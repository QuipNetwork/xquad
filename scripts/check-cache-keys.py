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
# Cache-key completeness guard (QUI-1842).
#
# uv rebuilds the `xquad` project, and with it the xqffi extension, only
# when a file listed under `[tool.uv] cache-keys` in the root pyproject.toml
# has a new modification time. An input missing from that list is invisible
# to CI: a fresh clone gives every listed file a new time, so the build runs
# whatever the list holds. It only bites a local checkout whose sole change
# is the unlisted file, where uv reuses its cached build and the tests run
# against stale Rust.
#
# This check compares the list with what the build reads. Two sources, since
# neither covers the other:
#
#   1. The dep-info file cargo writes beside the artefact
#      (target/debug/libxqffi.d). It names every source file rustc read,
#      each build script, and what a build script declared with
#      `rerun-if-changed` or a macro read with `include_str!` -- so
#      xqvm/build.rs, xqvm/opcodes.yaml and xqasm/src/grammar.pest are in
#      it. It names no manifest.
#   2. `cargo metadata`, for the manifest of every path crate xqffi links
#      and for the workspace manifest and lockfile. The toolchain file and
#      .cargo/config.toml are added by name when the tree has them.
#
# Paths outside the repository (the registry, the toolchain) and under the
# cargo target directory (a build script's generated output) are not inputs
# a key could track, and are dropped.
#
# Keys are matched the way uv applies them: each `file` key is a path or a
# glob relative to the project directory, expanded against the files on
# disk. A `dir` key tracks only whether a directory exists, and `git` and
# `env` keys track no file, so none of those covers an input. Both sides go
# through `realpath` first, so a checkout reached through a symlink agrees
# with the absolute paths cargo writes.
#
# Completeness only: a key that matches no build input is not reported
# (pyproject.toml and xquad/README.md are metadata inputs cargo never sees).
# The Python half of xqffi (the shim and the `.pyi` stubs) needs no key: the
# project installs editable, so an edit there is live without a build.

"""Check that uv's `cache-keys` cover every workspace file the xqffi build reads."""

from __future__ import annotations

import argparse
import glob
import json
import os
import re
import subprocess
import sys
import tomllib
from collections.abc import Iterable
from pathlib import Path
from typing import Any

REPO_ROOT = Path(__file__).resolve().parents[1]
PACKAGE = "xqffi"
DEP_INFO = Path("debug") / "libxqffi.d"

# Files cargo and rustup read that neither dep-info nor `cargo metadata`
# reports. Each is required only when the tree has it.
FIXED_INPUTS = ("rust-toolchain.toml", "rust-toolchain", ".cargo/config.toml")

_RULE_SEPARATOR = re.compile(r":(?:\s|$)")
_UNESCAPED_SPACE = re.compile(r"(?<!\\)\s+")


class CheckError(Exception):
    """Raised when the check cannot read one of its inputs."""


def parse_dep_info(text: str) -> list[str]:
    """Return the prerequisites of every rule in a Makefile-style dep-info file.

    Cargo escapes a space in a path as a backslash and a space; a backslash
    at the end of a line continues the rule. Comment lines (rustc's
    `# env-dep:` records) and targets are skipped.
    """

    prerequisites: list[str] = []
    for line in text.replace("\\\n", " ").splitlines():
        if line.lstrip().startswith("#"):
            continue
        parts = _RULE_SEPARATOR.split(line, maxsplit=1)
        if len(parts) != 2:
            continue
        prerequisites.extend(word.replace("\\ ", " ") for word in _UNESCAPED_SPACE.split(parts[1].strip()) if word)
    return prerequisites


def metadata_inputs(metadata: dict[str, Any], package: str = PACKAGE) -> list[Path]:
    """Return the manifests and lockfile the build of `package` depends on.

    Walks the resolved graph from `package` over normal and build
    dependencies and keeps the path crates (those with no `source`), so a
    registry crate and a workspace member `package` does not link are both
    left out. Raises `CheckError` when the metadata has no resolved graph
    or no such path crate.
    """

    packages = {entry["id"]: entry for entry in metadata.get("packages", [])}
    resolve = metadata.get("resolve")
    if not resolve:
        raise CheckError("cargo metadata has no resolved dependency graph")
    nodes = {node["id"]: node for node in resolve["nodes"]}
    roots = [key for key, entry in packages.items() if entry["name"] == package and entry["source"] is None]
    if not roots:
        raise CheckError(f"cargo metadata lists no path crate named {package}")

    seen: set[str] = set()
    pending = list(roots)
    while pending:
        current = pending.pop()
        if current in seen:
            continue
        seen.add(current)
        pending.extend(
            dep["pkg"]
            for dep in nodes[current]["deps"]
            if any(kind.get("kind") != "dev" for kind in dep.get("dep_kinds", [{}]))
        )

    workspace_root = Path(metadata["workspace_root"])
    manifests = sorted(Path(packages[key]["manifest_path"]) for key in seen if packages[key]["source"] is None)
    return [workspace_root / "Cargo.toml", workspace_root / "Cargo.lock", *manifests]


