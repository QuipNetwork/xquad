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

"""The first `import xqsa` in a fresh environment prints no SyntaxWarning.

dwave-samplers' docstrings hold invalid escape sequences, which Python 3.13
reports when it first compiles them. `xqsa/__init__.py` filters them; this
compiles everything afresh in a subprocess, so the cached `.pyc` files of
earlier runs cannot hide a warning.
"""

from __future__ import annotations

import subprocess
import sys
from pathlib import Path


def test_first_import_prints_no_syntax_warning(tmp_path: Path) -> None:
    result = subprocess.run(
        # An empty pycache prefix compiles every module afresh, and
        # `always` shows a SyntaxWarning whatever the environment's filters.
        [sys.executable, "-X", f"pycache_prefix={tmp_path}", "-W", "always::SyntaxWarning", "-c", "import xqsa"],
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    assert result.returncode == 0, result.stderr
    assert "SyntaxWarning" not in result.stderr
    # The run compiled the modules instead of reading a cache.
    assert any(tmp_path.rglob("*.pyc"))
