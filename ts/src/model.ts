/// <reference lib="esnext.disposable" preserve="true" />

import { TableAuditor } from "./audit.js"
import {
  EmissionError,
  F8Error,
  SpecificationError,
  toF8Error,
} from "./errors.js"
import { stringifyStrict } from "./json.js"
import {
  describeValueKind,
  parseFormattedOptions,
  validateOptionObject,
} from "./validation.js"
import type {
  CellError,
  CellInspection,
  CellNeighborInspection,
  CellOverrides,
  CellScalarValue,
  CellValueDict,
  ColumnInspection,
  CurrencyCode,
  DependencyNode,
  DependencyTraceOptions,
  DependencyTree,
  EmissionOptions,
  ExcelErrorCode,
  FormatDefaults,
  FormatPreset,
  FormattedOptions,
  ModelMarkdownDetail,
  ModelMarkdownOptions,
  ModelSummary,
  RowInspection,
  SemanticStyle,
  Shade,
  SheetCellInspection,
  SheetCellKind,
  SheetInspection,
  SheetRowInspection,
  SheetSummary,
  TableCellInfo,
  TableInspection,
  TableSummary,
} from "./types.js"

export interface WasmRecomputedModelBinding {
  free(): void
  recompute(overridesJson: string): WasmRecomputedModelBinding
  errors(): string
  value(target: string, row?: string, col?: string): unknown
  num(target: string, row?: string, col?: string): number
  formatted(target: string, row?: string, col?: string, unit?: string): string
}

export interface WasmCompiledModelBinding {
  free(): void
  emitWorkbook(optionsJson?: string): Uint8Array
  recompute(overridesJson: string): WasmRecomputedModelBinding
  summary(): string
  errors(): string
  toMarkdown(optionsJson?: string): string
  value(target: string, row?: string, col?: string): unknown
  num(target: string, row?: string, col?: string): number
  formatted(target: string, row?: string, col?: string, unit?: string): string
  inspectCell(target: string, row?: string, col?: string): string
  inspectTable(table: string): string
  inspectSheet(sheet: string): string
  precedentsOf(
    target: string,
    row?: string,
    col?: string,
    recursive?: boolean
  ): string
  dependentsOf(
    target: string,
    row?: string,
    col?: string,
    recursive?: boolean
  ): string
}

interface RawCoordinate {
  readonly table: string
  readonly row: string
  readonly col: string
}

interface RawCellError {
  readonly coordinate: RawCoordinate
  readonly sheet: string
  readonly physical_address: string
  readonly error: ExcelErrorCode
  readonly formula_expr: string | null
  readonly excel_formula: string | null
}

interface RawTableSummary {
  readonly id: string
  readonly title: string
  readonly row_count: number
  readonly col_count: number
  readonly cell_count: number
  readonly driver_count: number
  readonly formula_count: number
}

interface RawSheetSummary {
  readonly name: string
  readonly tables: readonly RawTableSummary[]
  readonly total_cells: number
}

interface RawModelSummary {
  readonly model_name: string
  readonly theme_name: string
  readonly sheets: readonly RawSheetSummary[]
  readonly total_sheets: number
  readonly total_tables: number
  readonly total_cells: number
  readonly total_drivers: number
  readonly total_formulas: number
}

interface RawCellNeighborInspection {
  readonly cell_id: RawCoordinate
  readonly sheet_address: string
  readonly value: CellValueDict | null
  readonly formatted_value: string | null
}

interface RawCellInspection {
  readonly coordinate: RawCoordinate
  readonly sheet: string
  readonly physical_address: string
  readonly evaluated_value: CellValueDict
  readonly formatted_value: string | null
  readonly format: FormatPreset | null
  readonly decimals: number | null
  readonly currency: CurrencyCode | null
  readonly is_highlight: boolean
  readonly shade: Shade | null
  readonly indent: number
  readonly is_formula: boolean
  readonly formula_expr: string | null
  readonly excel_formula: string | null
  readonly note: string | null
  readonly precedents: readonly RawCellNeighborInspection[]
  readonly dependents: readonly RawCellNeighborInspection[]
}

