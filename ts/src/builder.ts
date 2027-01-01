import { validateConditionalFormatRule } from "./cf.js"
import { compile as coreCompile } from "./compile.js"
import type { CompiledModel } from "./model.js"
import type {
  AddConditionalFormatOptions,
  AxisRole,
  AxisSelector,
  BandInputItem,
  BandSpecInput,
  CellInput,
  CellInputValue,
  CellOptions,
  CellValueLiteral,
  ColumnOptions,
  ColumnSpecInput,
  ConditionalFormatSpecInput,
  CurrencyCode,
  CurrencyCodeInput,
  DataColumnSpecInput,
  DataRowSpecInput,
  DetailedCellInput,
  FormatPreset,
  FreezePanesInput,
  HeaderFooterInput,
  LaneSpecInput,
  ModelOptions,
  ModelSpec,
  PageOrientation,
  PaperSize,
  PrintFitMode,
  ProjectManifestInput,
  RowOptions,
  RowSpecInput,
  SectionHeaderOptions,
  SectionHeaderRowSpecInput,
  SemanticStyle,
  Shade,
  SheetLayoutMode,
  SheetLayoutSpecInput,
  SheetOptions,
  SheetPrintSpecInput,
  SheetSpecInput,
  TableOptions,
  TableSpecInput,
  ThemeInput,
} from "./types.js"
import {
  defineDataProperty,
  describeValueKind,
  findUnknownObjectKey,
  isPlainObject,
} from "./validation.js"

const ALLOWED_CELL_KEYS: ReadonlySet<string> = new Set([
  "value",
  "expr",
  "style",
  "highlight",
  "shade",
  "format",
  "decimals",
  "currency",
  "indent",
  "note",
])

const ALLOWED_TABLE_OPTION_KEYS: ReadonlySet<string> = new Set([
  "subtitle",
  "currency",
  "collapsible",
])

const ALLOWED_COLUMN_OPTION_KEYS: ReadonlySet<string> = new Set([
  "role",
  "header",
  "headers",
  "group",
  "style",
  "highlight",
  "shade",
  "format",
  "decimals",
  "currency",
  "expr",
])

const ALLOWED_ROW_OPTION_KEYS: ReadonlySet<string> = new Set([
  "cells",
  "expr",
  "style",
  "highlight",
  "shade",
  "format",
  "decimals",
  "currency",
])

const ALLOWED_SECTION_HEADER_OPTION_KEYS: ReadonlySet<string> = new Set([
  "indent",
  "note",
])

const ALLOWED_CONDITIONAL_FORMAT_OPTION_KEYS: ReadonlySet<string> = new Set([
  "rows",
  "cols",
  "rule",
])

const ALLOWED_AXIS_SLICE_KEYS: ReadonlySet<string> = new Set(["start", "stop"])

const ALLOWED_FREEZE_PANES_KEYS: ReadonlySet<string> = new Set(["row", "col"])

const ALLOWED_SHEET_OPTION_KEYS: ReadonlySet<string> = new Set([
  "tabColor",
  "showGridlines",
  "freezePanes",
  "layout",
  "colWidth",
  "print",
  "model",
])

const ALLOWED_ADD_SHEET_OPTION_KEYS: ReadonlySet<string> = new Set([
  "tabColor",
  "showGridlines",
  "freezePanes",
  "layout",
  "colWidth",
  "print",
])

const ALLOWED_MODEL_OPTION_KEYS: ReadonlySet<string> = new Set([
  "name",
  "theme",
  "print",
])

const ALLOWED_BAND_KEYS: ReadonlySet<string> = new Set([
  "lanes",
  "gap",
  "laneGap",
  "pageBreakBefore",
])

const ALLOWED_LANE_KEYS: ReadonlySet<string> = new Set(["tables", "tableGap"])

function assertPlainObjectKeys(
  value: unknown,
  label: string,
  allowedKeys: ReadonlySet<string>
): Readonly<Record<string, unknown>> {
  if (!isPlainObject(value)) {
    throw new Error(
      `${label} must be a plain object, got ${formatInvalidValue(value)}`
    )
  }
  const unknownKey = findUnknownObjectKey(value, allowedKeys)
  if (unknownKey !== null) {
    throw new Error(`Unknown ${label} key '${unknownKey}'`)
  }
  return value
}

function validateOptionalBuilderOptions(
  value: unknown,
  label: string,
  allowedKeys: ReadonlySet<string>
): void {
  if (value !== undefined) {
    assertPlainObjectKeys(value, label, allowedKeys)
  }
}

function normalizeCurrency(currency: unknown): CurrencyCode {
  if (typeof currency === "string") {
    return currency.toLowerCase() as CurrencyCode
  }
  return currency as CurrencyCode
}

function normalizeBuilderCellObject(cell: CellOptions): DetailedCellInput {
  assertPlainObjectKeys(cell, "Cell options", ALLOWED_CELL_KEYS)
  const normCell: Record<string, unknown> = {}
  for (const [key, val] of Object.entries(cell)) {
    if (val === undefined) {
      continue
    }
    if (key === "currency" && typeof val === "string") {
      normCell[key] = val.toLowerCase()
    } else {
      normCell[key] = val
    }
  }
  return normCell as DetailedCellInput
}

function isCellValueLiteral(value: unknown): value is CellValueLiteral {
  return (
    value === null ||
    typeof value === "number" ||
    typeof value === "string" ||
    typeof value === "boolean"
  )
}

export class Cell {
  readonly value: CellValueLiteral | undefined
  readonly expr: string | null
  readonly style: SemanticStyle | null
  readonly highlight: boolean | null
  readonly shade: Shade | null
  readonly format: FormatPreset | null
  readonly decimals: number | null
  readonly currency: CurrencyCodeInput | null
  readonly indent: number | null
  readonly note: string | null

  constructor(options: CellOptions) {
    assertPlainObjectKeys(options, "Cell options", ALLOWED_CELL_KEYS)
    const hasValue = options.value !== undefined
    const hasExpr = options.expr !== undefined
    if (hasValue && hasExpr) {
      throw new Error("Cell cannot specify both 'value' and 'expr'")
    }
    if (!hasValue && !hasExpr) {
      throw new Error("Cell must specify either 'value' or 'expr'")
    }
    if (hasValue && !isCellValueLiteral(options.value)) {
      throw new Error(
        `Cell 'value' must be a number, string, boolean, or null, got ${describeValueKind(options.value)}`
      )
    }

    this.value = options.value
    this.expr = options.expr ?? null
    this.style = options.style ?? null
    this.highlight = options.highlight ?? null
    this.shade = options.shade ?? null
    this.format = options.format ?? null
    this.decimals = options.decimals ?? null
    this.currency = options.currency ?? null
    this.indent = options.indent ?? null
    this.note = options.note ?? null
  }
}