def covered_files(root: Path, cache_keys: Iterable[Any]) -> set[str]:
    """Return the real path of every file under `root` a `file` key matches.

    A key is a table with a `file` entry or a bare string, which uv reads
    as the same thing. Other kinds of key are ignored.
    """

    covered: set[str] = set()
    for key in cache_keys:
        pattern = key.get("file") if isinstance(key, dict) else key
        if not isinstance(pattern, str):
            continue
        covered.update(
            os.path.realpath(root / match)
            for match in glob.glob(pattern, root_dir=root, recursive=True, include_hidden=True)
        )
    return covered


def uncovered(root: Path, target_dir: Path, inputs: Iterable[str | Path], covered: set[str]) -> list[str]:
    """Return, relative to `root`, the inputs inside the repository no key covers.

    A relative input is taken from `root`. Inputs outside `root` or under
    `target_dir` are not candidates.
    """

    real_root = Path(os.path.realpath(root))
    real_target = Path(os.path.realpath(target_dir))
    missing: set[str] = set()
    for item in inputs:
        real = Path(os.path.realpath(root / item))
        if not real.is_relative_to(real_root) or real.is_relative_to(real_target):
            continue
        if str(real) not in covered:
            missing.add(real.relative_to(real_root).as_posix())
    return sorted(missing)


def load_cache_keys(pyproject: Path) -> list[Any]:
    """Read `[tool.uv] cache-keys` from `pyproject`, or raise `CheckError`."""

    try:
        with pyproject.open("rb") as handle:
            document = tomllib.load(handle)
    except (OSError, tomllib.TOMLDecodeError) as error:
        raise CheckError(f"cannot read {pyproject}: {error}") from error
    keys = document.get("tool", {}).get("uv", {}).get("cache-keys")
    if not isinstance(keys, list):
        raise CheckError(f"{pyproject} has no [tool.uv] cache-keys list")
    return keys


def load_metadata(root: Path, path: Path | None) -> dict[str, Any]:
    """Read cargo metadata from `path`, or run `cargo metadata` in `root`."""

    try:
        if path is not None:
            text = path.read_text(encoding="utf-8")
        else:
            text = subprocess.run(
                ["cargo", "metadata", "--locked", "--format-version", "1"],
                cwd=root,
                check=True,
                capture_output=True,
                text=True,
            ).stdout
        return json.loads(text)
    except subprocess.CalledProcessError as error:
        raise CheckError(f"cargo metadata failed: {error.stderr.strip()}") from error
    except (OSError, json.JSONDecodeError) as error:
        raise CheckError(f"cannot read cargo metadata: {error}") from error


def main(argv: list[str] | None = None) -> int:
    """Compare the cache keys with the build's inputs; return the exit status."""

    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=REPO_ROOT, help="project directory holding pyproject.toml")
    parser.add_argument("--dep-info", type=Path, help="dep-info file (default: <target>/debug/libxqffi.d)")
    parser.add_argument("--metadata", type=Path, help="saved `cargo metadata` output (default: run cargo)")
    args = parser.parse_args(argv)
    root: Path = args.root

    try:
        keys = load_cache_keys(root / "pyproject.toml")
        metadata = load_metadata(root, args.metadata)
        target_dir = Path(metadata["target_directory"])
        dep_info: Path = args.dep_info or target_dir / DEP_INFO
        try:
            built = parse_dep_info(dep_info.read_text(encoding="utf-8"))
        except OSError as error:
            raise CheckError(f"cannot read {dep_info}: {error}; run `cargo build --locked -p {PACKAGE}`") from error
        if not built:
            raise CheckError(f"{dep_info} lists no input")
        inputs: list[str | Path] = [
            *built,
            *metadata_inputs(metadata),
            *(name for name in FIXED_INPUTS if (root / name).is_file()),
        ]
    except CheckError as error:
        print(f"check-cache-keys: {error}", file=sys.stderr)
        return 1

    missing = uncovered(root, target_dir, inputs, covered_files(root, keys))
    for path in missing:
        print(
            f"check-cache-keys: {path}: read by the {PACKAGE} build but matched by no "
            "cache-keys entry in pyproject.toml",
            file=sys.stderr,
        )
    if missing:
        print(
            "check-cache-keys: add a `{ file = ... }` key for each, or uv keeps a stale build after an edit there",
            file=sys.stderr,
        )
        return 1
    checked = len(uncovered(root, target_dir, inputs, set()))
    print(f"check-cache-keys: all {checked} workspace inputs of the {PACKAGE} build match a cache-keys entry")
    return 0


if __name__ == "__main__":
    sys.exit(main())
