import { InspectionError, SpecificationError } from "./errors.js"
import { stringifyStrict } from "./json.js"
import type {
  CellScalarValue,
  CheckItem,
  CheckReportData,
  CheckStatus,
  ColumnInspection,
  FormatDefaults,
  FormattedOptions,
  NextAction,
  RowInspection,
  SplitDict,
  TableCellInfo,
  TableInspection,
  TableMarkdownOptions,
  TableOrient,
  TableViewMode,
} from "./types.js"
import {
  defineDataProperty,
  describeValueKind,
  isPlainObject,
  parseFormattedOptions,
  validateOptionObject,
} from "./validation.js"
import { formatCellValue, renderCheckReportMarkdown } from "./wasm.js"

const ALLOWED_TABLE_MARKDOWN_OPTION_KEYS: ReadonlySet<string> = new Set([
  "view",
  "rows",
  "cols",
  "includeSectionHeaders",
  "showIds",
  "compact",
])

const ALLOWED_TABLE_MARKDOWN_OPTION_KEYS_WITHOUT_VIEW: ReadonlySet<string> =
  new Set(["rows", "cols", "includeSectionHeaders", "showIds", "compact"])

function parseOptionalStringArray(
  value: unknown,
  contextLabel: string,
  itemLabel: string
): readonly string[] | undefined {
  if (value === undefined) {
    return undefined
  }
  if (!Array.isArray(value)) {
    const msg = `Invalid ${contextLabel}: expected an array of ${itemLabel}`
    throw new SpecificationError(msg, null, msg)
  }
  const result: string[] = []
  for (let i = 0; i < value.length; i++) {
    if (!Object.prototype.hasOwnProperty.call(value, i)) {
      const msg = `Invalid ${contextLabel}: expected an array of ${itemLabel}`
      throw new SpecificationError(msg, null, msg)
    }
    const item: unknown = value[i]
    if (typeof item !== "string") {
      const msg = `Invalid ${contextLabel}: expected an array of ${itemLabel}`
      throw new SpecificationError(msg, null, msg)
    }
    result.push(item)
  }
  return result
}

const EXCEL_ERROR_MAP: ReadonlyMap<string, string> = new Map([
  ["Div0", "#DIV/0!"],
  ["Value", "#VALUE!"],
  ["Ref", "#REF!"],
  ["Num", "#NUM!"],
  ["Na", "#N/A"],
  ["Name", "#NAME?"],
])

/**
 * Unboxes a Serde-tagged or raw cell value into an idiomatic scalar.
 *
 * Matches exact `"Empty"` (Rust Serde `CellValue::Empty`) and tagged plain objects; returns
 * `null` for unrecognized values or invalid numeric payloads.
 */
export function unboxCellValue(val: unknown): CellScalarValue {
  if (val === null || val === undefined) {
    return null
  }
  if (typeof val === "string") {
    if (val === "Empty") {
      return null
    }
    return val
  }
  if (typeof val === "boolean") {
    return val
  }
  if (typeof val === "number") {
    return val
  }
  if (isPlainObject(val)) {
    if ("Number" in val) {
      const num = val.Number
      if (typeof num === "number") {
        return num
      }
      return null
    }
    if ("Text" in val) {
      const text = val.Text
      if (typeof text === "string") {
        return text
      }
      if (typeof text === "number" || typeof text === "boolean") {
        return String(text)
      }
      return ""
    }
    if ("Boolean" in val) {
      return Boolean(val.Boolean)
    }
    if ("Empty" in val) {
      return null
    }
    if ("Error" in val) {
      const err = val.Error
      if (typeof err === "string") {
        return EXCEL_ERROR_MAP.get(err) ?? `#${err}!`
      }
      return "#ERROR!"
    }
    return null
  }
  return null
}

function normalizeInlineText(text: string): string {
  return text.replace(/\r\n|\r|\n/g, " ")
}

function escapeMarkdownCell(text: string): string {
  const normalized = normalizeInlineText(text)
  if (!normalized.includes("|")) {
    return normalized
  }
  return normalized.replace(
    /(\\*)(\|)/g,
    (_match, slashes: string) => `${"\\".repeat(slashes.length * 2 + 1)}|`
  )
}

function formatCompactMarkdownRow(cells: readonly string[]): string {
  return `|${cells.map((cell) => (cell ? ` ${cell} ` : " ")).join("|")}|`
}

