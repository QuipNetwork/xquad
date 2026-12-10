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
# The `test:windows` CI job runs this on the `hopper` runner, and a local
# Windows machine runs the same thing:
#
#     powershell -NoProfile -ExecutionPolicy Bypass -File scripts\run-windows-tests.ps1
#
# It puts the uv the Makefile pins (UV_VERSION) on PATH, installs Python 3.13
# through uv, installs the toolchain rust-toolchain.toml names through rustup,
# runs `uv sync --locked --extra quip` (which builds xqffi through maturin and
# quip-signer from its source distribution: neither has a Windows wheel), and
# then runs pytest twice:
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
# A tool already on PATH is used as it is: uv when its version matches the
# pin, rustup whenever it is present. A missing tool is downloaded into
# .windows-tools\ at the repository root (gitignored). rustup-init then
# installs its proxies into CARGO_HOME (the CI job points that inside the
# build directory) and the toolchain into RUSTUP_HOME, which defaults to
# %USERPROFILE%\.rustup. PATH changes last only as long as this process.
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

$RepoRoot = Split-Path -Parent $PSScriptRoot
Set-Location $RepoRoot
$ToolsDir = Join-Path $RepoRoot '.windows-tools'

# The `make test-py` selection (Makefile, test-py target).
$StandardPaths = @('xqcp/tests', 'xqsa/tests', 'xquad/tests', 'scripts/tests')
$StandardMarkers = 'not cuda and not qpu and not metal and not quip and not quip_cpu'
# The `make test-quip-sign` selection (Makefile, test-quip-sign target).
$QuipPaths = @('xqsa/tests/quip/test_signing.py')
$QuipMarkers = 'quip'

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

function Save-Download {
    param(
        [Parameter(Mandatory = $true)][string]$Uri,
        [Parameter(Mandatory = $true)][string]$OutFile
    )
    Invoke-Native 'curl.exe' @('-fsSL', '--retry', '3', '-o', $OutFile, $Uri)
}

function Write-Section {
    param([Parameter(Mandatory = $true)][string]$Title)
    Write-Host ''
    Write-Host "==> $Title"
}

New-Item -ItemType Directory -Force -Path $ToolsDir | Out-Null

Write-Section 'uv'
$pin = Select-String -Path (Join-Path $RepoRoot 'Makefile') -Pattern '^UV_VERSION\s*:=\s*(\S+)' |
    Select-Object -First 1
if (-not $pin) {
    throw 'could not read UV_VERSION from the Makefile'
}
$UvVersion = $pin.Matches[0].Groups[1].Value
$haveUv = $null
if (Get-Command uv -ErrorAction SilentlyContinue) {
    # `uv --version` prints "uv <version> (<commit> <date>)".
    $haveUv = ((& uv --version) -split ' ')[1]
}
if ($haveUv -ne $UvVersion) {
    $uvDir = Join-Path $ToolsDir "uv-$UvVersion"
    if (-not (Test-Path $uvDir)) {
        $zip = Join-Path $ToolsDir "uv-$UvVersion.zip"
        Save-Download "https://github.com/astral-sh/uv/releases/download/$UvVersion/uv-x86_64-pc-windows-msvc.zip" $zip
        Expand-Archive -Path $zip -DestinationPath $uvDir -Force
    }
    # Wherever the archive puts it, flat or under a directory.
    $uvExe = Get-ChildItem -Path $uvDir -Recurse -Filter 'uv.exe' | Select-Object -First 1
    if (-not $uvExe) {
        throw "no uv.exe under $uvDir"
    }
    $env:Path = "$($uvExe.DirectoryName);$env:Path"
}
Invoke-Native 'uv' @('--version')

Write-Section 'Python 3.13'
if (-not $env:UV_PYTHON) {
    $env:UV_PYTHON = '3.13'
}
Invoke-Native 'uv' @('python', 'install', $env:UV_PYTHON)

Write-Section 'Rust toolchain (rust-toolchain.toml)'
# Host rustup first, then CARGO_HOME, the order `.fragments: rust-toolchain`
# in .gitlab/ci/setup.yml uses and for the same reason: a cache-restored proxy
# must not shadow a working host install.
$cargoHome = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
$env:Path = "$(Join-Path $env:USERPROFILE '.cargo\bin');$(Join-Path $cargoHome 'bin');$env:Path"
if (-not (Get-Command rustup -ErrorAction SilentlyContinue)) {
    $init = Join-Path $ToolsDir 'rustup-init.exe'
    Save-Download 'https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe' $init
    Invoke-Native $init @('-y', '--no-modify-path', '--profile', 'minimal', '--default-toolchain', 'none')
}
# With no argument, `rustup toolchain install` installs the toolchain the
# rust-toolchain.toml in the current directory names (rustup 1.28 and later).
# --no-self-update: a host's own rustup is its owner's to upgrade, and a
# self-update relinks every proxy in its bin directory.
Invoke-Native 'rustup' @('toolchain', 'install', '--no-self-update')
Invoke-Native 'rustc' @('--version', '--verbose')
Invoke-Native 'cargo' @('--version')

Write-Section 'uv sync --extra quip (builds xqffi and quip-signer)'
try {
    Invoke-Native 'uv' @('sync', '--locked', '--extra', 'quip')
} catch {
    Write-Host ''
    Write-Host 'hint: if the output above says "os error 4551", Windows Smart App Control'
    Write-Host 'blocked a cargo build script. That is a policy of this machine, not a'
    Write-Host 'fault in the build, and this script does not work around it.'
    throw
}
Invoke-Native 'uv' @('run', '--no-sync', 'python', '-c', 'import platform, sys; print(sys.version); print(platform.platform())')

if ($JUnitDir) {
    New-Item -ItemType Directory -Force -Path $JUnitDir | Out-Null
}

# pytest gets a throwaway home. Path.home() reads USERPROFILE on Windows and
# HOME is what the POSIX-minded fixtures set, so both point at it. The suite's
# own fixtures already keep it out of the real profile; this is the second
# line of defence that keeps a test that forgets one from writing ~\.quip into
# the account of whoever runs this, which on `hopper` is the shared runner
# account. The directory is removed afterwards, pass or fail.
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