function serializeCellInput(cell: CellInputValue): CellInput {
  if (cell instanceof Cell) {
    const hasMeta =
      cell.style !== null ||
      cell.highlight !== null ||
      cell.shade !== null ||
      cell.format !== null ||
      cell.decimals !== null ||
      cell.currency !== null ||
      cell.indent !== null ||
      cell.note !== null
    if (cell.expr !== null || hasMeta) {
      return {
        ...(cell.value !== undefined ? { value: cell.value } : {}),
        ...(cell.expr !== null ? { expr: cell.expr } : {}),
        ...(cell.style !== null ? { style: cell.style } : {}),
        ...(cell.highlight !== null ? { highlight: cell.highlight } : {}),
        ...(cell.shade !== null ? { shade: cell.shade } : {}),
        ...(cell.format !== null ? { format: cell.format } : {}),
        ...(cell.decimals !== null ? { decimals: cell.decimals } : {}),
        ...(cell.currency !== null
          ? { currency: normalizeCurrency(cell.currency) }
          : {}),
        ...(cell.indent !== null ? { indent: cell.indent } : {}),
        ...(cell.note !== null ? { note: cell.note } : {}),
      }
    }
    return cell.value ?? null
  }

  if (isCellValueLiteral(cell)) {
    return cell
  }

  if (isPlainObject(cell)) {
    return normalizeBuilderCellObject(cell)
  }

  return cell as unknown as CellInput
}

interface DataColumnItem {
  readonly kind: "data"
  readonly id: string
  readonly role: AxisRole
  readonly group: string | null
  readonly headers: readonly string[]
  readonly style: SemanticStyle | null
  readonly highlight: boolean | null
  readonly shade: Shade | null
  readonly format: FormatPreset | null
  readonly decimals: number | null
  readonly currency: CurrencyCodeInput | null
  readonly expr: string | null
}

interface GutterColumnItem {
  readonly kind: "gutter"
}

type ColumnItem = DataColumnItem | GutterColumnItem

interface DataRowItem {
  readonly kind: "data"
  readonly id: string
  readonly cells: Map<string, CellInputValue>
  readonly expr: string | null
  readonly style: SemanticStyle | null
  readonly highlight: boolean | null
  readonly shade: Shade | null
  readonly format: FormatPreset | null
  readonly decimals: number | null
  readonly currency: CurrencyCodeInput | null
}

interface SectionHeaderRowItem {
  readonly kind: "section_header"
  readonly title: string
  readonly indent: number | null
  readonly note: string | null
}

interface GutterRowItem {
  readonly kind: "gutter"
}

type RowItem = DataRowItem | SectionHeaderRowItem | GutterRowItem

function isAxisSlice(
  selector: unknown
): selector is Readonly<Record<string, unknown>> {
  return isPlainObject(selector) && !(Symbol.iterator in selector)
}

interface ExtractedCellFields {
  readonly value: CellValueLiteral | undefined
  readonly expr: string | undefined
  readonly style: SemanticStyle | undefined
  readonly highlight: boolean | undefined
  readonly shade: Shade | undefined
  readonly format: FormatPreset | undefined
  readonly decimals: number | undefined
  readonly currency: CurrencyCodeInput | undefined
  readonly indent: number | undefined
  readonly note: string | undefined
}

function extractCellFields(
  cell: unknown,
  context: string
): ExtractedCellFields {
  if (cell instanceof Cell) {
    return {
      value: cell.value,
      expr: cell.expr ?? undefined,
      style: cell.style ?? undefined,
      highlight: cell.highlight ?? undefined,
      shade: cell.shade ?? undefined,
      format: cell.format ?? undefined,
      decimals: cell.decimals ?? undefined,
      currency: cell.currency ?? undefined,
      indent: cell.indent ?? undefined,
      note: cell.note ?? undefined,
    }
  }
  if (isPlainObject(cell)) {
    assertPlainObjectKeys(cell, "Cell options", ALLOWED_CELL_KEYS)
    const cellObj = cell as CellOptions
    return {
      value: cellObj.value,
      expr: cellObj.expr,
      style: cellObj.style,
      highlight: cellObj.highlight,
      shade: cellObj.shade,
      format: cellObj.format,
      decimals: cellObj.decimals,
      currency: cellObj.currency,
      indent: cellObj.indent,
      note: cellObj.note,
    }
  }
  if (isCellValueLiteral(cell)) {
    return {
      value: cell,
      expr: undefined,
      style: undefined,
      highlight: undefined,
      shade: undefined,
      format: undefined,
      decimals: undefined,
      currency: undefined,
      indent: undefined,
      note: undefined,
    }
  }
  throw new Error(
    `${context} must be a scalar literal, Cell, or plain options object, got ${describeValueKind(cell)}`
  )
}

export class Table {
  readonly id: string
  readonly title: string
  readonly subtitles: readonly string[]
  readonly currency: CurrencyCodeInput | null
  readonly collapsible: boolean

  readonly #columns: ColumnItem[] = []
  readonly #colIds: Set<string> = new Set()
  readonly #colRoles: Map<string, AxisRole> = new Map()
  readonly #rows: RowItem[] = []
  readonly #dataRows: Map<string, DataRowItem> = new Map()
  readonly #conditionalFormats: ConditionalFormatSpecInput[] = []

  constructor(id: string, title: string, options?: TableOptions) {
    validateOptionalBuilderOptions(
      options,
      "Table options",
      ALLOWED_TABLE_OPTION_KEYS
    )
    this.id = id
    this.title = title
    if (options?.subtitle === undefined) {
      this.subtitles = []
    } else if (typeof options.subtitle === "string") {
      this.subtitles = [options.subtitle]
    } else {
      this.subtitles = [...options.subtitle]
    }
    this.currency = options?.currency ?? null
    this.collapsible = options?.collapsible ?? false
  }

