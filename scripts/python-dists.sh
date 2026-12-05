#!/usr/bin/env bash
# Copyright (C) 2026 Postquant Labs Incorporated
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Build and validate (or build and publish) the xquad Python
# distribution. Single source of truth for the build/check/upload
# commands so the two CI jobs that touch them (release:validate,
# release:pypi) don't drift. The distribution and the import packages
# it carries live in scripts/python-packages.sh, shared with
# scripts/smoke-wheels.sh.
#
# Phases, in order. Both modes run build and verify; only publish mode
# reaches the third:
#   build    -- maturin builds the root pyproject.toml: abi3 wheels and
#               an sdist, all into dist/. Nothing is checked or uploaded
#               until every artefact exists.
#   verify   -- the wheel-content guard, twine check, then
#               scripts/smoke-wheels.sh, which opens the built wheels and
#               installs and imports them.
#   publish  -- twine upload via PyPI Trusted Publishing (OIDC).
#
# Modes:
#   check    -- build + verify. No network upload, no token needed. Used
#               by release:validate, which runs on every pipeline
#               including tags.
#   publish  -- build + verify + publish. The GitLab JWT in
#               PYPI_ID_TOKEN_XQUAD (release.yml's id_tokens block) is
#               exchanged for a PyPI API token. Used by release:pypi (tag
#               only). Before verify it copies the macOS wheels that
#               release:macos-wheels built (scripts/macos-wheels.sh) from
#               MACOS_WHEEL_DIR, default dist-macos/, into dist/, and it
#               uploads only when dist/ holds exactly the release set:
#               the sdist and one wheel per platform tag in
#               RELEASE_WHEEL_TAGS below.
#
# Run from the repo root.

set -euo pipefail

# DIST, NATIVE and PACKAGES. Shared with scripts/smoke-wheels.sh, which
# opens and imports what this builds, so neither can drift into a
# different idea of what the wheel holds. Sourced by path rather than
# relative to the cwd: every other path here assumes the repo root, but
# a `source` that misses is a harder failure to read.
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
# shellcheck source=python-packages.sh
source "${SCRIPT_DIR}/python-packages.sh"

mode="${1:-}"
case "${mode}" in
    check | publish) ;;
    *)
        echo "usage: $0 {check|publish}" >&2
        exit 2
        ;;
esac

JWT_VAR="PYPI_ID_TOKEN_$(printf '%s' "${DIST}" | tr '[:lower:]' '[:upper:]')"
if [[ "${mode}" == "publish" && -z "${!JWT_VAR:-}" ]]; then
    echo "${JWT_VAR} is required for publish mode (OIDC trusted publishing — set by GitLab id_tokens block in .gitlab/ci/release.yml)" >&2
    exit 1
fi

MACOS_WHEEL_DIR="${MACOS_WHEEL_DIR:-dist-macos}"

# Every wheel a release publishes, by platform tag, each as
# `${DIST}-<version>-cp313-abi3-<tag>.whl`. The Linux wheels are built
# below; the macOS wheels come from scripts/macos-wheels.sh.
LINUX_WHEEL_TAGS=(
    "manylinux2014_x86_64.manylinux_2_17_x86_64"
    "manylinux2014_aarch64.manylinux_2_17_aarch64"
)
RELEASE_WHEEL_TAGS=(
    "${LINUX_WHEEL_TAGS[@]}"
    "macosx_11_0_arm64"
    "macosx_10_12_x86_64"
)

# Exchange the GitLab OIDC JWT for a PyPI API token scoped to the
# project, then upload via twine using that token.
#
# We set TWINE_USERNAME/TWINE_PASSWORD explicitly rather than let
# twine auto-detect, because twine's `id.detect_credential` only
# reads the `PYPI_ID_TOKEN` env var, and the JWT is named after the
# distribution (`PYPI_ID_TOKEN_XQUAD`), as it was when one job
# published several.
publish_pkg() {
    local pkg="$1"
    local dist_glob="$2"
    local jwt="${!JWT_VAR}"

    # Build the request body via python3 rather than string interpolation
    # so weird characters in the JWT (none expected — base64url-safe — but
    # belt-and-suspenders) can't break the JSON.
    local body
    body=$(python3 -c 'import json,sys; print(json.dumps({"token": sys.argv[1]}))' "${jwt}")

    # Capture the raw response, then extract the token. If the token is
    # missing (e.g. PyPI returned 200 with an error payload like
    # `{"message":"publisher config mismatch"}`), surface the whole
    # response in the failure log instead of a generic message.
    local response
    if ! response=$(curl -sS --fail-with-body -X POST \
        https://pypi.org/_/oidc/mint-token \
        -H "Content-Type: application/json" \
        -d "${body}"); then
        echo "Failed to mint PyPI API token for ${pkg}: ${response}" >&2
        return 1
    fi

    local api_token
    if ! api_token=$(printf '%s' "${response}" \
        | python3 -c 'import sys,json; print(json.load(sys.stdin).get("token") or "")' 2>/dev/null); then
        api_token=""
    fi

    if [[ -z "${api_token}" ]]; then
        # Redact any minted token before logging to avoid leaking
        # credentials in CI output.
        local safe_response
        safe_response=$(printf '%s' "${response}" \
            | sed 's/"token":"[^"]*"/"token":"[REDACTED]"/g')
        echo "Failed to mint PyPI API token for ${pkg}: ${safe_response}" >&2
        return 1
    fi

    # shellcheck disable=SC2086  # Intentional: dist_glob must expand
    TWINE_USERNAME=__token__ TWINE_PASSWORD="${api_token}" \
        twine upload --non-interactive --skip-existing ${dist_glob}
}

