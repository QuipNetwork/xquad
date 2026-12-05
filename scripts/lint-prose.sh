#!/usr/bin/env bash
# Copyright (C) 2026 Postquant Labs Incorporated
# SPDX-License-Identifier: AGPL-3.0-or-later
#
# Prose linter for the handwritten book pages.
#
# Runs Vale over docs/book/src/**/*.md, minus the pages carrying the
# AUTO-GENERATED banner. Those are rendered from examples/*/README.md and
# from the opcode table, so a finding on one of them names a file nobody
# edits; the fix would belong in the generator or in the source README,
# and the page would be overwritten by the next `make regen-docs` either
# way.
#
# File selection lives here rather than in .vale.ini because Vale's own
# include/exclude patterns match paths, and "carries this banner" is a
# property of the content. Keeping it in bash also keeps the CI job on
# `bash grep` plus the Vale binary, with no Python or uv in the image.
#
# Usage:
#   scripts/lint-prose.sh [FILE...]
#
# With no arguments the handwritten pages are discovered. With arguments
# the named files are linted as given, banner or not, which is what makes
# a single page checkable while editing it.
#
# Vale is the release VALE_VERSION in the Makefile pins, the one CI
# runs. Releases disagree about what counts as an alert -- on merge
# request 232 a local 3.25.1 accepted a word CI's 3.15.1 flagged -- so
# no other version is ever handed a page. The script looks, in order, for:
#
#   1. a `vale` on PATH that reports the pinned version (CI's case: the
#      `vale` fragment in .gitlab/ci/setup.yml installs the pin there);
#   2. a copy cached by an earlier run under
#      ${XDG_CACHE_HOME:-~/.cache}/xquad/vale/<version>/;
#   3. the pinned release tarball for this host, downloaded from GitHub,
#      checked against the release's checksums file and cached as in 2.
#
# A `vale` on PATH at another version is passed over with a note, not
# used and not an error.
#
# Exit codes:
#   0  -- pass
#   1  -- Vale reported at least one alert at or above MinAlertLevel
#   2  -- setup error (pinned Vale unavailable, rule set incomplete, no
#         pages found)

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BOOK_SRC="${REPO_ROOT}/docs/book/src"
BANNER="AUTO-GENERATED FILE"
RULES_DIR="${REPO_ROOT}/.vale/styles/XQuad"

# The rules .vale.ini is expected to be enforcing, one per rule file.
#
# .vale.ini says `BasedOnStyles = XQuad`, which enables whatever rule
# files happen to be in RULES_DIR and says nothing at all about one that
# has gone missing. Delete Dashes.yml and the run stays green on
# em-dashes; delete all three and every page "passes" with no rule
# running, which this script then reports as "no findings". Only losing
# the directory itself is something Vale calls an error.
#
# So the set is asserted rather than assumed, and asserted in both
# directions: an explicit list is a claim about what coverage exists, and
# a rule added to the directory has to be named here before it counts.
EXPECTED_RULES="Dashes Emoji Spelling"

present="$(
    find "${RULES_DIR}" -maxdepth 1 -name '*.yml' -exec basename {} .yml \; 2> /dev/null | sort | tr '\n' ' '
)"
# shellcheck disable=SC2086 # EXPECTED_RULES is split into one name per line on purpose.
expected="$(printf '%s\n' ${EXPECTED_RULES} | sort | tr '\n' ' ')"
if [[ "${present}" != "${expected}" ]]; then
    {
        echo "error: the XQuad rule set is not what this script expects."
        echo ""
        echo "  expected: ${expected:-(none)}"
        echo "  present:  ${present:-(none)}"
        echo ""
        echo "Vale enables whatever it finds under ${RULES_DIR#"${REPO_ROOT}/"} and"
        echo "reports nothing when a rule file is absent, so a dropped rule would"
        echo "otherwise show up as a clean prose run rather than as lost coverage."
        echo "Restore the rule, or add a new one to EXPECTED_RULES in this script."
    } >&2
    exit 2
fi

