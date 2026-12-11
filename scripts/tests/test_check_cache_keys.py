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

"""Behavioural tests for scripts/check-cache-keys.py.

The parsing and matching functions are tested in-process. `main` is driven
against a small project tree built under `tmp_path`, with a hand-written
dep-info file and a saved `cargo metadata` document, so no test runs cargo.
"""

from __future__ import annotations

import importlib.util
import json
import os
from pathlib import Path
from types import ModuleType

import pytest

SCRIPT = Path(__file__).resolve().parents[1] / "check-cache-keys.py"


def _load_guard() -> ModuleType:
    """Import the guard by path; its hyphenated filename is not importable."""
    spec = importlib.util.spec_from_file_location("check_cache_keys", SCRIPT)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


guard = _load_guard()

ALL_KEYS = [
    "pyproject.toml",
    "Cargo.toml",
    "Cargo.lock",
    ".cargo/config.toml",
    "xqffi/Cargo.toml",
    "xqffi/src/**/*.rs",
    "xqvm/Cargo.toml",
    "xqvm/build.rs",
    "xqvm/src/**/*.rs",
    "xqvm/opcodes.yaml",
]

SOURCES = [
    "xqffi/src/lib.rs",
    "xqvm/build.rs",
    "xqvm/opcodes.yaml",
    "xqvm/src/lib.rs",
    "xqvm/src/bytecode/types/table.rs",
]


def _package(root: Path, name: str, *, registry: bool = False) -> dict:
    """A `cargo metadata` package entry for a path crate or a registry crate."""
    manifest = Path("/registry") / name / "Cargo.toml" if registry else root / name / "Cargo.toml"
    return {
        "id": name,
        "name": name,
        "source": "registry+https://github.com/rust-lang/crates.io-index" if registry else None,
        "manifest_path": str(manifest),
    }


def _node(name: str, **deps: str | None) -> dict:
    """A resolve node whose dependencies map a package id to its kind."""
    return {"id": name, "deps": [{"pkg": pkg, "dep_kinds": [{"kind": kind}]} for pkg, kind in deps.items()]}


def _metadata(root: Path) -> dict:
    """xqffi links xqvm and a registry crate; xqvm dev-depends on `devonly`; `other` is unrelated."""
    return {
        "packages": [
            _package(root, "xqffi"),
            _package(root, "xqvm"),
            _package(root, "devonly"),
            _package(root, "other"),
            _package(root, "pyo3", registry=True),
        ],
        "resolve": {
            "nodes": [
                _node("xqffi", xqvm=None, pyo3=None),
                _node("xqvm", devonly="dev", pyo3="build"),
                _node("devonly"),
                _node("other"),
                _node("pyo3"),
            ]
        },
        "workspace_root": str(root),
        "target_directory": str(root / "target"),
    }


def _project(tmp_path: Path, keys: list[str]) -> Path:
    """Build a project tree with the given `file` keys and return its real root."""
    root = Path(os.path.realpath(tmp_path)) / "repo"
    files = [*SOURCES, "Cargo.toml", "Cargo.lock", ".cargo/config.toml", "xqffi/Cargo.toml", "xqvm/Cargo.toml"]
    generated = "target/debug/build/xqvm-0123/out/opcodes_yaml.rs"
    for name in [*files, generated]:
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("", encoding="utf-8")
    entries = ", ".join(f'{{ file = "{key}" }}' for key in keys)
    (root / "pyproject.toml").write_text(f"[tool.uv]\ncache-keys = [ {entries} ]\n", encoding="utf-8")

    # Cargo escapes a space in a path, and a temporary directory may have one.
    listed = [str(root / name).replace(" ", "\\ ") for name in [*SOURCES, generated]]
    listed.append("/registry/pyo3/src/lib.rs")
    dep_info = root / "target" / "debug" / "libxqffi.d"
    dep_info.write_text(f"{root}/target/debug/libxqffi.dylib: {' '.join(listed)}\n", encoding="utf-8")
    (root / "metadata.json").write_text(json.dumps(_metadata(root)), encoding="utf-8")
    return root


