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

"""The `xquad` command in a real process: the installed script, `python -m xquad`, startup imports, fd-2 trace."""

from __future__ import annotations

import shutil
import signal
import subprocess
import sys
import time
from pathlib import Path

import pytest

XQUAD = shutil.which("xquad", path=str(Path(sys.executable).parent))


def _run(args: list[str], **kwargs: object) -> subprocess.CompletedProcess[str]:
    return subprocess.run(args, capture_output=True, text=True, check=False, **kwargs)


@pytest.mark.skipif(XQUAD is None, reason="the xquad console script is not installed beside this interpreter")
def test_installed_script_matches_python_m(tmp_path: Path) -> None:
    src = tmp_path / "prog.xqasm"
    src.write_text("PUSH 42\nHALT\n")
    script = _run([str(XQUAD), "vm", "run", "--text", str(src)])
    module = _run([sys.executable, "-m", "xquad", "vm", "run", "--text", str(src)])
    assert script.returncode == module.returncode == 0, script.stderr
    assert script.stdout == module.stdout == "stack (bottom to top):\n  42\n"
    assert _run([str(XQUAD), "--version"]).stdout == _run([sys.executable, "-m", "xquad", "--version"]).stdout
    usage = _run([str(XQUAD), "vm", "run"])
    assert usage.returncode == 2
    assert usage.stderr == _run([sys.executable, "-m", "xquad", "vm", "run"]).stderr
    assert usage.stderr.startswith("Usage: xquad vm run")


@pytest.mark.parametrize("args", [["--help"], ["vm", "asm", "--stdout"]], ids=["help", "vm-asm"])
def test_startup_leaves_solvers_and_dsl_unimported(tmp_path: Path, args: list[str]) -> None:
    src = tmp_path / "prog.xqasm"
    src.write_text("PUSH 42\nHALT\n")
    argv = [*args, str(src)] if args[0] == "vm" else args
    code = (
        "import sys\n"
        "from xquad.cli import main\n"
        f"sys.argv = ['xquad', *{argv!r}]\n"
        "try:\n"
        "    main()\n"
        "except SystemExit as e:\n"
        "    assert not e.code, e.code\n"
        "sys.stderr.write(' '.join(m for m in ('xqsa', 'xqcp') if m in sys.modules))\n"
    )
    result = subprocess.run([sys.executable, "-c", code], capture_output=True, check=True)
    assert result.stderr.decode().strip() == ""


def test_sigint_stops_an_unbounded_run(tmp_path: Path) -> None:
    src = tmp_path / "forever.xqasm"
    src.write_text(".0: NOP\nJUMP .0\n")
    trace = tmp_path / "trace.txt"
    args = ["vm", "run", "--text", "--unlimited-steps", "--trace", "--trace-file", str(trace), str(src)]
    if sys.platform == "win32":
        # Windows has no SIGINT to send; a console Ctrl-C is what a user's keypress raises. It goes to a whole
        # process group, so the child gets its own, and a new group starts with Ctrl-C ignored: the child turns
        # it back on before the CLI starts, the counterpart of SIG_DFL below.
        code = (
            "import ctypes, runpy, sys\n"
            "ctypes.windll.kernel32.SetConsoleCtrlHandler(None, 0)\n"
            f"sys.argv = ['xquad', *{args!r}]\n"
            "runpy.run_module('xquad', run_name='__main__')\n"
        )
        proc = subprocess.Popen([sys.executable, "-c", code], creationflags=subprocess.CREATE_NEW_PROCESS_GROUP)
        # STATUS_CONTROL_C_EXIT, the status an uncaught KeyboardInterrupt gives a Python script on Windows.
        interrupt, status = signal.CTRL_C_EVENT, 0xC000013A
    else:
        # SIG_DFL in the child, so Python installs its own handler there even if pytest inherited an ignore.
        proc = subprocess.Popen(
            [sys.executable, "-m", "xquad", *args],
            preexec_fn=lambda: signal.signal(signal.SIGINT, signal.SIG_DFL),
        )
        interrupt, status = signal.SIGINT, -signal.SIGINT
    try:
        # A trace on disk means the VM is running, so the CLI has already swapped the handler.
        deadline = time.monotonic() + 30
        while not (trace.exists() and trace.stat().st_size) and time.monotonic() < deadline:
            time.sleep(0.01)
        # Python gives an interrupt during startup the same status, so without a trace the test would prove nothing.
        assert trace.exists() and trace.stat().st_size, "the VM did not start within 30 s"
        proc.send_signal(interrupt)
        assert proc.wait(timeout=5) == status
    finally:
        proc.kill()
        proc.wait()


@pytest.mark.parametrize(
    ("target", "args"),
    [
        ("pathlib.Path.read_bytes", ["run"]),
        ("click.echo", ["run", "--text"]),
        ("pathlib.Path.read_bytes", ["asm", "--stdout"]),
        ("pathlib.Path.read_bytes", ["dis"]),
        ("pathlib.Path.read_bytes", ["check"]),
    ],
    ids=["run-reading", "run-printing", "asm", "dis", "check"],
)
def test_interrupt_outside_the_vm_run_is_not_a_failure(tmp_path: Path, target: str, args: list[str]) -> None:
    src = tmp_path / "prog.xqasm"
    src.write_text("PUSH 42\nHALT\n")
    code = (
        "import sys\n"
        "from unittest import mock\n"
        "from xquad.cli import main\n"
        f"sys.argv = ['xquad', 'vm', *{args!r}, {str(src)!r}]\n"
        f"with mock.patch({target!r}, side_effect=KeyboardInterrupt):\n"
        "    main()\n"
    )
    result = _run([sys.executable, "-c", code])
    assert result.returncode == (0xC000013A if sys.platform == "win32" else -signal.SIGINT), result.stderr
    assert result.stderr == ""


def test_run_trace_without_file_writes_to_stderr(tmp_path: Path) -> None:
    src = tmp_path / "prog.xqasm"
    src.write_text("PUSH 42\nHALT\n")
    result = _run([sys.executable, "-m", "xquad", "vm", "run", "--text", "--trace", str(src)])
    assert result.returncode == 0, result.stderr
    assert result.stderr.splitlines()[0].split()[:3] == ["step", "offset", "instruction"]
    assert result.stdout == "stack (bottom to top):\n  42\n"


@pytest.mark.parametrize("argv0", ["xquad.EXE", "xquad.exe", "C:\\Scripts\\xquad.EXE", "/usr/bin/xquad", "__main__.py"])
def test_program_is_named_xquad_whatever_argv0_says(argv0: str) -> None:
    # Windows installs the script as xquad.EXE, and click would take the program name from that.
    code = f"import sys\nfrom xquad.cli import main\nsys.argv = [{argv0!r}, 'vm', 'run']\nmain()\n"
    usage = _run([sys.executable, "-c", code])
    assert usage.returncode == 2
    assert usage.stderr.startswith("Usage: xquad vm run")
    assert "Try 'xquad vm run --help' for help." in usage.stderr
    assert "EXE" not in usage.stderr and "exe" not in usage.stderr
    version = _run([sys.executable, "-c", code.replace("'vm', 'run'", "'--version'")])
    assert version.stdout.startswith("xquad ")
