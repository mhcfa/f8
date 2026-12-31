"""Type definitions and TypedDict data contracts for the f8 Python SDK."""

from __future__ import annotations

from collections.abc import Mapping, Sequence
from pathlib import Path
from typing import TYPE_CHECKING, Literal, NotRequired, Protocol, TypedDict, runtime_checkable

from f8._core import RecomputedModel

if TYPE_CHECKING:
    from f8.audit import CheckReport as CheckReport
    from f8.builder import AxisSelector as AxisSelector
    from f8.builder import CellInputValue as CellInputValue

type ExcelErrorVariant = Literal["Div0", "Value", "Ref", "Num", "Na", "Name"]


class NumberCellValueDict(TypedDict):
    """Serde-tagged numeric cell value payload."""

    Number: float


class TextCellValueDict(TypedDict):
    """Serde-tagged text cell value payload."""

    Text: str


class BooleanCellValueDict(TypedDict):
    """Serde-tagged boolean cell value payload."""

    Boolean: bool


class ErrorCellValueDict(TypedDict):
    """Serde-tagged Excel error cell value payload."""

    Error: ExcelErrorVariant


type CellValueDict = (
    NumberCellValueDict
    | TextCellValueDict
    | BooleanCellValueDict
    | ErrorCellValueDict
    | Literal["Empty"]
)

type ExcelErrorCode = Literal["#DIV/0!", "#VALUE!", "#REF!", "#NUM!", "#N/A", "#NAME?"]

type DiagnosticCode = Literal[
    "RUNTIME_ERROR",
    "PRINT_LOW_SCALE",
    "PRINT_PAGE_OVERFLOW",
    "SUBTITLE_OVERFLOW",
    "HEADER_CLIP",
    "GRID_MEASURE_TEXT_INFLATION",
    "AUTO_MIXED_COLUMN_ROLES",
    "STACKED_COLUMN_MISALIGNMENT",
    "SUBTOTAL_DOUBLE_COUNT",
    "IFERROR_ZERO_IN_DISTRIBUTION",
    "DEAD_VECTOR_EXPR",
    "FORMULA_COMPLEXITY",
    "VECTOR_LITERAL_OVERRIDE",
    "FORMULA_HARDCODED_LITERAL",
    "BASIS_POINTS_ROUNDED_ZERO",
    "UNREFERENCED_INPUT",
]
type DiagnosticSeverity = Literal["error", "warning"]
type RuntimeErrorOrigin = Literal["root", "propagated"]
type CheckStatus = Literal["clean", "warnings", "errors"]
type DependencyTruncation = Literal["none", "already_expanded", "max_depth"]
type DependencyTraceFormat = Literal["tree", "flat"]

type ModelMarkdownDetail = Literal["values", "index", "layout"]

type SheetCellKind = Literal[
    "empty",
    "table_title",
    "table_subtitle",
    "column_header",
    "section_header",
    "gutter",
    "data",
    "overflow",
]

type SheetLayoutMode = Literal["auto", "grid"]

type PaperSize = Literal["a4", "letter"]
type PageOrientation = Literal["landscape", "portrait"]
type PrintFitMode = Literal["fit_width", "fit_page"]

type SemanticTone = Literal["positive", "negative", "warning", "neutral"]
type ToneStyleMode = Literal["fill_and_text", "fill_only", "text_only"]
type CellComparisonOp = Literal[
    "equal",
    "not_equal",
    "greater_than",
    "greater_than_or_equal",
    "less_than",
    "less_than_or_equal",
]
type ScaleDirection = Literal["high_is_good", "low_is_good"]
type ColorScalePalette = Literal["diverging", "sequential"]


class CellCoordinate(TypedDict):
    """Discrete cell coordinate identifier."""

    table: str
    row: str
    col: str


class CellError(TypedDict):
    """Runtime Excel error record discovered during workbook evaluation."""

    coordinate: CellCoordinate
    sheet: str
    physical_address: str
    error: ExcelErrorCode
    origin: RuntimeErrorOrigin
    root_causes: list[CellCoordinate]
    formula_expr: str | None
    excel_formula: str | None


class DiagnosticsNextAction(TypedDict):
    """Structured drill-down action targeting `diagnostics(...)`."""

    kind: Literal["diagnostics"]
    codes: list[DiagnosticCode]
    severity: DiagnosticSeverity | None
    roots_only: bool
    sheets: list[str]
    tables: list[str]


class LayoutNextAction(TypedDict):
    """Structured drill-down action targeting `to_markdown("layout", ...)`."""

    kind: Literal["layout"]
    sheets: list[str]