interface RawColumnInspection {
  readonly id: string | null
  readonly group: string | null
  readonly headers: readonly string[]
  readonly is_gutter: boolean
  readonly is_descriptor: boolean
  readonly style: SemanticStyle | null
  readonly shade: Shade | null
}

interface RawRowInspection {
  readonly id: string | null
  readonly section_title: string | null
  readonly is_section_header: boolean
  readonly is_gutter: boolean
  readonly indent: number
  readonly style: SemanticStyle | null
  readonly shade: Shade | null
}

interface RawTableCellInfo {
  readonly row: string
  readonly col: string
  readonly value: CellValueDict
  readonly formatted_value: string | null
  readonly is_formula: boolean
  readonly formula_expr: string | null
  readonly excel_formula: string | null
  readonly physical_a1: string
  readonly format: FormatPreset | null
  readonly decimals: number | null
  readonly currency: CurrencyCode | null
}

interface RawFormatDefaults {
  readonly currency_decimals: number
  readonly number_decimals: number
  readonly percentage_decimals: number
  readonly multiple_decimals: number
  readonly basis_points_decimals: number
}

interface RawTableInspection {
  readonly table_id: string
  readonly title: string
  readonly subtitles?: readonly string[]
  readonly sheet: string
  readonly format_defaults?: RawFormatDefaults
  readonly columns: readonly RawColumnInspection[]
  readonly rows: readonly RawRowInspection[]
  readonly cells: Readonly<Record<string, RawTableCellInfo>>
}

interface RawSheetCellInspection {
  readonly physical_col: number
  readonly physical_a1: string
  readonly table_id: string | null
  readonly row_id: string | null
  readonly col_id: string | null
  readonly kind: SheetCellKind
  readonly is_descriptor: boolean
  readonly value: CellValueDict
  readonly formatted_value: string | null
  readonly formula_expr: string | null
  readonly excel_formula: string | null
}

interface RawSheetRowInspection {
  readonly physical_row: number
  readonly excel_row: number
  readonly cells: readonly RawSheetCellInspection[]
}

interface RawSheetInspection {
  readonly sheet_id: string
  readonly title: string
  readonly tables: readonly string[]
  readonly min_col: number
  readonly max_col: number
  readonly min_row: number
  readonly max_row: number
  readonly col_widths: Readonly<Record<number, number>>
  readonly rows: readonly RawSheetRowInspection[]
}

interface RawDependencyNode {
  readonly cell_id: RawCoordinate
  readonly sheet_address: string
  readonly value: CellValueDict | null
  readonly formatted_value: string | null
  readonly excel_formula: string | null
  readonly is_pruned: boolean
  readonly children: readonly RawDependencyNode[]
}

interface RawDependencyTree {
  readonly root: RawCoordinate
  readonly direct_count: number
  readonly transitive_count: number
  readonly nodes: readonly RawDependencyNode[]
}

function mapTableSummary(raw: RawTableSummary): TableSummary {
  return {
    id: raw.id,
    title: raw.title,
    rowCount: raw.row_count,
    colCount: raw.col_count,
    cellCount: raw.cell_count,
    driverCount: raw.driver_count,
    formulaCount: raw.formula_count,
  }
}

function mapSheetSummary(raw: RawSheetSummary): SheetSummary {
  return {
    name: raw.name,
    tables: (raw.tables ?? []).map(mapTableSummary),
    totalCells: raw.total_cells,
  }
}

function mapModelSummary(raw: RawModelSummary): ModelSummary {
  return {
    modelName: raw.model_name,
    themeName: raw.theme_name,
    sheets: (raw.sheets ?? []).map(mapSheetSummary),
    totalSheets: raw.total_sheets,
    totalTables: raw.total_tables,
    totalCells: raw.total_cells,
    totalDrivers: raw.total_drivers,
    totalFormulas: raw.total_formulas,
  }
}

function mapCellError(raw: RawCellError): CellError {
  return {
    coordinate: {
      table: raw.coordinate.table,
      row: raw.coordinate.row,
      col: raw.coordinate.col,
    },
    sheet: raw.sheet,
    physicalAddress: raw.physical_address,
    error: raw.error,
    formulaExpr: raw.formula_expr ?? null,
    excelFormula: raw.excel_formula ?? null,
  }
}