  addColumn(id: string, options?: ColumnOptions): this {
    validateOptionalBuilderOptions(
      options,
      "Column options",
      ALLOWED_COLUMN_OPTION_KEYS
    )
    if (options?.header !== undefined && options?.headers !== undefined) {
      throw new Error("Cannot specify both 'header' and 'headers'")
    }
    if (options?.group !== undefined && options.group.trim().length === 0) {
      throw new Error("Column 'group' cannot be empty")
    }
    if (this.#colIds.has(id)) {
      throw new Error(`Column '${id}' already exists in table '${this.id}'`)
    }

    let normHeaders: readonly string[]
    if (options?.header !== undefined) {
      normHeaders = [options.header]
    } else if (options?.headers !== undefined) {
      normHeaders = [...options.headers]
    } else {
      normHeaders = []
    }

    const col: DataColumnItem = {
      kind: "data",
      id,
      role: options?.role ?? "measure",
      group: options?.group ?? null,
      headers: normHeaders,
      style: options?.style ?? null,
      highlight: options?.highlight ?? null,
      shade: options?.shade ?? null,
      format: options?.format ?? null,
      decimals: options?.decimals ?? null,
      currency: options?.currency ?? null,
      expr: options?.expr ?? null,
    }
    this.#columns.push(col)
    this.#colIds.add(id)
    this.#colRoles.set(id, col.role)
    return this
  }

  addColumnGutter(): this {
    this.#columns.push({ kind: "gutter" })
    return this
  }

  addRow(id: string, options?: RowOptions): this {
    validateOptionalBuilderOptions(
      options,
      "Row options",
      ALLOWED_ROW_OPTION_KEYS
    )
    if (options?.cells !== undefined && !isPlainObject(options.cells)) {
      throw new Error(
        `Row 'cells' must be a plain object, got ${formatInvalidValue(options.cells)}`
      )
    }
    if (this.#dataRows.has(id)) {
      throw new Error(`Row '${id}' already exists in table '${this.id}'`)
    }

    const storedCells = new Map<string, CellInputValue>()
    if (options?.cells !== undefined) {
      for (const [colId, cellVal] of Object.entries(options.cells)) {
        if (cellVal === undefined) {
          throw new Error(
            `Cell value for row '${id}', col '${colId}' cannot be undefined; use null for an explicit empty cell`
          )
        }
        if (isPlainObject(cellVal)) {
          assertPlainObjectKeys(cellVal, "Cell options", ALLOWED_CELL_KEYS)
          storedCells.set(colId, { ...cellVal } as CellOptions)
        } else {
          storedCells.set(colId, cellVal)
        }
      }
    }
    const row: DataRowItem = {
      kind: "data",
      id,
      cells: storedCells,
      expr: options?.expr ?? null,
      style: options?.style ?? null,
      highlight: options?.highlight ?? null,
      shade: options?.shade ?? null,
      format: options?.format ?? null,
      decimals: options?.decimals ?? null,
      currency: options?.currency ?? null,
    }
    this.#rows.push(row)
    this.#dataRows.set(id, row)
    return this
  }

  addRowGutter(): this {
    this.#rows.push({ kind: "gutter" })
    return this
  }

