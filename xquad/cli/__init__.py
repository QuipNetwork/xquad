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

"""The `xquad` command.

`xquad vm asm|dis|run|check` are the XQVM tools; `xquad quip ...` manages
Quip accounts and order receipts. Each command module imports only
`click` at module level and its backing package inside the command, so
`xquad --help` stays fast.
"""

from __future__ import annotations

from typing import Any

import click

from xquad.cli.asm import asm
from xquad.cli.check import check
from xquad.cli.dis import dis
from xquad.cli.quip import quip
from xquad.cli.run import run

__all__ = ["main"]


class _XquadGroup(click.Group):
    """The root group, named `xquad` in usage and error lines however it was started.

    click otherwise takes the name from `argv[0]`: `xquad.EXE` for the script
    Windows installs, `python -m xquad` for the module.
    """

    def main(self, args: Any = None, prog_name: str | None = None, **extra: Any) -> Any:
        return super().main(args, prog_name or "xquad", **extra)


# Children inherit the help option names.
@click.group(cls=_XquadGroup, context_settings={"help_option_names": ["-h", "--help"]})
@click.version_option(None, "-V", "--version", package_name="xquad", prog_name="xquad", message="%(prog)s %(version)s")
def main() -> None:
    """XQuad toolchain driver."""


@main.group()
def vm() -> None:
    """XQVM tools: assemble, disassemble, run and check bytecode."""


for _command in (asm, dis, run, check):
    vm.add_command(_command)

main.add_command(quip)