function mapCellNeighborInspection(
  raw: RawCellNeighborInspection
): CellNeighborInspection {
  return {
    cellId: {
      table: raw.cell_id.table,
      row: raw.cell_id.row,
      col: raw.cell_id.col,
    },
    sheetAddress: raw.sheet_address,
    value: raw.value ?? null,
    formattedValue: raw.formatted_value ?? null,
  }
}

function mapCellInspection(raw: RawCellInspection): CellInspection {
  return {
    coordinate: {
      table: raw.coordinate.table,
      row: raw.coordinate.row,
      col: raw.coordinate.col,
    },
    sheet: raw.sheet,
    physicalAddress: raw.physical_address,
    evaluatedValue: raw.evaluated_value,
    formattedValue: raw.formatted_value ?? null,
    format: raw.format ?? null,
    decimals: raw.decimals ?? null,
    currency: raw.currency ?? null,
    isHighlight: Boolean(raw.is_highlight),
    shade: raw.shade ?? null,
    indent: raw.indent ?? 0,
    isFormula: Boolean(raw.is_formula),
    formulaExpr: raw.formula_expr ?? null,
    excelFormula: raw.excel_formula ?? null,
    note: raw.note ?? null,
    precedents: (raw.precedents ?? []).map(mapCellNeighborInspection),
    dependents: (raw.dependents ?? []).map(mapCellNeighborInspection),
  }
}

function mapColumnInspection(col: RawColumnInspection): ColumnInspection {
  return {
    id: col.id ?? null,
    group: col.group ?? null,
    headers: col.headers ?? [],
    isGutter: Boolean(col.is_gutter),
    isDescriptor: Boolean(col.is_descriptor),
    style: col.style ?? null,
    shade: col.shade ?? null,
  }
}

function mapRowInspection(row: RawRowInspection): RowInspection {
  return {
    id: row.id ?? null,
    sectionTitle: row.section_title ?? null,
    isSectionHeader: Boolean(row.is_section_header),
    isGutter: Boolean(row.is_gutter),
    indent: row.indent ?? 0,
    style: row.style ?? null,
    shade: row.shade ?? null,
  }
}

function mapTableCellInfo(cell: RawTableCellInfo): TableCellInfo {
  return {
    row: cell.row,
    col: cell.col,
    value: cell.value,
    formattedValue: cell.formatted_value ?? null,
    isFormula: Boolean(cell.is_formula),
    formulaExpr: cell.formula_expr ?? null,
    excelFormula: cell.excel_formula ?? null,
    physicalA1: cell.physical_a1,
    format: cell.format ?? null,
    decimals: cell.decimals ?? null,
    currency: cell.currency ?? null,
  }
}

function mapFormatDefaults(raw?: RawFormatDefaults): FormatDefaults {
  return {
    currencyDecimals: raw?.currency_decimals ?? 0,
    numberDecimals: raw?.number_decimals ?? 0,
    percentageDecimals: raw?.percentage_decimals ?? 1,
    multipleDecimals: raw?.multiple_decimals ?? 1,
    basisPointsDecimals: raw?.basis_points_decimals ?? 0,
  }
}

function mapTableInspection(raw: RawTableInspection): TableInspection {
  const cells: Record<string, TableCellInfo> = {}
  for (const [key, cell] of Object.entries(raw.cells ?? {})) {
    cells[key] = mapTableCellInfo(cell)
  }
  return {
    tableId: raw.table_id,
    title: raw.title,
    subtitles: raw.subtitles ?? [],
    sheet: raw.sheet,
    formatDefaults: mapFormatDefaults(raw.format_defaults),
    columns: (raw.columns ?? []).map(mapColumnInspection),
    rows: (raw.rows ?? []).map(mapRowInspection),
    cells,
  }
}