  addSectionHeader(title: string, options?: SectionHeaderOptions): this {
    validateOptionalBuilderOptions(
      options,
      "SectionHeader options",
      ALLOWED_SECTION_HEADER_OPTION_KEYS
    )
    this.#rows.push({
      kind: "section_header",
      title,
      indent: options?.indent ?? null,
      note: options?.note ?? null,
    })
    return this
  }

  #resolveRowSelector(selector: AxisSelector): string[] {
    if (typeof selector === "string") {
      if (!this.#dataRows.has(selector)) {
        throw new Error(
          `Row '${selector}' does not exist in table '${this.id}'`
        )
      }
      return [selector]
    }

    if (isAxisSlice(selector)) {
      const unknownKey = findUnknownObjectKey(selector, ALLOWED_AXIS_SLICE_KEYS)
      if (unknownKey !== null) {
        throw new Error(
          `Unknown row slice selector key '${unknownKey}'; expected only 'start' and 'stop'`
        )
      }
      if (
        typeof selector.start !== "string" ||
        typeof selector.stop !== "string"
      ) {
        throw new Error(
          "Row slice selector requires string 'start' and 'stop' bounds"
        )
      }
      if (!this.#dataRows.has(selector.start)) {
        throw new Error(
          `Row '${selector.start}' does not exist in table '${this.id}'`
        )
      }
      if (!this.#dataRows.has(selector.stop)) {
        throw new Error(
          `Row '${selector.stop}' does not exist in table '${this.id}'`
        )
      }
      const dataRowIds = this.#rows
        .filter((r): r is DataRowItem => r.kind === "data")
        .map((r) => r.id)
      const startIdx = dataRowIds.indexOf(selector.start)
      const stopIdx = dataRowIds.indexOf(selector.stop)
      if (startIdx > stopIdx) {
        throw new Error(
          `Inverted row slice '${selector.start}'..'${selector.stop}' in table '${this.id}'`
        )
      }
      return dataRowIds.slice(startIdx, stopIdx + 1)
    }

    if (
      typeof selector !== "object" ||
      selector === null ||
      !(Symbol.iterator in selector)
    ) {
      throw new Error(
        "Row selector must be a string, an iterable of strings, or a { start, stop } slice object"
      )
    }

    const rowIds = Array.from(selector)
    if (rowIds.length === 0) {
      throw new Error("Row selector iterable cannot be empty")
    }
    for (const rowId of rowIds) {
      if (!this.#dataRows.has(rowId)) {
        throw new Error(`Row '${rowId}' does not exist in table '${this.id}'`)
      }
    }
    return rowIds
  }

  #resolveColSelector(selector: AxisSelector): string[] {
    if (typeof selector === "string") {
      if (!this.#colIds.has(selector)) {
        throw new Error(
          `Column '${selector}' does not exist in table '${this.id}'`
        )
      }
      return [selector]
    }

    if (isAxisSlice(selector)) {
      const unknownKey = findUnknownObjectKey(selector, ALLOWED_AXIS_SLICE_KEYS)
      if (unknownKey !== null) {
        throw new Error(
          `Unknown column slice selector key '${unknownKey}'; expected only 'start' and 'stop'`
        )
      }
      if (
        typeof selector.start !== "string" ||
        typeof selector.stop !== "string"
      ) {
        throw new Error(
          "Column slice selector requires string 'start' and 'stop' bounds"
        )
      }
      if (!this.#colIds.has(selector.start)) {
        throw new Error(
          `Column '${selector.start}' does not exist in table '${this.id}'`
        )
      }
      if (!this.#colIds.has(selector.stop)) {
        throw new Error(
          `Column '${selector.stop}' does not exist in table '${this.id}'`
        )
      }
      const dataColIds = this.#columns
        .filter((c): c is DataColumnItem => c.kind === "data")
        .map((c) => c.id)
      const startIdx = dataColIds.indexOf(selector.start)
      const stopIdx = dataColIds.indexOf(selector.stop)
      if (startIdx > stopIdx) {
        throw new Error(
          `Inverted column slice '${selector.start}'..'${selector.stop}' in table '${this.id}'`
        )
      }
      return dataColIds.slice(startIdx, stopIdx + 1)
    }

    if (
      typeof selector !== "object" ||
      selector === null ||
      !(Symbol.iterator in selector)
    ) {
      throw new Error(
        "Column selector must be a string, an iterable of strings, or a { start, stop } slice object"
      )
    }

    const colIds = Array.from(selector)
    if (colIds.length === 0) {
      throw new Error("Column selector iterable cannot be empty")
    }
    for (const colId of colIds) {
      if (!this.#colIds.has(colId)) {
        throw new Error(
          `Column '${colId}' does not exist in table '${this.id}'`
        )
      }
    }
    return colIds
  }

  #resolveCellOverride(row: string, col: string, cell: CellInputValue): Cell {
    const targetRow = this.#dataRows.get(row)
    if (!targetRow) {
      throw new Error(`Row '${row}' does not exist in table '${this.id}'`)
    }
    const base = extractCellFields(
      cell,
      `Cell override for row '${row}', col '${col}'`
    )
    const existing = targetRow.cells.has(col)
      ? extractCellFields(
          targetRow.cells.get(col),
          `Existing cell for row '${row}', col '${col}'`
        )
      : undefined

    const hasInputPayload = base.value !== undefined || base.expr !== undefined

    let finalVal: CellValueLiteral | undefined
    let finalExpr: string | undefined

    if (hasInputPayload) {
      if (base.value !== undefined && base.expr !== undefined) {
        throw new Error(
          `Cell override for row '${row}', col '${col}' cannot specify both 'value' and 'expr'`
        )
      }
      finalVal = base.value
      finalExpr = base.expr
    } else if (existing !== undefined) {
      if (existing.value !== undefined && existing.expr !== undefined) {
        throw new Error(
          `Cell override for row '${row}', col '${col}' cannot specify both 'value' and 'expr'`
        )
      }
      if (existing.value === undefined && existing.expr === undefined) {
        throw new Error(
          `Cell override for row '${row}', col '${col}' must specify either 'value' or 'expr'`
        )
      }
      finalVal = existing.value
      finalExpr = existing.expr
    } else {
      throw new Error(
        `Cell override for row '${row}', col '${col}' must specify either 'value' or 'expr'`
      )
    }

    return new Cell({
      value: finalVal,
      expr: finalExpr,
      style: base.style ?? existing?.style,
      highlight: base.highlight ?? existing?.highlight,
      shade: base.shade ?? existing?.shade,
      format: base.format ?? existing?.format,
      decimals: base.decimals ?? existing?.decimals,
      currency: base.currency ?? existing?.currency,
      indent: base.indent ?? existing?.indent,
      note: base.note ?? existing?.note,
    })
  }

  setCell(row: string, col: string, cell: CellInputValue): this {
    const targetRow = this.#dataRows.get(row)
    if (!targetRow) {
      throw new Error(`Row '${row}' does not exist in table '${this.id}'`)
    }
    if (!this.#colIds.has(col)) {
      throw new Error(`Column '${col}' does not exist in table '${this.id}'`)
    }

    targetRow.cells.set(col, this.#resolveCellOverride(row, col, cell))
    return this
  }

  setCells(rows: AxisSelector, cols: AxisSelector, cell: CellInputValue): this {
    const rowIds = this.#resolveRowSelector(rows)
    const colIds = this.#resolveColSelector(cols)

    const updates: Array<readonly [string, string, Cell]> = []
    for (const rId of rowIds) {
      for (const cId of colIds) {
        const resolved = this.#resolveCellOverride(rId, cId, cell)
        updates.push([rId, cId, resolved])
      }
    }

    for (const [rId, cId, resolvedCell] of updates) {
      const targetRow = this.#dataRows.get(rId)
      if (targetRow) {
        targetRow.cells.set(cId, resolvedCell)
      }
    }

    return this
  }

  addConditionalFormat(options: AddConditionalFormatOptions): this {
    assertPlainObjectKeys(
      options,
      "ConditionalFormat options",
      ALLOWED_CONDITIONAL_FORMAT_OPTION_KEYS
    )
    if (options.rows === undefined) {
      throw new Error(
        `ConditionalFormat options for table '${this.id}' requires 'rows'`
      )
    }
    if (options.rule === undefined) {
      throw new Error(
        `ConditionalFormat options for table '${this.id}' requires 'rule'`
      )
    }

    const rowIds = this.#resolveRowSelector(options.rows)
    const seenRows = new Set<string>()
    for (const rowId of rowIds) {
      if (seenRows.has(rowId)) {
        throw new Error(
          `Duplicate row '${rowId}' in conditional format for table '${this.id}'`
        )
      }
      seenRows.add(rowId)
    }

    let colIds: string[]
    if (options.cols === undefined) {
      colIds = this.#columns
        .filter(
          (c): c is DataColumnItem => c.kind === "data" && c.role === "measure"
        )
        .map((c) => c.id)
      if (colIds.length === 0) {
        throw new Error(
          `Table '${this.id}' has no measure columns for conditional formatting`
        )
      }
    } else {
      colIds = this.#resolveColSelector(options.cols)
      const seenCols = new Set<string>()
      for (const colId of colIds) {
        if (seenCols.has(colId)) {
          throw new Error(
            `Duplicate column '${colId}' in conditional format for table '${this.id}'`
          )
        }
        seenCols.add(colId)
        if (this.#colRoles.get(colId) === "descriptor") {
          throw new Error(
            `Column '${colId}' in table '${this.id}' is a descriptor column and cannot be targeted by conditional formatting`
          )
        }
      }
    }

    const validatedRule = validateConditionalFormatRule(options.rule)
    this.#conditionalFormats.push({
      rows: rowIds,
      cols: colIds,
      rule: validatedRule,
    })
    return this
  }

  toSpec(): TableSpecInput {
    const colsSpec: ColumnSpecInput[] = this.#columns.map(
      (col): ColumnSpecInput => {
        switch (col.kind) {
          case "gutter":
            return { kind: "gutter" }
          case "data": {
            const dataCol: DataColumnSpecInput = {
              kind: "data",
              id: col.id,
              role: col.role,
              headers: [...col.headers],
              ...(col.group !== null ? { group: col.group } : {}),
              ...(col.style !== null ? { style: col.style } : {}),
              ...(col.highlight !== null ? { highlight: col.highlight } : {}),
              ...(col.shade !== null ? { shade: col.shade } : {}),
              ...(col.format !== null ? { format: col.format } : {}),
              ...(col.decimals !== null ? { decimals: col.decimals } : {}),
              ...(col.currency !== null
                ? { currency: normalizeCurrency(col.currency) }
                : {}),
              ...(col.expr !== null ? { expr: col.expr } : {}),
            }
            return dataCol
          }
        }
      }
    )

    const rowsSpec: RowSpecInput[] = this.#rows.map((row): RowSpecInput => {
      switch (row.kind) {
        case "gutter":
          return { kind: "gutter" }
        case "section_header": {
          const shRow: SectionHeaderRowSpecInput = {
            kind: "section_header",
            title: row.title,
            ...(row.indent !== null ? { indent: row.indent } : {}),
            ...(row.note !== null ? { note: row.note } : {}),
          }
          return shRow
        }
        case "data": {
          const cellsSpec: Record<string, CellInput> = {}
          for (const [colId, cellIn] of row.cells.entries()) {
            defineDataProperty(cellsSpec, colId, serializeCellInput(cellIn))
          }
          const dataRow: DataRowSpecInput = {
            kind: "data",
            id: row.id,
            cells: cellsSpec,
            ...(row.style !== null ? { style: row.style } : {}),
            ...(row.highlight !== null ? { highlight: row.highlight } : {}),
            ...(row.shade !== null ? { shade: row.shade } : {}),
            ...(row.format !== null ? { format: row.format } : {}),
            ...(row.decimals !== null ? { decimals: row.decimals } : {}),
            ...(row.currency !== null
              ? { currency: normalizeCurrency(row.currency) }
              : {}),
            ...(row.expr !== null ? { expr: row.expr } : {}),
          }
          return dataRow
        }
      }
    })

    return {
      id: this.id,
      title: this.title,
      collapsible: this.collapsible,
      columns: colsSpec,
      rows: rowsSpec,
      ...(this.subtitles.length > 0 ? { subtitles: [...this.subtitles] } : {}),
      ...(this.currency !== null
        ? { currency: normalizeCurrency(this.currency) }
        : {}),
      ...(this.#conditionalFormats.length > 0
        ? {
            conditionalFormats: this.#conditionalFormats.map(
              (spec): ConditionalFormatSpecInput => ({
                rows: [...spec.rows],
                cols: [...spec.cols],
                rule: validateConditionalFormatRule(spec.rule),
              })
            ),
          }
        : {}),
    }
  }
}

