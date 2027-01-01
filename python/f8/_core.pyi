"""Native Rust compiler bindings (`f8._core`)."""

from collections.abc import Sequence
from pathlib import Path
from typing import Never, final

from f8.types import (
    CellCoordinate,
    CellError,
    CellInspection,
    CellOverrides,
    CellScalarValue,
    CellValueDict,
    CheckReportDict,
    CurrencyCode,
    DependencyTraceFormat,
    DependencyTree,
    Diagnostic,
    DiagnosticCode,
    DiagnosticSeverity,
    EmissionOptions,
    FormatDefaults,
    FormatPreset,
    ManifestInput,
    ModelMarkdownDetail,
    ModelSummary,
    SheetInspection,
    TableInput,
    TableInspection,
)

__all__ = [
    "__version__",
    "compile",
    "default_theme",
    "format_cell_value",
    "_CompiledModel",
    "_RecomputedModel",
    "F8Error",
    "CycleDetectedError",
    "ReferenceResolutionError",
    "SpecificationError",
    "FormulaParseError",
    "InspectionError",
    "EmissionError",
]

__version__: str

def format_cell_value(
    value: CellValueDict | None,
    format: FormatPreset | None = None,
    decimals: int | None = None,
    currency: CurrencyCode | None = None,
    unit: str = "",
    format_defaults: FormatDefaults | None = None,
) -> str:
    """Formats a Serde-tagged cell value using core typed accounting formatting."""

def default_theme() -> dict[str, object]:
    """Returns the built-in `corporate_navy` theme specification dictionary."""

def compile(
    manifest: ManifestInput,
    tables: Sequence[TableInput],
) -> _CompiledModel:
    """Compiles a project manifest and table specifications into a native `_CompiledModel`."""

@final
class _CompiledModel:
    """Native compiled, verified, and evaluated financial model handle."""

    def __new__(cls, _: Never, /) -> Never: ...
    def emit_workbook(self, options: EmissionOptions | None = None) -> bytes:
        """Emits the compiled OpenXML (`.xlsx`) workbook into an in-memory `bytes` buffer."""

    def save(self, path: str | Path, options: EmissionOptions | None = None) -> None:
        """Emits and writes the compiled OpenXML (`.xlsx`) workbook to `path`."""

    def recompute(self, overrides: CellOverrides) -> _RecomputedModel:
        """Incrementally recomputes affected downstream cells after pinning `overrides`."""

    def summary(self) -> ModelSummary:
        """Returns high-level structural and cell classification statistics for the model."""

    def check(self, *, input_tables: Sequence[str] | None = None) -> tuple[CheckReportDict, str]:
        """Runs the unified model health check and returns `(CheckReportDict, markdown)`."""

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

    def has_errors(self) -> bool:
        """Returns `True` iff the model contains at least one error-severity runtime error."""

    def unreferenced_inputs(
        self,
        *,
        sheets: Sequence[str] | None = None,
        tables: Sequence[str] | None = None,
    ) -> list[CellCoordinate]:
        """Returns non-null measure literal cells that have zero downstream dependents."""

    def errors(self) -> list[CellError]:
        """Returns all runtime Excel domain errors sorted roots-first in canonical order."""

    def to_markdown(
        self,
        detail: ModelMarkdownDetail = "values",
        *,
        sheets: Sequence[str] | None = None,
        tables: Sequence[str] | None = None,
        show_ids: bool = True,
    ) -> str:
        """Renders a compact whole-workbook GitHub-Flavored Markdown summary."""

    def value(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
    ) -> CellScalarValue:
        """Returns the unboxed scalar value (`float | str | bool | None`) for a cell coordinate."""

    def num(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
    ) -> float:
        """Returns the evaluated numeric cell value as a `float` (raises `TypeError` otherwise)."""

    def formatted(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
        *,
        unit: str = "",
    ) -> str:
        """Returns the formatted display string for a coordinate with an optional unit suffix."""

    def inspect_cell(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
    ) -> CellInspection:
        """Returns the cell inspection payload including formulas, formatting, and neighbors."""

    def inspect_table(self, table: str) -> TableInspection:
        """Returns the raw 2D `TableInspection` dictionary for `table`."""

    def inspect_sheet(self, sheet: str) -> SheetInspection:
        """Returns the physical grid `SheetInspection` dictionary for `sheet`."""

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

@final
class _RecomputedModel:
    """Native immutable, value-only recomputed view handle over a compiled financial model."""

    def __new__(cls, _: Never, /) -> Never: ...
    def recompute(self, overrides: CellOverrides) -> _RecomputedModel:
        """Chains another incremental recompute on top of this recomputed view."""

    def check(self, *, input_tables: Sequence[str] | None = None) -> tuple[CheckReportDict, str]:
        """Runs the unified model health check and returns `(CheckReportDict, markdown)`."""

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

    def has_errors(self) -> bool:
        """Returns `True` iff this recomputed view has an error-severity runtime error."""

    def errors(self) -> list[CellError]:
        """Returns all active runtime Excel domain errors sorted roots-first in canonical order."""

    def value(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
    ) -> CellScalarValue:
        """Returns the unboxed scalar value (`float | str | bool | None`) for a cell coordinate."""

    def num(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
    ) -> float:
        """Returns the evaluated numeric cell value as a `float` (raises `TypeError` otherwise)."""

    def formatted(
        self,
        target: str,
        row: str | None = None,
        col: str | None = None,
        *,
        unit: str = "",
    ) -> str:
        """Returns the formatted display string for a coordinate with an optional unit suffix."""

class F8Error(Exception):
    """Base exception for all f8 compiler, evaluation, inspection, and emission errors."""

    message: str
    def __init__(self, _: Never, /) -> None: ...

class CycleDetectedError(F8Error):
    """Raised when the dependency graph contains a circular cell reference."""

    cycle: list[str]

class ReferenceResolutionError(F8Error):
    """Raised when a formula coordinate or range reference cannot be resolved."""

    coordinate: str
    target_table: str
    row: str | None
    col: str | None

class SpecificationError(F8Error):
    """Raised when a model manifest or table specification violates schema or IR invariants."""

    table: str | None
    reason: str

class FormulaParseError(F8Error):
    """Raised when an f8 DSL expression fails lexical or syntactic parsing."""

    table: str
    row: str | None
    col: str | None
    token_offset: int | None

class InspectionError(F8Error):
    """Raised when an inspected sheet, table, or cell coordinate does not exist."""

    entity: str

class EmissionError(F8Error):
    """Raised when OpenXML (.xlsx) workbook generation or file I/O fails."""