class UnreferencedInputsNextAction(TypedDict):
    """Structured drill-down action targeting `unreferenced_inputs(...)`."""

    kind: Literal["unreferenced_inputs"]
    tables: list[str]


type NextAction = DiagnosticsNextAction | LayoutNextAction | UnreferencedInputsNextAction


class Diagnostic(TypedDict):
    """Structured diagnostic record emitted by `diagnostics(...)`."""

    code: DiagnosticCode
    severity: DiagnosticSeverity
    origin: RuntimeErrorOrigin | None
    excel_error: ExcelErrorCode | None
    is_explicit_na: bool | None
    sheet: str | None
    table: str | None
    coordinate: CellCoordinate | None
    physical_address: str | None
    root_causes: list[CellCoordinate]
    message: str


class CheckItem(TypedDict):
    """Grouped bounded triage entry within a `CheckReport`."""

    code: DiagnosticCode
    severity: DiagnosticSeverity
    count: int
    root_count: int | None
    affected_targets: list[str]
    truncated_count: int
    next_action: NextAction


class CheckReportDict(TypedDict):
    """Serialized dictionary representation of a `CheckReport`."""

    status: CheckStatus
    error_count: int
    root_error_count: int
    warning_count: int
    items: list[CheckItem]


class TableSummary(TypedDict):
    """Table-level dimension and disjoint cell classification summary."""

    id: str
    title: str
    row_count: int
    col_count: int
    cell_count: int
    measure_inputs: int
    formula_cells: int
    descriptor_cells: int
    empty_cells: int


class SheetSummary(TypedDict):
    """Worksheet-level summary of contained tables and cell counts."""

    name: str
    tables: list[TableSummary]
    total_cells: int


class ModelSummary(TypedDict):
    """High-level compiled model statistics, structure, and diagnostic rollups."""

    model_name: str
    theme_name: str
    sheets: list[SheetSummary]
    total_sheets: int
    total_tables: int
    total_cells: int
    total_measure_inputs: int
    total_formula_cells: int
    total_descriptor_cells: int
    total_empty_cells: int
    error_count: int
    root_error_count: int
    warning_count: int
    diagnostics_by_code: dict[DiagnosticCode, int]


class CellNeighborInspection(TypedDict):
    """Immediate precedent or dependent cell neighbor inspection."""

    cell_id: CellCoordinate
    sheet_address: str
    value: CellValueDict | None
    formatted_value: str | None


class CellInspection(TypedDict):
    """Detailed inspection record for an individual cell."""

    coordinate: CellCoordinate
    sheet: str
    physical_address: str
    evaluated_value: CellValueDict
    formatted_value: str | None
    format: FormatPreset | None
    decimals: int | None
    currency: CurrencyCode | None
    is_highlight: bool
    shade: Shade | None
    indent: int
    is_formula: bool
    formula_expr: str | None
    excel_formula: str | None
    note: str | None
    precedents: list[CellNeighborInspection]
    dependents: list[CellNeighborInspection]


class DependencyNode(TypedDict):
    """Node in a hierarchical or flat precedent/dependent calculation trace."""

    cell_id: CellCoordinate
    sheet_address: str
    value: CellValueDict | None
    formatted_value: str | None
    formula_expr: str | None
    excel_formula: str | None
    depth: int
    truncation: DependencyTruncation
    children: list[DependencyNode]


class DependencyTree(TypedDict):
    """Hierarchical dependency or blast-radius calculation tree."""

    root: CellCoordinate
    direct_count: int
    transitive_count: int
    nodes: list[DependencyNode]


class ColumnInspection(TypedDict):
    """Column inspection metadata within a table view."""

    id: str | None
    group: str | None
    headers: list[str]
    is_gutter: bool
    is_descriptor: bool
    style: SemanticStyle | None
    shade: Shade | None


class RowInspection(TypedDict):
    """Row inspection metadata within a table view."""

    id: str | None
    section_title: str | None
    is_section_header: bool
    is_gutter: bool
    indent: int
    style: SemanticStyle | None
    shade: Shade | None
    note: str | None


class TableCellInfo(TypedDict):
    """Cell audit metadata within a 2D table inspection view."""

    row: str
    col: str
    value: CellValueDict
    formatted_value: str | None
    is_formula: bool
    formula_expr: str | None
    excel_formula: str | None
    physical_a1: str
    format: FormatPreset | None
    decimals: int | None
    currency: CurrencyCode | None
    note: str | None


