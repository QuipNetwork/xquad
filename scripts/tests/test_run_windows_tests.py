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

The rest hold the script and the `test:windows` job to each other on what a
run may take from the persistent Windows runners (QUI-2713, QUI-2762): tools
only from the build directory, only tag and protected-ref runs on the
protected runner, and no cache.

The checks on the job read parsed YAML. The checks on the script are text
guards: they catch a line that was removed or moved, not one that no longer
does what it says. Only a run of the job on a Windows runner shows that.
"""

from __future__ import annotations

import re
import shlex
from pathlib import Path

import pytest
import yaml

ROOT = Path(__file__).resolve().parents[2]
SCRIPT = ROOT / "scripts" / "run-windows-tests.ps1"
MAKEFILE = ROOT / "Makefile"
TEST_YML = ROOT / ".gitlab" / "ci" / "test.yml"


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
    assert _script_array("SyncArgs") == ["sync", "--locked", "--extra", "quip"]
    assert "Invoke-Native 'uv' $SyncArgs" in SCRIPT.read_text(encoding="utf-8")


def test_script_restores_a_missing_xqffi_extension_before_pytest() -> None:
    """The Windows port of scripts/ensure-xqffi.sh: a sync that left no .pyd is followed by a reinstall.

    A runner's `git clean` removes the gitignored extension, and a sync that
    finds a cached build of the checkout does not run maturin to put it back.
    """
    text = SCRIPT.read_text(encoding="utf-8")
    sync = text.index("Invoke-Native 'uv' $SyncArgs")
    check = text.index("if (Test-Xqffi)", sync)
    reinstall = text.index("Invoke-Native 'uv' ($SyncArgs + @('--reinstall-package', 'xquad'))", check)
    recheck = text.index("if (-not (Test-Xqffi))", reinstall)
    assert "throw" in text[recheck : text.index("\n}", recheck)], "a reinstall that restores nothing must fail the job"
    assert text.index("'pytest'") > recheck, "the extension must be checked before pytest runs"
    assert "-Filter 'xqffi*.pyd'" in text
    # The same file name ensure-xqffi.sh looks for on Windows.
    assert 'compgen -G "xqffi/xqffi*.pyd"' in (ROOT / "scripts" / "ensure-xqffi.sh").read_text(encoding="utf-8")


class _CiLoader(yaml.SafeLoader):
    """A safe loader that reads GitLab's `!reference` tags as plain lists."""


_CiLoader.add_multi_constructor("!", lambda loader, _suffix, node: loader.construct_sequence(node))


def _windows_job() -> dict:
    return yaml.load(TEST_YML.read_text(encoding="utf-8"), Loader=_CiLoader)["test:windows"]


def test_job_runs_the_script_with_build_dir_tools() -> None:
    """The variable the job sets is the one the script reads, and CARGO_HOME is the build directory's."""
    job = _windows_job()
    assert job["variables"]["XQUAD_WINDOWS_BUILD_DIR_TOOLS"] == "1"
    assert "$BuildDirTools = $env:XQUAD_WINDOWS_BUILD_DIR_TOOLS -eq '1'" in SCRIPT.read_text(encoding="utf-8")
    root = yaml.load((ROOT / ".gitlab-ci.yml").read_text(encoding="utf-8"), Loader=_CiLoader)
    assert root["variables"]["CARGO_HOME"] == "${CI_PROJECT_DIR}/.cargo"


def test_job_caches_nothing() -> None:
    """An explicit empty list: without the key the job inherits the default cache, `.cargo/bin/` included."""
    root = yaml.load((ROOT / ".gitlab-ci.yml").read_text(encoding="utf-8"), Loader=_CiLoader)
    assert root["default"]["cache"], "nothing to opt out of: drop `cache: []` and this test"
    assert _windows_job()["cache"] == []


def test_each_runner_takes_one_windows_run_at_a_time() -> None:
    """The lock is named after the runner's tag, so the two machines do not wait for each other."""
    assert _windows_job()["resource_group"] == "$WINDOWS_RUNNER_TAG"


def test_protected_refs_and_tags_run_on_the_protected_runner() -> None:
    """A run that carries protected variables never asks for the unprotected runner, a release merge request's included.

    GitLab takes the first rule that matches, so the protected rule names no
    pipeline source and comes before the merge request rule.
    """
    job = _windows_job()
    assert "$WINDOWS_RUNNER_TAG" in job["tags"]
    assert not {"windows", "windows-protected", "windows-unprotected"} & set(job["tags"])
    assert job["variables"]["WINDOWS_RUNNER_TAG"] == "windows-unprotected"
    tags = {rule["if"]: rule.get("variables", {}).get("WINDOWS_RUNNER_TAG") for rule in job["rules"]}
    assert tags["$CI_COMMIT_TAG"] == "windows-protected"
    assert tags['$CI_COMMIT_REF_PROTECTED == "true"'] == "windows-protected"
    assert tags['$CI_PIPELINE_SOURCE == "merge_request_event"'] is None
    assert tags["$CI_COMMIT_BRANCH"] is None
    assert {value for value in tags.values() if value is not None} == {"windows-protected"}
    conditions = list(tags)
    merge_request_rule = conditions.index('$CI_PIPELINE_SOURCE == "merge_request_event"')
    assert conditions.index('$CI_COMMIT_REF_PROTECTED == "true"') < merge_request_rule