function formatInvalidValue(value: unknown): string {
  if (
    typeof value === "string" ||
    typeof value === "number" ||
    typeof value === "boolean" ||
    typeof value === "bigint" ||
    typeof value === "symbol" ||
    value === null ||
    value === undefined
  ) {
    return String(value)
  }
  try {
    return JSON.stringify(value)
  } catch {
    return typeof value
  }
}

function validateNonNegativeInt(
  value: unknown,
  field: string
): number | undefined {
  if (value === undefined) {
    return undefined
  }
  if (typeof value !== "number" || !Number.isInteger(value) || value < 0) {
    throw new Error(
      `'${field}' must be a non-negative integer, got ${formatInvalidValue(value)}`
    )
  }
  return value
}

const ALLOWED_PRINT_KEYS = new Set([
  "paperSize",
  "orientation",
  "fit",
  "centerHorizontally",
  "header",
  "footer",
])

const ALLOWED_HEADER_FOOTER_KEYS = new Set(["left", "center", "right"])

type PrintScope = "model" | "sheet"

function validateOptionalPaperSize(value: unknown): PaperSize | undefined {
  if (value === undefined) {
    return undefined
  }
  if (typeof value !== "string") {
    throw new Error(
      `'paperSize' must be a string, got ${formatInvalidValue(value)}`
    )
  }
  if (value === "a4" || value === "letter") {
    return value
  }
  throw new Error(`Invalid paperSize '${value}'; expected 'a4' or 'letter'`)
}

function validateOptionalOrientation(
  value: unknown
): PageOrientation | undefined {
  if (value === undefined) {
    return undefined
  }
  if (typeof value !== "string") {
    throw new Error(
      `'orientation' must be a string, got ${formatInvalidValue(value)}`
    )
  }
  if (value === "landscape" || value === "portrait") {
    return value
  }
  throw new Error(
    `Invalid orientation '${value}'; expected 'landscape' or 'portrait'`
  )
}

function validateOptionalFit(value: unknown): PrintFitMode | undefined {
  if (value === undefined) {
    return undefined
  }
  if (typeof value !== "string") {
    throw new Error(`'fit' must be a string, got ${formatInvalidValue(value)}`)
  }
  if (value === "fit_width" || value === "fit_page") {
    return value
  }
  throw new Error(`Invalid fit '${value}'; expected 'fit_width' or 'fit_page'`)
}

function cloneHeaderFooter(hf: HeaderFooterInput): HeaderFooterInput {
  return {
    ...(hf.left !== undefined ? { left: hf.left } : {}),
    ...(hf.center !== undefined ? { center: hf.center } : {}),
    ...(hf.right !== undefined ? { right: hf.right } : {}),
  }
}

function clonePrintSpec(
  printSpec: SheetPrintSpecInput | null
): SheetPrintSpecInput | null {
  if (printSpec === null) {
    return null
  }
  return {
    paperSize: printSpec.paperSize,
    ...(printSpec.orientation !== undefined
      ? { orientation: printSpec.orientation }
      : {}),
    ...(printSpec.fit !== undefined ? { fit: printSpec.fit } : {}),
    ...(printSpec.centerHorizontally !== undefined
      ? { centerHorizontally: printSpec.centerHorizontally }
      : {}),
    ...(printSpec.header !== undefined
      ? { header: cloneHeaderFooter(printSpec.header) }
      : {}),
    ...(printSpec.footer !== undefined
      ? { footer: cloneHeaderFooter(printSpec.footer) }
      : {}),
  }
}

