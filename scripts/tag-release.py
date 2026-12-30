#!/usr/bin/env python3
# Copyright (C) 2026 Postquant Labs Incorporated
#
# This program is free software: you can redistribute it and/or modify
# it under the terms of the GNU Affero General Public License as published by
# the Free Software Foundation, either version 3 of the License, or
# (at your option) any later version.
#
# This program is distributed in the hope that it will be useful,
# but WITHOUT ANY WARRANTY; without even the implied warranty of
# MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
# GNU Affero General Public License for more details.
#
# You should have received a copy of the GNU Affero General Public License
# along with this program.  If not, see <https://www.gnu.org/licenses/>.
#
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Tag a merged release pull request and start the release pipeline.
#
# release-auto-tag.yml runs this on every push to main. When the pushed
# commit is the merge of a `release/vX.Y.Z` pull request, it creates the
# annotated tag `vX.Y.Z` on that commit and starts ci.yml on the tag.
# Any other push exits 0 having done nothing. That includes a pull request
# from a fork, whatever its branch is called: anyone can name a branch
# `release/vX.Y.Z` in a fork, and only push access here may start a release.
#
# The message is the release summary from the pull request's description
# (scripts/release-summary.sh), which the release page reads back from
# the tag.
#
# ci.yml has to be started by hand. GitHub starts no workflow for a tag
# created with GITHUB_TOKEN, except through workflow_dispatch and
# repository_dispatch, so the tag alone would publish nothing and leave
# nothing red. A dispatch on `refs/tags/vX.Y.Z` gives ci.yml the same
# github.ref and github.ref_type as a tag push.
#
# Safe to re-run: an existing tag on this commit is kept, and ci.yml is
# started only if it has no run on the tag yet, so a run that stopped
# between the two steps can be finished. A tag of that name on another
# commit is an error, since the merged release would never publish.
#
# Every API failure exits non-zero. A release that silently never
# happens is worse than a red workflow.
#
# Environment:
#   GH_TOKEN        -- needs contents: write (the tag), pull-requests: read
#                      and actions: write (the dispatch).
#   REPO            -- owner/name.
#   SHA             -- the commit pushed to main.
#   GITHUB_API_URL  -- set by the runner.
#   LOOKUP_DELAY_SECONDS -- optional wait between lookups; the tests use 0.
#
# Standard library only: it runs on the runner's own python3.

from __future__ import annotations

import json
import os
import re
import subprocess
import sys
import time
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Any

RELEASE_BRANCH = re.compile(r"release/(v\d+\.\d+\.\d+)")
SUMMARY_SCRIPT = Path(__file__).resolve().parent / "release-summary.sh"
WORKFLOW = "ci.yml"

# The job starts within seconds of the merge, and GitHub may not have tied
# the commit to its pull request yet. An empty answer looks the same as an
# ordinary push, so it is asked for again before it is believed.
LOOKUP_ATTEMPTS = 3
LOOKUP_DELAY_SECONDS = 5.0


class TagError(Exception):
    """Raised when the release cannot be tagged or started."""


class GitHub:
    """The few REST calls this script makes against one repository."""

    def __init__(self, api_url: str, repo: str, token: str) -> None:
        self._base = f"{api_url.rstrip('/')}/repos/{repo}"
        self._token = token

    def call(self, method: str, path: str, body: dict[str, Any] | None = None, *, missing_ok: bool = False) -> Any:
        """Return the decoded response, or None when it is empty or an allowed 404."""
        request = urllib.request.Request(
            f"{self._base}/{path}", data=None if body is None else json.dumps(body).encode(), method=method
        )
        request.add_header("Authorization", f"Bearer {self._token}")
        request.add_header("Accept", "application/vnd.github+json")
        request.add_header("X-GitHub-Api-Version", "2022-11-28")
        request.add_header("Content-Type", "application/json")
        try:
            with urllib.request.urlopen(request, timeout=30) as response:
                raw = response.read()
        except urllib.error.HTTPError as exc:
            if exc.code == 404 and missing_ok:
                return None
            detail = exc.read().decode(errors="replace")[:300]
            raise TagError(f"{method} {path}: HTTP {exc.code}: {detail}") from exc
        except OSError as exc:
            raise TagError(f"{method} {path}: {exc}") from exc
        return json.loads(raw) if raw else None


