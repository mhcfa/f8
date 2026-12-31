"""Python wrapper facades for compiled and recomputed financial models."""

from __future__ import annotations

from collections.abc import Sequence
from pathlib import Path
from typing import Never, Protocol, final, runtime_checkable

from f8._core import _CompiledModel, _RecomputedModel
from f8._core import compile as _core_compile
from f8.audit import CheckReport, TableAuditor, create_check_report
from f8.types import (
    CellCoordinate,
    CellError,
    CellInspection,
    CellOverrides,
    CellScalarValue,
    DependencyTraceFormat,
    DependencyTree,
    Diagnostic,
    DiagnosticCode,
    DiagnosticSeverity,
    EmissionOptions,
    ManifestInput,
    ModelMarkdownDetail,
    ModelSummary,
    SheetInspection,
    TableInput,
    TableInspection,
)

__all__ = ["CompiledModel", "ModelView", "RecomputedModel", "compile"]


def _wrap_compiled(core: _CompiledModel) -> CompiledModel:
    model = object.__new__(CompiledModel)
    object.__setattr__(model, "_core", core)
    return model


def _wrap_recomputed(core: _RecomputedModel) -> RecomputedModel:
    model = object.__new__(RecomputedModel)
    object.__setattr__(model, "_core", core)
    return model


def compile(manifest: ManifestInput, tables: Sequence[TableInput]) -> CompiledModel:
    """Compiles a project manifest and table specifications into an evaluated `CompiledModel`."""
    return _wrap_compiled(_core_compile(manifest, tables))


@final
class CompiledModel:
    """Compiled, verified, and evaluated financial model ready for auditing and `.xlsx` emission."""

    __slots__ = ("_core",)

    _core: _CompiledModel

    def __new__(cls, *args: Never, **kwargs: Never) -> Never:
        raise TypeError(
            "CompiledModel cannot be instantiated directly; "
            "obtain one via compile(...) or Model.compile()"
        )

    def __setattr__(self, name: str, value: object) -> None:
        raise AttributeError("CompiledModel is immutable")

    def __delattr__(self, name: str) -> None:
        raise AttributeError("CompiledModel is immutable")

    def emit_workbook(self, options: EmissionOptions | None = None) -> bytes:
        """Emits the compiled OpenXML (`.xlsx`) workbook into an in-memory `bytes` buffer."""
        return self._core.emit_workbook(options)

    def save(self, path: str | Path, options: EmissionOptions | None = None) -> None:
        """Emits and writes the compiled OpenXML (`.xlsx`) workbook to `path`."""
        self._core.save(path, options)

    def recompute(self, overrides: CellOverrides) -> RecomputedModel:
        """Incrementally recomputes affected downstream cells after pinning `overrides`."""
        return _wrap_recomputed(self._core.recompute(overrides))

    def summary(self) -> ModelSummary:
        """Returns high-level structural and cell classification statistics for the model."""
        return self._core.summary()

    def check(self, *, input_tables: Sequence[str] | None = None) -> CheckReport:
        """Runs the unified model health check and returns a bounded `CheckReport`."""
        raw, markdown = self._core.check(input_tables=input_tables)
        return create_check_report(raw, markdown)

    def diagnostics(
        self,
        *,
        codes: Sequence[DiagnosticCode] | None = None,
        severity: DiagnosticSeverity | None = None,
        sheets: Sequence[str] | None = None,
        tables: Sequence[str] | None = None,
        roots_only: bool = False,
        input_tables: Sequence[str] | None = None,
    ) -> list[Diagnostic]:
        """Queries structured model diagnostics with optional filtering."""
        return self._core.diagnostics(
            codes=codes,
            severity=severity,
            sheets=sheets,
            tables=tables,
            roots_only=roots_only,
            input_tables=input_tables,
        )

    def has_errors(self) -> bool:
        """Returns `True` iff the model contains at least one error-severity runtime error."""
        return self._core.has_errors()

    def unreferenced_inputs(
        self,
        *,
        sheets: Sequence[str] | None = None,
        tables: Sequence[str] | None = None,
    ) -> list[CellCoordinate]:
        """Returns non-null measure literal cells that have zero downstream dependents."""
        return self._core.unreferenced_inputs(sheets=sheets, tables=tables)

    def errors(self) -> list[CellError]:
        """Returns all runtime Excel domain errors sorted roots-first in canonical order."""
        return self._core.errors()

    def to_markdown(
        self,
        detail: ModelMarkdownDetail = "values",
        *,
        sheets: Sequence[str] | None = None,
        tables: Sequence[str] | None = None,
        show_ids: bool = True,
    ) -> str:
        """Renders a compact whole-workbook GitHub-Flavored Markdown summary."""
        return self._core.to_markdown(
            detail,
            sheets=sheets,
            tables=tables,
            show_ids=show_ids,
        )

    def value(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
    ) -> CellScalarValue:
        """Returns the unboxed scalar value (`float | str | bool | None`) for a cell coordinate."""
        return self._core.value(target, row, col)

    def num(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
    ) -> float:
        """Returns the evaluated numeric cell value as a `float` (raises `TypeError` otherwise)."""
        return self._core.num(target, row, col)

    def formatted(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
        *,
        unit: str = "",
    ) -> str:
        """Returns the formatted display string for a coordinate with an optional unit suffix."""
        return self._core.formatted(target, row, col, unit=unit)

    def inspect_cell(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
    ) -> CellInspection:
        """Returns the cell inspection payload including formulas, formatting, and neighbors."""
        return self._core.inspect_cell(target, row, col)

    def inspect_table(self, table: str) -> TableInspection:
        """Returns the raw 2D `TableInspection` dictionary for `table`."""
        return self._core.inspect_table(table)

    def table(self, table: str) -> TableAuditor:
        """Returns a high-level `TableAuditor` wrapper for inspecting and exporting `table`."""
        return TableAuditor(self._core.inspect_table(table))

    def inspect_sheet(self, sheet: str) -> SheetInspection:
        """Returns the physical grid `SheetInspection` dictionary for `sheet`."""
        return self._core.inspect_sheet(sheet)

    def precedents_of(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
        recursive: bool | None = None,
        *,
        max_depth: int | None = None,
        format: DependencyTraceFormat = "tree",
    ) -> DependencyTree:
        """Traces direct or recursive upstream precedent cells for the target coordinate."""
        return self._core.precedents_of(
            target,
            row,
            col,
            recursive,
            max_depth=max_depth,
            format=format,
        )

    def dependents_of(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
        recursive: bool | None = None,
        *,
        max_depth: int | None = None,
        format: DependencyTraceFormat = "tree",
    ) -> DependencyTree:
        """Traces direct or recursive downstream dependent cells for the target coordinate."""
        return self._core.dependents_of(
            target,
            row,
            col,
            recursive,
            max_depth=max_depth,
            format=format,
        )


