import type { Cell, Model, Table } from "./builder.js"

export type CellScalarValue = number | string | boolean | null

export type ExcelErrorVariant = "Div0" | "Value" | "Ref" | "Num" | "Na" | "Name"

export type CellValueDict =
  | { readonly Number: number }
  | { readonly Text: string }
  | { readonly Boolean: boolean }
  | "Empty"
  | { readonly Error: ExcelErrorVariant }

export type ExcelErrorCode =
  | "#DIV/0!"
  | "#VALUE!"
  | "#REF!"
  | "#NUM!"
  | "#N/A"
  | "#NAME?"

export type DiagnosticCode =
  | "RUNTIME_ERROR"
  | "PRINT_LOW_SCALE"
  | "PRINT_PAGE_OVERFLOW"
  | "SUBTITLE_OVERFLOW"
  | "HEADER_CLIP"
  | "GRID_MEASURE_TEXT_INFLATION"
  | "AUTO_MIXED_COLUMN_ROLES"
  | "STACKED_COLUMN_MISALIGNMENT"
  | "SUBTOTAL_DOUBLE_COUNT"
  | "IFERROR_ZERO_IN_DISTRIBUTION"
  | "DEAD_VECTOR_EXPR"
  | "FORMULA_COMPLEXITY"
  | "VECTOR_LITERAL_OVERRIDE"
  | "FORMULA_HARDCODED_LITERAL"
  | "BASIS_POINTS_ROUNDED_ZERO"
  | "UNREFERENCED_INPUT"

export type DiagnosticSeverity = "error" | "warning"

export type RuntimeErrorOrigin = "root" | "propagated"

export type CheckStatus = "clean" | "warnings" | "errors"

export type DependencyTruncation = "none" | "already_expanded" | "max_depth"

export type DependencyTraceFormat = "tree" | "flat"

export type ModelMarkdownDetail = "values" | "index" | "layout"

export type FormatPreset =
  | "currency"
  | "number"
  | "percentage"
  | "multiple"
  | "basis_points"
  | "date"
  | "text"
  | "integer"

export type CurrencyCode =
  | "usd"
  | "eur"
  | "gbp"
  | "jpy"
  | "chf"
  | "cad"
  | "aud"
  | "cny"
  | "hkd"
  | "sgd"
  | "sek"
  | "nok"
  | "nzd"
  | "inr"
  | "brl"

export type CurrencyCodeInput =
  | CurrencyCode
  | "USD"
  | "EUR"
  | "GBP"
  | "JPY"
  | "CHF"
  | "CAD"
  | "AUD"
  | "CNY"
  | "HKD"
  | "SGD"
  | "SEK"
  | "NOK"
  | "NZD"
  | "INR"
  | "BRL"

export type SemanticStyle = "data" | "bold" | "subtotal" | "total"

export type Shade = "none" | "muted" | "alt"

export type AxisRole = "measure" | "descriptor"

export type SheetCellKind =
  | "empty"
  | "table_title"
  | "table_subtitle"
  | "column_header"
  | "section_header"
  | "gutter"
  | "data"
  | "overflow"

export type SheetLayoutMode = "auto" | "grid"

export type PaperSize = "a4" | "letter"

export type PageOrientation = "landscape" | "portrait"

export type PrintFitMode = "fit_width" | "fit_page"

export type SemanticTone = "positive" | "negative" | "warning" | "neutral"

export type ToneStyleMode = "fill_and_text" | "fill_only" | "text_only"

export type CellComparisonOp =
  | "equal"
  | "not_equal"
  | "greater_than"
  | "greater_than_or_equal"
  | "less_than"
  | "less_than_or_equal"

export type ScaleDirection = "high_is_good" | "low_is_good"

export type ColorScalePalette = "diverging" | "sequential"

export interface ToneStyleConfig {
  readonly fill: string
  readonly text: string
}