function mapSheetCellInspection(
  cell: RawSheetCellInspection
): SheetCellInspection {
  return {
    physicalCol: cell.physical_col,
    physicalA1: cell.physical_a1,
    tableId: cell.table_id ?? null,
    rowId: cell.row_id ?? null,
    colId: cell.col_id ?? null,
    kind: cell.kind,
    isDescriptor: Boolean(cell.is_descriptor),
    value: cell.value,
    formattedValue: cell.formatted_value ?? null,
    formulaExpr: cell.formula_expr ?? null,
    excelFormula: cell.excel_formula ?? null,
  }
}

function mapSheetRowInspection(row: RawSheetRowInspection): SheetRowInspection {
  return {
    physicalRow: row.physical_row,
    excelRow: row.excel_row,
    cells: (row.cells ?? []).map(mapSheetCellInspection),
  }
}

function mapSheetInspection(raw: RawSheetInspection): SheetInspection {
  return {
    sheetId: raw.sheet_id,
    title: raw.title,
    tables: raw.tables ?? [],
    minCol: raw.min_col,
    maxCol: raw.max_col,
    minRow: raw.min_row,
    maxRow: raw.max_row,
    colWidths: raw.col_widths ?? {},
    rows: (raw.rows ?? []).map(mapSheetRowInspection),
  }
}

function mapDependencyNode(node: RawDependencyNode): DependencyNode {
  return {
    cellId: {
      table: node.cell_id.table,
      row: node.cell_id.row,
      col: node.cell_id.col,
    },
    sheetAddress: node.sheet_address,
    value: node.value ?? null,
    formattedValue: node.formatted_value ?? null,
    excelFormula: node.excel_formula ?? null,
    isPruned: Boolean(node.is_pruned),
    children: (node.children ?? []).map(mapDependencyNode),
  }
}

function mapDependencyTree(raw: RawDependencyTree): DependencyTree {
  return {
    root: {
      table: raw.root.table,
      row: raw.root.row,
      col: raw.root.col,
    },
    directCount: raw.direct_count,
    transitiveCount: raw.transitive_count,
    nodes: (raw.nodes ?? []).map(mapDependencyNode),
  }
}

function serializeOverrides(overrides: unknown): string {
  if (
    typeof overrides !== "object" ||
    overrides === null ||
    Array.isArray(overrides)
  ) {
    const kind =
      overrides === null
        ? "null"
        : Array.isArray(overrides)
          ? "array"
          : typeof overrides
    const msg = `Invalid overrides container of type '${kind}': expected a plain object mapping cell coordinates to literals`
    throw new SpecificationError(msg, null, msg)
  }

  const proto: unknown = Object.getPrototypeOf(overrides)
  if (proto !== Object.prototype && proto !== null) {
    const msg =
      "Invalid overrides container: expected a plain object with Object.prototype or null prototype"
    throw new SpecificationError(msg, null, msg)
  }

  const toJsonDesc = Object.getOwnPropertyDescriptor(overrides, "toJSON")
  if (
    toJsonDesc !== undefined &&
    (typeof toJsonDesc.value === "function" ||
      (typeof toJsonDesc.get === "function" &&
        typeof toJsonDesc.get.call(overrides) === "function"))
  ) {
    const msg =
      "Invalid overrides container: objects with a toJSON method are not allowed"
    throw new SpecificationError(msg, null, msg)
  }

  const enumerableSymbols = Object.getOwnPropertySymbols(overrides).filter(
    (sym) => Object.prototype.propertyIsEnumerable.call(overrides, sym)
  )
  if (enumerableSymbols.length > 0) {
    const msg =
      "Invalid override key of type 'symbol': expected string coordinate keys"
    throw new SpecificationError(msg, null, msg)
  }

  const parts: string[] = []
  for (const [key, val] of Object.entries(overrides)) {
    const keyJson = JSON.stringify(key)
    if (val === null || typeof val === "string" || typeof val === "boolean") {
      parts.push(`${keyJson}:{"value":${JSON.stringify(val)}}`)
      continue
    }
    if (typeof val === "number") {
      if (Number.isFinite(val)) {
        parts.push(`${keyJson}:{"value":${JSON.stringify(val)}}`)
        continue
      }
      const msg = `Numeric override value '${String(val)}' for '${key}' must be finite`
      parts.push(`${keyJson}:{"invalid":${JSON.stringify(msg)}}`)
      continue
    }
    const kind = describeValueKind(val)
    const msg = `Invalid override value for '${key}' of type '${kind}': expected finite number, string, boolean, or null`
    parts.push(`${keyJson}:{"invalid":${JSON.stringify(msg)}}`)
  }

  return `{${parts.join(",")}}`
}

