"""Module layering, import-cycle, stub parity, and factory-only immutability hygiene tests."""

from __future__ import annotations

import ast
import re
from collections.abc import Callable
from pathlib import Path
from typing import cast, get_type_hints

import f8
import f8._core as core_module
import f8.audit as audit_module
import f8.model as model_module
import f8.types as types_module
import pytest
from f8 import CheckReport, CompiledModel, Model, ModelView, RecomputedModel

REPO_ROOT = Path(__file__).resolve().parents[2]
PYTHON_PKG_DIR = REPO_ROOT / "python" / "f8"
PYO3_SRC_DIR = REPO_ROOT / "crates" / "f8-python" / "src"


def _is_type_checking_guard(test: ast.expr) -> bool:
    return (isinstance(test, ast.Name) and test.id == "TYPE_CHECKING") or (
        isinstance(test, ast.Attribute)
        and test.attr == "TYPE_CHECKING"
        and isinstance(test.value, ast.Name)
        and test.value.id == "typing"
    )


def _extract_top_level_f8_imports(source: str, module_name: str) -> set[str]:
    """Extracts top-level runtime `f8.*` module imports (skipping `if TYPE_CHECKING:` and defs)."""
    tree = ast.parse(source)
    imports: set[str] = set()

    def _visit_stmts(stmts: list[ast.stmt]) -> None:
        for stmt in stmts:
            if isinstance(stmt, ast.Import):
                for alias in stmt.names:
                    if alias.name == "f8" or alias.name.startswith("f8."):
                        imports.add(alias.name)
            elif isinstance(stmt, ast.ImportFrom):
                if stmt.level > 0:
                    # Relative import within f8 package
                    pkg_parts = module_name.split(".")[:-1]
                    up = stmt.level - 1
                    base = pkg_parts[: len(pkg_parts) - up] if up < len(pkg_parts) else []
                    if stmt.module:
                        target = ".".join([*base, stmt.module])
                        if target == "f8" or target.startswith("f8."):
                            imports.add(target)
                    else:
                        for alias in stmt.names:
                            target = ".".join([*base, alias.name])
                            if target == "f8" or target.startswith("f8."):
                                imports.add(target)
                elif stmt.module == "f8":
                    for alias in stmt.names:
                        candidate = f"f8.{alias.name}"
                        if (PYTHON_PKG_DIR / f"{alias.name}.py").exists() or alias.name == "_core":
                            imports.add(candidate)
                        else:
                            imports.add("f8")
                elif stmt.module is not None and stmt.module.startswith("f8."):
                    imports.add(stmt.module)
            elif isinstance(stmt, ast.If):
                if _is_type_checking_guard(stmt.test):
                    _visit_stmts(stmt.orelse)
                else:
                    _visit_stmts(stmt.body)
                    _visit_stmts(stmt.orelse)
            elif isinstance(stmt, (ast.Try, ast.TryStar)):
                _visit_stmts(stmt.body)
                for handler in stmt.handlers:
                    _visit_stmts(handler.body)
                _visit_stmts(stmt.orelse)
                _visit_stmts(stmt.finalbody)
            elif isinstance(stmt, (ast.With, ast.AsyncWith)):
                _visit_stmts(stmt.body)
            elif isinstance(stmt, (ast.For, ast.AsyncFor, ast.While)):
                _visit_stmts(stmt.body)
                _visit_stmts(stmt.orelse)

    _visit_stmts(tree.body)
    return imports


def _find_cycles(graph: dict[str, list[str]]) -> list[list[str]]:
    state: dict[str, str] = {}
    stack: list[str] = []
    cycles: list[list[str]] = []

    def _dfs(node: str) -> None:
        state[node] = "visiting"
        stack.append(node)
        for nxt in graph.get(node, []):
            nxt_state = state.get(nxt)
            if nxt_state == "visiting":
                start = stack.index(nxt)
                cycles.append([*stack[start:], nxt])
            elif nxt_state is None:
                _dfs(nxt)
        stack.pop()
        state[node] = "visited"

    for node in sorted(graph):
        if node not in state:
            _dfs(node)

    return cycles


def _extract_stub_imports(pyi_path: Path) -> set[str]:
    tree = ast.parse(pyi_path.read_text(encoding="utf-8"))
    imported: set[str] = set()
    for node in ast.walk(tree):
        if isinstance(node, ast.Import):
            for alias in node.names:
                imported.add(alias.name)
        elif isinstance(node, ast.ImportFrom) and node.module is not None:
            imported.add(node.module)
    return imported


def _extract_stub_all(pyi_path: Path) -> list[str]:
    tree = ast.parse(pyi_path.read_text(encoding="utf-8"))
    for stmt in tree.body:
        if isinstance(stmt, ast.Assign):
            for target in stmt.targets:
                if isinstance(target, ast.Name) and target.id == "__all__":
                    assert isinstance(stmt.value, (ast.List, ast.Tuple))
                    values: list[str] = []
                    for elt in stmt.value.elts:
                        assert isinstance(elt, ast.Constant) and isinstance(elt.value, str)
                        values.append(elt.value)
                    return values
    raise AssertionError(f"{pyi_path} does not define __all__")