def merged_pull(github: GitHub, sha: str, delay: float) -> dict[str, Any] | None:
    """The pull request whose merge into main produced `sha`, or None for any other push."""
    for attempt in range(1, LOOKUP_ATTEMPTS + 1):
        for pull in github.call("GET", f"commits/{sha}/pulls"):
            if pull["merged_at"] and pull["merge_commit_sha"] == sha and pull["base"]["ref"] == "main":
                return pull
        if attempt < LOOKUP_ATTEMPTS:
            print(f"No merged pull request for {sha} yet (attempt {attempt}/{LOOKUP_ATTEMPTS}).")
            time.sleep(delay)
    return None


def release_summary(description: str) -> str:
    """The public summary held in a release pull request's description."""
    result = subprocess.run(["bash", str(SUMMARY_SCRIPT)], input=description, stdout=subprocess.PIPE, text=True)
    if result.returncode != 0:
        raise TagError(f"release-summary.sh exited {result.returncode}")
    return result.stdout


def tagged_commit(github: GitHub, tag: str) -> str | None:
    """The commit `tag` points at, or None when there is no such tag."""
    ref = github.call("GET", f"git/ref/tags/{tag}", missing_ok=True)
    if ref is None:
        return None
    target = ref["object"]
    if target["type"] == "tag":
        target = github.call("GET", f"git/tags/{target['sha']}")["object"]
    return target["sha"]


def ensure_tag(github: GitHub, tag: str, sha: str, description: str) -> None:
    """Create the annotated tag on `sha`, or accept one that is already there."""
    existing = tagged_commit(github, tag)
    if existing == sha:
        print(f"Tag {tag} already exists on this commit.")
        return
    if existing is not None:
        raise TagError(f"tag {tag} already exists on {existing}, not on the release merge {sha}")
    message = release_summary(description)
    print(f"Tag message:\n{message}")
    created = github.call("POST", "git/tags", {"tag": tag, "message": message, "object": sha, "type": "commit"})
    github.call("POST", "git/refs", {"ref": f"refs/tags/{tag}", "sha": created["sha"]})
    print(f"Created tag {tag}.")


def ensure_pipeline(github: GitHub, tag: str, sha: str) -> None:
    """Start ci.yml on the tag unless it has already run there."""
    query = urllib.parse.urlencode({"branch": tag, "head_sha": sha})
    if github.call("GET", f"actions/workflows/{WORKFLOW}/runs?{query}")["total_count"]:
        print(f"{WORKFLOW} already has a run on {tag}; re-run that one if it failed.")
        return
    github.call("POST", f"actions/workflows/{WORKFLOW}/dispatches", {"ref": f"refs/tags/{tag}"})
    print(f"Started {WORKFLOW} on {tag}.")


def main() -> int:
    github = GitHub(
        os.environ.get("GITHUB_API_URL", "https://api.github.com"), os.environ["REPO"], os.environ["GH_TOKEN"]
    )
    sha = os.environ["SHA"]
    delay = float(os.environ.get("LOOKUP_DELAY_SECONDS", LOOKUP_DELAY_SECONDS))
    try:
        pull = merged_pull(github, sha, delay)
        if pull is None:
            print("No merged pull request for this commit -- nothing to tag.")
            return 0
        branch = pull["head"]["ref"]
        match = RELEASE_BRANCH.fullmatch(branch)
        if match is None:
            print(f"{branch} is not a release branch -- nothing to tag.")
            return 0
        # The head repository is null once a fork has been deleted.
        head_repo = (pull["head"]["repo"] or {}).get("full_name", "")
        if head_repo.lower() != os.environ["REPO"].lower():
            print(f"{branch} comes from a fork ({head_repo or 'deleted'}) -- nothing to tag.")
            return 0
        tag = match.group(1)
        ensure_tag(github, tag, sha, pull["body"] or "")
        ensure_pipeline(github, tag, sha)
    except TagError as exc:
        print(f"error: tag-release: {exc}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
