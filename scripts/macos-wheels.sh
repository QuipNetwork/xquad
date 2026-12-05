#!/usr/bin/env bash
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
# Build and check the xquad macOS wheels (QUI-2174).
#
# Two abi3 wheels, both built on an Apple Silicon host:
#
#   aarch64-apple-darwin  MACOSX_DEPLOYMENT_TARGET=11.0   macosx_11_0_arm64
#   x86_64-apple-darwin   MACOSX_DEPLOYMENT_TARGET=10.12  macosx_10_12_x86_64
#
# maturin takes the platform tag from MACOSX_DEPLOYMENT_TARGET, so the
# deployment targets above are what the tags assert. The Linux wheels'
# `--zig --compatibility manylinux2014` do not apply here.
#
# maturin runs at MATURIN_VERSION from the Makefile, the same pin the Linux
# release build installs (.gitlab/ci/setup.yml, `python-publish`), through
# `uvx` so nothing is installed on the host.
#
# Each wheel is then checked from a directory outside the repository, in a
# fresh venv on a uv-managed CPython 3.13 of the wheel's architecture:
# install the wheel with the index off, resolve its dependencies from PyPI,
# import xquad and xqffi, and run a program through the `xquad vm run` CLI.
# The x86_64 wheel runs under Rosetta. On a host without Rosetta its check
# is skipped with a warning, and the wheel has to be checked by hand before
# it is published. On a tag pipeline (CI_COMMIT_TAG set) that skip is an
# error instead: release:pypi uploads these wheels as built, so a warning
# in a job log would be all that stood between an unchecked wheel and PyPI.
#
# The wheels land in MACOS_WHEEL_DIR (default dist-macos/ at the repo root),
# which release:pypi takes as an artifact and uploads with the Linux wheels.
# It is kept apart from dist/ because scripts/python-dists.sh clears dist/
# before every build.
#
# Usage:
#   scripts/macos-wheels.sh
#
# Needs a macOS arm64 host with rustup, uv and curl on PATH.
#
# Exit codes:
#   0  -- both wheels built; the arm64 wheel, and the x86_64 wheel where
#         Rosetta is present, passed the check
#   1  -- a build failed, a wheel carries an unexpected tag, a check failed,
#         or on a tag pipeline the x86_64 wheel could not be checked
#   2  -- setup error (wrong host, missing tool, no maturin pin)

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
cd "${REPO_ROOT}"

# shellcheck source=python-packages.sh
source "${REPO_ROOT}/scripts/python-packages.sh"

OUT_DIR="${MACOS_WHEEL_DIR:-${REPO_ROOT}/dist-macos}"
WORKDIR=""

cleanup() {
    [[ -n "${WORKDIR}" ]] && rm -rf "${WORKDIR}"
    return 0
}
trap cleanup EXIT

die_setup() {
    echo "error: $1" >&2
    exit 2
}

require() {
    command -v "$1" >/dev/null 2>&1 || die_setup "$1 is required but not on PATH"
}

[[ "$(uname -s)" == "Darwin" && "$(uname -m)" == "arm64" ]] \
    || die_setup "macOS wheels are built on a macOS arm64 host; this is $(uname -s) $(uname -m)"
require rustup
require uv

MATURIN_VERSION="$(sed -n 's/^MATURIN_VERSION[[:space:]]*:=[[:space:]]*//p' "${REPO_ROOT}/Makefile" | head -n1)"
[[ -n "${MATURIN_VERSION}" ]] || die_setup "could not read MATURIN_VERSION from the Makefile"

maturin() {
    uvx --python 3.13 --from "maturin==${MATURIN_VERSION}" maturin "$@"
}

# One row per wheel: Rust target, deployment target, platform tag, and the
# uv Python request for an interpreter of the same architecture.
WHEELS=(
    "aarch64-apple-darwin 11.0 macosx_11_0_arm64 cpython-3.13-macos-aarch64-none"
    "x86_64-apple-darwin 10.12 macosx_10_12_x86_64 cpython-3.13-macos-x86_64-none"
)

# --- build -----------------------------------------------------------------