function formatSectionHeaderRow(
  sectionTitle: string,
  colCount: number
): string {
  const trimmed = normalizeInlineText(sectionTitle).trim()
  const firstCell = trimmed ? `**${escapeMarkdownCell(trimmed)}**` : ""
  const cells: string[] = [firstCell]
  for (let i = 1; i < colCount; i++) {
    cells.push("")
  }
  return formatCompactMarkdownRow(cells)
}

interface RenderColumn {
  readonly id: string | null
  readonly header: string
  readonly isDescriptor: boolean
  readonly isFirstDescriptor: boolean
}

function cloneNextAction(action: NextAction, freeze = false): NextAction {
  switch (action.kind) {
    case "diagnostics": {
      const codes = [...action.codes]
      const sheets = [...action.sheets]
      const tables = [...action.tables]
      const cloned: NextAction = {
        kind: "diagnostics",
        codes: freeze ? Object.freeze(codes) : codes,
        severity: action.severity,
        rootsOnly: action.rootsOnly,
        sheets: freeze ? Object.freeze(sheets) : sheets,
        tables: freeze ? Object.freeze(tables) : tables,
      }
      return freeze ? Object.freeze(cloned) : cloned
    }
    case "layout": {
      const sheets = [...action.sheets]
      const cloned: NextAction = {
        kind: "layout",
        sheets: freeze ? Object.freeze(sheets) : sheets,
      }
      return freeze ? Object.freeze(cloned) : cloned
    }
    case "unreferenced_inputs": {
      const tables = [...action.tables]
      const cloned: NextAction = {
        kind: "unreferenced_inputs",
        tables: freeze ? Object.freeze(tables) : tables,
      }
      return freeze ? Object.freeze(cloned) : cloned
    }
  }
}

function cloneCheckItem(item: CheckItem, freeze = false): CheckItem {
  const affectedTargets = [...item.affectedTargets]
  const cloned: CheckItem = {
    code: item.code,
    severity: item.severity,
    count: item.count,
    rootCount: item.rootCount,
    affectedTargets: freeze ? Object.freeze(affectedTargets) : affectedTargets,
    truncatedCount: item.truncatedCount,
    nextAction: cloneNextAction(item.nextAction, freeze),
  }
  return freeze ? Object.freeze(cloned) : cloned
}

function serializeNextActionWire(action: NextAction): Record<string, unknown> {
  switch (action.kind) {
    case "diagnostics":
      return {
        kind: "diagnostics",
        codes: [...action.codes],
        severity: action.severity,
        roots_only: action.rootsOnly,
        sheets: [...action.sheets],
        tables: [...action.tables],
      }
    case "layout":
      return {
        kind: "layout",
        sheets: [...action.sheets],
      }
    case "unreferenced_inputs":
      return {
        kind: "unreferenced_inputs",
        tables: [...action.tables],
      }
  }
}

export class CheckReport {
  readonly status: CheckStatus
  readonly errorCount: number
  readonly rootErrorCount: number
  readonly warningCount: number
  readonly items: readonly CheckItem[]

  constructor(data: CheckReportData) {
    this.status = data.status
    this.errorCount = data.errorCount
    this.rootErrorCount = data.rootErrorCount
    this.warningCount = data.warningCount
    this.items = Object.freeze(
      data.items.map((item) => cloneCheckItem(item, true))
    )
    Object.freeze(this)
  }

  /**
   * Renders a concise Markdown triage summary with TypeScript drill-down snippets.
   *
   * Layout (`toMarkdown("layout")`) and `unreferencedInputs` snippets target the base
   * `CompiledModel`, even when the report was produced by `RecomputedModel.check()`.
   */
  toMarkdown(): string {
    const wire = {
      status: this.status,
      error_count: this.errorCount,
      root_error_count: this.rootErrorCount,
      warning_count: this.warningCount,
      items: this.items.map((item) => ({
        code: item.code,
        severity: item.severity,
        count: item.count,
        root_count: item.rootCount,
        affected_targets: [...item.affectedTargets],
        truncated_count: item.truncatedCount,
        next_action: serializeNextActionWire(item.nextAction),
      })),
    }
    return renderCheckReportMarkdown(stringifyStrict(wire))
  }