class FormatDefaults(TypedDict):
    """Theme default fractional precision per numeric format preset."""

    currency_decimals: int
    number_decimals: int
    percentage_decimals: int
    multiple_decimals: int
    basis_points_decimals: int


class TableInspection(TypedDict):
    """Comprehensive 2D tabular inspection for an entire table."""

    table_id: str
    title: str
    subtitles: list[str]
    sheet: str
    format_defaults: FormatDefaults
    columns: list[ColumnInspection]
    rows: list[RowInspection]
    cells: dict[str, TableCellInfo]


class SheetCellInspection(TypedDict):
    """Inspection record for a discrete physical cell on a worksheet."""

    physical_col: int
    physical_a1: str
    table_id: str | None
    row_id: str | None
    col_id: str | None
    kind: SheetCellKind
    is_descriptor: bool
    value: CellValueDict
    formatted_value: str | None
    formula_expr: str | None
    excel_formula: str | None


class SheetRowInspection(TypedDict):
    """Physical row record spanning all cells in a sheet bounding box."""

    physical_row: int
    excel_row: int
    cells: list[SheetCellInspection]


class SheetInspection(TypedDict):
    """Comprehensive physical grid inspection for an entire worksheet."""

    sheet_id: str
    title: str
    tables: list[str]
    min_col: int
    max_col: int
    min_row: int
    max_row: int
    col_widths: dict[int, float]
    rows: list[SheetRowInspection]


class EmissionOptions(TypedDict, total=False):
    """Options controlling OpenXML workbook emission.

    Attributes:
        values_only: Emit evaluated literals instead of live formulas (frozen audit
            workbook). Frozen runtime Excel errors are written as literal text
            strings (e.g. ``"#DIV/0!"``, ``t="s"``) because ``rust_xlsxwriter``
            has no static error-cell API; numeric conditional-formatting rules can
            match those strings in Excel.
        omit_formula_cache: Skip populating Pass 4 formula results, emitting
            ``rust_xlsxwriter``'s default ``<v>0</v>`` placeholder so Excel
            recalculates on open. When ``False`` (default), evaluated results are
            written into ``<v>`` tags except for ambiguous string results (such as
            ``""``, ``"42"``, ``"TRUE"``, or ``"#N/A"``), which emit ``t="str"``
            with an empty ``<v></v>`` cache.
        strict: Abort emission with ``EmissionError`` if ``has_errors()`` is
            ``True``.
        title: Document title metadata in ``docProps/core.xml``.
        author: Document author metadata in ``docProps/core.xml`` (default
            ``"f8 Compiler"``).
    """

    values_only: bool
    omit_formula_cache: bool
    strict: bool
    title: str
    author: str


type AxisRole = Literal["measure", "descriptor"]

type FormatPreset = Literal[
    "currency",
    "percentage",
    "number",
    "multiple",
    "basis_points",
    "date",
    "text",
    "integer",
]

type SemanticStyle = Literal["data", "bold", "subtotal", "total"]

type Shade = Literal["none", "muted", "alt"]

type CurrencyCode = Literal[
    "usd",
    "eur",
    "gbp",
    "jpy",
    "chf",
    "cad",
    "aud",
    "cny",
    "hkd",
    "sgd",
    "sek",
    "nok",
    "nzd",
    "inr",
    "brl",
]

type CurrencyCodeInput = (
    CurrencyCode
    | Literal[
        "USD",
        "EUR",
        "GBP",
        "JPY",
        "CHF",
        "CAD",
        "AUD",
        "CNY",
        "HKD",
        "SGD",
        "SEK",
        "NOK",
        "NZD",
        "INR",
        "BRL",
    ]
)

type CellValueLiteral = float | int | str | bool | None
type CellScalarValue = CellValueLiteral
type CellCoordinateKey = str | tuple[str, str, str]
type CellOverrides = (
    Mapping[str, CellValueLiteral]
    | Mapping[tuple[str, str, str], CellValueLiteral]
    | Mapping[CellCoordinateKey, CellValueLiteral]
)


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


type TableOrient = Literal["records", "dict", "index", "split"]
type TableViewMode = Literal["values", "formulas", "expr", "addresses"]


class SplitDict(TypedDict):
    """Tabular dataset split into columns, index row IDs, and 2D data matrix."""

    columns: list[str]
    index: list[str]
    data: list[list[CellScalarValue]]


class DetailedCellDict(TypedDict, total=False):
    """Detailed 0D cell override specification dictionary."""

    value: CellValueLiteral
    expr: str
    style: SemanticStyle
    highlight: bool
    shade: Shade
    format: FormatPreset
    decimals: int
    currency: CurrencyCode
    indent: int
    note: str