function normalizeHeaderFooterInput(
  value: unknown,
  section: "header" | "footer",
  scope: PrintScope
): HeaderFooterInput | "none" | undefined {
  if (value === undefined) {
    return undefined
  }
  if (value === "none") {
    if (scope === "sheet") {
      return "none"
    }
    throw new Error(`Model-level print '${section}' cannot be 'none'`)
  }
  if (!isPlainObject(value)) {
    throw new Error(
      `Print ${section} must be an object${scope === "sheet" ? " or 'none'" : ""}, got ${formatInvalidValue(value)}`
    )
  }
  const unknownKey = findUnknownObjectKey(value, ALLOWED_HEADER_FOOTER_KEYS)
  if (unknownKey !== null) {
    throw new Error(`Unknown print ${section} key '${unknownKey}'`)
  }
  const out: { left?: string; center?: string; right?: string } = {}
  for (const [key, zoneVal] of Object.entries(value)) {
    if (zoneVal !== undefined) {
      if (typeof zoneVal !== "string") {
        throw new Error(
          `Print ${section} '${key}' must be a string, got ${formatInvalidValue(zoneVal)}`
        )
      }
      if (key === "left") {
        out.left = zoneVal
      } else if (key === "center") {
        out.center = zoneVal
      } else {
        out.right = zoneVal
      }
    }
  }
  if (
    out.left === undefined &&
    out.center === undefined &&
    out.right === undefined
  ) {
    throw new Error(
      `Print ${section} must specify at least one of 'left', 'center', or 'right'`
    )
  }
  return out
}

interface ParsedPrintOverride {
  readonly paperSize: PaperSize | undefined
  readonly orientation: PageOrientation | undefined
  readonly fit: PrintFitMode | undefined
  readonly centerHorizontally: boolean | undefined
  readonly header: HeaderFooterInput | "none" | undefined
  readonly footer: HeaderFooterInput | "none" | undefined
}

function parsePrintOverride(
  value: unknown,
  scope: PrintScope
): ParsedPrintOverride {
  if (!isPlainObject(value)) {
    throw new Error(
      `Print configuration must be an object${scope === "sheet" ? " or 'none'" : ""}, got ${formatInvalidValue(value)}`
    )
  }
  const unknownKey = findUnknownObjectKey(value, ALLOWED_PRINT_KEYS)
  if (unknownKey !== null) {
    throw new Error(`Unknown print configuration key '${unknownKey}'`)
  }
  const paperSize = validateOptionalPaperSize(value.paperSize)
  const orientation = validateOptionalOrientation(value.orientation)
  const fit = validateOptionalFit(value.fit)
  if (
    value.centerHorizontally !== undefined &&
    typeof value.centerHorizontally !== "boolean"
  ) {
    throw new Error(
      `'centerHorizontally' must be a boolean, got ${formatInvalidValue(value.centerHorizontally)}`
    )
  }
  const header = normalizeHeaderFooterInput(value.header, "header", scope)
  const footer = normalizeHeaderFooterInput(value.footer, "footer", scope)
  return {
    paperSize,
    orientation,
    fit,
    centerHorizontally: value.centerHorizontally,
    header,
    footer,
  }
}

function resolveHeaderFooterSection(
  baseSection: HeaderFooterInput | undefined,
  overrideSection: HeaderFooterInput | "none" | undefined
): HeaderFooterInput | undefined {
  if (overrideSection === "none") {
    return undefined
  }
  if (overrideSection !== undefined) {
    return overrideSection
  }
  return baseSection !== undefined ? cloneHeaderFooter(baseSection) : undefined
}

function resolvePrint(
  base: SheetPrintSpecInput | null,
  override: unknown,
  scope: PrintScope
): SheetPrintSpecInput | null {
  if (override === undefined) {
    return clonePrintSpec(base)
  }
  if (scope === "sheet" && override === "none") {
    return null
  }
  const parsed = parsePrintOverride(override, scope)
  const paperSize = parsed.paperSize ?? base?.paperSize
  if (paperSize === undefined) {
    const label = scope === "model" ? "Model" : "Sheet"
    throw new Error(`${label} print configuration requires 'paperSize'`)
  }
  const orientation = parsed.orientation ?? base?.orientation
  const fit = parsed.fit ?? base?.fit
  const centerHorizontally =
    parsed.centerHorizontally ?? base?.centerHorizontally
  const header = resolveHeaderFooterSection(base?.header, parsed.header)
  const footer = resolveHeaderFooterSection(base?.footer, parsed.footer)

  return {
    paperSize,
    ...(orientation !== undefined ? { orientation } : {}),
    ...(fit !== undefined ? { fit } : {}),
    ...(centerHorizontally !== undefined ? { centerHorizontally } : {}),
    ...(header !== undefined ? { header } : {}),
    ...(footer !== undefined ? { footer } : {}),
  }
}

export class Sheet {
  readonly name: string
  readonly tabColor: string | null
  readonly showGridlines: boolean
  readonly freezePanes: FreezePanesInput | null
  readonly layout: SheetLayoutMode
  readonly colWidth: number | null
  readonly print: SheetPrintSpecInput | null

  readonly #model: Model | null
  readonly #tables: Table[] = []
  readonly #tableIds: Set<string> = new Set()
  readonly #tablesById: Map<string, Table> = new Map()
  #bands: BandSpecInput[] | null = null