# --- build -----------------------------------------------------------------
# Three artefacts, all from the root pyproject.toml, all into dist/:
#   1. abi3 wheel for linux-x86_64 (cross-compiled via cargo-zigbuild)
#   2. abi3 wheel for linux-aarch64 (cross-compiled via cargo-zigbuild)
#   3. sdist (universal source fallback for Windows and other platforms)
# plus, in check mode on a host that is not Linux, a wheel for that host
# (below), which only the smoke test reads, and in publish mode the two
# macOS wheels built elsewhere (after the sdist).
#
# Both Linux wheels link through zig against glibc 2.17 and carry the
# manylinux2014 tag (QUI-2177). A native build takes its glibc floor from
# the build image instead: on rust:1.99.0-trixie that is manylinux_2_34,
# so the floor would move every time the image did. With the tag named,
# maturin's audit fails the build if the library needs a newer glibc
# symbol than 2.17, and the guard after the builds checks the tags the
# wheels actually carry.
#
# `maturin publish` has no OIDC support (no --trusted-publishing flag);
# it only accepts --username/--password. Split build from upload so the
# artefacts go through twine and the OIDC mint below.
#
# The directory is cleared first so an artefact left by an earlier
# version cannot be picked up by the guards or the upload.

rm -rf dist
mkdir -p dist

# 1-2. Linux abi3 wheels (abi3 tag comes from pyo3's abi3-py313 feature)
maturin build --locked --release --out dist \
    --target x86_64-unknown-linux-gnu --zig --compatibility manylinux2014
maturin build --locked --release --out dist \
    --target aarch64-unknown-linux-gnu --zig --compatibility manylinux2014

# A host wheel for the smoke test, on a host that is not Linux. Neither
# Linux wheel installs on macOS, and the smoke test installs with the
# index off so the copy on PyPI cannot shadow the build, so without this a
# local `make check-release` there has nothing to install. Check mode
# only: publish mode runs on the Linux release image and uploads exactly
# what the tag guard below approves. The guard skips this wheel, as it
# skips every wheel that is not for Linux.
if [[ "${mode}" == "check" && "$(uname -s)" != "Linux" ]]; then
    maturin build --locked --release --out dist
fi

# 3. sdist (universal source fallback)
#
# No `--locked` here, unlike the two builds above: `maturin sdist` does
# not accept the flag (checked against maturin 1.13.3) even though it
# does re-resolve -- it shells out to `cargo metadata`, which rewrites a
# stale Cargo.lock in place. The ordering is what covers it. This script
# is `set -euo pipefail` and sdist runs LAST, so a lock that would have
# to change has already hard-failed at the first `maturin build
# --locked` and the run never reaches here. Moving sdist ahead of the
# builds, or dropping `--locked` from them, reopens the gap silently:
# the wheels uploaded to PyPI would be built from a re-resolved
# dependency set that no lockfile records.
maturin sdist --out dist