export interface ConditionalFormatThemeConfig {
  readonly positive: ToneStyleConfig
  readonly negative: ToneStyleConfig
  readonly warning: ToneStyleConfig
  readonly neutral: ToneStyleConfig
  readonly diverging_low: string
  readonly diverging_mid: string
  readonly diverging_high: string
  readonly sequential_low: string
  readonly sequential_high: string
}

export interface NumberThresholdInput {
  readonly kind: "number"
  readonly value: number
}

export interface TextThresholdInput {
  readonly kind: "text"
  readonly value: string
}

export type ThresholdValueInput = NumberThresholdInput | TextThresholdInput

export interface DiscreteFormatStyleInput {
  readonly tone: SemanticTone
  readonly mode?: ToneStyleMode
}

export interface LowestScaleAnchorInput {
  readonly kind: "lowest"
}

export interface HighestScaleAnchorInput {
  readonly kind: "highest"
}

export interface NumberScaleAnchorInput {
  readonly kind: "number"
  readonly value: number
}

export interface PercentileScaleAnchorInput {
  readonly kind: "percentile"
  readonly value: number
}

export type ScaleAnchorInput =
  | LowestScaleAnchorInput
  | HighestScaleAnchorInput
  | NumberScaleAnchorInput
  | PercentileScaleAnchorInput

export interface CellCompareRuleInput {
  readonly kind: "cell_compare"
  readonly op: CellComparisonOp
  readonly value: ThresholdValueInput
  readonly style: DiscreteFormatStyleInput
  readonly stopIfTrue?: boolean
}

export interface TwoColorScaleRuleInput {
  readonly kind: "two_color_scale"
  readonly direction?: ScaleDirection
  readonly min: ScaleAnchorInput
  readonly max: ScaleAnchorInput
}

export interface ThreeColorScaleRuleInput {
  readonly kind: "three_color_scale"
  readonly direction?: ScaleDirection
  readonly min: ScaleAnchorInput
  readonly mid: ScaleAnchorInput
  readonly max: ScaleAnchorInput
}

export type ConditionalFormatRuleInput =
  | CellCompareRuleInput
  | TwoColorScaleRuleInput
  | ThreeColorScaleRuleInput

export interface ConditionalFormatSpecInput {
  readonly rows: readonly string[]
  readonly cols: readonly string[]
  readonly rule: ConditionalFormatRuleInput
}

export interface HeaderFooterInput {
  readonly left?: string
  readonly center?: string
  readonly right?: string
}

export interface SheetPrintSpecInput {
  readonly paperSize: PaperSize
  readonly orientation?: PageOrientation
  readonly fit?: PrintFitMode
  readonly centerHorizontally?: boolean
  readonly header?: HeaderFooterInput
  readonly footer?: HeaderFooterInput
}

export interface SheetPrintOverrideInput {
  readonly paperSize?: PaperSize
  readonly orientation?: PageOrientation
  readonly fit?: PrintFitMode
  readonly centerHorizontally?: boolean
  readonly header?: HeaderFooterInput | "none"
  readonly footer?: HeaderFooterInput | "none"
}

export interface AutoSheetLayoutSpecInput {
  readonly kind: "auto"
}

export interface GridSheetLayoutSpecInput {
  readonly kind: "grid"
  readonly colWidth?: number
}

export type SheetLayoutSpecInput =
  | AutoSheetLayoutSpecInput
  | GridSheetLayoutSpecInput

export interface CellCoordinate {
  readonly table: string
  readonly row: string
  readonly col: string
}

export interface CellError {
  readonly coordinate: CellCoordinate
  readonly sheet: string
  readonly physicalAddress: string
  readonly error: ExcelErrorCode
  readonly origin: RuntimeErrorOrigin
  readonly rootCauses: readonly CellCoordinate[]
  readonly formulaExpr: string | null
  readonly excelFormula: string | null
}