files=()
if [[ $# -gt 0 ]]; then
    files=("$@")
else
    # -L lists the files that do NOT contain the banner. -r walks the tree,
    # --include restricts it to Markdown so a stray image or CSS file under
    # docs/book/src cannot enter the list.
    while IFS= read -r page; do
        files+=("${page}")
    done < <(grep -rL --include='*.md' "${BANNER}" "${BOOK_SRC}" | sort)
fi

if [[ ${#files[@]} -eq 0 ]]; then
    echo "error: no pages to lint under ${BOOK_SRC}" >&2
    exit 2
fi

# Read the pin the same way the `vale` fragment in .gitlab/ci/setup.yml
# does, so the version run here is the version CI downloads.
pinned="$(sed -n 's/^VALE_VERSION[[:space:]]*:=[[:space:]]*//p' "${REPO_ROOT}/Makefile" | head -n1)"
if [[ -z "${pinned}" ]]; then
    echo "error: could not read VALE_VERSION from ${REPO_ROOT}/Makefile." >&2
    exit 2
fi

RELEASE_URL="https://github.com/errata-ai/vale/releases/download/v${pinned}"
CACHE_DIR="${XDG_CACHE_HOME:-${HOME:?HOME is not set}/.cache}/xquad/vale/${pinned}"

# The version a Vale binary reports, or nothing when it fails or prints
# something other than "vale version X.Y.Z".
vale_version() {
    "$1" --version 2> /dev/null | sed -n 's/^vale version[[:space:]]*//p' | head -n1 || true
}

# Vale's release asset suffix for this host, or failure for a host it
# publishes no tarball for.
vale_platform() {
    local os arch
    case "$(uname -s)" in
        Darwin) os="macOS" ;;
        Linux) os="Linux" ;;
        *) return 1 ;;
    esac
    case "$(uname -m)" in
        arm64 | aarch64) arch="arm64" ;;
        x86_64 | amd64) arch="64-bit" ;;
        *) return 1 ;;
    esac
    printf '%s_%s\n' "${os}" "${arch}"
}

sha256_of() {
    if command -v sha256sum > /dev/null 2>&1; then
        sha256sum "$1" | cut -d' ' -f1
    else
        shasum -a 256 "$1" | cut -d' ' -f1
    fi
}

# Exit 2 naming the pinned version and the manual route, after the
# caller's own one-line reason.
fail_fetch() {
    {
        echo "error: $1"
        echo ""
        echo "The prose check runs only Vale ${pinned}, the version VALE_VERSION in"
        echo "the Makefile pins and CI runs. To install it by hand, download the"
        echo "tarball for your platform from"
        echo ""
        echo "    https://github.com/errata-ai/vale/releases/tag/v${pinned}"
        echo ""
        echo "and put its \`vale\` on PATH, or at ${CACHE_DIR}/vale."
    } >&2
    exit 2
}

# Bounded, because -s prints nothing while it waits: a stalled connection
# fails with the exit 2 below instead of hanging the run without a word.
CURL_OPTS=(-fsSL --retry 3 --connect-timeout 20 --max-time 300)

# Download the pinned release into CACHE_DIR. The tarball is unpacked in
# a staging directory beside the cache and moved into place only once
# its checksum matched, so an interrupted or corrupt download never
# leaves a `vale` behind for the next run to trust.
fetch_vale() {
    local platform asset staging expected actual
    platform="$(vale_platform)" ||
        fail_fetch "Vale publishes no release for this host ($(uname -s) $(uname -m))."
    asset="vale_${pinned}_${platform}.tar.gz"

    # Every failure below exits 2 by hand: set -e would exit 1, which this
    # script reserves for prose findings.
    if ! mkdir -p "${CACHE_DIR}" || ! staging="$(mktemp -d "${CACHE_DIR}/fetch.XXXXXX")"; then
        fail_fetch "could not create a download directory under ${CACHE_DIR}."
    fi
    FETCH_STAGING="${staging}"
    echo "prose: fetching Vale ${pinned} (${platform}) into ${CACHE_DIR}" >&2
    if ! curl "${CURL_OPTS[@]}" -o "${staging}/${asset}" "${RELEASE_URL}/${asset}" ||
        ! curl "${CURL_OPTS[@]}" -o "${staging}/checksums.txt" "${RELEASE_URL}/vale_${pinned}_checksums.txt"; then
        discard_staging "${staging}"
        fail_fetch "could not download ${asset} from ${RELEASE_URL}."
    fi

    expected="$(awk -v name="${asset}" '$2 == name { print $1 }' "${staging}/checksums.txt")"
    actual="$(sha256_of "${staging}/${asset}")"
    if [[ -z "${expected}" || "${expected}" != "${actual}" ]]; then
        discard_staging "${staging}"
        fail_fetch "${asset} does not match the release checksum (expected ${expected:-none}, got ${actual})."
    fi

    if ! tar -xzf "${staging}/${asset}" -C "${staging}" vale; then
        discard_staging "${staging}"
        fail_fetch "${asset} holds no \`vale\` binary."
    fi
    if ! mv -f "${staging}/vale" "${CACHE_DIR}/vale"; then
        discard_staging "${staging}"
        fail_fetch "could not move the downloaded vale into ${CACHE_DIR}."
    fi
    discard_staging "${staging}"
}

