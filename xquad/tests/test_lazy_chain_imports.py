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

"""Importing XQuad loads none of SolverQuip's chain stack.

`substrate-interface`, `quip-signer`, `scalecodec`, `websocket-client` and
`certifi` are base dependencies, but `xqsa.quip` and `xquad quip` import
them inside the functions that reach the chain. This checks, in a fresh
interpreter, that `import xqsa` and `xquad` startup leave them unloaded, so a
module-level import of one fails here instead of slowing every start.
"""

from __future__ import annotations

import json
import subprocess
import sys

_CHAIN_STACK = ("substrateinterface", "quip_signer", "scalecodec", "websocket", "certifi")

_PROBE = f"""
import json, sys
import xqsa, xqsa.quip, xquad, xquad.cli, xquad.cli.quip
roots = {_CHAIN_STACK!r}
print(json.dumps(sorted(m for m in sys.modules if m.split(".")[0] in roots)))
"""


def test_import_loads_no_chain_module() -> None:
    result = subprocess.run(
        [sys.executable, "-c", _PROBE],
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    assert result.returncode == 0, result.stderr
    assert json.loads(result.stdout) == []