export interface DiagnosticsNextAction {
  readonly kind: "diagnostics"
  readonly codes: readonly DiagnosticCode[]
  readonly severity: DiagnosticSeverity | null
  readonly rootsOnly: boolean
  readonly sheets: readonly string[]
  readonly tables: readonly string[]
}

export interface LayoutNextAction {
  readonly kind: "layout"
  readonly sheets: readonly string[]
}

export interface UnreferencedInputsNextAction {
  readonly kind: "unreferenced_inputs"
  readonly tables: readonly string[]
}

export type NextAction =
  | DiagnosticsNextAction
  | LayoutNextAction
  | UnreferencedInputsNextAction

export interface Diagnostic {
  readonly code: DiagnosticCode
  readonly severity: DiagnosticSeverity
  readonly origin: RuntimeErrorOrigin | null
  readonly excelError: ExcelErrorCode | null
  readonly isExplicitNa: boolean | null
  readonly sheet: string | null
  readonly table: string | null
  readonly coordinate: CellCoordinate | null
  readonly physicalAddress: string | null
  readonly rootCauses: readonly CellCoordinate[]
  readonly message: string
}

export interface CheckItem {
  readonly code: DiagnosticCode
  readonly severity: DiagnosticSeverity
  readonly count: number
  readonly rootCount: number | null
  readonly affectedTargets: readonly string[]
  readonly truncatedCount: number
  readonly nextAction: NextAction
}

export interface CheckReportData {
  readonly status: CheckStatus
  readonly errorCount: number
  readonly rootErrorCount: number
  readonly warningCount: number
  readonly items: readonly CheckItem[]
}

export interface CheckOptions {
  readonly inputTables?: readonly string[]
}

export interface DiagnosticFilter {
  readonly codes?: readonly DiagnosticCode[]
  readonly severity?: DiagnosticSeverity
  readonly sheets?: readonly string[]
  readonly tables?: readonly string[]
  readonly rootsOnly?: boolean
  readonly inputTables?: readonly string[]
}

export interface UnreferencedInputsOptions {
  readonly sheets?: readonly string[]
  readonly tables?: readonly string[]
}

export interface ModelMarkdownOptions {
  readonly detail?: ModelMarkdownDetail
  readonly sheets?: readonly string[]
  readonly tables?: readonly string[]
  readonly showIds?: boolean
}

export interface TableSummary {
  readonly id: string
  readonly title: string
  readonly rowCount: number
  readonly colCount: number
  readonly cellCount: number
  readonly measureInputs: number
  readonly formulaCells: number
  readonly descriptorCells: number
  readonly emptyCells: number
}

export interface SheetSummary {
  readonly name: string
  readonly tables: readonly TableSummary[]
  readonly totalCells: number
}

export interface ModelSummary {
  readonly modelName: string
  readonly themeName: string
  readonly sheets: readonly SheetSummary[]
  readonly totalSheets: number
  readonly totalTables: number
  readonly totalCells: number
  readonly totalMeasureInputs: number
  readonly totalFormulaCells: number
  readonly totalDescriptorCells: number
  readonly totalEmptyCells: number
  readonly errorCount: number
  readonly rootErrorCount: number
  readonly warningCount: number
  readonly diagnosticsByCode: Readonly<Partial<Record<DiagnosticCode, number>>>
}

export interface CellNeighborInspection {
  readonly cellId: CellCoordinate
  readonly sheetAddress: string
  readonly value: CellValueDict | null
  readonly formattedValue: string | null
}

export interface CellInspection {
  readonly coordinate: CellCoordinate
  readonly sheet: string
  readonly physicalAddress: string
  readonly evaluatedValue: CellValueDict
  readonly formattedValue: string | null
  readonly format: FormatPreset | null
  readonly decimals: number | null
  readonly currency: CurrencyCode | null
  readonly isHighlight: boolean
  readonly shade: Shade | null
  readonly indent: number
  readonly isFormula: boolean
  readonly formulaExpr: string | null
  readonly excelFormula: string | null
  readonly note: string | null
  readonly precedents: readonly CellNeighborInspection[]
  readonly dependents: readonly CellNeighborInspection[]
}

