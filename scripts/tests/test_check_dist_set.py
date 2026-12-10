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

"""Behavioural tests for scripts/check-dist-set.sh.

The script is the last guard before release:pypi uploads: it refuses a
dist/ that is not exactly the sdist plus one wheel per release tag. PyPI
never lets a version's files be replaced, so a partial or stray upload
cannot be taken back. Each case builds a directory of empty files named
like the artefacts, since the script matches by name alone.

Every case runs under each bash on the host: the script also runs from
scripts/macos-wheels.sh, where the bash on PATH may be macOS's 3.2.
"""

from __future__ import annotations

import shutil
import subprocess
import sys
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parents[1] / "check-dist-set.sh"

LINUX = [
    "manylinux2014_x86_64.manylinux_2_17_x86_64",
    "manylinux2014_aarch64.manylinux_2_17_aarch64",
]
MACOS = ["macosx_11_0_arm64", "macosx_10_12_x86_64"]
RELEASE = LINUX + MACOS
SDIST = "xquad-0.7.0.tar.gz"


def wheel(tag: str, version: str = "0.7.0") -> str:
    return f"xquad-{version}-cp313-abi3-{tag}.whl"


def _bashes() -> list[str]:
    found = {}
    for candidate in ("/bin/bash", shutil.which("bash")):
        if candidate and Path(candidate).exists():
            found[Path(candidate).resolve()] = candidate
    return list(found.values())


@pytest.fixture(params=_bashes())
def bash(request: pytest.FixtureRequest) -> str:
    return request.param


def make_dir(tmp_path: Path, names: list[str]) -> Path:
    directory = tmp_path / "dist"
    directory.mkdir()
    for name in names:
        (directory / name).touch()
    return directory


def run(bash: str, *args: str | Path) -> subprocess.CompletedProcess[str]:
    if sys.platform == "win32":
        pytest.skip("drives a bash script with POSIX tools on PATH; native Windows has neither")
    return subprocess.run(
        [bash, str(SCRIPT), *map(str, args)],
        capture_output=True,
        text=True,
        check=False,
    )


def test_release_set_passes(tmp_path: Path, bash: str) -> None:
    dist = make_dir(tmp_path, [SDIST, *map(wheel, RELEASE)])
    result = run(bash, "--sdist", dist, *RELEASE)
    assert result.returncode == 0, result.stderr


def test_wheels_only_set_passes(tmp_path: Path, bash: str) -> None:
    dist = make_dir(tmp_path, [wheel(tag) for tag in MACOS])
    result = run(bash, dist, *MACOS)
    assert result.returncode == 0, result.stderr


def test_missing_wheel_fails(tmp_path: Path, bash: str) -> None:
    dist = make_dir(tmp_path, [SDIST, *map(wheel, LINUX)])
    result = run(bash, "--sdist", dist, *RELEASE)
    assert result.returncode == 1
    for tag in MACOS:
        assert f"cp313-abi3-{tag} in {dist}, found 0" in result.stderr
    assert "holds 3 files, expected 5" in result.stderr


def test_duplicate_wheel_fails(tmp_path: Path, bash: str) -> None:
    dist = make_dir(tmp_path, [SDIST, *map(wheel, RELEASE), wheel(MACOS[0], "0.6.0")])
    result = run(bash, "--sdist", dist, *RELEASE)
    assert result.returncode == 1
    assert f"cp313-abi3-{MACOS[0]} in {dist}, found 2" in result.stderr


def test_wrong_deployment_target_fails(tmp_path: Path, bash: str) -> None:
    dist = make_dir(tmp_path, [SDIST, *map(wheel, LINUX), wheel(MACOS[0]), wheel("macosx_10_13_x86_64")])
    result = run(bash, "--sdist", dist, *RELEASE)
    assert result.returncode == 1
    assert f"cp313-abi3-{MACOS[1]} in {dist}, found 0" in result.stderr


def test_stray_file_fails_and_is_listed(tmp_path: Path, bash: str) -> None:
    dist = make_dir(tmp_path, [SDIST, *map(wheel, RELEASE), "notes.txt"])
    result = run(bash, "--sdist", dist, *RELEASE)
    assert result.returncode == 1
    assert "holds 6 files, expected 5" in result.stderr
    assert "  notes.txt" in result.stderr


def test_missing_sdist_fails(tmp_path: Path, bash: str) -> None:
    dist = make_dir(tmp_path, list(map(wheel, RELEASE)))
    result = run(bash, "--sdist", dist, *RELEASE)
    assert result.returncode == 1
    assert "expected one xquad sdist" in result.stderr


def test_sdist_without_flag_is_a_stray(tmp_path: Path, bash: str) -> None:
    dist = make_dir(tmp_path, [SDIST, *map(wheel, MACOS)])
    result = run(bash, dist, *MACOS)
    assert result.returncode == 1
    assert "holds 3 files, expected 2" in result.stderr


def test_empty_directory_fails(tmp_path: Path, bash: str) -> None:
    dist = make_dir(tmp_path, [])
    result = run(bash, dist, *MACOS)
    assert result.returncode == 1
    assert "holds 0 files, expected 2" in result.stderr


@pytest.mark.parametrize("args", [[], ["--sdist"], ["dist-only"]])
def test_usage_errors(tmp_path: Path, bash: str, args: list[str]) -> None:
    result = run(bash, *args)
    assert result.returncode == 2
    assert "usage:" in result.stderr


def test_missing_directory_is_a_usage_error(tmp_path: Path, bash: str) -> None:
    result = run(bash, tmp_path / "absent", *MACOS)
    assert result.returncode == 2
    assert "is not a directory" in result.stderr
