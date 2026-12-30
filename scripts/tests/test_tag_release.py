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
"""Behavioural tests for scripts/tag-release.py.

Each test serves a small fake of the GitHub REST API on a local port,
runs the script against it the way release-auto-tag.yml does, and checks
the exit code and the writes the fake received.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import threading
from collections.abc import Iterator
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from typing import Any

import pytest

SCRIPT = Path(__file__).resolve().parents[1] / "tag-release.py"
SHA = "a" * 40
OTHER_SHA = "b" * 40
TAG_OBJECT = "c" * 40
PREFIX = "/repos/QuipNetwork/xquad/"
PULLS = f"commits/{SHA}/pulls"
REF = "git/ref/tags/v0.7.2"
RUNS = f"actions/workflows/ci.yml/runs?branch=v0.7.2&head_sha={SHA}"
DISPATCH = "actions/workflows/ci.yml/dispatches"
BODY = """## Release v0.7.2

- [ ] a checklist box, QUI-1234

<!-- release-notes:start -->
### Highlights

- one thing
<!-- release-notes:end -->
"""


def head(ref: str, repo: str | None = "QuipNetwork/xquad") -> dict[str, Any]:
    return {"ref": ref, "repo": repo and {"full_name": repo}}


def pull(**overrides: Any) -> dict[str, Any]:
    return {
        "merged_at": "2026-12-30T00:00:00Z",
        "merge_commit_sha": SHA,
        "head": head("release/v0.7.2"),
        "base": {"ref": "main"},
        "body": BODY,
        **overrides,
    }


class FakeGitHub:
    """Canned (status, body) replies by "METHOD path"; a list of replies is served in turn."""

    def __init__(self) -> None:
        self.replies: dict[str, Any] = {
            f"GET {PULLS}": (200, [pull()]),
            f"GET {REF}": (404, {"message": "Not Found"}),
            "POST git/tags": (201, {"sha": TAG_OBJECT}),
            "POST git/refs": (201, {}),
            f"GET {RUNS}": (200, {"total_count": 0}),
            f"POST {DISPATCH}": (204, None),
        }
        self.writes: list[tuple[str, dict[str, Any]]] = []
        fake = self

        class Handler(BaseHTTPRequestHandler):
            def _reply(self) -> None:
                path = self.path.removeprefix(PREFIX)
                length = int(self.headers.get("Content-Length") or 0)
                if length:
                    fake.writes.append((path, json.loads(self.rfile.read(length))))
                reply = fake.replies.get(f"{self.command} {path}", (500, {"message": f"unexpected {path}"}))
                if isinstance(reply, list):
                    reply = reply.pop(0)
                status, body = reply
                raw = b"" if body is None else json.dumps(body).encode()
                self.send_response(status)
                self.send_header("Content-Length", str(len(raw)))
                self.end_headers()
                self.wfile.write(raw)

            do_GET = _reply
            do_POST = _reply

            def log_message(self, format: str, *args: Any) -> None:
                pass

        self.server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
        threading.Thread(target=self.server.serve_forever, daemon=True).start()

    def run(self) -> subprocess.CompletedProcess[str]:
        env = {
            **os.environ,
            "GITHUB_API_URL": f"http://127.0.0.1:{self.server.server_port}",
            "GH_TOKEN": "test-token",
            "REPO": "QuipNetwork/xquad",
            "SHA": SHA,
            "LOOKUP_DELAY_SECONDS": "0",
            "no_proxy": "127.0.0.1",
        }
        return subprocess.run([sys.executable, str(SCRIPT)], env=env, capture_output=True, text=True)


@pytest.fixture
def github() -> Iterator[FakeGitHub]:
    if sys.platform == "win32":
        pytest.skip("runs release-summary.sh, a bash script with POSIX tools on PATH; native Windows has neither")
    fake = FakeGitHub()
    yield fake
    fake.server.shutdown()
    fake.server.server_close()


def test_release_merge_is_tagged_with_its_summary_and_started(github: FakeGitHub) -> None:
    result = github.run()
    assert result.returncode == 0, result.stderr
    assert github.writes == [
        (
            "git/tags",
            {"tag": "v0.7.2", "message": "### Highlights\n\n- one thing\n", "object": SHA, "type": "commit"},
        ),
        ("git/refs", {"ref": "refs/tags/v0.7.2", "sha": TAG_OBJECT}),
        (DISPATCH, {"ref": "refs/tags/v0.7.2"}),
    ]


@pytest.mark.parametrize("body", [None, "no markers here"])
def test_missing_summary_still_tags_with_the_placeholder(github: FakeGitHub, body: str | None) -> None:
    github.replies[f"GET {PULLS}"] = (200, [pull(body=body)])
    assert github.run().returncode == 0
    assert github.writes[0][1]["message"].startswith("**Release summary missing.**")


@pytest.mark.parametrize(
    "pulls",
    [
        [],
        [pull(head=head("feature/x"))],
        [pull(head=head("release/v0.7.2-rc1"))],
        [pull(head=head("release/v0.7.2", "someone/xquad"))],
        [pull(head=head("release/v0.7.2", None))],
        [pull(merged_at=None)],
        [pull(merge_commit_sha=OTHER_SHA)],
        [pull(base={"ref": "dev"})],
    ],
)
def test_other_pushes_write_nothing(github: FakeGitHub, pulls: list[dict[str, Any]]) -> None:
    github.replies[f"GET {PULLS}"] = (200, pulls)
    result = github.run()
    assert result.returncode == 0, result.stderr
    assert "nothing to tag" in result.stdout
    assert github.writes == []


def test_late_pull_request_record_is_waited_for(github: FakeGitHub) -> None:
    github.replies[f"GET {PULLS}"] = [(200, []), (200, [pull()])]
    assert github.run().returncode == 0
    assert github.writes[-1][0] == DISPATCH


@pytest.mark.parametrize("runs", [0, 1])
def test_rerun_keeps_the_tag_and_starts_only_a_missing_run(github: FakeGitHub, runs: int) -> None:
    github.replies[f"GET {REF}"] = (200, {"object": {"type": "tag", "sha": TAG_OBJECT}})
    github.replies[f"GET git/tags/{TAG_OBJECT}"] = (200, {"object": {"type": "commit", "sha": SHA}})
    github.replies[f"GET {RUNS}"] = (200, {"total_count": runs})
    assert github.run().returncode == 0
    assert [path for path, _ in github.writes] == ([] if runs else [DISPATCH])


def test_tag_on_another_commit_fails(github: FakeGitHub) -> None:
    github.replies[f"GET {REF}"] = (200, {"object": {"type": "commit", "sha": OTHER_SHA}})
    result = github.run()
    assert result.returncode == 1
    assert OTHER_SHA in result.stderr
    assert github.writes == []


@pytest.mark.parametrize("call", [f"GET {PULLS}", "POST git/tags", "POST git/refs", f"POST {DISPATCH}"])
def test_api_failure_is_red(github: FakeGitHub, call: str) -> None:
    github.replies[call] = (403, {"message": "Resource not accessible by integration"})
    result = github.run()
    assert result.returncode == 1
    assert "HTTP 403" in result.stderr