def _link_directory(link: Path, target: Path) -> None:
    """Make `link` a directory link to `target`.

    A symlink on POSIX. Windows only lets an elevated or Developer Mode
    account create one, so there it is a junction, which any account may
    create and which `realpath` resolves the same way.
    """
    if os.name == "nt":
        import _winapi

        _winapi.CreateJunction(str(target), str(link))
    else:
        link.symlink_to(target, target_is_directory=True)


def _run(root: Path, *extra: str) -> int:
    return guard.main(["--root", str(root), "--metadata", str(root / "metadata.json"), *extra])


# -- parse_dep_info -----------------------------------------------------------


def test_parse_reads_the_prerequisites_of_one_rule() -> None:
    assert guard.parse_dep_info("/t/libx.d: /r/a.rs /r/b.rs\n") == ["/r/a.rs", "/r/b.rs"]


def test_parse_unescapes_a_space_in_a_path() -> None:
    assert guard.parse_dep_info("/t/x: /my\\ repo/a.rs /r/b.rs\n") == ["/my repo/a.rs", "/r/b.rs"]


def test_parse_joins_continued_lines_and_collects_every_rule() -> None:
    text = "/t/x.rlib: /r/a.rs \\\n  /r/b.rs\n\n/t/x.d: /r/c.rs\n"
    assert guard.parse_dep_info(text) == ["/r/a.rs", "/r/b.rs", "/r/c.rs"]


def test_parse_skips_comments_and_rules_without_prerequisites() -> None:
    text = "# env-dep:OUT_DIR=/t/out\n/r/a.rs:\n/t/x: /r/a.rs\n"
    assert guard.parse_dep_info(text) == ["/r/a.rs"]


# -- metadata_inputs ----------------------------------------------------------


def test_metadata_keeps_the_path_crates_xqffi_links(tmp_path: Path) -> None:
    inputs = guard.metadata_inputs(_metadata(tmp_path))
    assert inputs == [
        tmp_path / "Cargo.toml",
        tmp_path / "Cargo.lock",
        tmp_path / "xqffi" / "Cargo.toml",
        tmp_path / "xqvm" / "Cargo.toml",
    ]


def test_metadata_follows_a_build_dependency(tmp_path: Path) -> None:
    metadata = _metadata(tmp_path)
    metadata["resolve"]["nodes"][1] = _node("xqvm", other="build")
    assert tmp_path / "other" / "Cargo.toml" in guard.metadata_inputs(metadata)


def test_metadata_without_a_resolved_graph_is_an_error(tmp_path: Path) -> None:
    metadata = _metadata(tmp_path)
    metadata["resolve"] = None
    with pytest.raises(guard.CheckError, match="no resolved dependency graph"):
        guard.metadata_inputs(metadata)


def test_metadata_without_the_package_is_an_error(tmp_path: Path) -> None:
    with pytest.raises(guard.CheckError, match="no path crate named absent"):
        guard.metadata_inputs(_metadata(tmp_path), package="absent")


# -- covered_files ------------------------------------------------------------


def test_recursive_glob_matches_at_every_depth(tmp_path: Path) -> None:
    root = _project(tmp_path, [])
    covered = guard.covered_files(root, [{"file": "xqvm/src/**/*.rs"}])
    assert covered == {str(root / "xqvm/src/lib.rs"), str(root / "xqvm/src/bytecode/types/table.rs")}


def test_a_key_reaches_into_a_hidden_directory(tmp_path: Path) -> None:
    root = _project(tmp_path, [])
    assert guard.covered_files(root, [{"file": ".cargo/config.toml"}]) == {str(root / ".cargo/config.toml")}
    assert str(root / ".cargo/config.toml") in guard.covered_files(root, [{"file": "**/*.toml"}])


def test_a_bare_string_key_is_a_file_key(tmp_path: Path) -> None:
    root = _project(tmp_path, [])
    assert guard.covered_files(root, ["Cargo.lock"]) == {str(root / "Cargo.lock")}


