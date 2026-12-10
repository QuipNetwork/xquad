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

"""Behavioural tests for the exit codes of scripts/lint-prose.sh.

The script documents three exits -- 0 pass, 1 prose findings, 2 setup
error -- and Vale exits non-zero for two unrelated reasons, so the tests
that matter are about which of Vale's failures maps to which of the
script's.

The rule-set guard is covered too. It is not about Vale's exit codes at
all, but it shares this script and fails the same way -- exit 2, before
Vale runs.

Vale is stubbed rather than invoked. `make test-py` runs in an image that
carries no Vale binary (it is installed only for the `docs:handwritten`
job), and the behaviour under test belongs to the script and not to Vale:
what the script does with a given exit code and a given stream is exactly
the thing that was wrong. Three cases pin the real Vale contract the
script reads -- alerts on stdout, configuration failures on stderr -- and
run only where the pinned release is at hand, on PATH or in the cache the
script fills.

The script runs only the Vale release the Makefile pins, fetching it when
it has to. Those cases stub `curl` and `uname` too: no test downloads
anything, and each one asserts which URLs the script asked for.
"""

from __future__ import annotations

import hashlib
import io
import os
import platform
import re
import shutil
import subprocess
import sys
import tarfile
from pathlib import Path

import pytest

SCRIPT = Path(__file__).resolve().parents[1] / "lint-prose.sh"
REPO_ROOT = Path(__file__).resolve().parents[2]
RULES_DIR = REPO_ROOT / ".vale" / "styles" / "XQuad"

PINNED = re.search(
    r"^VALE_VERSION[ \t]*:=[ \t]*(\S+)",
    (REPO_ROOT / "Makefile").read_text(encoding="utf-8"),
    re.MULTILINE,
).group(1)
RELEASE_URL = f"https://github.com/errata-ai/vale/releases/download/v{PINNED}"

ALERT_LINE = "page.md:3:12:XQuad.Dashes:Write `--` rather than —."
CONFIG_ERROR = "/repo/.vale.ini:0:E201:The path '/repo/.nope' does not exist."


def vale_stub_text(*, stdout: str = "", stderr: str = "", code: int = 0, version: str = PINNED) -> str:
    """A `vale` that emits fixed output and exits `code`.

    `vale --version` answers `vale version <version>`, the pinned release
    unless a case says otherwise.
    """
    return (
        "#!/bin/sh\n"
        f"if [ \"$1\" = --version ]; then echo 'vale version {version}'; exit 0; fi\n"
        f"[ -n '{stdout}' ] && printf '%s\\n' {stdout!r}\n"
        f"[ -n '{stderr}' ] && printf '%s\\n' {stderr!r} >&2\n"
        f"exit {code}\n"
    )