rustup target add aarch64-apple-darwin x86_64-apple-darwin
maturin --version

rm -rf "${OUT_DIR}"
mkdir -p "${OUT_DIR}"

for row in "${WHEELS[@]}"; do
    read -r target deployment _ _ <<<"${row}"
    MACOSX_DEPLOYMENT_TARGET="${deployment}" \
        maturin build --locked --release --out "${OUT_DIR}" --target "${target}"
done

# --- tags ------------------------------------------------------------------
# Exactly one wheel per expected tag and nothing else. A deployment target
# that did not reach maturin, or a host default that won over it, shows up
# here as a tag nobody asked for.

tags=()
for row in "${WHEELS[@]}"; do
    read -r _ _ tag _ <<<"${row}"
    tags+=("${tag}")
done
bash "${REPO_ROOT}/scripts/check-dist-set.sh" "${OUT_DIR}" "${tags[@]}"

# --- check -----------------------------------------------------------------

# Multiplies calldata[0] by 6, so `--calldata 7` leaves 42 on the stack.
# Exercises the assembler, calldata and the VM through the installed CLI.
PROGRAM=$'PUSH 0\nINPUT r0\nLOAD r0\nPUSH 6\nMUL\nHALT\n'
EXPECTED=$'stack (bottom to top):\n  42'

WORKDIR="$(mktemp -d)"
printf '%s' "${PROGRAM}" >"${WORKDIR}/program.xqasm"

has_rosetta() {
    arch -x86_64 /usr/bin/true >/dev/null 2>&1
}

check_wheel() {
    local tag="$1" python_request="$2"
    local wheel venv python output
    wheel="$(echo "${OUT_DIR}/${DIST}"-*-cp313-abi3-"${tag}".whl)"
    venv="${WORKDIR}/venv-${tag}"

    echo ">> checking ${wheel##*/} on ${python_request}"
    uv venv --quiet --no-project --python "${python_request}" "${venv}"
    python="${venv}/bin/python"
    # The wheel first with the index off, so a release already on PyPI cannot
    # stand in for the build; then its dependencies, resolved for this
    # interpreter's platform.
    uv pip install --quiet --python "${python}" --no-index --no-deps "${wheel}"
    uv pip install --quiet --python "${python}" --find-links "${OUT_DIR}" "${DIST}"

    (
        cd "${WORKDIR}"
        "${python}" -I -c '
import platform
import sys

import xqffi
import xquad

for module in (xqffi, xquad):
    if not module.__file__.startswith(sys.prefix):
        sys.exit(f"{module.__name__} imported from {module.__file__}, outside the venv at {sys.prefix}")
print(f"imported xquad and xqffi on {platform.machine()}")
'
        output="$("${venv}/bin/xquad" vm run --text --calldata 7 program.xqasm)"
        if [[ "${output}" != "${EXPECTED}" ]]; then
            echo "ERROR: xquad vm run printed:" >&2
            echo "${output}" >&2
            echo "expected:" >&2
            echo "${EXPECTED}" >&2
            exit 1
        fi
        echo "xquad vm run: ok"
    )
}

for row in "${WHEELS[@]}"; do
    read -r _ _ tag python_request <<<"${row}"
    if [[ "${tag}" == *_x86_64 ]] && ! has_rosetta; then
        if [[ -n "${CI_COMMIT_TAG:-}" ]]; then
            echo "ERROR: Rosetta is not installed; ${tag} was built but cannot be checked." >&2
            echo "       This is the pipeline of tag ${CI_COMMIT_TAG}, and release:pypi uploads the wheel as built." >&2
            echo "       Retry the job on a runner with Rosetta, or install it there (RELEASING.md)." >&2
            exit 1
        fi
        echo "warning: Rosetta is not installed; ${tag} was built but not checked." >&2
        echo "         Check it by hand on an Intel Mac before publishing (RELEASING.md)." >&2
        continue
    fi
    check_wheel "${tag}" "${python_request}"
done

echo ">> macOS wheels in ${OUT_DIR}:"
ls -1 "${OUT_DIR}"