class CellOptionsDict(TypedDict, total=False):
    """Fluent builder 0D cell override options dictionary accepting case-insensitive currencies."""

    value: CellValueLiteral
    expr: str
    style: SemanticStyle
    highlight: bool
    shade: Shade
    format: FormatPreset
    decimals: int
    currency: CurrencyCodeInput
    indent: int
    note: str


class FreezePanesDict(TypedDict):
    """0-indexed split coordinate for worksheet freeze panes."""

    row: int
    col: int


class AutoSheetLayoutSpecDict(TypedDict):
    """Automatic per-column width arbitration layout specification dictionary."""

    kind: Literal["auto"]


class GridSheetLayoutSpecDict(TypedDict):
    """Uniform column grid layout specification dictionary."""

    kind: Literal["grid"]
    col_width: NotRequired[float]


type SheetLayoutSpecDict = AutoSheetLayoutSpecDict | GridSheetLayoutSpecDict


class HeaderFooterDict(TypedDict, total=False):
    """Structured 3-zone worksheet print header or footer dictionary."""

    left: str
    center: str
    right: str


class SheetPrintDict(TypedDict):
    """Canonical worksheet print specification dictionary."""

    paper_size: PaperSize
    orientation: NotRequired[PageOrientation]
    fit: NotRequired[PrintFitMode]
    center_horizontally: NotRequired[bool]
    header: NotRequired[HeaderFooterDict]
    footer: NotRequired[HeaderFooterDict]


class SheetPrintOverrideDict(TypedDict, total=False):
    """Per-sheet print override dictionary cascading over `Model.print`."""

    paper_size: PaperSize
    orientation: PageOrientation
    fit: PrintFitMode
    center_horizontally: bool
    header: HeaderFooterDict | Literal["none"]
    footer: HeaderFooterDict | Literal["none"]


class LaneSpecDict(TypedDict):
    """Specification dictionary for a vertical lane of tables within a band."""

    tables: Sequence[str]
    table_gap: NotRequired[int]


class BandSpecDict(TypedDict):
    """Specification dictionary for a horizontal band of lanes on a worksheet."""

    lanes: Sequence[LaneSpecDict]
    gap: NotRequired[int]
    lane_gap: NotRequired[int]
    page_break_before: NotRequired[bool]


class SheetSpecDict(TypedDict):
    """Worksheet manifest specification dictionary."""

    name: str
    bands: Sequence[BandSpecDict]
    tab_color: NotRequired[str]
    freeze_panes: NotRequired[FreezePanesDict]
    show_gridlines: NotRequired[bool]
    layout: NotRequired[SheetLayoutSpecDict]
    print: NotRequired[SheetPrintDict]


class ProjectManifestDict(TypedDict):
    """Complete project manifest specification dictionary."""

    model_name: str
    theme: NotRequired[Mapping[str, object] | str]
    sheets: Sequence[SheetSpecDict]


class DataColumnSpecDict(TypedDict):
    """Specification dictionary for a tabular data column."""

    kind: Literal["data"]
    id: str
    role: NotRequired[AxisRole]
    group: NotRequired[str]
    headers: NotRequired[Sequence[str]]
    style: NotRequired[SemanticStyle]
    highlight: NotRequired[bool]
    shade: NotRequired[Shade]
    format: NotRequired[FormatPreset]
    decimals: NotRequired[int]
    currency: NotRequired[CurrencyCode]
    expr: NotRequired[str]


class GutterColumnSpecDict(TypedDict):
    """Specification dictionary for an empty spacing column gutter."""

    kind: Literal["gutter"]


type ColumnSpecDict = DataColumnSpecDict | GutterColumnSpecDict


class DataRowSpecDict(TypedDict):
    """Specification dictionary for a tabular data row."""

    kind: Literal["data"]
    id: str
    style: NotRequired[SemanticStyle]
    highlight: NotRequired[bool]
    shade: NotRequired[Shade]
    format: NotRequired[FormatPreset]
    decimals: NotRequired[int]
    currency: NotRequired[CurrencyCode]
    expr: NotRequired[str]
    cells: NotRequired[Mapping[str, CellValueLiteral | DetailedCellDict]]


class SectionHeaderRowSpecDict(TypedDict):
    """Specification dictionary for a table section header row."""

    kind: Literal["section_header"]
    title: str
    indent: NotRequired[int]
    note: NotRequired[str]