def test_build_dir_tools_keep_the_host_rust_off_path() -> None:
    """Only the local mode puts %USERPROFILE%\\.cargo\\bin on PATH; CI checks where each tool resolves."""
    text = SCRIPT.read_text(encoding="utf-8")
    branch = text.index("if ($BuildDirTools) {\n    # Only the build directory's CARGO_HOME")
    local = text.index("} else {", branch)
    host_bin = text.index("Join-Path $env:USERPROFILE '.cargo\\bin'")
    assert host_bin > local, "the host's .cargo\\bin belongs to the local branch only"
    assert text.count("Join-Path $env:USERPROFILE '.cargo\\bin'") == 1
    assert "$env:RUSTUP_HOME = Join-Path $ToolsDir 'rustup'" in text
    assert "if (-not $BuildDirTools -and (Get-Command uv" in text
    assert "Assert-BuildDirTool 'uv'" in text
    assert "foreach ($tool in @('rustup', 'cargo', 'rustc'))" in text
    assert text.index("Assert-BuildDirTool $tool") < text.index("'uv' $SyncArgs"), "check before anything builds"


def _build_dir_block() -> str:
    """The script's build-directory setup, from its section header to the closing brace."""
    text = SCRIPT.read_text(encoding="utf-8")
    branch = text.index("if ($BuildDirTools) {\n    Write-Section")
    return text[branch : text.index("\n}\n", branch)]


def test_build_dir_tools_read_no_host_uv_or_cargo_config() -> None:
    """uv's user and system uv.toml, and cargo and uv files above the checkout, all outlive a job."""
    text = SCRIPT.read_text(encoding="utf-8")
    block = _build_dir_block()
    assert "$env:APPDATA = Join-Path $hostDirs 'appdata'" in block
    assert "$env:USERPROFILE = Join-Path $hostDirs 'home'" in block
    assert "$env:TEMP = Join-Path $ToolsDir 'tmp'" in block
    assert block.index("dropped from PATH") < block.index("$env:USERPROFILE = "), "filter the real profile first"
    for name in ("UV_NO_CONFIG", "UV_CONFIG_FILE"):
        assert f"$env:{name} = " not in text, f"{name} would drop the project's [tool.uv] settings"
    assert "UV_NO_SYSTEM_CONFIG" not in text, "the pinned uv ignores it; the script fails on the file instead"
    assert "$env:SystemDrive\\ProgramData\\uv\\uv.toml" in block
    assert "foreach ($name in @('.cargo\\config.toml', '.cargo\\config', 'pyproject.toml'))" in block


def test_build_dir_tools_load_powershell_modules_from_the_system_only() -> None:
    """The account's own module folder comes first by default, so this precedes the first module cmdlet."""
    text = SCRIPT.read_text(encoding="utf-8")
    assert text.index('$env:PSModulePath = "$PSHOME\\Modules"') < text.index("$RepoRoot = Split-Path")


def test_build_dir_tools_clear_the_variables_that_steer_the_tools() -> None:
    """RUSTC_WRAPPER and the like go; what the job's YAML sets stays, and nothing else does."""
    block = _build_dir_block()
    match = re.search(r"\$steering = '([^']+)'", block)
    assert match is not None
    steering = re.compile(match.group(1), re.IGNORECASE)
    for name in (
        "RUSTC_WRAPPER",
        "RUSTC_WORKSPACE_WRAPPER",
        "CARGO_BUILD_RUSTC_WRAPPER",
        "RUSTUP_DIST_SERVER",
        "RUSTUP_TOOLCHAIN",
        "UV_INDEX",
        "UV_INDEX_URL",
        "UV_CONFIG_FILE",
        "UV_PYTHON_INSTALL_MIRROR",
        "GIT_CONFIG_GLOBAL",
        "SSL_CERT_FILE",
        "XDG_CONFIG_HOME",
        "PYTHONPATH",
        "PYTEST_ADDOPTS",
    ):
        assert steering.match(name), f"{name} reaches the tools"
    for name in ("Path", "SystemRoot", "SystemDrive", "TEMP", "CI_PROJECT_DIR", "PSModulePath"):
        assert not steering.match(name), f"{name} must survive"

    kept_list = re.search(r"\$keptVariables = @\(([^)]*)\)", block)
    assert kept_list is not None
    kept = set(re.findall(r"'([^']+)'", kept_list.group(1)))
    root = yaml.load((ROOT / ".gitlab-ci.yml").read_text(encoding="utf-8"), Loader=_CiLoader)
    set_by_yaml = {name for name in {**root["variables"], **_windows_job()["variables"]} if steering.match(name)}
    assert kept == set_by_yaml


def test_job_starts_powershell_by_its_own_path() -> None:
    """A bare `powershell` is looked up on PATH, which starts with a directory a job can write to."""
    command = _windows_job()["script"][0]
    assert command.startswith('& "$PSHOME\\powershell.exe" ')
    assert "-File scripts/run-windows-tests.ps1" in command


def test_downloads_are_pinned_and_checked() -> None:
    """The uv checksum belongs to the Makefile's UV_VERSION, so a bump of one alone fails here."""
    pin = re.search(r"^UV_VERSION\s*:=\s*(\S+)", MAKEFILE.read_text(encoding="utf-8"), re.MULTILINE)
    assert pin is not None
    assert _script_string("UvPinnedVersion") == pin.group(1)
    for name in ("UvSha256", "RustupInitSha256"):
        assert re.fullmatch(r"[0-9a-f]{64}", _script_string(name))
    text = SCRIPT.read_text(encoding="utf-8")
    downloads = re.findall(r"^\s*Save-Download .*$", text, re.MULTILINE)
    assert [line.split()[-1] for line in downloads] == ["$UvSha256", "$RustupInitSha256"]
    assert "Join-Path ([System.Environment]::SystemDirectory) 'curl.exe'" in text
    assert "Invoke-Native 'curl.exe'" not in text
