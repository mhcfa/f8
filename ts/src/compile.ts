import { toF8Error } from "./errors.js"
import { stringifyStrict } from "./json.js"
import { CompiledModel } from "./model.js"
import type {
  DetailedCellInput,
  ProjectManifestInput,
  SheetSpecInput,
  TableSpecInput,
} from "./types.js"
import { compileWasm, defaultThemeJson } from "./wasm.js"

export function normalizeDetailedCellObject(cell: DetailedCellInput): {
  readonly cell: DetailedCellInput
  readonly modified: boolean
} {
  const normCell: Record<string, unknown> = {}
  let modified = false
  for (const [key, val] of Object.entries(cell)) {
    if (val === undefined) {
      modified = true
      continue
    }
    if (key === "currency" && typeof val === "string") {
      const lowered = val.toLowerCase()
      if (lowered !== val) {
        modified = true
      }
      normCell[key] = lowered
    } else {
      normCell[key] = val
    }
  }
  return modified
    ? { cell: normCell as DetailedCellInput, modified: true }
    : { cell, modified: false }
}

export function defaultTheme(): Record<string, unknown> {
  try {
    return JSON.parse(defaultThemeJson()) as Record<string, unknown>
  } catch (err: unknown) {
    throw toF8Error(err)
  }
}

function renameKey(
  obj: Record<string, unknown>,
  from: string,
  to: string
): void {
  if (from in obj && !(to in obj)) {
    const val = obj[from]
    delete obj[from]
    if (val !== undefined) {
      obj[to] = val
    }
  }
}

function stringifyTables(tables: unknown): string {
  if (!Array.isArray(tables)) {
    return stringifyStrict(tables, null)
  }
  const parts: string[] = []
  for (let i = 0; i < tables.length; i++) {
    const table: unknown = tables[i]
    const tableId =
      typeof table === "object" &&
      table !== null &&
      !Array.isArray(table) &&
      typeof (table as Record<string, unknown>).id === "string"
        ? ((table as Record<string, unknown>).id as string)
        : null
    parts.push(stringifyStrict(table, tableId))
  }
  return `[${parts.join(",")}]`
}

function normalizeManifest(manifest: ProjectManifestInput): unknown {
  const rawManifest: unknown = manifest
  if (
    typeof rawManifest !== "object" ||
    rawManifest === null ||
    Array.isArray(rawManifest)
  ) {
    return rawManifest
  }
  const rawSheets: unknown = manifest.sheets
  const sheets = Array.isArray(rawSheets)
    ? manifest.sheets.map((sheet: SheetSpecInput) => {
        if (
          typeof sheet !== "object" ||
          sheet === null ||
          Array.isArray(sheet)
        ) {
          return sheet
        }
        const normSheet: Record<string, unknown> = { ...sheet }
        renameKey(normSheet, "tabColor", "tab_color")
        renameKey(normSheet, "freezePanes", "freeze_panes")
        renameKey(normSheet, "showGridlines", "show_gridlines")
        if (
          typeof normSheet.layout === "object" &&
          normSheet.layout !== null &&
          !Array.isArray(normSheet.layout)
        ) {
          const layoutObj: Record<string, unknown> = {
            ...(normSheet.layout as Record<string, unknown>),
          }
          renameKey(layoutObj, "colWidth", "col_width")
          normSheet.layout = layoutObj
        }
        if (
          typeof normSheet.print === "object" &&
          normSheet.print !== null &&
          !Array.isArray(normSheet.print)
        ) {
          const printObj: Record<string, unknown> = {
            ...(normSheet.print as Record<string, unknown>),
          }
          renameKey(printObj, "paperSize", "paper_size")
          renameKey(printObj, "centerHorizontally", "center_horizontally")
          normSheet.print = printObj
        }
        if (Array.isArray(normSheet.bands)) {
          normSheet.bands = normSheet.bands.map((band: unknown) => {
            if (
              typeof band !== "object" ||
              band === null ||
              Array.isArray(band)
            ) {
              return band
            }
            const normBand: Record<string, unknown> = {
              ...(band as Record<string, unknown>),
            }
            renameKey(normBand, "laneGap", "lane_gap")
            renameKey(normBand, "pageBreakBefore", "page_break_before")
            if (Array.isArray(normBand.lanes)) {
              normBand.lanes = normBand.lanes.map((lane: unknown) => {
                if (
                  typeof lane !== "object" ||
                  lane === null ||
                  Array.isArray(lane)
                ) {
                  return lane
                }
                const normLane: Record<string, unknown> = {
                  ...(lane as Record<string, unknown>),
                }
                renameKey(normLane, "tableGap", "table_gap")
                return normLane
              })
            }
            return normBand
          })
        }
        return normSheet
      })
    : rawSheets

  const res: Record<string, unknown> = {
    model_name: manifest.modelName,
    sheets,
  }
  if (manifest.theme !== undefined) {
    res.theme = manifest.theme
  }
  return res
}