export interface ColumnInspection {
  readonly id: string | null
  readonly group: string | null
  readonly headers: readonly string[]
  readonly isGutter: boolean
  readonly isDescriptor: boolean
  readonly style: SemanticStyle | null
  readonly shade: Shade | null
}

export interface RowInspection {
  readonly id: string | null
  readonly sectionTitle: string | null
  readonly isSectionHeader: boolean
  readonly isGutter: boolean
  readonly indent: number
  readonly style: SemanticStyle | null
  readonly shade: Shade | null
  readonly note: string | null
}

export interface TableCellInfo {
  readonly row: string
  readonly col: string
  readonly value: CellValueDict
  readonly formattedValue: string | null
  readonly isFormula: boolean
  readonly formulaExpr: string | null
  readonly excelFormula: string | null
  readonly physicalA1: string
  readonly format: FormatPreset | null
  readonly decimals: number | null
  readonly currency: CurrencyCode | null
  readonly note: string | null
}

export interface FormatDefaults {
  readonly currencyDecimals: number
  readonly numberDecimals: number
  readonly percentageDecimals: number
  readonly multipleDecimals: number
  readonly basisPointsDecimals: number
}

export interface TableInspection {
  readonly tableId: string
  readonly title: string
  readonly subtitles: readonly string[]
  readonly sheet: string
  readonly formatDefaults: FormatDefaults
  readonly columns: readonly ColumnInspection[]
  readonly rows: readonly RowInspection[]
  readonly cells: Readonly<Record<string, TableCellInfo>>
}

export interface SheetCellInspection {
  readonly physicalCol: number
  readonly physicalA1: string
  readonly tableId: string | null
  readonly rowId: string | null
  readonly colId: string | null
  readonly kind: SheetCellKind
  readonly isDescriptor: boolean
  readonly value: CellValueDict
  readonly formattedValue: string | null
  readonly formulaExpr: string | null
  readonly excelFormula: string | null
}

export interface SheetRowInspection {
  readonly physicalRow: number
  readonly excelRow: number
  readonly cells: readonly SheetCellInspection[]
}

export interface SheetInspection {
  readonly sheetId: string
  readonly title: string
  readonly tables: readonly string[]
  readonly minCol: number
  readonly maxCol: number
  readonly minRow: number
  readonly maxRow: number
  readonly colWidths: Readonly<Record<number, number>>
  readonly rows: readonly SheetRowInspection[]
}

export interface DependencyNode {
  readonly cellId: CellCoordinate
  readonly sheetAddress: string
  readonly value: CellValueDict | null
  readonly formattedValue: string | null
  readonly formulaExpr: string | null
  readonly excelFormula: string | null
  readonly depth: number
  readonly truncation: DependencyTruncation
  readonly children: readonly DependencyNode[]
}

export interface DependencyTree {
  readonly root: CellCoordinate
  readonly directCount: number
  readonly transitiveCount: number
  readonly nodes: readonly DependencyNode[]
}

/** Options controlling OpenXML workbook emission. */
export interface EmissionOptions {
  /**
   * Emit evaluated literals instead of live formulas (frozen audit workbook).
   * Frozen runtime Excel errors are emitted as literal text strings (e.g.
   * `"#DIV/0!"`, `t="s"`) because `rust_xlsxwriter` has no static error-cell
   * API; numeric conditional-formatting rules can match those strings in Excel.
   */
  readonly valuesOnly?: boolean
  /**
   * Skip populating Pass 4 formula results, emitting `rust_xlsxwriter`'s
   * default `<v>0</v>` placeholder so Excel recalculates on open. When `false`
   * (default), evaluated results are written into `<v>` tags except for
   * ambiguous string results (such as `""`, `"42"`, `"TRUE"`, or `"#N/A"`),
   * which emit `t="str"` with an empty `<v></v>` cache.
   */
  readonly omitFormulaCache?: boolean
  /** Abort emission with `EmissionError` if `hasErrors()` is `true`. */
  readonly strict?: boolean
  /** Document title metadata in `docProps/core.xml`. */
  readonly title?: string
  /** Document author metadata in `docProps/core.xml` (default `"f8 Compiler"`). */
  readonly author?: string
}