def test_python_sdk_has_zero_runtime_import_cycles() -> None:
    py_files = sorted(PYTHON_PKG_DIR.glob("*.py"))
    assert py_files, f"no Python files found in {PYTHON_PKG_DIR}"

    modules: dict[str, Path] = {}
    for path in py_files:
        mod_name = "f8" if path.stem == "__init__" else f"f8.{path.stem}"
        modules[mod_name] = path

    graph: dict[str, list[str]] = {"f8._core": []}
    for mod_name, path in sorted(modules.items()):
        deps = _extract_top_level_f8_imports(path.read_text(encoding="utf-8"), mod_name)
        graph[mod_name] = sorted(dep for dep in deps if dep in modules or dep == "f8._core")

    cycles = _find_cycles(graph)
    assert cycles == [], f"Detected Python runtime import cycles: {cycles}"


def test_types_module_has_zero_top_level_f8_imports() -> None:
    types_source = (PYTHON_PKG_DIR / "types.py").read_text(encoding="utf-8")
    top_level_f8 = _extract_top_level_f8_imports(types_source, "f8.types")
    assert top_level_f8 == set(), f"f8.types has top-level f8.* runtime imports: {top_level_f8}"


def test_core_pyi_imports_and_exports_match_runtime_extension() -> None:
    pyi_path = PYTHON_PKG_DIR / "_core.pyi"
    stub_imports = _extract_stub_imports(pyi_path)
    for forbidden in ("f8.audit", "f8.model", "f8.builder"):
        assert forbidden not in stub_imports, f"_core.pyi must not import {forbidden}"

    f8_imports = {mod for mod in stub_imports if mod == "f8" or mod.startswith("f8.")}
    assert f8_imports == {"f8.types"}, f"_core.pyi may only import from f8.types, got {f8_imports}"

    pyi_all = _extract_stub_all(pyi_path)
    assert len(pyi_all) == len(set(pyi_all)), f"Duplicate entries in _core.pyi __all__: {pyi_all}"

    runtime_exports = {
        name
        for name in vars(core_module)
        if name == "__version__" or not (name.startswith("__") and name.endswith("__"))
    }
    assert set(pyi_all) == runtime_exports
    assert not hasattr(core_module, "render_check_report_markdown")
    assert not hasattr(core_module, "CompiledModel")
    assert not hasattr(core_module, "RecomputedModel")
    assert hasattr(core_module, "_CompiledModel")
    assert hasattr(core_module, "_RecomputedModel")
    assert not hasattr(core_module._CompiledModel, "table")


def test_pyo3_crate_has_zero_upward_f8_imports() -> None:
    rs_files = sorted(PYO3_SRC_DIR.glob("*.rs"))
    assert rs_files, f"no Rust files found in {PYO3_SRC_DIR}"

    pattern = re.compile(r'py\.import\(\s*"f8(?:\.[^"]*)?"\s*\)')
    violations: list[str] = []
    for path in rs_files:
        text = path.read_text(encoding="utf-8")
        for match in pattern.finditer(text):
            violations.append(f"{path.name}: {match.group(0)}")

    assert violations == [], f"crates/f8-python must never import f8.* at runtime: {violations}"


def test_public_exports_model_view_and_factory_only_immutability() -> None:
    assert len(f8.__all__) == len(set(f8.__all__))
    for name in f8.__all__:
        assert hasattr(f8, name), f"f8.__all__ entry {name!r} missing from f8"

    assert not hasattr(f8, "create_check_report")
    assert hasattr(audit_module, "create_check_report")
    assert f8.compile is model_module.compile
    assert f8.CompiledModel is model_module.CompiledModel
    assert f8.RecomputedModel is model_module.RecomputedModel
    assert f8.ModelView is model_module.ModelView
    assert f8.ModelView is types_module.ModelView
    missing_attr = "NoSuchExport"
    with pytest.raises(AttributeError):
        getattr(types_module, missing_attr)

    recompute_hints = get_type_hints(ModelView.recompute)
    check_hints = get_type_hints(ModelView.check)
    assert recompute_hints["return"] is RecomputedModel
    assert check_hints["return"] is CheckReport

    model = Model("HygieneModel")
    tbl = model.add_sheet("Main").add_table("T", "Table")
    tbl.add_column("c1", header="Val")
    tbl.add_row("r1", cells={"c1": 10.0})

    compiled = model.compile()
    recomputed = compiled.recompute({("T", "r1", "c1"): 20.0})
    report = compiled.check()

    assert isinstance(compiled, CompiledModel)
    assert isinstance(recomputed, RecomputedModel)
    assert isinstance(report, CheckReport)
    assert isinstance(compiled, ModelView)
    assert isinstance(recomputed, ModelView)

    # Factory-only construction rejects direct user instantiation with TypeError
    for cls in (CompiledModel, RecomputedModel, CheckReport):
        ctor = cast(Callable[..., object], cls)
        with pytest.raises(TypeError, match="cannot be instantiated directly"):
            ctor()

    # Immutability rejects attribute mutation and deletion with AttributeError
    for obj, attr_name in (
        (compiled, "_core"),
        (compiled, "extra"),
        (recomputed, "_core"),
        (recomputed, "extra"),
        (report, "status"),
        (report, "_markdown"),
    ):
        with pytest.raises(AttributeError, match="immutable"):
            setattr(obj, attr_name, "mutated")
        with pytest.raises(AttributeError, match="immutable"):
            delattr(obj, attr_name)

    # CheckReport equality compares both _raw and _markdown
    same_raw_diff_md = audit_module.create_check_report(report.to_dict(), "# Different\n")
    assert same_raw_diff_md != report
    same_both = audit_module.create_check_report(report.to_dict(), report.to_markdown())
    assert same_both == report