function normalizeTables(tables: readonly TableSpecInput[]): unknown {
  const rawTables: unknown = tables
  if (!Array.isArray(rawTables)) {
    return rawTables
  }
  return tables.map((t) => {
    if (typeof t !== "object" || t === null || Array.isArray(t)) {
      return t
    }
    const normTable: Record<string, unknown> = { ...t }
    const rawSubtitles: unknown = t.subtitles
    if (Array.isArray(rawSubtitles)) {
      if (t.subtitles !== undefined && t.subtitles.length > 0) {
        normTable.subtitles = [...t.subtitles]
      } else {
        delete normTable.subtitles
      }
    }
    if (typeof t.currency === "string") {
      normTable.currency = t.currency.toLowerCase()
    }
    const rawColumns: unknown = t.columns
    if (Array.isArray(rawColumns)) {
      normTable.columns = t.columns.map((c) => {
        if (
          typeof c === "object" &&
          c !== null &&
          !Array.isArray(c) &&
          c.kind === "data" &&
          typeof c.currency === "string"
        ) {
          return {
            ...c,
            currency: c.currency.toLowerCase(),
          }
        }
        return c
      })
    }
    const rawRows: unknown = t.rows
    if (Array.isArray(rawRows)) {
      normTable.rows = t.rows.map((r) => {
        if (typeof r !== "object" || r === null || Array.isArray(r)) {
          return r
        }
        if (r.kind === "sectionHeader") {
          return {
            ...r,
            kind: "section_header",
          }
        }
        if (r.kind === "data") {
          let normRow: Record<string, unknown> | null = null
          if (typeof r.currency === "string") {
            normRow = {
              ...r,
              currency: r.currency.toLowerCase(),
            }
          }
          if (
            typeof r.cells === "object" &&
            r.cells !== null &&
            !Array.isArray(r.cells)
          ) {
            const normCells: Record<string, unknown> = {}
            let cellsModified = false
            for (const [colId, cell] of Object.entries(r.cells)) {
              if (
                typeof cell === "object" &&
                cell !== null &&
                !Array.isArray(cell)
              ) {
                const normalized = normalizeDetailedCellObject(cell)
                normCells[colId] = normalized.cell
                if (normalized.modified) {
                  cellsModified = true
                }
              } else {
                normCells[colId] = cell
              }
            }
            if (cellsModified) {
              normRow = {
                ...(normRow ?? r),
                cells: normCells,
              }
            }
          }
          if (normRow !== null) {
            return normRow
          }
        }
        return r
      })
    }
    return normTable
  })
}

export function compile(
  manifest: ProjectManifestInput,
  tables: readonly TableSpecInput[]
): CompiledModel {
  try {
    const manifestJson = stringifyStrict(normalizeManifest(manifest), null)
    const tablesJson = stringifyTables(normalizeTables(tables))
    const model = compileWasm(manifestJson, tablesJson)
    return new CompiledModel(model)
  } catch (err: unknown) {
    throw toF8Error(err)
  }
}