@final
class RecomputedModel:
    """Immutable, value-only recomputed view over a compiled financial model."""

    __slots__ = ("_core",)

    _core: _RecomputedModel

    def __new__(cls, *args: Never, **kwargs: Never) -> Never:
        raise TypeError(
            "RecomputedModel cannot be instantiated directly; "
            "obtain one via compiled.recompute(...) or recomputed.recompute(...)"
        )

    def __setattr__(self, name: str, value: object) -> None:
        raise AttributeError("RecomputedModel is immutable")

    def __delattr__(self, name: str) -> None:
        raise AttributeError("RecomputedModel is immutable")

    def recompute(self, overrides: CellOverrides) -> RecomputedModel:
        """Chains another incremental recompute on top of this recomputed view."""
        return _wrap_recomputed(self._core.recompute(overrides))

    def check(self, *, input_tables: Sequence[str] | None = None) -> CheckReport:
        """Runs the unified model health check on this recomputed view."""
        raw, markdown = self._core.check(input_tables=input_tables)
        return create_check_report(raw, markdown)

    def diagnostics(
        self,
        *,
        codes: Sequence[DiagnosticCode] | None = None,
        severity: DiagnosticSeverity | None = None,
        sheets: Sequence[str] | None = None,
        tables: Sequence[str] | None = None,
        roots_only: bool = False,
        input_tables: Sequence[str] | None = None,
    ) -> list[Diagnostic]:
        """Queries structured model diagnostics on this recomputed view with optional filtering."""
        return self._core.diagnostics(
            codes=codes,
            severity=severity,
            sheets=sheets,
            tables=tables,
            roots_only=roots_only,
            input_tables=input_tables,
        )

    def has_errors(self) -> bool:
        """Returns `True` iff this recomputed view has an error-severity runtime error."""
        return self._core.has_errors()

    def errors(self) -> list[CellError]:
        """Returns all active runtime Excel domain errors sorted roots-first in canonical order."""
        return self._core.errors()

    def value(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
    ) -> CellScalarValue:
        """Returns the unboxed scalar value (`float | str | bool | None`) for a cell coordinate."""
        return self._core.value(target, row, col)

    def num(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
    ) -> float:
        """Returns the evaluated numeric cell value as a `float` (raises `TypeError` otherwise)."""
        return self._core.num(target, row, col)

    def formatted(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
        *,
        unit: str = "",
    ) -> str:
        """Returns the formatted display string for a coordinate with an optional unit suffix."""
        return self._core.formatted(target, row, col, unit=unit)


@runtime_checkable
class ModelView(Protocol):
    """Shared read, diagnostic, and recompute protocol for compiled and recomputed models."""

    def recompute(self, overrides: CellOverrides) -> RecomputedModel:
        """Incrementally recomputes affected downstream cells after pinning `overrides`."""
        ...

    def check(self, *, input_tables: Sequence[str] | None = None) -> CheckReport:
        """Runs the unified model health check and returns a bounded `CheckReport`."""
        ...

    def diagnostics(
        self,
        *,
        codes: Sequence[DiagnosticCode] | None = None,
        severity: DiagnosticSeverity | None = None,
        sheets: Sequence[str] | None = None,
        tables: Sequence[str] | None = None,
        roots_only: bool = False,
        input_tables: Sequence[str] | None = None,
    ) -> list[Diagnostic]:
        """Queries structured model diagnostics with optional filtering."""
        ...

    def has_errors(self) -> bool:
        """Returns `True` iff at least one error-severity runtime error is active."""
        ...

    def errors(self) -> list[CellError]:
        """Returns all active runtime Excel domain errors sorted roots-first in canonical order."""
        ...

    def value(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
    ) -> CellScalarValue:
        """Returns the unboxed scalar value (`float | str | bool | None`) for a cell coordinate."""
        ...

    def num(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
    ) -> float:
        """Returns the evaluated numeric cell value as a `float` (raises `TypeError` otherwise)."""
        ...

    def formatted(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
        *,
        unit: str = "",
    ) -> str:
        """Returns the formatted display string for a coordinate with an optional unit suffix."""
        ...
