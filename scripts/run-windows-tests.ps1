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
#
# Run the non-hardware Python suite on native Windows, where there is no
# `make`.
#
# The `test:windows` CI job runs this on the Windows runners, and a local
# Windows machine runs the same thing:
#
#     powershell -NoProfile -ExecutionPolicy Bypass -File scripts\run-windows-tests.ps1
#
# It puts the uv the Makefile pins (UV_VERSION) on PATH, installs Python 3.13
# through uv, installs the toolchain rust-toolchain.toml names through rustup,
# runs `uv sync --locked --extra quip` (which builds xqffi through maturin and
# quip-signer from its source distribution: neither has a Windows wheel),
# reinstalls the xquad project when that sync left xqffi\xqffi*.pyd missing
# (scripts/ensure-xqffi.sh does the same on Linux and macOS), and then runs
# pytest twice:
#
#   standard  what `make test-py` runs
#   quip      what `make test-quip-sign` runs: the signing tests carry the
#             `quip` marker, so the standard run deselects them even with the
#             extra installed
#
# Both runs happen even when the first fails, and the script exits non-zero
# when either did. scripts/tests/test_run_windows_tests.py holds the two
# selections below to the Makefile's, so edit them there and here together.
#
# Requirements this script does not install: the MSVC build tools (the C++
# workload of Visual Studio Build Tools), which rustc links with, and
# curl.exe, which Windows has carried since Windows 10 1803.
#
# By default a tool already on PATH is used as it is: uv when its version
# matches the pin, rustup whenever it is present, %USERPROFILE%\.cargo\bin
# included. A missing tool is downloaded into .windows-tools\ at the
# repository root (gitignored). rustup-init then installs its proxies into
# CARGO_HOME and the toolchain into RUSTUP_HOME, which defaults to
# %USERPROFILE%\.rustup. PATH changes last only as long as this process.
#
# XQUAD_WINDOWS_BUILD_DIR_TOOLS=1, which the test:windows job sets, runs
# only tools from the build directory instead. The Windows runners are
# persistent machines, so anything a job leaves in the runner account's
# profile would run in the next job on that runner, which on the
# unprotected runner is another merge request's (QUI-2713, QUI-2762). In
# this mode the script:
#
#   * loads PowerShell modules from $PSHOME only, not from the account's
#     Documents folder, which PSModulePath lists first;
#   * requires CARGO_HOME inside the repository and puts RUSTUP_HOME in
#     .windows-tools\rustup;
#   * clears the environment variables that steer cargo, rustup, uv, git,
#     curl, Python and the MSVC tools, except the ones the job sets;
#   * drops every PATH entry under %USERPROFILE%;
#   * points APPDATA, USERPROFILE, HOME, TEMP and TMP at empty directories
#     under .windows-tools, so neither uv (%APPDATA%\uv) nor cargo's git
#     (.gitconfig) reads config from the runner account's profile, while
#     the project's own pyproject.toml settings still apply;
#   * fails if uv's system config, ProgramData\uv\uv.toml, exists, or if a
#     parent of the repository holds a .cargo\config.toml, a .cargo\config
#     or a pyproject.toml: cargo would read the first two, and uv could
#     take the last for the root of a workspace that contains this project;
#   * empties .windows-tools and CARGO_HOME\bin, then downloads the pinned
#     uv and rustup, ignoring a host install and one an earlier run left;
#   * fails unless uv, rustup, cargo and rustc resolve inside the
#     repository.
#
# In either mode curl is the one in the Windows system directory, and the
# uv and rustup-init downloads have to match the SHA-256 pinned below.
#
# Everything is x86_64, including on a Windows on Arm machine: dimod and
# dwave-samplers publish no win_arm64 wheels, so x64 Python under emulation is
# the supported way to run this there, and xqffi has to be built for the same
# architecture as the Python that imports it.
#
# Windows PowerShell 5.1 does not stop on a failing native command, so every
# setup command goes through Invoke-Native, which turns a non-zero exit code
# into a terminating error; under `-File` that exits the process with code 1.

