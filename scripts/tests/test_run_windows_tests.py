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

"""scripts/run-windows-tests.ps1 selects the tests the Makefile selects.

Windows has no `make`, so the script repeats the pytest paths and marker
expressions of `make test-py` and `make test-quip-sign`. Nothing on Windows
would notice the two drifting apart: the Windows job would go on passing
over a suite that is no longer the one Linux runs. These tests read both
files as text, so they hold the script to the Makefile on any platform.
"""

from __future__ import annotations

import re
import shlex
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "run-windows-tests.ps1"
MAKEFILE = ROOT / "Makefile"


def _makefile_selection(target: str) -> tuple[list[str], str]:
    """The paths and the `-m` expression of the pytest line in `target`'s recipe."""
    lines = MAKEFILE.read_text(encoding="utf-8").splitlines()
    start = next(i for i, line in enumerate(lines) if line.startswith(f"{target}:"))
    recipe = []
    for line in lines[start + 1 :]:
        if not line.startswith("\t"):
            break
        recipe.append(line)
    pytest_lines = [line for line in recipe if " pytest " in line]
    assert len(pytest_lines) == 1, f"expected one pytest line in {target}, found {pytest_lines}"
    words = shlex.split(pytest_lines[0])
    args = words[words.index("pytest") + 1 :]
    marker_at = args.index("-m")
    assert args[marker_at + 2 :] == [], f"{target} passes pytest options the script does not know: {args}"
    return args[:marker_at], args[marker_at + 1]


def _script_array(name: str) -> list[str]:
    text = SCRIPT.read_text(encoding="utf-8")
    match = re.search(rf"^\${name} = @\((.*)\)$", text, flags=re.MULTILINE)
    assert match, f"${name} is not assigned as a one-line array in {SCRIPT.name}"
    return re.findall(r"'([^']*)'", match.group(1))


def _script_string(name: str) -> str:
    text = SCRIPT.read_text(encoding="utf-8")
    match = re.search(rf"^\${name} = '([^']*)'$", text, flags=re.MULTILINE)
    assert match, f"${name} is not assigned as a one-line string in {SCRIPT.name}"
    return match.group(1)


@pytest.mark.parametrize(
    ("target", "paths", "markers"),
    [
        ("test-py", "StandardPaths", "StandardMarkers"),
        ("test-quip-sign", "QuipPaths", "QuipMarkers"),
    ],
)
def test_script_selection_matches_the_makefile(target: str, paths: str, markers: str) -> None:
    make_paths, make_markers = _makefile_selection(target)
    assert _script_array(paths) == make_paths
    assert _script_string(markers) == make_markers


def test_script_syncs_the_extra_the_quip_run_needs() -> None:
    """Without the extra the signing module is skipped whole and the quip run passes over nothing."""
    assert "'sync', '--locked', '--extra', 'quip'" in SCRIPT.read_text(encoding="utf-8")