# 4. The macOS wheels, publish mode only. They are built on a Mac by
# release:macos-wheels and reach this Linux job as its artifact, so they
# join dist/ here and go through every check below with the rest.
if [[ "${mode}" == "publish" ]]; then
    if ! compgen -G "${MACOS_WHEEL_DIR}/*.whl" >/dev/null; then
        echo "ERROR: no macOS wheels in ${MACOS_WHEEL_DIR}/; release:pypi takes them from release:macos-wheels' artifact." >&2
        exit 1
    fi
    cp "${MACOS_WHEEL_DIR}"/*.whl dist/
fi

# --- verify ----------------------------------------------------------------

# Release-set guard, publish mode only (QUI-2174). A release uploads exactly
# the sdist and one wheel per tag in RELEASE_WHEEL_TAGS. A missing macOS
# artifact, a wheel built for another deployment target or a stray file in
# dist/ would otherwise upload a partial or unintended release, and PyPI
# never lets a version's files be replaced. check mode builds the Linux
# wheels alone, and check_wheel_tags below covers those.
if [[ "${mode}" == "publish" ]]; then
    if ! bash scripts/check-dist-set.sh --sdist dist "${RELEASE_WHEEL_TAGS[@]}"; then
        echo "       Nothing was uploaded." >&2
        exit 1
    fi
fi

# Platform-tag guard, ported from quip-validator's scripts/python-dists.sh.
# `twine check` validates metadata only and never reads a platform tag, so
# a wheel tagged plain `linux_x86_64` passes it and is then rejected at
# upload time. A bare manylinux match is not enough either: a native build
# is tagged with whatever glibc floor its symbols need, so the floor would
# drift with the image and the check would still pass. Assert the exact
# tags instead, and that both are present. Only Linux wheels are judged;
# other platforms are skipped, not rejected, so adding macOS wheels
# (QUI-2174) needs no change here.
check_wheel_tags() {
    local expected_tags=("${LINUX_WHEEL_TAGS[@]}")
    local whl tag matched
    for whl in dist/*.whl; do
        case "${whl##*/}" in
            *manylinux* | *musllinux* | *linux_*) ;;
            *) continue ;;
        esac
        matched=""
        for tag in "${expected_tags[@]}"; do
            [[ "${whl}" == *"-${tag}.whl" ]] && matched=1
        done
        if [[ -z "${matched}" ]]; then
            echo "ERROR: ${whl##*/} does not carry one of the expected platform tags: ${expected_tags[*]}." >&2
            echo "       The glibc floor moved or the build fell back to a native link; keep --zig --compatibility manylinux2014 on every Linux wheel build." >&2
            exit 1
        fi
    done
    for tag in "${expected_tags[@]}"; do
        if ! compgen -G "dist/*-${tag}.whl" >/dev/null; then
            echo "ERROR: no wheel with platform tag ${tag} in dist/; expected: ${expected_tags[*]}." >&2
            exit 1
        fi
    done
}

check_wheel_tags

# Wheel-content guard (QUI-792, ported from quip-validator's
# scripts/python-dists.sh). A wheel is a zip; `twine check` validates
# metadata but never opens the archive. quip-signer once shipped a wheel
# whose maturin layout packed the extension and dropped its Python
# package, and every other check passed. Open each wheel and assert the
# whole import surface is there -- the xqffi shim, its stubs and typing
# marker and the extension itself, and each pure-Python package -- and
# that nothing from the source tree's build side came along with it
# (`python-source = "."` makes the repo root the source, so the
# `[tool.maturin]` excludes are all that keep it out).
check_wheel_contents() {
    local whl
    for whl in dist/*.whl; do
        python3 - "${whl}" "${NATIVE}" "${PACKAGES[@]}" <<'PY'
import sys
import zipfile

wheel, native, packages = sys.argv[1], sys.argv[2], sys.argv[3:]
names = set(zipfile.ZipFile(wheel).namelist())

required = [
    f"{native}/__init__.py",
    f"{native}/asm.pyi",
    f"{native}/checker.pyi",
    f"{native}/vm.pyi",
    f"{native}/xqffi.pyi",
    f"{native}/py.typed",
    f"{native}/xqffi.abi3.so",
    *(f"{package}/__init__.py" for package in packages),
    "xquad/cli/__init__.py",
]
missing = [member for member in required if member not in names]
forbidden = sorted(
    name
    for name in names
    if name.rsplit("/", 1)[-1] == "Cargo.toml" or name.endswith(".rs") or "tests" in name.split("/")[:-1]
)

name = wheel.rsplit("/", 1)[-1]
for member in missing:
    print(f"ERROR: {name} is missing {member} (QUI-792).", file=sys.stderr)
for member in forbidden:
    print(f"ERROR: {name} carries {member}, which is build input, not package content.", file=sys.stderr)
if missing or forbidden:
    print(
        "       Check [tool.maturin] in pyproject.toml: python-source, python-packages and the"
        " wheel-only excludes decide what the wheel holds.",
        file=sys.stderr,
    )
    sys.exit(1)
PY
    done
}

check_wheel_contents

# `twine check` reads metadata and renders the long description. It never
# opens the wheel; the guard above and the smoke test do. Both run in
# either mode, so publish never uploads an artefact that check mode would
# have rejected.
twine check dist/*

bash scripts/smoke-wheels.sh

# --- publish ---------------------------------------------------------------
# Everything is built and verified by this point, so an upload failure is
# a PyPI or credential problem rather than a half-built release.

if [[ "${mode}" == "publish" ]]; then
    publish_pkg "${DIST}" "dist/*"
fi
