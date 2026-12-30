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
# Assert a directory holds exactly an expected set of xquad artefacts
# (QUI-2174): one cp313-abi3 wheel per platform tag given, one sdist when
# --sdist is passed, and nothing else.
#
# scripts/python-dists.sh runs it over dist/ before a publish, with the
# sdist and all four release wheel tags, so a missing macOS artifact, a
# wheel built for another deployment target or a stray file stops the
# upload: PyPI never lets a version's files be replaced. scripts/macos-wheels.sh
# runs it over its own output with the two macOS tags.
#
# Matching is by file name only. The checks that open the wheels live in
# python-dists.sh and smoke-wheels.sh.
#
# Usage:
#   scripts/check-dist-set.sh [--sdist] DIR TAG...
#
# Exit codes:
#   0  -- DIR holds exactly the expected files
#   1  -- a file is missing, duplicated or unexpected
#   2  -- usage error

set -euo pipefail

# shellcheck source=python-packages.sh
source "$(dirname "${BASH_SOURCE[0]}")/python-packages.sh"

usage() {
    echo "usage: $0 [--sdist] DIR TAG..." >&2
    exit 2
}

sdist=""
if [[ "${1:-}" == "--sdist" ]]; then
    sdist=1
    shift
fi
[[ $# -ge 2 ]] || usage
dir="$1"
shift
[[ -d "${dir}" ]] || {
    echo "error: ${dir} is not a directory" >&2
    exit 2
}

# Number of entries in DIR matching a glob. Plain loops rather than mapfile
# or nullglob arrays, so the script runs under macOS's bash 3.2 with `set -u`.
count() {
    local path n=0
    for path in "${dir}"/$1; do
        [[ -e "${path}" ]] && n=$((n + 1))
    done
    echo "${n}"
}

failed=""
expected=$#
for tag in "$@"; do
    n="$(count "${DIST}-*-cp313-abi3-${tag}.whl")"
    if [[ "${n}" -ne 1 ]]; then
        echo "ERROR: expected one ${DIST} wheel tagged cp313-abi3-${tag} in ${dir}, found ${n}." >&2
        failed=1
    fi
done
if [[ -n "${sdist}" ]]; then
    expected=$((expected + 1))
    n="$(count "${DIST}-*.tar.gz")"
    if [[ "${n}" -ne 1 ]]; then
        echo "ERROR: expected one ${DIST} sdist in ${dir}, found ${n}." >&2
        failed=1
    fi
fi
n="$(count "*")"
if [[ "${n}" -ne "${expected}" ]]; then
    echo "ERROR: ${dir} holds ${n} files, expected ${expected}:" >&2
    for path in "${dir}"/*; do
        [[ -e "${path}" ]] && echo "  ${path##*/}" >&2
    done
    failed=1
fi
[[ -z "${failed}" ]]