  constructor(name: string, options?: SheetOptions) {
    validateOptionalBuilderOptions(
      options,
      "Sheet options",
      ALLOWED_SHEET_OPTION_KEYS
    )

    let validatedFreezePanes: FreezePanesInput | null = null
    if (options?.freezePanes !== undefined) {
      const rawFreeze = assertPlainObjectKeys(
        options.freezePanes,
        "freezePanes",
        ALLOWED_FREEZE_PANES_KEYS
      )
      const row = rawFreeze.row
      const col = rawFreeze.col
      if (
        typeof row !== "number" ||
        typeof col !== "number" ||
        row < 0 ||
        col < 0 ||
        !Number.isInteger(row) ||
        !Number.isInteger(col)
      ) {
        throw new Error(
          `freezePanes must have non-negative integer row and col, got (${formatInvalidValue(row)}, ${formatInvalidValue(col)})`
        )
      }
      validatedFreezePanes = { row, col }
    }

    const layout: SheetLayoutMode = options?.layout ?? "auto"
    if (layout !== "auto" && layout !== "grid") {
      throw new Error(
        `Invalid sheet layout '${String(layout)}'. Expected 'auto' or 'grid'.`
      )
    }

    if (options?.colWidth !== undefined) {
      if (layout === "auto") {
        throw new Error("colWidth can only be specified when layout is 'grid'")
      }
      if (
        typeof options.colWidth !== "number" ||
        !Number.isFinite(options.colWidth) ||
        options.colWidth < 1 ||
        options.colWidth > 255
      ) {
        throw new Error(
          `colWidth must be a finite number in [1, 255], got ${String(options.colWidth)}`
        )
      }
    }

    const basePrint = options?.model?.print ?? null
    const resolvedPrint = resolvePrint(basePrint, options?.print, "sheet")

    this.name = name
    this.tabColor = options?.tabColor ?? null
    this.showGridlines = options?.showGridlines ?? false
    this.freezePanes = validatedFreezePanes
    this.layout = layout
    this.colWidth = options?.colWidth ?? null
    this.print = resolvedPrint
    this.#model = options?.model ?? null
  }

  get tables(): readonly Table[] {
    return [...this.#tables]
  }

  get bands(): readonly BandSpecInput[] {
    if (this.#bands !== null) {
      return this.#bands.map((band): BandSpecInput => ({
        lanes: band.lanes.map((lane): LaneSpecInput => ({
          tables: [...lane.tables],
          ...(lane.tableGap !== undefined ? { tableGap: lane.tableGap } : {}),
        })),
        ...(band.gap !== undefined ? { gap: band.gap } : {}),
        ...(band.laneGap !== undefined ? { laneGap: band.laneGap } : {}),
        ...(band.pageBreakBefore === true ? { pageBreakBefore: true } : {}),
      }))
    }
    return this.#tables.map((t): BandSpecInput => ({
      lanes: [{ tables: [t.id] }],
    }))
  }

  addTable(id: string, title: string, options?: TableOptions): Table {
    if (this.#model !== null) {
      for (const s of this.#model.sheets) {
        for (const t of s.tables) {
          if (t.id === id) {
            throw new Error(
              `Table '${id}' already exists in model '${this.#model.name}'`
            )
          }
        }
      }
    }
    if (this.#tableIds.has(id)) {
      throw new Error(`Table '${id}' already exists in sheet '${this.name}'`)
    }

    const table = new Table(id, title, options)
    this.#tables.push(table)
    this.#tableIds.add(id)
    this.#tablesById.set(id, table)
    return table
  }

  #resolveTableRef(ref: unknown): string {
    if (ref instanceof Table) {
      if (this.#tablesById.get(ref.id) !== ref) {
        throw new Error(
          `Table '${ref.id}' does not belong to sheet '${this.name}'`
        )
      }
      return ref.id
    }
    if (typeof ref === "string") {
      if (!this.#tablesById.has(ref)) {
        throw new Error(
          `Table '${ref}' does not belong to sheet '${this.name}'`
        )
      }
      return ref
    }
    throw new Error(
      `Table reference must be a Table or string, got ${typeof ref}`
    )
  }

  setBands(bands: readonly BandInputItem[]): this {
    if (!Array.isArray(bands)) {
      throw new Error(
        "Sheet.setBands requires an array of BandInput, Table, or string items"
      )
    }

    const normalizedBands: BandSpecInput[] = []
    const seenIds = new Set<string>()

    for (let bandIdx = 0; bandIdx < bands.length; bandIdx++) {
      const item: unknown = bands[bandIdx]
      if (typeof item === "string" || item instanceof Table) {
        const tid = this.#resolveTableRef(item)
        if (seenIds.has(tid)) {
          throw new Error(
            `Duplicate table '${tid}' in bands for sheet '${this.name}'`
          )
        }
        seenIds.add(tid)
        normalizedBands.push({ lanes: [{ tables: [tid] }] })
      } else if (isPlainObject(item)) {
        const unknownBandKey = findUnknownObjectKey(item, ALLOWED_BAND_KEYS)
        if (unknownBandKey !== null) {
          throw new Error(
            `Band at index ${bandIdx} has unknown key '${unknownBandKey}'`
          )
        }
        if (!Array.isArray(item.lanes)) {
          throw new Error(
            `Band at index ${bandIdx} must specify a 'lanes' array`
          )
        }
        if (item.lanes.length === 0) {
          throw new Error(`Band at index ${bandIdx} 'lanes' cannot be empty`)
        }
        const gap = validateNonNegativeInt(item.gap, "gap")
        const laneGap = validateNonNegativeInt(item.laneGap, "laneGap")
        if (
          item.pageBreakBefore !== undefined &&
          typeof item.pageBreakBefore !== "boolean"
        ) {
          throw new Error(
            `'pageBreakBefore' must be a boolean, got ${formatInvalidValue(item.pageBreakBefore)}`
          )
        }
        const pageBreakBefore = item.pageBreakBefore === true
        if (bandIdx === 0 && gap !== undefined) {
          throw new Error(
            `Sheet '${this.name}': band 0 cannot specify 'gap' (${gap}) because no preceding band exists`
          )
        }
        if (bandIdx === 0 && pageBreakBefore) {
          throw new Error(
            `Sheet '${this.name}': band 0 cannot specify 'pageBreakBefore: true' because no preceding band exists`
          )
        }
        if (item.lanes.length === 1 && laneGap !== undefined) {
          throw new Error(
            `Band at index ${bandIdx} has a single lane and cannot specify 'laneGap' (${laneGap})`
          )
        }

        const normLanes: LaneSpecInput[] = []
        for (const laneObj of item.lanes as readonly unknown[]) {
          if (typeof laneObj === "string" || laneObj instanceof Table) {
            const tid = this.#resolveTableRef(laneObj)
            if (seenIds.has(tid)) {
              throw new Error(
                `Duplicate table '${tid}' in bands for sheet '${this.name}'`
              )
            }
            seenIds.add(tid)
            normLanes.push({ tables: [tid] })
          } else if (isPlainObject(laneObj)) {
            const unknownLaneKey = findUnknownObjectKey(
              laneObj,
              ALLOWED_LANE_KEYS
            )
            if (unknownLaneKey !== null) {
              throw new Error(`Unknown lane key '${unknownLaneKey}'`)
            }
            if (!Array.isArray(laneObj.tables)) {
              throw new Error(
                "Band lane item must be a LaneInput object with a 'tables' array, Table, or string"
              )
            }
            if (laneObj.tables.length === 0) {
              throw new Error("Lane 'tables' cannot be empty")
            }
            const tableGap = validateNonNegativeInt(
              laneObj.tableGap,
              "tableGap"
            )
            if (laneObj.tables.length === 1 && tableGap !== undefined) {
              throw new Error(
                `Lane with a single table cannot specify 'tableGap' (${tableGap})`
              )
            }
            const laneTables: string[] = []
            for (const ref of laneObj.tables as readonly unknown[]) {
              const tid = this.#resolveTableRef(ref)
              if (seenIds.has(tid)) {
                throw new Error(
                  `Duplicate table '${tid}' in bands for sheet '${this.name}'`
                )
              }
              seenIds.add(tid)
              laneTables.push(tid)
            }
            normLanes.push({
              tables: laneTables,
              ...(tableGap !== undefined ? { tableGap } : {}),
            })
          } else {
            throw new Error(
              "Band lane item must be a LaneInput object with a 'tables' array, Table, or string"
            )
          }
        }

        normalizedBands.push({
          lanes: normLanes,
          ...(gap !== undefined ? { gap } : {}),
          ...(laneGap !== undefined ? { laneGap } : {}),
          ...(pageBreakBefore ? { pageBreakBefore: true } : {}),
        })
      } else {
        throw new Error(
          `Band item at index ${bandIdx} must be a BandInput object, Table, or string`
        )
      }
    }

    const missing = this.#tables
      .filter((t) => !seenIds.has(t.id))
      .map((t) => t.id)
    if (missing.length > 0) {
      throw new Error(
        `Sheet '${this.name}': setBands is missing table(s): ${missing.join(", ")}`
      )
    }

    this.#bands = normalizedBands
    return this
  }

  getTable(id: string): Table {
    for (const table of this.#tables) {
      if (table.id === id) {
        return table
      }
    }
    throw new Error(`Table '${id}' not found in sheet '${this.name}'`)
  }

  toSpec(): SheetSpecInput {
    if (this.#bands !== null) {
      const bandTableIds = new Set<string>()
      for (const band of this.#bands) {
        for (const lane of band.lanes) {
          for (const tid of lane.tables) {
            bandTableIds.add(tid)
          }
        }
      }
      const missing = this.#tables
        .filter((t) => !bandTableIds.has(t.id))
        .map((t) => t.id)
      if (missing.length > 0) {
        throw new Error(
          `Sheet '${this.name}': table(s) added after setBands are missing from bands: ${missing.join(", ")}`
        )
      }
    }

    const layoutSpec: SheetLayoutSpecInput | undefined =
      this.layout === "grid"
        ? {
            kind: "grid",
            ...(this.colWidth !== null ? { colWidth: this.colWidth } : {}),
          }
        : undefined
    const printSpec = clonePrintSpec(this.print)
    return {
      name: this.name,
      showGridlines: this.showGridlines,
      bands: this.bands,
      ...(this.tabColor !== null ? { tabColor: this.tabColor } : {}),
      ...(this.freezePanes !== null
        ? {
            freezePanes: {
              row: this.freezePanes.row,
              col: this.freezePanes.col,
            },
          }
        : {}),
      ...(layoutSpec !== undefined ? { layout: layoutSpec } : {}),
      ...(printSpec !== null ? { print: printSpec } : {}),
    }
  }
}