const ALLOWED_EMISSION_OPTION_KEYS: ReadonlySet<string> = new Set([
  "valuesOnly",
  "omitFormulaCache",
  "title",
  "author",
])

const ALLOWED_MODEL_MARKDOWN_OPTION_KEYS: ReadonlySet<string> = new Set([
  "detail",
  "sheets",
  "tables",
  "showIds",
])

const ALLOWED_MODEL_MARKDOWN_OPTION_KEYS_WITHOUT_DETAIL: ReadonlySet<string> =
  new Set(["sheets", "tables", "showIds"])

const ALLOWED_DEPENDENCY_TRACE_OPTION_KEYS: ReadonlySet<string> = new Set([
  "recursive",
])

function resolveFormattedArgs(
  arg2: unknown,
  arg3: unknown,
  arg4: unknown
): {
  readonly row: string | undefined
  readonly col: string | undefined
  readonly unit: string
} {
  if (typeof arg2 === "string") {
    if (arg3 !== undefined && typeof arg3 !== "string") {
      const msg = `Invalid formatted column argument of type '${describeValueKind(arg3)}': expected a string`
      throw new SpecificationError(msg, null, msg)
    }
    return {
      row: arg2,
      col: arg3,
      unit: parseFormattedOptions(arg4),
    }
  }
  if (arg3 !== undefined || arg4 !== undefined) {
    const msg = "Unexpected extra arguments to formatted(coordinate, options)"
    throw new SpecificationError(msg, null, msg)
  }
  return {
    row: undefined,
    col: undefined,
    unit: parseFormattedOptions(arg2),
  }
}

function resolveDependencyTraceArgs(
  arg2: unknown,
  arg3: unknown,
  arg4: unknown,
  methodName: "precedentsOf" | "dependentsOf"
): {
  readonly row: string | undefined
  readonly col: string | undefined
  readonly recursive: boolean
} {
  let row: string | undefined
  let col: string | undefined
  let options: unknown

  if (typeof arg2 === "string") {
    row = arg2
    if (arg3 !== undefined && typeof arg3 !== "string") {
      const msg = `Invalid ${methodName} column argument of type '${describeValueKind(arg3)}': expected a string`
      throw new SpecificationError(msg, null, msg)
    }
    col = arg3
    options = arg4
  } else {
    if (arg3 !== undefined || arg4 !== undefined) {
      const msg = `Unexpected extra arguments to ${methodName}(coordinate, options)`
      throw new SpecificationError(msg, null, msg)
    }
    options = arg2
  }

  const validated = validateOptionObject(
    options,
    `${methodName} options`,
    ALLOWED_DEPENDENCY_TRACE_OPTION_KEYS
  )
  if (validated === undefined) {
    return { row, col, recursive: false }
  }
  const recursive = validated.recursive
  if (recursive !== undefined && typeof recursive !== "boolean") {
    const msg = `Invalid ${methodName} option 'recursive' of type '${describeValueKind(recursive)}': expected a boolean`
    throw new SpecificationError(msg, null, msg)
  }
  return { row, col, recursive: recursive ?? false }
}

export interface ModelView {
  recompute(overrides: CellOverrides): RecomputedModel
  errors(): CellError[]
  value(coordinate: string): CellScalarValue
  value(table: string, row: string, col: string): CellScalarValue
  num(coordinate: string): number
  num(table: string, row: string, col: string): number
  formatted(coordinate: string, options?: FormattedOptions): string
  formatted(
    table: string,
    row: string,
    col: string,
    options?: FormattedOptions
  ): string
}

export class RecomputedModel implements ModelView, Disposable {
  readonly #wasm: WasmRecomputedModelBinding
  #disposed = false
  declare [Symbol.dispose]: () => void

  constructor(wasm: WasmRecomputedModelBinding) {
    this.#wasm = wasm
  }

