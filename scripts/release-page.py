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
# Release page builder (QUI-1896).
#
# Builds the body of one release's GitLab Release page from two parts:
#
#   1. The summary: the text between the release-notes markers of the
#      release merge request, which release:auto-tag froze into the
#      annotated tag message (scripts/release-summary.sh). Before the tag
#      exists, `--summary FILE` stands in for it, so the release MR can
#      preview the page.
#   2. The changelog: git-cliff's render of the release's range, as
#      `make changelog-release ... STRIP=all` writes it. cliff.toml has
#      already dropped the internal entries and the ticket ids.
#
# Between and after them it writes the generated sections: the packages
# on crates.io and PyPI, the install line, the documentation link, the
# changelog folded into <details> with its entry count, and the compare
# link to the previous release. The packages are listed without asking
# the registries: release:notes runs after release:crates and
# release:pypi, so by then they have published.
#
# The page is public. A ticket id anywhere in it fails the run before
# anything is written, so release:notes publishes nothing rather than
# the id; the summary is the only way one can still get in.
#
# Stdlib only: run through the Makefile's VERPY, with no project install.
#
# Usage: release-page.py VERSION CHANGELOG [--summary FILE]

from __future__ import annotations

import argparse
import re
import subprocess
import sys
from pathlib import Path

CRATES = ("xqvm", "xqasm")
PYPI = ("xquad",)
DOCS = "https://developers.quip.network/docs/xquad/"
REPO = "https://github.com/QuipNetwork/xquad"

# Must match scripts/release-summary.sh, which writes it into the tag when
# the release MR had no summary; scripts/tests/test_release_page.py holds
# the two together.
PLACEHOLDER = (
    "**Release summary missing.** This page was published without its summary. "
    'Maintainers: add it by hand (RELEASING.md, "Release page").'
)

TICKET_ID = re.compile(r"QUI-\d+", re.IGNORECASE)
STABLE_TAG = re.compile(r"v\d+\.\d+\.\d+")


class PageError(Exception):
    """Raised when the page cannot be built or must not be published."""


def _git(*args: str) -> str:
    """Run one git command and return its stdout; raise PageError if it fails."""
    result = subprocess.run(["git", *args], capture_output=True, text=True)
    if result.returncode != 0:
        raise PageError(f"git {' '.join(args)}: {result.stderr.strip()}")
    return result.stdout


def _tag_exists(tag: str) -> bool:
    return (
        subprocess.run(["git", "rev-parse", "-q", "--verify", f"refs/tags/{tag}"], capture_output=True).returncode == 0
    )


def previous_release(tag: str) -> str:
    """The newest release tag before `tag`, or before HEAD when `tag` does not exist yet.

    The same lookup as the Makefile's changelog-release, so the diff link
    spans the range the changelog was rendered from: prerelease tags
    (anything with a `-`) are never a boundary.
    """
    ref = f"{tag}^" if _tag_exists(tag) else "HEAD"
    prev = _git("describe", "--tags", "--abbrev=0", "--exclude=*-*", ref).strip()
    if not STABLE_TAG.fullmatch(prev):
        raise PageError(f"previous release of {tag} is {prev!r}, not a vX.Y.Z tag")
    return prev


def tag_summary(tag: str) -> str:
    """The summary release:auto-tag wrote into the annotated tag `tag`.

    A lightweight tag is refused: `%(contents)` would give the tagged
    commit's message, which would then be published as the summary.
    `%(contents)` ends with the signature on a signed tag (the legacy
    manual flow signs), so that is cut off the end.
    """
    if not _tag_exists(tag):
        raise PageError(f"no tag {tag}; pass --summary to preview a page before the tag exists")
    if _git("cat-file", "-t", f"refs/tags/{tag}").strip() != "tag":
        raise PageError(
            f"{tag} is a lightweight tag and carries no summary; build the page with"
            ' --summary and publish it by hand (RELEASING.md, "Release page")'
        )
    contents = _git("tag", "-l", "--format=%(contents)", tag)
    signature = _git("tag", "-l", "--format=%(contents:signature)", tag).rstrip("\n")
    if signature:
        contents = contents.rstrip("\n").removesuffix(signature)
    return contents


def changelog(text: str) -> tuple[str, int]:
    """git-cliff's render without its version heading, and its entry count.

    Each `### Group` gets a blank line under it, which GitLab and GitHub
    need to render the list that follows inside <details>.
    """
    groups: dict[str, list[str]] = {}
    current = None
    for line in text.splitlines():
        if line.startswith("### "):
            current = line.removeprefix("### ").strip()
            groups.setdefault(current, [])
        elif line.startswith("- ") and current is not None:
            groups[current].append(line)
    out: list[str] = []
    for group, entries in groups.items():
        if entries:
            out += [f"### {group}", "", *entries, ""]
    return "\n".join(out).strip(), sum(map(len, groups.values()))


def build(version: str, prev: str, summary: str, log: str) -> str:
    """The page for `version` (X.Y.Z): summary, packages, install, docs, changelog, diff link."""
    summary = summary.strip() or PLACEHOLDER
    body, count = changelog(log)
    crates = " · ".join(f"[{c}](https://crates.io/crates/{c}/{version})" for c in CRATES)
    pypi = " · ".join(f"[{p}](https://pypi.org/project/{p}/{version}/)" for p in PYPI)
    lines = [
        summary,
        "",
        "### Packages",
        "",
        "| Registry | Packages |",
        "| --- | --- |",
        f"| crates.io | {crates} |",
        f"| PyPI | {pypi} |",
        "",
        "```sh",
        f"pip install xquad=={version}",
        "```",
        "",
        f"Documentation: [developers.quip.network/docs/xquad]({DOCS})",
        "",
        "<details>",
        f"<summary>Full changelog ({count} {'change' if count == 1 else 'changes'})</summary>",
        "",
        body,
        "",
        "</details>",
        "",
        f"**Full diff**: [{prev}...v{version}]({REPO}/-/compare/{prev}...v{version})",
    ]
    page = "\n".join(lines) + "\n"
    leaks = sorted(set(TICKET_ID.findall(page)), key=lambda t: int(t.partition("-")[2]))
    if leaks:
        raise PageError(
            "ticket ids on the public page: "
            + ", ".join(leaks)
            + ". cliff.toml strips them from the changelog, so they come from the release summary: "
            'publish the page by hand without them (RELEASING.md, "Release page")'
        )
    return page


def main(argv: list[str]) -> int:
    parser = argparse.ArgumentParser(description="Build one xquad release page (QUI-1896).")
    parser.add_argument("version", help="the release tag, vX.Y.Z")
    parser.add_argument("changelog", type=Path, help="git-cliff's render of the release (STRIP=all)")
    parser.add_argument("--summary", type=Path, help="the summary to use in place of the tag message")
    args = parser.parse_args(argv)

    try:
        if not STABLE_TAG.fullmatch(args.version):
            raise PageError(f"{args.version!r} is not a release tag (vX.Y.Z); prereleases get no page")
        summary = args.summary.read_text(encoding="utf-8") if args.summary else tag_summary(args.version)
        prev = previous_release(args.version)
        page = build(args.version.removeprefix("v"), prev, summary, args.changelog.read_text(encoding="utf-8"))
    except (PageError, OSError) as exc:
        print(f"error: release-page: {exc}", file=sys.stderr)
        return 1
    sys.stdout.write(page)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