[CmdletBinding()]
param(
    # A directory for pytest's JUnit XML reports, standard.xml and quip.xml.
    # No reports when empty.
    [string]$JUnitDir = ''
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
# Progress rendering makes Expand-Archive several times slower on 5.1.
$ProgressPreference = 'SilentlyContinue'

# Set by the test:windows job; see the header. PSModulePath comes before the
# first cmdlet that is not built into the engine: PowerShell loads the module
# of each one, Split-Path included, from the first directory that has it.
$BuildDirTools = $env:XQUAD_WINDOWS_BUILD_DIR_TOOLS -eq '1'
if ($BuildDirTools) {
    $env:PSModulePath = "$PSHOME\Modules"
}

$RepoRoot = Split-Path -Parent $PSScriptRoot
Set-Location $RepoRoot
$ToolsDir = Join-Path $RepoRoot '.windows-tools'

# SHA-256 of uv-x86_64-pc-windows-msvc.zip for the Makefile's UV_VERSION,
# from the .sha256 file beside it in the uv release. A uv bump changes both
# lines; scripts/tests/test_run_windows_tests.py fails when they disagree.
$UvPinnedVersion = '0.11.7'
$UvSha256 = 'fe0c7815acf4fc45f8a5eff58ed3cf7ae2e15c3cf1dceadbd10c816ec1690cc1'
# rustup-init.exe, from static.rust-lang.org/rustup/archive/<version>/, which
# carries a .sha256 file too. The toolchain is rust-toolchain.toml's business.
$RustupVersion = '1.29.3'
$RustupInitSha256 = '38027d51d69a5d05493627a0634dbea52d6cd793c8f072d2373d3f4163eec7db'

# The `make test-py` selection (Makefile, test-py target).
$StandardPaths = @('xqcp/tests', 'xqsa/tests', 'xquad/tests', 'scripts/tests')
$StandardMarkers = 'not cuda and not qpu and not metal and not quip and not quip_cpu'
# The `make test-quip-sign` selection (Makefile, test-quip-sign target).
$QuipPaths = @('xqsa/tests/quip/test_signing.py')
$QuipMarkers = 'quip'
# The one sync, with the extra the quip run needs; the xqffi reinstall
# repeats it, so the extra stays installed.
$SyncArgs = @('sync', '--locked', '--extra', 'quip')

function Invoke-Native {
    param(
        [Parameter(Mandatory = $true)][string]$Command,
        [string[]]$Arguments = @()
    )
    if (-not (Get-Command $Command -ErrorAction SilentlyContinue)) {
        throw "'$Command' is not on PATH"
    }
    # 'Stop' would turn a native command's stderr lines into terminating
    # errors wherever the host redirects them; cargo reports progress there.
    $saved = $ErrorActionPreference
    $ErrorActionPreference = 'Continue'
    try {
        & $Command @Arguments
    } finally {
        $ErrorActionPreference = $saved
    }
    if ($LASTEXITCODE -ne 0) {
        throw "'$Command $($Arguments -join ' ')' exited with code $LASTEXITCODE"
    }
}

# Download $Uri and fail unless the file has the pinned checksum. curl by its
# path in the system directory, because on `hopper` PATH starts with a
# directory a job can write to.
function Save-Download {
    param(
        [Parameter(Mandatory = $true)][string]$Uri,
        [Parameter(Mandatory = $true)][string]$OutFile,
        [Parameter(Mandatory = $true)][string]$Sha256
    )
    $curl = Join-Path ([System.Environment]::SystemDirectory) 'curl.exe'
    Invoke-Native $curl @('-fsSL', '--retry', '3', '-o', $OutFile, $Uri)
    $actual = (Get-FileHash -Algorithm SHA256 -LiteralPath $OutFile).Hash
    if ($actual -ne $Sha256) {
        Remove-Item -Force -LiteralPath $OutFile
        throw "$Uri has SHA-256 $actual, not the pinned $Sha256"
    }
}

# The full form of one PATH entry: no quotes, backslashes only, and, on
# Windows PowerShell's .NET Framework, 8.3 short names expanded. $null when
# it is not a path.
function Get-FullPathEntry {
    param([Parameter(Mandatory = $true)][string]$Entry)
    try {
        [System.IO.Path]::GetFullPath($Entry.Replace('"', '').Trim()).TrimEnd('\')
    } catch {
        $null
    }
}

# True when $Path is $RepoRoot or below it.
function Test-InRepo {
    param([Parameter(Mandatory = $true)][string]$Path)
    $full = [System.IO.Path]::GetFullPath($Path).TrimEnd('\')
    $root = $RepoRoot.TrimEnd('\')
    ($full -eq $root) -or $full.StartsWith("$root\", [System.StringComparison]::OrdinalIgnoreCase)
}

# In build-directory mode, fail unless $Command resolves inside the repository.
function Assert-BuildDirTool {
    param([Parameter(Mandatory = $true)][string]$Command)
    $found = Get-Command $Command -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $found) {
        throw "'$Command' is not on PATH"
    }
    if (-not (Test-InRepo $found.Source)) {
        throw "'$Command' resolves to $($found.Source), outside $RepoRoot"
    }
    Write-Host "$Command -> $($found.Source)"
}

function Write-Section {
    param([Parameter(Mandatory = $true)][string]$Title)
    Write-Host ''
    Write-Host "==> $Title"
}

if ($BuildDirTools) {
    Write-Section 'Tools from the build directory only (XQUAD_WINDOWS_BUILD_DIR_TOOLS=1)'
    if (-not $env:CARGO_HOME -or -not (Test-InRepo $env:CARGO_HOME)) {
        throw "XQUAD_WINDOWS_BUILD_DIR_TOOLS=1 needs CARGO_HOME inside $RepoRoot, not '$env:CARGO_HOME'"
    }
    # Nothing an earlier run left is run.
    foreach ($stale in @($ToolsDir, (Join-Path $env:CARGO_HOME 'bin'))) {
        if (Test-Path $stale) {
            Remove-Item -Recurse -Force $stale
        }
    }
    # A variable in the account's registry environment reaches every job after
    # the runner service restarts, and RUSTC_WRAPPER or UV_CONFIG_FILE would
    # get past every check below. Kept: what the job's YAML sets.
    $keptVariables = @(
        'CARGO_HOME', 'CARGO_INCREMENTAL', 'CARGO_NET_RETRY', 'CARGO_PROFILE_DEV_DEBUG',
        'CARGO_REGISTRIES_CRATES_IO_PROTOCOL', 'CARGO_TERM_COLOR',
        'UV_CACHE_DIR', 'UV_LINK_MODE', 'UV_PYTHON_INSTALL_DIR', 'UV_PYTHON_PREFERENCE'
    )
    $steering = '^((CARGO|CURL|GIT|MATURIN|PIP|PYO3|PYTEST|RUSTC|RUSTDOC|RUSTUP|SSL|UV|XDG)_.*|PYTHON.*|RUSTC|RUSTDOC|RUSTFLAGS|RUSTDOCFLAGS|CC|CXX|CL|_CL_|LINK|_LINK_)$'
    foreach ($name in @(Get-ChildItem Env: | ForEach-Object { $_.Name })) {
        if (($name -match $steering) -and ($keptVariables -notcontains $name)) {
            # The name only: a CI variable's value may be a secret.
            Write-Host "cleared from the environment: $name"
            Remove-Item -LiteralPath "Env:\$name"
        }
    }
    $env:RUSTUP_HOME = Join-Path $ToolsDir 'rustup'
    Write-Host "CARGO_HOME=$env:CARGO_HOME"
    Write-Host "RUSTUP_HOME=$env:RUSTUP_HOME"
    $userProfile = Get-FullPathEntry $env:USERPROFILE
    if (-not $userProfile) {
        throw "USERPROFILE is not a path: '$env:USERPROFILE'"
    }
    $kept = @()
    foreach ($entry in ($env:Path -split ';')) {
        if (-not $entry.Trim()) {
            continue
        }
        $full = Get-FullPathEntry $entry
        if (-not $full -or ($full -eq $userProfile) -or
            $full.StartsWith("$userProfile\", [System.StringComparison]::OrdinalIgnoreCase)) {
            Write-Host "dropped from PATH: $entry"
        } else {
            $kept += $entry
        }
    }
    $env:Path = $kept -join ';'
    # uv's user-level config lives in %APPDATA%\uv, and cargo's git reads
    # the .gitconfig in the home directory; empty directories here mean
    # none. TEMP is otherwise one directory for every job on the host.
    # UV_NO_CONFIG and UV_CONFIG_FILE are not options: either drops the
    # project's [tool.uv] settings too.
    $hostDirs = Join-Path $ToolsDir 'host'
    $env:APPDATA = Join-Path $hostDirs 'appdata'
    $env:USERPROFILE = Join-Path $hostDirs 'home'
    $env:HOME = $env:USERPROFILE
    $env:TEMP = Join-Path $ToolsDir 'tmp'
    $env:TMP = $env:TEMP
    New-Item -ItemType Directory -Force -Path $env:APPDATA, $env:USERPROFILE, $env:TEMP | Out-Null
    Write-Host "APPDATA=$env:APPDATA"
    Write-Host "USERPROFILE=HOME=$env:USERPROFILE"
    Write-Host "TEMP=TMP=$env:TEMP"
    # The pinned uv has no switch that skips only the system config, and it
    # builds the path from SYSTEMDRIVE.
    $hostConfigs = @("$env:SystemDrive\ProgramData\uv\uv.toml")
    # cargo merges config from every parent of the working directory, and uv
    # looks through them for a workspace that lists this project, whose
    # uv.lock it would then use. Those directories outlive the job.
    $dir = Split-Path -Parent $RepoRoot
    while ($dir) {
        foreach ($name in @('.cargo\config.toml', '.cargo\config', 'pyproject.toml')) {
            $hostConfigs += Join-Path $dir $name
        }
        $dir = Split-Path -Parent $dir
    }
    foreach ($config in $hostConfigs) {
        if (Test-Path -LiteralPath $config) {
            throw "cargo or uv would read $config, outside $RepoRoot; remove it from the host"
        }
    }
}

New-Item -ItemType Directory -Force -Path $ToolsDir | Out-Null

Write-Section 'uv'
$pin = Select-String -Path (Join-Path $RepoRoot 'Makefile') -Pattern '^UV_VERSION\s*:=\s*(\S+)' |
    Select-Object -First 1
if (-not $pin) {
    throw 'could not read UV_VERSION from the Makefile'
}
$UvVersion = $pin.Matches[0].Groups[1].Value
if ($UvVersion -ne $UvPinnedVersion) {
    throw "the Makefile pins uv $UvVersion, but this script has the checksum of $UvPinnedVersion"
}
$haveUv = $null
if (-not $BuildDirTools -and (Get-Command uv -ErrorAction SilentlyContinue)) {
    # `uv --version` prints "uv <version> (<commit> <date>)".
    $haveUv = ((& uv --version) -split ' ')[1]
}
if ($haveUv -ne $UvVersion) {
    $uvDir = Join-Path $ToolsDir "uv-$UvVersion"
    if (-not (Test-Path $uvDir)) {
        $zip = Join-Path $ToolsDir "uv-$UvVersion.zip"
        Save-Download "https://github.com/astral-sh/uv/releases/download/$UvVersion/uv-x86_64-pc-windows-msvc.zip" $zip $UvSha256
        Expand-Archive -Path $zip -DestinationPath $uvDir -Force
    }
    # Wherever the archive puts it, flat or under a directory.
    $uvExe = Get-ChildItem -Path $uvDir -Recurse -Filter 'uv.exe' | Select-Object -First 1
    if (-not $uvExe) {
        throw "no uv.exe under $uvDir"
    }
    $env:Path = "$($uvExe.DirectoryName);$env:Path"
}
if ($BuildDirTools) {
    Assert-BuildDirTool 'uv'
}
Invoke-Native 'uv' @('--version')

Write-Section 'Python 3.13'
if (-not $env:UV_PYTHON) {
    $env:UV_PYTHON = '3.13'
}
Invoke-Native 'uv' @('python', 'install', $env:UV_PYTHON)

Write-Section 'Rust toolchain (rust-toolchain.toml)'
if ($BuildDirTools) {
    # Only the build directory's CARGO_HOME, whose bin was emptied above: a
    # rustup elsewhere on PATH is the host's.
    $env:Path = "$(Join-Path $env:CARGO_HOME 'bin');$env:Path"
    $haveRustup = $false
} else {
    # Host rustup first, then CARGO_HOME, the order `.fragments:
    # rust-toolchain` in .gitlab/ci/setup.yml uses and for the same reason: a
    # cache-restored proxy must not shadow a working host install.
    $cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
    $env:Path = "$(Join-Path $env:USERPROFILE '.cargo\bin');$(Join-Path $cargoHome 'bin');$env:Path"
    $haveRustup = [bool](Get-Command rustup -ErrorAction SilentlyContinue)
}
if (-not $haveRustup) {
    $init = Join-Path $ToolsDir 'rustup-init.exe'
    Save-Download "https://static.rust-lang.org/rustup/archive/$RustupVersion/x86_64-pc-windows-msvc/rustup-init.exe" $init $RustupInitSha256
    Invoke-Native $init @('-y', '--no-modify-path', '--profile', 'minimal', '--default-toolchain', 'none')
}
# With no argument, `rustup toolchain install` installs the toolchain the
# rust-toolchain.toml in the current directory names (rustup 1.28 and later).
# --no-self-update: a host's own rustup is its owner's to upgrade, and a
# self-update relinks every proxy in its bin directory.
Invoke-Native 'rustup' @('toolchain', 'install', '--no-self-update')
if ($BuildDirTools) {
    # cargo and rustc are rustup proxies; `rustup which` names the binary
    # each one forwards to, which has to be in RUSTUP_HOME.
    foreach ($tool in @('rustup', 'cargo', 'rustc')) {
        Assert-BuildDirTool $tool
    }
    foreach ($tool in @('cargo', 'rustc')) {
        $output = @(Invoke-Native 'rustup' @('which', $tool))
        if ($output.Count -eq 0) {
            throw "'rustup which $tool' printed no path"
        }
        $target = $output[0].Trim()
        if (-not (Test-InRepo $target)) {
            throw "rustup resolves $tool to $target, outside $RepoRoot"
        }
        Write-Host "$tool runs $target"
    }
}
Invoke-Native 'rustc' @('--version', '--verbose')
Invoke-Native 'cargo' @('--version')

Write-Section 'uv sync --extra quip (builds xqffi and quip-signer)'
try {
    Invoke-Native 'uv' $SyncArgs
} catch {
    Write-Host ''
    Write-Host 'hint: if the output above says "os error 4551", Windows Smart App Control'
    Write-Host 'blocked a cargo build script. That is a policy of this machine, not a'
    Write-Host 'fault in the build, and this script does not work around it.'
    throw
}

Write-Section 'xqffi extension (scripts/ensure-xqffi.sh on Linux and macOS)'
# maturin builds the extension into the source tree as xqffi\xqffi.pyd
# (gitignored), and nothing uv tracks covers it. A `git clean` removes it
# while the tracked inputs keep their times, so when the uv cache holds an
# editable build of this checkout, the sync installs that build without
# running maturin and `import xqffi` fails with "No module named
# 'xqffi.xqffi'". Reinstalling the project runs maturin again.
function Test-Xqffi {
    [bool](Get-ChildItem -Path (Join-Path $RepoRoot 'xqffi') -Filter 'xqffi*.pyd' -ErrorAction SilentlyContinue)
}
if (Test-Xqffi) {
    Write-Host 'xqffi\xqffi*.pyd is present'
} else {
    Write-Host 'xqffi\xqffi*.pyd is missing; reinstalling the xquad project'
    Invoke-Native 'uv' ($SyncArgs + @('--reinstall-package', 'xquad'))
    if (-not (Test-Xqffi)) {
        throw 'xqffi\xqffi*.pyd is still missing after reinstalling the xquad project'
    }
}
Invoke-Native 'uv' @('run', '--no-sync', 'python', '-c', 'import platform, sys; print(sys.version); print(platform.platform())')

if ($JUnitDir) {
    New-Item -ItemType Directory -Force -Path $JUnitDir | Out-Null
}

# pytest gets a throwaway home. Path.home() reads USERPROFILE on Windows and
# HOME is what the POSIX-minded fixtures set, so both point at it. The suite's
# own fixtures already keep it out of the real profile; this is the second
# line of defence that keeps a test that forgets one from writing ~\.quip into
# the account of whoever runs this, which in CI is the runner account that
# every job on that runner shares. The directory is removed afterwards, pass
# or fail.
$pytestHome = Join-Path $ToolsDir 'pytest-home'
if (Test-Path $pytestHome) {
    Remove-Item -Recurse -Force $pytestHome
}
New-Item -ItemType Directory -Force -Path $pytestHome | Out-Null
$savedUserProfile = $env:USERPROFILE
$savedHome = $env:HOME
$runs = @(
    @{ Name = 'standard'; Paths = $StandardPaths; Markers = $StandardMarkers },
    @{ Name = 'quip'; Paths = $QuipPaths; Markers = $QuipMarkers }
)
$failed = @()
try {
    $env:USERPROFILE = $pytestHome
    $env:HOME = $pytestHome
    # pytest's exit code is the verdict, so these do not go through
    # Invoke-Native: a failing run must not stop the other from running.
    $ErrorActionPreference = 'Continue'
    foreach ($run in $runs) {
        Write-Section "pytest ($($run.Name))"
        $pytestArgs = @('run', '--no-sync', 'pytest') + $run.Paths + @('-m', $run.Markers, '-ra')
        if ($JUnitDir) {
            $pytestArgs += "--junitxml=$(Join-Path $JUnitDir "$($run.Name).xml")"
        }
        & uv @pytestArgs
        if ($LASTEXITCODE -ne 0) {
            $failed += "$($run.Name) (exit code $LASTEXITCODE)"
        }
    }
} finally {
    $ErrorActionPreference = 'Stop'
    $env:USERPROFILE = $savedUserProfile
    $env:HOME = $savedHome
    Remove-Item -Recurse -Force $pytestHome -ErrorAction SilentlyContinue
}

Write-Host ''
if ($failed.Count -gt 0) {
    Write-Host "FAILED: $($failed -join ', ')"
    exit 1
}
Write-Host 'Both pytest runs passed.'
exit 0