export interface FormattedOptions {
  readonly unit?: string
}

export interface DependencyTraceOptions {
  readonly recursive?: boolean
  readonly maxDepth?: number
  readonly format?: DependencyTraceFormat
}

export type TableOrient = "records" | "dict" | "index" | "split"

export type TableViewMode = "values" | "formulas" | "expr" | "addresses"

export interface SplitDict {
  readonly columns: string[]
  readonly index: string[]
  readonly data: CellScalarValue[][]
}

export interface TableMarkdownOptions {
  readonly view?: TableViewMode
  readonly rows?: readonly string[]
  readonly cols?: readonly string[]
  readonly includeSectionHeaders?: boolean
  readonly showIds?: boolean
  readonly compact?: boolean
}

export type CellValueLiteral = number | string | boolean | null

export type CellOverrides = Readonly<Record<string, CellValueLiteral>>

export interface DetailedCellInput {
  readonly value?: CellValueLiteral
  readonly expr?: string
  readonly style?: SemanticStyle
  readonly highlight?: boolean
  readonly shade?: Shade
  readonly format?: FormatPreset
  readonly decimals?: number
  readonly currency?: CurrencyCode
  readonly indent?: number
  readonly note?: string
}

export type CellInput = CellValueLiteral | DetailedCellInput

export interface FreezePanesInput {
  readonly row: number
  readonly col: number
}

export type TableRef = string | Table

export interface LaneInput {
  readonly tables: readonly TableRef[]
  readonly tableGap?: number
}

export type LaneInputItem = LaneInput | TableRef

export interface BandInput {
  readonly lanes: readonly LaneInputItem[]
  readonly gap?: number
  readonly laneGap?: number
  readonly pageBreakBefore?: boolean
}

export type BandInputItem = BandInput | TableRef

export interface LaneSpecInput {
  readonly tables: readonly string[]
  readonly tableGap?: number
}

export interface BandSpecInput {
  readonly lanes: readonly LaneSpecInput[]
  readonly gap?: number
  readonly laneGap?: number
  readonly pageBreakBefore?: boolean
}

export interface SheetSpecInput {
  readonly name: string
  readonly bands: readonly BandSpecInput[]
  readonly tabColor?: string
  readonly freezePanes?: FreezePanesInput
  readonly showGridlines?: boolean
  readonly layout?: SheetLayoutSpecInput
  readonly print?: SheetPrintSpecInput
}

export interface ProjectManifestInput {
  readonly modelName: string
  readonly theme?: string | Readonly<Record<string, unknown>>
  readonly sheets: readonly SheetSpecInput[]
}

export interface DataColumnSpecInput {
  readonly kind: "data"
  readonly id: string
  readonly role?: AxisRole
  readonly group?: string
  readonly headers?: readonly string[]
  readonly style?: SemanticStyle
  readonly highlight?: boolean
  readonly shade?: Shade
  readonly format?: FormatPreset
  readonly decimals?: number
  readonly currency?: CurrencyCode
  readonly expr?: string
}

export interface GutterColumnSpecInput {
  readonly kind: "gutter"
}

export type ColumnSpecInput = DataColumnSpecInput | GutterColumnSpecInput

export interface DataRowSpecInput {
  readonly kind: "data"
  readonly id: string
  readonly style?: SemanticStyle
  readonly highlight?: boolean
  readonly shade?: Shade
  readonly format?: FormatPreset
  readonly decimals?: number
  readonly currency?: CurrencyCode
  readonly expr?: string
  readonly cells?: Readonly<Record<string, CellInput>>
}