class GutterRowSpecDict(TypedDict):
    """Specification dictionary for an empty spacing row gutter."""

    kind: Literal["gutter"]


type RowSpecDict = DataRowSpecDict | SectionHeaderRowSpecDict | GutterRowSpecDict


class ToneStyleDict(TypedDict):
    """Foreground and background hex color pair for a semantic conditional formatting tone."""

    fill: str
    text: str


class ConditionalFormatThemeDict(TypedDict):
    """Theme semantic tokens and scale palettes for value-based conditional formatting."""

    positive: ToneStyleDict
    negative: ToneStyleDict
    warning: ToneStyleDict
    neutral: ToneStyleDict
    diverging_low: str
    diverging_mid: str
    diverging_high: str
    sequential_low: str
    sequential_high: str


class NumberThresholdDict(TypedDict):
    """Numeric threshold value for a `cell_compare` conditional formatting rule."""

    kind: Literal["number"]
    value: float


class TextThresholdDict(TypedDict):
    """Exact text threshold value for a `cell_compare` conditional formatting rule."""

    kind: Literal["text"]
    value: str


type ThresholdValueDict = NumberThresholdDict | TextThresholdDict


class DiscreteFormatStyleDict(TypedDict):
    """Semantic tone and channel mode for a discrete conditional formatting rule."""

    tone: SemanticTone
    mode: NotRequired[ToneStyleMode]


class LowestScaleAnchorDict(TypedDict):
    """Lowest-value anchor for a color-scale conditional formatting rule."""

    kind: Literal["lowest"]


class HighestScaleAnchorDict(TypedDict):
    """Highest-value anchor for a color-scale conditional formatting rule."""

    kind: Literal["highest"]


class NumberScaleAnchorDict(TypedDict):
    """Fixed numeric anchor for a color-scale conditional formatting rule."""

    kind: Literal["number"]
    value: float


class PercentileScaleAnchorDict(TypedDict):
    """Percentile anchor (`0.0..=100.0`) for a color-scale conditional formatting rule."""

    kind: Literal["percentile"]
    value: float


type ScaleAnchorDict = (
    LowestScaleAnchorDict
    | HighestScaleAnchorDict
    | NumberScaleAnchorDict
    | PercentileScaleAnchorDict
)


class CellCompareRuleDict(TypedDict):
    """Cell-comparison conditional formatting rule dictionary."""

    kind: Literal["cell_compare"]
    op: CellComparisonOp
    value: ThresholdValueDict
    style: DiscreteFormatStyleDict
    stop_if_true: NotRequired[bool]


class TwoColorScaleRuleDict(TypedDict):
    """Two-color sequential heatmap conditional formatting rule dictionary."""

    kind: Literal["two_color_scale"]
    direction: NotRequired[ScaleDirection]
    min: ScaleAnchorDict
    max: ScaleAnchorDict


class ThreeColorScaleRuleDict(TypedDict):
    """Three-color diverging heatmap conditional formatting rule dictionary."""

    kind: Literal["three_color_scale"]
    direction: NotRequired[ScaleDirection]
    min: ScaleAnchorDict
    mid: ScaleAnchorDict
    max: ScaleAnchorDict


type ConditionalFormatRuleDict = (
    CellCompareRuleDict | TwoColorScaleRuleDict | ThreeColorScaleRuleDict
)
type ConditionalFormatRuleInput = ConditionalFormatRuleDict


class ConditionalFormatSpecDict(TypedDict):
    """Table-level conditional formatting rule paired with explicit target rows and columns."""

    rows: Sequence[str]
    cols: Sequence[str]
    rule: ConditionalFormatRuleDict


class TableSpecDict(TypedDict):
    """Specification dictionary for a complete financial table."""

    id: str
    title: str
    subtitles: NotRequired[Sequence[str]]
    currency: NotRequired[CurrencyCode]
    collapsible: NotRequired[bool]
    columns: Sequence[ColumnSpecDict]
    rows: Sequence[RowSpecDict]
    conditional_formats: NotRequired[Sequence[ConditionalFormatSpecDict]]


type ManifestInput = ProjectManifestDict
type TableInput = TableSpecDict
type ThemeInput = Mapping[str, object] | Path | str


def __getattr__(name: str) -> object:
    if name == "AxisSelector":
        from f8.builder import AxisSelector

        return AxisSelector
    if name == "CellInputValue":
        from f8.builder import CellInputValue

        return CellInputValue
    raise AttributeError(f"module {__name__!r} has no attribute {name!r}")