  dispose(): void {
    if (this.#disposed) {
      return
    }
    this.#disposed = true
    this.#wasm.free()
  }

  #ensureNotDisposed(): void {
    if (this.#disposed) {
      throw new F8Error("RecomputedModel has already been disposed")
    }
  }

  recompute(overrides: CellOverrides): RecomputedModel {
    this.#ensureNotDisposed()
    try {
      const overridesJson = serializeOverrides(overrides)
      return new RecomputedModel(this.#wasm.recompute(overridesJson))
    } catch (err) {
      throw toF8Error(err)
    }
  }

  errors(): CellError[] {
    this.#ensureNotDisposed()
    try {
      const raw = JSON.parse(this.#wasm.errors()) as readonly RawCellError[]
      return (raw ?? []).map(mapCellError)
    } catch (err) {
      throw toF8Error(err)
    }
  }

  value(coordinate: string): CellScalarValue
  value(table: string, row: string, col: string): CellScalarValue
  value(target: string, row?: string, col?: string): CellScalarValue {
    this.#ensureNotDisposed()
    try {
      const val = this.#wasm.value(target, row, col)
      return val as CellScalarValue
    } catch (err) {
      throw toF8Error(err)
    }
  }

  num(coordinate: string): number
  num(table: string, row: string, col: string): number
  num(target: string, row?: string, col?: string): number {
    this.#ensureNotDisposed()
    try {
      return this.#wasm.num(target, row, col)
    } catch (err) {
      throw toF8Error(err)
    }
  }

  formatted(coordinate: string, options?: FormattedOptions): string
  formatted(
    table: string,
    row: string,
    col: string,
    options?: FormattedOptions
  ): string
  formatted(
    target: string,
    arg2?: string | FormattedOptions,
    arg3?: string,
    arg4?: FormattedOptions
  ): string {
    this.#ensureNotDisposed()
    try {
      const { row, col, unit } = resolveFormattedArgs(arg2, arg3, arg4)
      return this.#wasm.formatted(target, row, col, unit)
    } catch (err) {
      throw toF8Error(err)
    }
  }
}

export class CompiledModel implements ModelView, Disposable {
  readonly #wasm: WasmCompiledModelBinding
  #disposed = false
  declare [Symbol.dispose]: () => void

  constructor(wasm: WasmCompiledModelBinding) {
    this.#wasm = wasm
  }

  dispose(): void {
    if (this.#disposed) {
      return
    }
    this.#disposed = true
    this.#wasm.free()
  }

  #ensureNotDisposed(): void {
    if (this.#disposed) {
      throw new F8Error("CompiledModel has already been disposed")
    }
  }

  emitWorkbook(options?: EmissionOptions): Uint8Array {
    this.#ensureNotDisposed()
    try {
      const validated = validateOptionObject(
        options,
        "emitWorkbook options",
        ALLOWED_EMISSION_OPTION_KEYS
      )
      let rawOptions: string | undefined
      if (validated !== undefined) {
        const payload: Record<string, unknown> = {}
        if (validated.valuesOnly !== undefined) {
          payload.values_only = validated.valuesOnly
        }
        if (validated.omitFormulaCache !== undefined) {
          payload.omit_formula_cache = validated.omitFormulaCache
        }
        if (validated.title !== undefined) {
          payload.title = validated.title
        }
        if (validated.author !== undefined) {
          payload.author = validated.author
        }
        rawOptions = stringifyStrict(payload)
      }
      return this.#wasm.emitWorkbook(rawOptions)
    } catch (err) {
      throw toF8Error(err)
    }
  }

  save(path: string, options?: EmissionOptions): void {
    try {
      const bytes = this.emitWorkbook(options)
      const fs =
        typeof process !== "undefined" &&
        typeof process.getBuiltinModule === "function"
          ? process.getBuiltinModule("node:fs")
          : undefined
      const pathMod =
        typeof process !== "undefined" &&
        typeof process.getBuiltinModule === "function"
          ? process.getBuiltinModule("node:path")
          : undefined
      if (!fs || !pathMod) {
        throw new Error("save() requires filesystem support (node:fs)")
      }
      const parent = pathMod.dirname(path)
      if (parent && !fs.existsSync(parent)) {
        fs.mkdirSync(parent, { recursive: true })
      }
      fs.writeFileSync(path, bytes)
    } catch (err) {
      if (err instanceof F8Error) {
        throw err
      }
      const msg = err instanceof Error ? err.message : String(err)
      throw new EmissionError(`Failed to save workbook to '${path}': ${msg}`, {
        cause: err,
      })
    }
  }

  recompute(overrides: CellOverrides): RecomputedModel {
    this.#ensureNotDisposed()
    try {
      const overridesJson = serializeOverrides(overrides)
      return new RecomputedModel(this.#wasm.recompute(overridesJson))
    } catch (err) {
      throw toF8Error(err)
    }
  }

  summary(): ModelSummary {
    this.#ensureNotDisposed()
    try {
      const raw = JSON.parse(this.#wasm.summary()) as RawModelSummary
      return mapModelSummary(raw)
    } catch (err) {
      throw toF8Error(err)
    }
  }

  errors(): CellError[] {
    this.#ensureNotDisposed()
    try {
      const raw = JSON.parse(this.#wasm.errors()) as readonly RawCellError[]
      return (raw ?? []).map(mapCellError)
    } catch (err) {
      throw toF8Error(err)
    }
  }

  toMarkdown(options?: ModelMarkdownOptions): string
  toMarkdown(
    detail: ModelMarkdownDetail,
    options?: Omit<ModelMarkdownOptions, "detail">
  ): string
  toMarkdown(
    arg1?: ModelMarkdownDetail | ModelMarkdownOptions,
    arg2?: Omit<ModelMarkdownOptions, "detail">
  ): string {
    this.#ensureNotDisposed()

    let detail: unknown
    let opts: Readonly<Record<string, unknown>> | undefined

    if (typeof arg1 === "string") {
      detail = arg1
      opts = validateOptionObject(
        arg2,
        "toMarkdown(detail, options)",
        ALLOWED_MODEL_MARKDOWN_OPTION_KEYS_WITHOUT_DETAIL
      )
    } else {
      if (arg2 !== undefined) {
        const msg =
          "Unexpected second argument to toMarkdown(): pass options as a single object or pass a detail mode string first"
        throw new SpecificationError(msg, null, msg)
      }
      opts = validateOptionObject(
        arg1,
        "toMarkdown options",
        ALLOWED_MODEL_MARKDOWN_OPTION_KEYS
      )
      detail = opts?.detail === undefined ? "values" : opts.detail
    }

    if (detail !== "values" && detail !== "index" && detail !== "layout") {
      throw new Error(
        `Invalid detail mode '${String(detail)}'. Expected one of 'values', 'index', 'layout'.`
      )
    }

    try {
      const rawOptions: Record<string, unknown> = { detail }
      if (opts?.showIds !== undefined) {
        rawOptions.show_ids = opts.showIds
      }
      if (opts?.sheets !== undefined) {
        if (!Array.isArray(opts.sheets)) {
          const msg = `Invalid toMarkdown option 'sheets' of type '${describeValueKind(opts.sheets)}': expected an array of sheet names`
          throw new SpecificationError(msg, null, msg)
        }
        rawOptions.sheets = [...opts.sheets]
      }
      if (opts?.tables !== undefined) {
        if (!Array.isArray(opts.tables)) {
          const msg = `Invalid toMarkdown option 'tables' of type '${describeValueKind(opts.tables)}': expected an array of table IDs`
          throw new SpecificationError(msg, null, msg)
        }
        rawOptions.tables = [...opts.tables]
      }
      return this.#wasm.toMarkdown(stringifyStrict(rawOptions))
    } catch (err) {
      throw toF8Error(err)
    }
  }

  value(coordinate: string): CellScalarValue
  value(table: string, row: string, col: string): CellScalarValue
  value(target: string, row?: string, col?: string): CellScalarValue {
    this.#ensureNotDisposed()
    try {
      const val = this.#wasm.value(target, row, col)
      return val as CellScalarValue
    } catch (err) {
      throw toF8Error(err)
    }
  }

  num(coordinate: string): number
  num(table: string, row: string, col: string): number
  num(target: string, row?: string, col?: string): number {
    this.#ensureNotDisposed()
    try {
      return this.#wasm.num(target, row, col)
    } catch (err) {
      throw toF8Error(err)
    }
  }

  formatted(coordinate: string, options?: FormattedOptions): string
  formatted(
    table: string,
    row: string,
    col: string,
    options?: FormattedOptions
  ): string
  formatted(
    target: string,
    arg2?: string | FormattedOptions,
    arg3?: string,
    arg4?: FormattedOptions
  ): string {
    this.#ensureNotDisposed()
    try {
      const { row, col, unit } = resolveFormattedArgs(arg2, arg3, arg4)
      return this.#wasm.formatted(target, row, col, unit)
    } catch (err) {
      throw toF8Error(err)
    }
  }

  inspectCell(coordinate: string): CellInspection
  inspectCell(table: string, row: string, col: string): CellInspection
  inspectCell(target: string, row?: string, col?: string): CellInspection {
    this.#ensureNotDisposed()
    try {
      const raw = JSON.parse(
        this.#wasm.inspectCell(target, row, col)
      ) as RawCellInspection
      return mapCellInspection(raw)
    } catch (err) {
      throw toF8Error(err)
    }
  }

  inspectTable(table: string): TableInspection {
    this.#ensureNotDisposed()
    try {
      const raw = JSON.parse(
        this.#wasm.inspectTable(table)
      ) as RawTableInspection
      return mapTableInspection(raw)
    } catch (err) {
      throw toF8Error(err)
    }
  }

  table(table: string): TableAuditor {
    return new TableAuditor(this.inspectTable(table))
  }

  inspectSheet(sheet: string): SheetInspection {
    this.#ensureNotDisposed()
    try {
      const raw = JSON.parse(
        this.#wasm.inspectSheet(sheet)
      ) as RawSheetInspection
      return mapSheetInspection(raw)
    } catch (err) {
      throw toF8Error(err)
    }
  }

  precedentsOf(
    coordinate: string,
    options?: DependencyTraceOptions
  ): DependencyTree
  precedentsOf(
    table: string,
    row: string,
    col: string,
    options?: DependencyTraceOptions
  ): DependencyTree
  precedentsOf(
    target: string,
    arg2?: string | DependencyTraceOptions,
    arg3?: string,
    arg4?: DependencyTraceOptions
  ): DependencyTree {
    this.#ensureNotDisposed()
    try {
      const { row, col, recursive } = resolveDependencyTraceArgs(
        arg2,
        arg3,
        arg4,
        "precedentsOf"
      )
      const raw = JSON.parse(
        this.#wasm.precedentsOf(target, row, col, recursive)
      ) as RawDependencyTree
      return mapDependencyTree(raw)
    } catch (err) {
      throw toF8Error(err)
    }
  }

  dependentsOf(
    coordinate: string,
    options?: DependencyTraceOptions
  ): DependencyTree
  dependentsOf(
    table: string,
    row: string,
    col: string,
    options?: DependencyTraceOptions
  ): DependencyTree
  dependentsOf(
    target: string,
    arg2?: string | DependencyTraceOptions,
    arg3?: string,
    arg4?: DependencyTraceOptions
  ): DependencyTree {
    this.#ensureNotDisposed()
    try {
      const { row, col, recursive } = resolveDependencyTraceArgs(
        arg2,
        arg3,
        arg4,
        "dependentsOf"
      )
      const raw = JSON.parse(
        this.#wasm.dependentsOf(target, row, col, recursive)
      ) as RawDependencyTree
      return mapDependencyTree(raw)
    } catch (err) {
      throw toF8Error(err)
    }
  }
}

function attachSymbolDispose<T extends { dispose(): void }>(proto: T): void {
  if (typeof Symbol.dispose === "symbol") {
    Object.defineProperty(proto, Symbol.dispose, {
      value(this: T): void {
        this.dispose()
      },
      writable: true,
      enumerable: false,
      configurable: true,
    })
  }
}

attachSymbolDispose(RecomputedModel.prototype)
attachSymbolDispose(CompiledModel.prototype)