export interface SectionHeaderRowSpecInput {
  readonly kind: "section_header" | "sectionHeader"
  readonly title: string
  readonly indent?: number
  readonly note?: string
}

export interface GutterRowSpecInput {
  readonly kind: "gutter"
}

export type RowSpecInput =
  | DataRowSpecInput
  | SectionHeaderRowSpecInput
  | GutterRowSpecInput

export interface TableSpecInput {
  readonly id: string
  readonly title: string
  readonly subtitles?: readonly string[]
  readonly currency?: CurrencyCode
  readonly collapsible?: boolean
  readonly columns: readonly ColumnSpecInput[]
  readonly rows: readonly RowSpecInput[]
  readonly conditionalFormats?: readonly ConditionalFormatSpecInput[]
}

export type ThemeInput = string | Readonly<Record<string, unknown>> | URL

export interface CellOptions {
  readonly value?: CellValueLiteral
  readonly expr?: string
  readonly style?: SemanticStyle
  readonly highlight?: boolean
  readonly shade?: Shade
  readonly format?: FormatPreset
  readonly decimals?: number
  readonly currency?: CurrencyCodeInput
  readonly indent?: number
  readonly note?: string
}

export type CellInputValue = CellValueLiteral | Cell | CellOptions

export interface AxisSlice {
  readonly start: string
  readonly stop: string
}

export type AxisSelector = string | Iterable<string> | AxisSlice

export interface ModelOptions {
  readonly name?: string
  readonly theme?: ThemeInput
  readonly print?: SheetPrintSpecInput
}

export interface ModelSpec {
  readonly manifest: ProjectManifestInput
  readonly tables: readonly TableSpecInput[]
}

export interface SheetOptions {
  readonly tabColor?: string
  readonly showGridlines?: boolean
  readonly freezePanes?: FreezePanesInput
  readonly layout?: SheetLayoutMode
  readonly colWidth?: number
  readonly print?: SheetPrintOverrideInput | "none"
  readonly model?: Model
}

export interface TableOptions {
  readonly subtitle?: string | readonly string[]
  readonly currency?: CurrencyCodeInput
  readonly collapsible?: boolean
}

export interface ColumnOptions {
  readonly role?: AxisRole
  readonly header?: string
  readonly headers?: readonly string[]
  readonly group?: string
  readonly style?: SemanticStyle
  readonly highlight?: boolean
  readonly shade?: Shade
  readonly format?: FormatPreset
  readonly decimals?: number
  readonly currency?: CurrencyCodeInput
  readonly expr?: string
}

export interface RowOptions {
  readonly cells?: Readonly<Record<string, CellInputValue>>
  readonly expr?: string
  readonly style?: SemanticStyle
  readonly highlight?: boolean
  readonly shade?: Shade
  readonly format?: FormatPreset
  readonly decimals?: number
  readonly currency?: CurrencyCodeInput
}

export interface SectionHeaderOptions {
  readonly indent?: number
  readonly note?: string
}

export interface CellIsOptions {
  readonly tone: SemanticTone
  readonly mode?: ToneStyleMode
  readonly stopIfTrue?: boolean
}

export interface SequentialColorScaleOptions {
  readonly palette: "sequential"
  readonly direction?: ScaleDirection
  readonly min?: ScaleAnchorInput
  readonly max?: ScaleAnchorInput
}

export interface DivergingColorScaleOptions {
  readonly palette?: "diverging"
  readonly direction?: ScaleDirection
  readonly min?: ScaleAnchorInput
  readonly mid?: ScaleAnchorInput
  readonly max?: ScaleAnchorInput
}

export type ColorScaleOptions =
  | SequentialColorScaleOptions
  | DivergingColorScaleOptions

export interface AddConditionalFormatOptions {
  readonly rows: AxisSelector
  readonly cols?: AxisSelector
  readonly rule: ConditionalFormatRuleInput
}