# Remove a staging directory by its known contents rather than
# recursively, so a wrong path can only ever cost these three names.
discard_staging() {
    rm -f "$1/vale" "$1/checksums.txt" "$1"/vale_*.tar.gz
    rmdir "$1" 2> /dev/null || true
}

# An interrupt (Ctrl-C, a killed `make`) passes every handled failure in
# fetch_vale by, so the staging directory is discarded on the way out as
# well. Discarding twice is harmless.
FETCH_STAGING=""
trap '[[ -z "${FETCH_STAGING}" ]] || discard_staging "${FETCH_STAGING}"' EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

vale_bin=""
if command -v vale > /dev/null 2>&1; then
    on_path="$(vale_version vale)"
    if [[ "${on_path}" == "${pinned}" ]]; then
        vale_bin="vale"
    else
        echo "prose: vale on PATH reports version ${on_path:-(unknown)}, not the pinned ${pinned}; not using it." >&2
    fi
fi
if [[ -z "${vale_bin}" ]]; then
    if [[ ! -x "${CACHE_DIR}/vale" || "$(vale_version "${CACHE_DIR}/vale")" != "${pinned}" ]]; then
        fetch_vale
    fi
    if [[ "$(vale_version "${CACHE_DIR}/vale")" != "${pinned}" ]]; then
        fail_fetch "the downloaded ${CACHE_DIR}/vale does not report version ${pinned}."
    fi
    vale_bin="${CACHE_DIR}/vale"
fi

# --no-global is load-bearing, not tidiness. Without it Vale merges the
# developer's own ~/.config/vale configuration into this repository's, so
# a page passes on one machine and fails on another with no visible cause.
# Reproducing CI's verdict locally is the whole point of checking the
# config into the tree; QUI-977 linted every page it wrote against a
# global config nobody else had.
cd "${REPO_ROOT}"
alerts=""
status=0
alerts="$("${vale_bin}" --no-global --output line "${files[@]}")" || status=$?

if [[ -n "${alerts}" ]]; then
    printf '%s\n' "${alerts}"
fi

if [[ ${status} -eq 0 ]]; then
    echo "prose: ${#files[@]} handwritten page(s) checked, no findings."
    exit 0
fi

# Vale exits non-zero for two unrelated reasons, and this script's two
# non-zero exits mean two different things, so the reasons have to be
# told apart. Vale 3.15.1 writes alerts to stdout and exits 1, and writes
# configuration and runtime failures (E100, E201) to stderr and exits 2 --
# but the split tested here is the STREAM rather than the code, because
# Vale has historically exited with the alert COUNT and a future release
# returning to that would silently reclassify a two-alert run as a config
# error. Alert text on stdout is the durable signal that Vale ran and had
# something to say about the prose.
if [[ -z "${alerts}" ]]; then
    echo "" >&2
    echo "prose: vale exited ${status} without reporting a finding, so this is a" >&2
    echo "Vale configuration or runtime error and not a prose problem. Its own" >&2
    echo "diagnostic is above; .vale.ini and .vale/styles/XQuad/*.yml are what" >&2
    echo "it is complaining about." >&2
    exit 2
fi

echo "" >&2
echo "prose: ${#files[@]} handwritten page(s) checked, findings above." >&2
echo "Vocabulary lives in .vale/styles/XQuad/vocab.txt; the house rules" >&2
echo "are the .yml files beside it." >&2
exit 1