def write_executable(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")
    path.chmod(0o755)


def write_vale_stub(bin_dir: Path, **behaviour: object) -> None:
    """Install a `vale` on PATH; see `vale_stub_text` for `behaviour`."""
    write_executable(bin_dir / "vale", vale_stub_text(**behaviour))


# The system directories every case needs for bash, grep and sort, and
# where no Vale is ever installed -- the stub cases must resolve `vale` to
# the stub and the missing-vale case must resolve it to nothing, so
# neither may inherit a PATH that happens to carry a real one.
SYSTEM_PATH = "/usr/bin:/bin"


def run_script(page: Path, path: str, **env: str) -> subprocess.CompletedProcess[str]:
    """Run the linter over one page with `path` as its PATH.

    A named page keeps the run off the 72-page book sweep, so a case turns
    on the stub's verdict rather than on the state of the tree. HOME is the
    page's directory, so the Vale cache starts empty in every case.
    """
    if sys.platform == "win32":
        pytest.skip("drives a bash script with POSIX tools on PATH; native Windows has neither")
    return subprocess.run(
        ["bash", str(SCRIPT), str(page)],
        env={"PATH": path, "HOME": str(page.parent), **env},
        cwd=str(REPO_ROOT),
        capture_output=True,
        text=True,
    )


def stubbed(bin_dir: Path) -> str:
    """A PATH resolving `vale` to the stub in `bin_dir`."""
    return f"{bin_dir}:{SYSTEM_PATH}"


@pytest.fixture
def page(tmp_path: Path) -> Path:
    """A Markdown file to name on the command line."""
    target = tmp_path / "page.md"
    target.write_text("# Page\n\nBody.\n", encoding="utf-8")
    return target


def cached_vale(home: Path) -> Path:
    """Where the script caches the pinned Vale for a run with this HOME."""
    return home / ".cache" / "xquad" / "vale" / PINNED / "vale"


def host_asset() -> str:
    """The release tarball the script picks for this host."""
    system = {"Darwin": "macOS", "Linux": "Linux"}.get(platform.system())
    machine = {"arm64": "arm64", "aarch64": "arm64", "x86_64": "64-bit", "AMD64": "64-bit"}.get(platform.machine())
    if system is None or machine is None:
        pytest.skip(f"Vale publishes no tarball for {platform.system()} {platform.machine()}")
    return f"vale_{PINNED}_{system}_{machine}.tar.gz"


def write_release(releases: Path, vale_text: str, *, checksum: str | None = None) -> str:
    """Lay out a fake pinned release for the `curl` stub to serve.

    Writes this host's tarball holding `vale_text` as `vale`, and the
    release's checksums file listing it -- with the tarball's real digest
    unless `checksum` overrides it. Returns the tarball's name.
    """
    asset = host_asset()
    payload = vale_text.encode("utf-8")
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:gz") as archive:
        member = tarfile.TarInfo("vale")
        member.size = len(payload)
        member.mode = 0o755
        archive.addfile(member, io.BytesIO(payload))
    releases.mkdir(parents=True, exist_ok=True)
    (releases / asset).write_bytes(buffer.getvalue())
    digest = checksum or hashlib.sha256(buffer.getvalue()).hexdigest()
    (releases / f"vale_{PINNED}_checksums.txt").write_text(f"{digest}  {asset}\n", encoding="utf-8")
    return asset


def write_curl_stub(bin_dir: Path, log: Path, releases: Path | None) -> None:
    """Install a `curl` that serves files from `releases` by URL basename.

    Every URL asked for is appended to `log`. With `releases` None it fails
    the way curl does offline, so a case can assert the script never
    reached for the network as well as what it does when it cannot.
    """
    serve = (
        f'cp "{releases}/$(basename "$url")" "$out"\n'
        if releases is not None
        else "echo 'curl: (6) Could not resolve host: github.com' >&2; exit 6\n"
    )
    write_executable(
        bin_dir / "curl",
        "#!/bin/sh\n"
        'out=""; url=""\n'
        "while [ $# -gt 0 ]; do\n"
        '    case "$1" in -o) out="$2"; shift 2 ;; *) url="$1"; shift ;; esac\n'
        "done\n"
        f'echo "$url" >> "{log}"\n' + serve,
    )


def requested(log: Path) -> list[str]:
    return log.read_text(encoding="utf-8").splitlines() if log.exists() else []


def test_clean_run_passes(page: Path, tmp_path: Path) -> None:
    write_vale_stub(tmp_path / "bin")

    result = run_script(page, stubbed(tmp_path / "bin"))

    assert result.returncode == 0, result.stdout + result.stderr
    assert "no findings" in result.stdout


def test_alerts_are_a_prose_failure(page: Path, tmp_path: Path) -> None:
    write_vale_stub(tmp_path / "bin", stdout=ALERT_LINE, code=1)

    result = run_script(page, stubbed(tmp_path / "bin"))

    assert result.returncode == 1
    assert ALERT_LINE in result.stdout
    assert "findings above" in result.stderr


def test_config_failure_is_a_setup_error(page: Path, tmp_path: Path) -> None:
    """A broken config must not be reported as a prose finding.

    This is the case the script got wrong: every non-zero exit was mapped
    to 1 and announced as "findings above", sending the reader to look for
    a prose problem that does not exist while Vale's own diagnostic named
    the config file.
    """
    write_vale_stub(tmp_path / "bin", stderr=CONFIG_ERROR, code=2)

    result = run_script(page, stubbed(tmp_path / "bin"))

    assert result.returncode == 2
    assert CONFIG_ERROR in result.stderr
    assert "configuration or runtime error" in result.stderr
    assert "findings above" not in result.stderr


def test_an_alert_count_exit_is_still_a_prose_failure(page: Path, tmp_path: Path) -> None:
    """The split is on the stream, not on the number.

    Vale has historically exited with the alert count. A discriminator
    keyed on the code alone would read a two-alert run as the exit-2 setup
    error, so the durable signal is alert text on stdout.
    """
    write_vale_stub(tmp_path / "bin", stdout=ALERT_LINE, code=3)

    result = run_script(page, stubbed(tmp_path / "bin"))

    assert result.returncode == 1
    assert "findings above" in result.stderr


def test_pinned_vale_on_path_is_used_without_a_download(page: Path, tmp_path: Path) -> None:
    """CI's case: the `vale` fragment installs the pin on PATH."""
    bin_dir = tmp_path / "bin"
    log = tmp_path / "curl.log"
    write_vale_stub(bin_dir)
    write_curl_stub(bin_dir, log, releases=None)

    result = run_script(page, stubbed(bin_dir))

    assert result.returncode == 0, result.stdout + result.stderr
    assert requested(log) == []
    assert not cached_vale(tmp_path).exists()


def test_another_vale_on_path_is_passed_over_for_the_pinned_release(page: Path, tmp_path: Path) -> None:
    """A Vale at another version never sees the page.

    The PATH stub would report an alert if it were asked to lint, so the
    clean pass shows the fetched pinned copy ran instead.
    """
    bin_dir = tmp_path / "bin"
    log = tmp_path / "curl.log"
    write_vale_stub(bin_dir, stdout=ALERT_LINE, code=1, version="0.0.1")
    asset = write_release(tmp_path / "releases", vale_stub_text())
    write_curl_stub(bin_dir, log, releases=tmp_path / "releases")

    result = run_script(page, stubbed(bin_dir))

    assert result.returncode == 0, result.stdout + result.stderr
    assert ALERT_LINE not in result.stdout
    assert f"reports version 0.0.1, not the pinned {PINNED}" in result.stderr
    assert requested(log) == [f"{RELEASE_URL}/{asset}", f"{RELEASE_URL}/vale_{PINNED}_checksums.txt"]
    assert cached_vale(tmp_path).is_file()
    assert sorted(path.name for path in cached_vale(tmp_path).parent.iterdir()) == ["vale"]


def test_a_cached_pinned_vale_is_reused(page: Path, tmp_path: Path) -> None:
    bin_dir = tmp_path / "bin"
    log = tmp_path / "curl.log"
    write_executable(cached_vale(tmp_path), vale_stub_text())
    write_curl_stub(bin_dir, log, releases=None)

    result = run_script(page, stubbed(bin_dir))

    assert result.returncode == 0, result.stdout + result.stderr
    assert requested(log) == []


def test_a_cached_vale_at_another_version_is_replaced(page: Path, tmp_path: Path) -> None:
    bin_dir = tmp_path / "bin"
    log = tmp_path / "curl.log"
    write_executable(cached_vale(tmp_path), vale_stub_text(stdout=ALERT_LINE, code=1, version="0.0.1"))
    write_release(tmp_path / "releases", vale_stub_text())
    write_curl_stub(bin_dir, log, releases=tmp_path / "releases")

    result = run_script(page, stubbed(bin_dir))

    assert result.returncode == 0, result.stdout + result.stderr
    assert len(requested(log)) == 2
    assert f"vale version {PINNED}" in cached_vale(tmp_path).read_text(encoding="utf-8")


def test_a_failed_download_is_a_setup_error(page: Path, tmp_path: Path) -> None:
    """Offline with no Vale at hand: exit 2, naming the pin and the way out."""
    assert shutil.which("vale", path=SYSTEM_PATH) is None, "SYSTEM_PATH is meant to carry no vale"
    bin_dir = tmp_path / "bin"
    log = tmp_path / "curl.log"
    write_curl_stub(bin_dir, log, releases=None)

    result = run_script(page, stubbed(bin_dir))

    assert result.returncode == 2
    assert "could not download" in result.stderr
    assert f"runs only Vale {PINNED}" in result.stderr
    assert f"releases/tag/v{PINNED}" in result.stderr
    assert len(requested(log)) == 1
    assert list(cached_vale(tmp_path).parent.iterdir()) == []


def test_a_checksum_mismatch_is_a_setup_error(page: Path, tmp_path: Path) -> None:
    """A tarball that does not match the release checksum is never run."""
    bin_dir = tmp_path / "bin"
    log = tmp_path / "curl.log"
    write_release(tmp_path / "releases", vale_stub_text(), checksum="0" * 64)
    write_curl_stub(bin_dir, log, releases=tmp_path / "releases")

    result = run_script(page, stubbed(bin_dir))

    assert result.returncode == 2
    assert "does not match the release checksum" in result.stderr
    assert list(cached_vale(tmp_path).parent.iterdir()) == []


def test_an_interrupted_download_leaves_no_staging_directory(page: Path, tmp_path: Path) -> None:
    """A run killed mid-download cleans up after itself.

    The `curl` stub writes part of the tarball and then signals the
    script, the way a Ctrl-C or a killed `make` reaches it. No handled
    failure runs, so only the exit trap can remove the staging directory.
    """
    bin_dir = tmp_path / "bin"
    write_executable(
        bin_dir / "curl",
        "#!/bin/sh\n"
        'out=""\n'
        "while [ $# -gt 0 ]; do\n"
        '    case "$1" in -o) out="$2"; shift 2 ;; *) shift ;; esac\n'
        "done\n"
        'printf partial > "$out"\n'
        "kill -TERM $PPID\n",
    )

    result = run_script(page, stubbed(bin_dir))

    assert result.returncode == 143
    assert list(cached_vale(tmp_path).parent.iterdir()) == []


def test_an_unknown_platform_is_a_setup_error(page: Path, tmp_path: Path) -> None:
    """A host Vale publishes no tarball for fails before any download."""
    bin_dir = tmp_path / "bin"
    log = tmp_path / "curl.log"
    write_curl_stub(bin_dir, log, releases=None)
    write_executable(bin_dir / "uname", '#!/bin/sh\n[ "$1" = -s ] && echo Plan9 || echo mips\n')

    result = run_script(page, stubbed(bin_dir))

    assert result.returncode == 2
    assert "no release for this host (Plan9 mips)" in result.stderr
    assert f"releases/tag/v{PINNED}" in result.stderr
    assert requested(log) == []


def pinned_vale_dir() -> Path | None:
    """A directory holding the real pinned Vale, or None.

    The Vale on PATH when it reports the pin, else the copy a local
    `make check-docs-prose` cached. The real-Vale cases put it first on
    PATH, so they run wherever the script itself would run that release.
    """
    on_path = shutil.which("vale")
    candidates = [Path(on_path)] if on_path else []
    cache_home = Path(os.environ.get("XDG_CACHE_HOME") or Path.home() / ".cache")
    candidates.append(cache_home / "xquad" / "vale" / PINNED / "vale")
    for candidate in candidates:
        if not os.access(candidate, os.X_OK):
            continue
        result = subprocess.run([str(candidate), "--version"], capture_output=True, text=True)
        if result.stdout.strip() == f"vale version {PINNED}":
            return candidate.parent
    return None


PINNED_VALE_DIR = pinned_vale_dir()
requires_pinned_vale = pytest.mark.skipif(
    PINNED_VALE_DIR is None,
    reason=f"vale {PINNED} is neither on PATH nor cached; run `make check-docs-prose` once",
)


def real_path() -> str:
    """A PATH resolving `vale` to the real pinned release."""
    return f"{PINNED_VALE_DIR}:{SYSTEM_PATH}"


@requires_pinned_vale
def test_real_vale_reports_alerts_on_stdout(tmp_path: Path) -> None:
    """Pins the Vale contract the stubs above encode."""
    target = tmp_path / "page.md"
    target.write_text("# Page\n\nAn em-dash — here.\n", encoding="utf-8")

    result = run_script(target, real_path())

    assert result.returncode == 1
    assert "XQuad.Dashes" in result.stdout
    assert "findings above" in result.stderr


@requires_pinned_vale
def test_real_vale_reports_a_broken_config_on_stderr(tmp_path: Path) -> None:
    """The other half of the contract, without breaking the tree's config.

    `VALE_CONFIG_PATH` is how Vale is pointed at a config other than the
    one beside it, so a deliberately broken file can be used without the
    repository's own .vale.ini being touched.
    """
    broken = tmp_path / "broken.ini"
    broken.write_text("StylesPath = .nope/styles\nMinAlertLevel = suggestion\n", encoding="utf-8")
    target = tmp_path / "page.md"
    target.write_text("# Page\n\nBody.\n", encoding="utf-8")

    result = run_script(target, real_path(), VALE_CONFIG_PATH=str(broken))

    assert result.returncode == 2
    assert "configuration or runtime error" in result.stderr
    assert "findings above" not in result.stderr


def test_the_expected_rule_set_is_the_one_in_the_tree() -> None:
    """The list in the script names exactly the rule files that exist.

    Asserted from the outside so the guard cannot be satisfied by a stale
    list: a rule added to .vale/styles/XQuad without being named in
    EXPECTED_RULES fails here, and so does a name left behind by a rule
    that was removed.
    """
    declared = SCRIPT.read_text(encoding="utf-8")
    line = next(ln for ln in declared.splitlines() if ln.startswith("EXPECTED_RULES="))
    expected = sorted(line.split("=", 1)[1].strip().strip('"').split())
    present = sorted(path.stem for path in RULES_DIR.glob("*.yml"))

    assert expected == present


def test_a_missing_rule_file_is_a_setup_error(page: Path, tmp_path: Path) -> None:
    """A dropped rule must not read as a clean prose run.

    `BasedOnStyles = XQuad` enables whatever rule files are present and
    reports nothing about one that is absent. With all three gone Vale
    exits 0 having run no rule at all, which the script would otherwise
    announce as 72 pages checked with no findings -- a green run that
    checked nothing.
    """
    write_vale_stub(tmp_path / "bin")
    hidden = tmp_path / "Dashes.yml"
    shutil.move(str(RULES_DIR / "Dashes.yml"), str(hidden))
    try:
        result = run_script(page, stubbed(tmp_path / "bin"))
    finally:
        shutil.move(str(hidden), str(RULES_DIR / "Dashes.yml"))

    assert result.returncode == 2
    assert "rule set is not what this script expects" in result.stderr
    assert "Dashes" in result.stderr


@requires_pinned_vale
def test_real_vale_is_silent_about_a_missing_rule(tmp_path: Path) -> None:
    """Pins the Vale behaviour the guard above exists to compensate for.

    Run against a styles directory holding no rules at all, Vale exits 0
    on a page carrying both an em-dash and an emoji. Nothing in its output
    distinguishes that from a page that is genuinely clean, which is why
    the rule set has to be checked before Vale is asked anything.
    """
    styles = tmp_path / "styles" / "XQuad"
    styles.mkdir(parents=True)
    (styles / "vocab.txt").write_text("", encoding="utf-8")
    config = tmp_path / "empty.ini"
    config.write_text(
        f"StylesPath = {tmp_path / 'styles'}\nMinAlertLevel = error\n\n[*.md]\nBasedOnStyles = XQuad\n",
        encoding="utf-8",
    )
    target = tmp_path / "page.md"
    target.write_text("# Page\n\nAn em-dash — and an emoji 🎉.\n", encoding="utf-8")

    result = subprocess.run(
        [str(PINNED_VALE_DIR / "vale"), "--no-global", "--config", str(config), "--output", "line", str(target)],
        capture_output=True,
        text=True,
    )

    assert result.returncode == 0, result.stdout + result.stderr
    assert result.stdout.strip() == ""