def test_keys_that_track_no_file_cover_nothing(tmp_path: Path) -> None:
    root = _project(tmp_path, [])
    keys = [{"dir": "xqvm/src"}, {"env": "CC"}, {"git": {"commit": True}}]
    assert guard.covered_files(root, keys) == set()


# -- uncovered ----------------------------------------------------------------


def test_paths_outside_the_root_and_under_target_are_not_candidates(tmp_path: Path) -> None:
    root = _project(tmp_path, [])
    inputs = ["/registry/pyo3/src/lib.rs", str(root / "target/debug/build/xqvm-0123/out/opcodes_yaml.rs")]
    assert guard.uncovered(root, root / "target", inputs, set()) == []


def test_a_relative_input_is_taken_from_the_root(tmp_path: Path) -> None:
    root = _project(tmp_path, [])
    assert guard.uncovered(root, root / "target", ["xqvm/build.rs"], set()) == ["xqvm/build.rs"]


def test_a_symlinked_root_agrees_with_real_paths(tmp_path: Path) -> None:
    root = _project(tmp_path, [])
    link = root.parent / "link"
    _link_directory(link, root)
    covered = guard.covered_files(link, [{"file": "xqvm/build.rs"}])
    inputs = [str(root / "xqvm/build.rs"), str(link / "xqvm/opcodes.yaml")]
    assert guard.uncovered(link, link / "target", inputs, covered) == ["xqvm/opcodes.yaml"]


# -- main ---------------------------------------------------------------------


def test_main_passes_when_every_input_is_covered(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    root = _project(tmp_path, ALL_KEYS)
    assert _run(root) == 0
    assert "all 10 workspace inputs" in capsys.readouterr().out


def test_main_names_a_build_script_with_no_key(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    root = _project(tmp_path, [key for key in ALL_KEYS if key != "xqvm/build.rs"])
    assert _run(root) == 1
    err = capsys.readouterr().err
    assert "check-cache-keys: xqvm/build.rs: read by the xqffi build" in err
    assert "opcodes.yaml" not in err


def test_main_names_a_manifest_and_a_config_file_with_no_key(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    root = _project(tmp_path, [key for key in ALL_KEYS if key not in ("xqvm/Cargo.toml", ".cargo/config.toml")])
    assert _run(root) == 1
    err = capsys.readouterr().err
    assert "check-cache-keys: xqvm/Cargo.toml:" in err
    assert "check-cache-keys: .cargo/config.toml:" in err


def test_main_reads_the_dep_info_it_is_given(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    root = _project(tmp_path, ALL_KEYS)
    (root / "xqvm/extra.txt").write_text("", encoding="utf-8")
    other = root / "other.d"
    extra = str(root / "xqvm" / "extra.txt").replace(" ", "\\ ")
    other.write_text(f"x: {extra}\n", encoding="utf-8")
    assert _run(root, "--dep-info", str(other)) == 1
    assert "check-cache-keys: xqvm/extra.txt:" in capsys.readouterr().err


def test_main_fails_when_the_dep_info_is_missing(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    root = _project(tmp_path, ALL_KEYS)
    (root / "target/debug/libxqffi.d").unlink()
    assert _run(root) == 1
    assert "cargo build --locked -p xqffi" in capsys.readouterr().err


def test_main_fails_when_the_dep_info_lists_nothing(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    root = _project(tmp_path, ALL_KEYS)
    (root / "target/debug/libxqffi.d").write_text("", encoding="utf-8")
    assert _run(root) == 1
    assert "lists no input" in capsys.readouterr().err


def test_main_fails_without_a_cache_keys_list(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    root = _project(tmp_path, ALL_KEYS)
    (root / "pyproject.toml").write_text("[tool.uv]\n", encoding="utf-8")
    assert _run(root) == 1
    assert "no [tool.uv] cache-keys list" in capsys.readouterr().err


def test_main_fails_on_unreadable_metadata(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    root = _project(tmp_path, ALL_KEYS)
    (root / "metadata.json").write_text("{", encoding="utf-8")
    assert _run(root) == 1
    assert "cannot read cargo metadata" in capsys.readouterr().err