function resolveThemeInput(
  theme: ThemeInput
): string | Readonly<Record<string, unknown>> {
  if (theme instanceof URL) {
    const fs =
      typeof process !== "undefined" &&
      typeof process.getBuiltinModule === "function"
        ? process.getBuiltinModule("node:fs")
        : undefined
    if (!fs) {
      throw new Error(
        "Loading a theme from a file URL requires filesystem support (node:fs)"
      )
    }
    const rawText = fs.readFileSync(theme, "utf-8")
    const parsed: unknown = JSON.parse(rawText)
    if (!isPlainObject(parsed)) {
      throw new Error(
        `Theme JSON file '${theme.toString()}' must contain a JSON object at root`
      )
    }
    return parsed
  }
  return theme
}

export class Model {
  readonly name: string
  readonly theme: string | Readonly<Record<string, unknown>>
  readonly print: SheetPrintSpecInput | null

  readonly #sheets: Sheet[] = []
  readonly #sheetNames: Set<string> = new Set()

  constructor(options?: ModelOptions) {
    validateOptionalBuilderOptions(
      options,
      "Model options",
      ALLOWED_MODEL_OPTION_KEYS
    )
    this.name = options?.name ?? "Model"
    this.theme = resolveThemeInput(options?.theme ?? "corporate_navy")
    this.print = resolvePrint(null, options?.print, "model")
  }

  get sheets(): readonly Sheet[] {
    return [...this.#sheets]
  }

  get tables(): readonly Table[] {
    return this.#sheets.flatMap((s) => s.tables)
  }

  addSheet(name: string, options?: Omit<SheetOptions, "model">): Sheet {
    validateOptionalBuilderOptions(
      options,
      "Sheet options",
      ALLOWED_ADD_SHEET_OPTION_KEYS
    )
    const normalizedName = name.toLowerCase()
    if (this.#sheetNames.has(normalizedName)) {
      throw new Error(`Sheet '${name}' already exists in model '${this.name}'`)
    }

    const sheet = new Sheet(name, { ...options, model: this })
    this.#sheets.push(sheet)
    this.#sheetNames.add(normalizedName)
    return sheet
  }

  getSheet(name: string): Sheet {
    for (const sheet of this.#sheets) {
      if (sheet.name === name) {
        return sheet
      }
    }
    throw new Error(`Sheet '${name}' not found in model '${this.name}'`)
  }

  getTable(id: string): Table {
    for (const sheet of this.#sheets) {
      for (const table of sheet.tables) {
        if (table.id === id) {
          return table
        }
      }
    }
    throw new Error(`Table '${id}' not found in model '${this.name}'`)
  }

  toSpec(): ModelSpec {
    const manifest: ProjectManifestInput = {
      modelName: this.name,
      theme: this.theme,
      sheets: this.#sheets.map((s) => s.toSpec()),
    }
    const tables: TableSpecInput[] = this.tables.map((t) => t.toSpec())
    return { manifest, tables }
  }

  compile(): CompiledModel {
    const { manifest, tables } = this.toSpec()
    return coreCompile(manifest, tables)
  }
}