  toJSON(): CheckReportData {
    return {
      status: this.status,
      errorCount: this.errorCount,
      rootErrorCount: this.rootErrorCount,
      warningCount: this.warningCount,
      items: this.items.map((item) => cloneCheckItem(item, false)),
    }
  }
}

export class TableAuditor {
  readonly #raw: TableInspection
  readonly #formatDefaults: FormatDefaults | null
  readonly #id: string
  readonly #title: string
  readonly #subtitles: readonly string[]
  readonly #sheet: string
  readonly #columns: readonly string[]
  readonly #measureColumns: readonly string[]
  readonly #rows: readonly string[]
  readonly #rowSet: ReadonlySet<string>
  readonly #cellMap: Map<string, Map<string, TableCellInfo>>

  constructor(raw: TableInspection) {
    this.#raw = raw
    this.#formatDefaults = raw.formatDefaults ?? null
    this.#id = raw.tableId
    this.#title = raw.title
    this.#subtitles = [...(raw.subtitles ?? [])]
    this.#sheet = raw.sheet

    const cols: string[] = []
    const measureCols: string[] = []
    for (const c of raw.columns ?? []) {
      if (!c.isGutter && c.id !== null) {
        cols.push(c.id)
        if (!c.isDescriptor) {
          measureCols.push(c.id)
        }
      }
    }
    this.#columns = cols
    this.#measureColumns = measureCols

    const dataRows: string[] = []
    for (const r of raw.rows ?? []) {
      if (!r.isGutter && !r.isSectionHeader && r.id !== null) {
        dataRows.push(r.id)
      }
    }
    this.#rows = dataRows
    this.#rowSet = new Set(dataRows)

    this.#cellMap = new Map()
    for (const cellInfo of Object.values(raw.cells ?? {})) {
      this.#setCell(cellInfo.row, cellInfo.col, cellInfo)
    }
  }

