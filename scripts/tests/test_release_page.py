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
"""Tests for scripts/release-page.py, the release page release:notes publishes.

The format tests call the builder directly. The tag tests build a
throwaway repository with release and prerelease tags and run the
script's entry point in it, the way release:notes does on a tag.
"""

from __future__ import annotations

import importlib.util
import subprocess
import sys
from pathlib import Path

import pytest

SCRIPTS = Path(__file__).resolve().parents[1]


def _load():
    spec = importlib.util.spec_from_file_location("release_page", SCRIPTS / "release-page.py")
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


release_page = _load()

CHANGELOG = """## [1.1.0] - 2026-12-16

### Added
- **xqvm**: Add a thing

### Fixed
- **xqsa**: Fix a thing
- Fix another thing **[BREAKING]**
"""

GIT_CONFIG = [
    "-c",
    "user.name=Test Author",
    "-c",
    "user.email=test@example.com",
    "-c",
    "commit.gpgsign=false",
    "-c",
    "tag.gpgsign=false",
    "-c",
    "core.hooksPath=/dev/null",
]


def git(repo: Path, *args: str) -> None:
    subprocess.run(["git", "-C", str(repo), *GIT_CONFIG, *args], check=True, capture_output=True, text=True)


def test_the_page_has_every_section_in_order() -> None:
    page = release_page.build("1.1.0", "v1.0.0", "The release does a thing.\n", CHANGELOG)
    assert page == (
        "The release does a thing.\n"
        "\n"
        "### Packages\n"
        "\n"
        "| Registry | Packages |\n"
        "| --- | --- |\n"
        "| crates.io | [xqvm](https://crates.io/crates/xqvm/1.1.0) · [xqasm](https://crates.io/crates/xqasm/1.1.0) |\n"
        "| PyPI | [xquad](https://pypi.org/project/xquad/1.1.0/) |\n"
        "\n"
        "```sh\n"
        "pip install xquad==1.1.0\n"
        "```\n"
        "\n"
        "Documentation: [developers.quip.network/docs/xquad](https://developers.quip.network/docs/xquad/)\n"
        "\n"
        "<details>\n"
        "<summary>Full changelog (3 changes)</summary>\n"
        "\n"
        "### Added\n"
        "\n"
        "- **xqvm**: Add a thing\n"
        "\n"
        "### Fixed\n"
        "\n"
        "- **xqsa**: Fix a thing\n"
        "- Fix another thing **[BREAKING]**\n"
        "\n"
        "</details>\n"
        "\n"
        "**Full diff**: [v1.0.0...v1.1.0](https://github.com/QuipNetwork/xquad/-/compare/v1.0.0...v1.1.0)\n"
    )


def test_the_changelog_drops_its_heading_and_empty_groups() -> None:
    body, count = release_page.changelog("## [1.1.0] - 2026-12-16\n\n### Added\n\n### Fixed\n- one\n")
    assert body == "### Fixed\n\n- one"
    assert count == 1


def test_a_single_change_is_not_plural() -> None:
    page = release_page.build("1.1.0", "v1.0.0", "Summary.", "### Fixed\n- one\n")
    assert "<summary>Full changelog (1 change)</summary>" in page


def test_an_empty_summary_publishes_the_placeholder() -> None:
    page = release_page.build("1.1.0", "v1.0.0", "\n  \n", CHANGELOG)
    assert page.startswith(release_page.PLACEHOLDER + "\n\n### Packages\n")


def test_a_ticket_id_fails_the_page() -> None:
    with pytest.raises(release_page.PageError, match="QUI-12, QUI-345"):
        release_page.build("1.1.0", "v1.0.0", "Fixes QUI-345 and QUI-12.", CHANGELOG)


def test_a_lowercase_ticket_id_fails_the_page() -> None:
    with pytest.raises(release_page.PageError, match="qui-1896"):
        release_page.build("1.1.0", "v1.0.0", "Work from feature/qui-1896.", CHANGELOG)


@pytest.mark.skipif(sys.platform == "win32", reason="drives a bash script; native Windows has none")
def test_the_placeholder_matches_the_one_the_tag_carries() -> None:
    result = subprocess.run(
        ["bash", str(SCRIPTS / "release-summary.sh")], input="", capture_output=True, text=True, check=True
    )
    assert result.stdout == release_page.PLACEHOLDER + "\n"


@pytest.fixture
def repo(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    """A repository with v1.0.0, a prerelease v1.1.0-rc1, and an untagged commit on top."""
    git(tmp_path, "init", "-q", "-b", "main")
    for subject, tag in (("feat: one", "v1.0.0"), ("feat: two", "v1.1.0-rc1"), ("feat: three", None)):
        git(tmp_path, "commit", "-q", "--allow-empty", "-m", subject)
        if tag:
            git(tmp_path, "tag", "-a", tag, "-m", tag)
    (tmp_path / "notes.md").write_text(CHANGELOG)
    monkeypatch.chdir(tmp_path)
    return tmp_path


def test_a_tag_supplies_the_summary_and_the_previous_release(repo: Path, capsys: pytest.CaptureFixture[str]) -> None:
    summary = repo / "summary.md"
    summary.write_text("The release does a thing.\n\n### Highlights\n\n- one\n")
    git(repo, "tag", "-a", "--cleanup=verbatim", "-F", str(summary), "v1.1.0")

    assert release_page.main(["v1.1.0", "notes.md"]) == 0
    page = capsys.readouterr().out
    assert page.startswith("The release does a thing.\n\n### Highlights\n\n- one\n\n### Packages\n")
    # The prerelease tag between them is never the previous release.
    assert page.endswith("[v1.0.0...v1.1.0](https://github.com/QuipNetwork/xquad/-/compare/v1.0.0...v1.1.0)\n")


def test_before_the_tag_the_summary_comes_from_a_file(repo: Path, capsys: pytest.CaptureFixture[str]) -> None:
    (repo / "summary.md").write_text("Preview summary.\n")
    assert release_page.main(["v1.1.0", "notes.md", "--summary", "summary.md"]) == 0
    page = capsys.readouterr().out
    assert page.startswith("Preview summary.\n\n### Packages\n")
    assert "[v1.0.0...v1.1.0]" in page


def test_before_the_tag_without_a_summary_it_fails(repo: Path, capsys: pytest.CaptureFixture[str]) -> None:
    assert release_page.main(["v1.1.0", "notes.md"]) == 1
    assert "pass --summary" in capsys.readouterr().err


def test_a_lightweight_tag_is_refused(repo: Path, capsys: pytest.CaptureFixture[str]) -> None:
    git(repo, "tag", "v1.1.0")
    assert release_page.main(["v1.1.0", "notes.md"]) == 1
    captured = capsys.readouterr()
    assert captured.out == ""
    assert "lightweight tag" in captured.err


def test_a_prerelease_gets_no_page(repo: Path, capsys: pytest.CaptureFixture[str]) -> None:
    assert release_page.main(["v1.1.0-rc1", "notes.md"]) == 1
    assert "prereleases get no page" in capsys.readouterr().err


def test_a_ticket_id_in_the_tag_writes_nothing(repo: Path, capsys: pytest.CaptureFixture[str]) -> None:
    git(repo, "tag", "-a", "v1.1.0", "-m", "Summary naming QUI-7.")
    assert release_page.main(["v1.1.0", "notes.md"]) == 1
    captured = capsys.readouterr()
    assert captured.out == ""
    assert "QUI-7" in captured.err