  #setCell(row: string, col: string, info: TableCellInfo): void {
    let rowMap = this.#cellMap.get(row)
    if (rowMap === undefined) {
      rowMap = new Map()
      this.#cellMap.set(row, rowMap)
    }
    rowMap.set(col, info)
  }

  #getCell(row: string, col: string): TableCellInfo | undefined {
    return this.#cellMap.get(row)?.get(col)
  }

  get id(): string {
    return this.#id
  }

  get title(): string {
    return this.#title
  }

  get subtitles(): string[] {
    return [...this.#subtitles]
  }

  get sheet(): string {
    return this.#sheet
  }

  get columns(): string[] {
    return [...this.#columns]
  }

  get measureColumns(): string[] {
    return [...this.#measureColumns]
  }

  get rows(): string[] {
    return [...this.#rows]
  }

  get shape(): [number, number] {
    return [this.#rows.length, this.#columns.length]
  }

  get length(): number {
    return this.#rows.length
  }

  cell(row: string, col: string): TableCellInfo {
    const info = this.#getCell(row, col)
    if (info !== undefined) {
      return info
    }
    throw new InspectionError(
      `Coordinate ('${row}', '${col}') not found in table '${this.#id}'`,
      `${this.#id}[${JSON.stringify(row)}, ${JSON.stringify(col)}]`
    )
  }

  value(row: string, col: string): CellScalarValue {
    return unboxCellValue(this.cell(row, col).value)
  }

  num(row: string, col: string): number {
    const val = this.value(row, col)
    if (typeof val !== "number") {
      throw new TypeError(
        `Cell ('${row}', '${col}') in table '${this.#id}' did not evaluate to a number (got ${JSON.stringify(val)})`
      )
    }
    return val
  }

  formatted(row: string, col: string, options?: FormattedOptions): string {
    const unit = parseFormattedOptions(options)
    const cellInfo = this.cell(row, col)
    if (
      !unit &&
      cellInfo.formattedValue !== null &&
      cellInfo.formattedValue !== undefined
    ) {
      return cellInfo.formattedValue
    }
    return formatCellValue({
      value: cellInfo.value,
      format: cellInfo.format,
      decimals: cellInfo.decimals,
      currency: cellInfo.currency,
      unit,
      formatDefaults: this.#formatDefaults,
    })
  }

  rowValues(row: string, cols?: readonly string[]): CellScalarValue[] {
    const validatedCols = parseOptionalStringArray(
      cols,
      "rowValues argument 'cols'",
      "column ID strings"
    )
    if (!this.#rowSet.has(row)) {
      throw new InspectionError(
        `Row '${row}' not found in table '${this.#id}'`,
        row
      )
    }
    const targetCols = validatedCols ?? this.#measureColumns
    return targetCols.map((col) => this.value(row, col))
  }

  rowNums(row: string, cols?: readonly string[]): number[] {
    const validatedCols = parseOptionalStringArray(
      cols,
      "rowNums argument 'cols'",
      "column ID strings"
    )
    if (!this.#rowSet.has(row)) {
      throw new InspectionError(
        `Row '${row}' not found in table '${this.#id}'`,
        row
      )
    }
    const targetCols = validatedCols ?? this.#measureColumns
    return targetCols.map((col) => this.num(row, col))
  }

  formula(row: string, col: string): string | null {
    return this.cell(row, col).excelFormula ?? null
  }

  expr(row: string, col: string): string | null {
    return this.cell(row, col).formulaExpr ?? null
  }

  address(row: string, col: string): string {
    return this.cell(row, col).physicalA1 ?? ""
  }

  toDict(orient?: "records"): Record<string, CellScalarValue>[]
  toDict(orient: "dict"): Record<string, CellScalarValue[]>
  toDict(orient: "index"): Record<string, Record<string, CellScalarValue>>
  toDict(orient: "split"): SplitDict
  toDict(
    orient?: TableOrient
  ):
    | Record<string, CellScalarValue>[]
    | Record<string, CellScalarValue[]>
    | Record<string, Record<string, CellScalarValue>>
    | SplitDict
  toDict(
    orient: TableOrient = "records"
  ):
    | Record<string, CellScalarValue>[]
    | Record<string, CellScalarValue[]>
    | Record<string, Record<string, CellScalarValue>>
    | SplitDict {
    switch (orient) {
      case "records": {
        const records: Record<string, CellScalarValue>[] = []
        for (const r of this.#rows) {
          const rowDict: Record<string, CellScalarValue> = {}
          for (const c of this.#columns) {
            const cellInfo = this.#getCell(r, c)
            defineDataProperty(
              rowDict,
              c,
              cellInfo !== undefined ? unboxCellValue(cellInfo.value) : null
            )
          }
          records.push(rowDict)
        }
        return records
      }
      case "dict": {
        const colMap = new Map<string, CellScalarValue[]>()
        for (const c of this.#columns) {
          colMap.set(c, [])
        }
        for (const r of this.#rows) {
          for (const c of this.#columns) {
            const cellInfo = this.#getCell(r, c)
            const val =
              cellInfo !== undefined ? unboxCellValue(cellInfo.value) : null
            colMap.get(c)?.push(val)
          }
        }
        const colDict: Record<string, CellScalarValue[]> = {}
        for (const [c, vals] of colMap.entries()) {
          defineDataProperty(colDict, c, vals)
        }
        return colDict
      }
      case "index": {
        const indexDict: Record<string, Record<string, CellScalarValue>> = {}
        for (const r of this.#rows) {
          const rowDict: Record<string, CellScalarValue> = {}
          for (const c of this.#columns) {
            const cellInfo = this.#getCell(r, c)
            defineDataProperty(
              rowDict,
              c,
              cellInfo !== undefined ? unboxCellValue(cellInfo.value) : null
            )
          }
          defineDataProperty(indexDict, r, rowDict)
        }
        return indexDict
      }
      case "split": {
        const data: CellScalarValue[][] = []
        for (const r of this.#rows) {
          const rowData: CellScalarValue[] = []
          for (const c of this.#columns) {
            const cellInfo = this.#getCell(r, c)
            rowData.push(
              cellInfo !== undefined ? unboxCellValue(cellInfo.value) : null
            )
          }
          data.push(rowData)
        }
        return {
          columns: [...this.#columns],
          index: [...this.#rows],
          data,
        }
      }
      default: {
        const msg = `Invalid orient '${String(orient)}'. Expected one of 'records', 'dict', 'index', 'split'.`
        throw new SpecificationError(msg, null, msg)
      }
    }
  }

  toMarkdown(options?: TableMarkdownOptions): string
  toMarkdown(
    view: TableViewMode,
    options?: Omit<TableMarkdownOptions, "view">
  ): string
  toMarkdown(
    arg1?: TableViewMode | TableMarkdownOptions,
    arg2?: Omit<TableMarkdownOptions, "view">
  ): string {
    let view: unknown
    let opts: Readonly<Record<string, unknown>> | undefined

    if (typeof arg1 === "string") {
      view = arg1
      opts = validateOptionObject(
        arg2,
        "toMarkdown(view, options)",
        ALLOWED_TABLE_MARKDOWN_OPTION_KEYS_WITHOUT_VIEW
      )
    } else {
      if (arg2 !== undefined) {
        const msg =
          "Unexpected second argument to toMarkdown(): pass options as a single object or pass a view mode string first"
        throw new SpecificationError(msg, null, msg)
      }
      opts = validateOptionObject(
        arg1,
        "toMarkdown options",
        ALLOWED_TABLE_MARKDOWN_OPTION_KEYS
      )
      view = opts?.view === undefined ? "values" : opts.view
    }

    if (
      view !== "values" &&
      view !== "formulas" &&
      view !== "expr" &&
      view !== "addresses"
    ) {
      const msg = `Invalid view mode '${String(view)}'. Expected one of 'values', 'formulas', 'expr', 'addresses'.`
      throw new SpecificationError(msg, null, msg)
    }

    const rows = parseOptionalStringArray(
      opts?.rows,
      "toMarkdown option 'rows'",
      "row ID strings"
    )
    const cols = parseOptionalStringArray(
      opts?.cols,
      "toMarkdown option 'cols'",
      "column ID strings"
    )

    let includeSectionHeaders: boolean | undefined
    if (opts?.includeSectionHeaders !== undefined) {
      if (typeof opts.includeSectionHeaders !== "boolean") {
        const msg = `Invalid toMarkdown option 'includeSectionHeaders' of type '${describeValueKind(opts.includeSectionHeaders)}': expected a boolean`
        throw new SpecificationError(msg, null, msg)
      }
      includeSectionHeaders = opts.includeSectionHeaders
    }

    let showIds = false
    if (opts?.showIds !== undefined) {
      if (typeof opts.showIds !== "boolean") {
        const msg = `Invalid toMarkdown option 'showIds' of type '${describeValueKind(opts.showIds)}': expected a boolean`
        throw new SpecificationError(msg, null, msg)
      }
      showIds = opts.showIds
    }

    let compact = false
    if (opts?.compact !== undefined) {
      if (typeof opts.compact !== "boolean") {
        const msg = `Invalid toMarkdown option 'compact' of type '${describeValueKind(opts.compact)}': expected a boolean`
        throw new SpecificationError(msg, null, msg)
      }
      compact = opts.compact
    }

    const nonGutterCols: ColumnInspection[] = (this.#raw.columns ?? []).filter(
      (c) => !c.isGutter
    )
    if (nonGutterCols.length === 0) {
      return ""
    }

    const colSpecById = new Map<string, ColumnInspection>()
    for (const c of nonGutterCols) {
      if (c.id !== null) {
        colSpecById.set(c.id, c)
      }
    }

    let selectedCols: ColumnInspection[]
    if (cols === undefined) {
      selectedCols = nonGutterCols
    } else {
      for (const cid of cols) {
        if (!colSpecById.has(cid)) {
          throw new InspectionError(
            `Column '${cid}' not found in table '${this.#id}'`,
            cid
          )
        }
      }
      const requestedColSet = new Set(cols)
      const retainedDescriptors = nonGutterCols.filter(
        (c) => c.isDescriptor && (c.id === null || !requestedColSet.has(c.id))
      )
      const requestedSpecs: ColumnInspection[] = []
      for (const cid of cols) {
        const spec = colSpecById.get(cid)
        if (spec !== undefined) {
          requestedSpecs.push(spec)
        }
      }
      selectedCols = [...retainedDescriptors, ...requestedSpecs]
    }

    if (selectedCols.length === 0) {
      return ""
    }

    const rawRows: RowInspection[] = (this.#raw.rows ?? []).filter(
      (r) => !r.isGutter
    )
    const rowSpecById = new Map<string, RowInspection>()
    for (const r of rawRows) {
      if (!r.isSectionHeader && r.id !== null) {
        rowSpecById.set(r.id, r)
      }
    }

    let selectedRows: RowInspection[]
    if (rows === undefined) {
      const showSections = includeSectionHeaders ?? true
      selectedRows = rawRows.filter((r) => showSections || !r.isSectionHeader)
    } else {
      for (const rid of rows) {
        if (!rowSpecById.has(rid)) {
          throw new InspectionError(
            `Row '${rid}' not found in table '${this.#id}'`,
            rid
          )
        }
      }
      const showSections = includeSectionHeaders ?? false
      if (!showSections) {
        selectedRows = []
        for (const rid of rows) {
          const spec = rowSpecById.get(rid)
          if (spec !== undefined) {
            selectedRows.push(spec)
          }
        }
      } else {
        const rowOwnerSection = new Map<
          string,
          readonly [number, RowInspection]
        >()
        let activeSection: readonly [number, RowInspection] | null = null
        for (let rawIdx = 0; rawIdx < rawRows.length; rawIdx++) {
          const r = rawRows[rawIdx]
          if (r === undefined) {
            continue
          }
          if (r.isSectionHeader) {
            activeSection = [rawIdx, r]
          } else if (r.id !== null && activeSection !== null) {
            rowOwnerSection.set(r.id, activeSection)
          }
        }

        selectedRows = []
        let currentSectionIdx: number | null = null
        for (const rid of rows) {
          const owner = rowOwnerSection.get(rid)
          const ownerIdx = owner !== undefined ? owner[0] : null
          if (owner !== undefined && ownerIdx !== currentSectionIdx) {
            selectedRows.push(owner[1])
          }
          currentSectionIdx = ownerIdx
          const spec = rowSpecById.get(rid)
          if (spec !== undefined) {
            selectedRows.push(spec)
          }
        }
      }
    }

    let seenDescriptor = false
    const renderCols: RenderColumn[] = selectedCols.map((c) => {
      const colId = c.id
      const isDescriptor = c.isDescriptor
      const isFirstDescriptor = isDescriptor && !seenDescriptor
      if (isDescriptor) {
        seenDescriptor = true
      }
      const stackedHeader = (c.headers ?? [])
        .filter((h) => h.length > 0)
        .map((h) => normalizeInlineText(h))
        .join(" ")
      const group = c.group ? normalizeInlineText(c.group) : ""
      const normColId = colId !== null ? normalizeInlineText(colId) : ""
      let displayHeader: string
      if (group && stackedHeader) {
        displayHeader = `${group}: ${stackedHeader}`
      } else if (group) {
        displayHeader = group
      } else if (stackedHeader) {
        displayHeader = stackedHeader
      } else {
        displayHeader = normColId
      }

      const headerLabel =
        showIds &&
        normColId &&
        displayHeader.toLowerCase() !== normColId.toLowerCase()
          ? `${displayHeader} [${normColId}]`
          : displayHeader

      return {
        id: colId,
        header: escapeMarkdownCell(headerLabel),
        isDescriptor,
        isFirstDescriptor,
      }
    })

    const rowIndentMap = new Map<string, number>()
    const rowBoldMap = new Map<string, boolean>()
    for (const [rid, r] of rowSpecById.entries()) {
      rowIndentMap.set(rid, r.indent ?? 0)
      rowBoldMap.set(
        rid,
        r.style === "bold" || r.style === "subtotal" || r.style === "total"
      )
    }

    const getCellText = (rowId: string, col: RenderColumn): string => {
      if (col.id === null) {
        return ""
      }
      const cellInfo = this.#getCell(rowId, col.id)
      const isBold = rowBoldMap.get(rowId) ?? false

      let valStr = cellInfo !== undefined ? (cellInfo.formattedValue ?? "") : ""
      if (!valStr && cellInfo !== undefined) {
        const rawVal = unboxCellValue(cellInfo.value)
        valStr = rawVal !== null ? String(rawVal) : ""
      }

      if (col.isDescriptor) {
        const normRowId = normalizeInlineText(rowId)
        const trimmedVal = normalizeInlineText(valStr).trim()
        let indent = 0
        let label: string
        if (col.isFirstDescriptor) {
          indent = rowIndentMap.get(rowId) ?? 0
          if (!trimmedVal) {
            label = normRowId
          } else if (
            showIds &&
            trimmedVal.toLowerCase() !== normRowId.toLowerCase()
          ) {
            label = `${trimmedVal} [${normRowId}]`
          } else {
            label = trimmedVal
          }
        } else {
          label = trimmedVal
        }
        const escapedLabel = escapeMarkdownCell(label)
        if (!escapedLabel) {
          return ""
        }
        const pad = "  ".repeat(indent)
        if (isBold) {
          return `${pad}**${escapedLabel}**`
        }
        return `${pad}${escapedLabel}`
      }

      let rawText: string
      switch (view) {
        case "values":
          rawText = valStr ? valStr : "—"
          break
        case "formulas":
          if (cellInfo !== undefined && cellInfo.isFormula) {
            rawText = cellInfo.excelFormula ?? ""
          } else {
            rawText = valStr
          }
          break
        case "expr":
          if (cellInfo !== undefined && cellInfo.isFormula) {
            rawText = cellInfo.formulaExpr ?? ""
          } else {
            rawText = valStr
          }
          break
        case "addresses":
          rawText = cellInfo !== undefined ? (cellInfo.physicalA1 ?? "") : ""
          break
      }

      const escapedText = escapeMarkdownCell(rawText)
      if (isBold && escapedText) {
        return `**${escapedText}**`
      }
      return escapedText
    }

    const outLines: string[] = []

    if (compact) {
      outLines.push(
        formatCompactMarkdownRow(renderCols.map((col) => col.header))
      )
      outLines.push(
        formatCompactMarkdownRow(
          renderCols.map((col) => (col.isDescriptor ? ":---" : "---:"))
        )
      )
      for (const r of selectedRows) {
        if (r.isSectionHeader) {
          outLines.push(
            formatSectionHeaderRow(r.sectionTitle ?? "", renderCols.length)
          )
          continue
        }
        const rowId = r.id
        if (!rowId) {
          continue
        }
        outLines.push(
          formatCompactMarkdownRow(
            renderCols.map((col) => getCellText(rowId, col))
          )
        )
      }
      return `${outLines.join("\n")}\n`
    }

    const colWidths: number[] = renderCols.map((col) =>
      Math.max(col.header.length, 4)
    )

    for (const r of selectedRows) {
      if (r.isSectionHeader) {
        continue
      }
      const rowId = r.id
      if (!rowId) {
        continue
      }
      for (let colIdx = 0; colIdx < renderCols.length; colIdx++) {
        const col = renderCols[colIdx]
        if (col === undefined) {
          continue
        }
        const text = getCellText(rowId, col)
        const currentWidth = colWidths[colIdx] ?? 4
        if (text.length > currentWidth) {
          colWidths[colIdx] = text.length
        }
      }
    }

    const headerCells: string[] = []
    for (let colIdx = 0; colIdx < renderCols.length; colIdx++) {
      const col = renderCols[colIdx]
      if (col === undefined) {
        continue
      }
      const w = colWidths[colIdx] ?? 4
      const padded = col.isDescriptor
        ? col.header.padEnd(w, " ")
        : col.header.padStart(w, " ")
      headerCells.push(` ${padded} `)
    }
    outLines.push(`|${headerCells.join("|")}|`)

    const alignCells: string[] = []
    for (let colIdx = 0; colIdx < renderCols.length; colIdx++) {
      const col = renderCols[colIdx]
      if (col === undefined) {
        continue
      }
      const w = colWidths[colIdx] ?? 4
      const dashes = "-".repeat(w - 1)
      alignCells.push(col.isDescriptor ? ` :${dashes} ` : ` ${dashes}: `)
    }
    outLines.push(`|${alignCells.join("|")}|`)

    for (const r of selectedRows) {
      if (r.isSectionHeader) {
        outLines.push(
          formatSectionHeaderRow(r.sectionTitle ?? "", renderCols.length)
        )
        continue
      }
      const rowId = r.id
      if (!rowId) {
        continue
      }
      const rowCells: string[] = []
      for (let colIdx = 0; colIdx < renderCols.length; colIdx++) {
        const col = renderCols[colIdx]
        if (col === undefined) {
          continue
        }
        const text = getCellText(rowId, col)
        const w = colWidths[colIdx] ?? 4
        const padded = col.isDescriptor
          ? text.padEnd(w, " ")
          : text.padStart(w, " ")
        rowCells.push(` ${padded} `)
      }
      outLines.push(`|${rowCells.join("|")}|`)
    }

    return `${outLines.join("\n")}\n`
  }
}
