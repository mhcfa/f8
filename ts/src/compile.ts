import { toF8Error } from "./errors.js"
import { stringifyStrict } from "./json.js"
import { CompiledModel } from "./model.js"
import type {
  DetailedCellInput,
  ProjectManifestInput,
  TableSpecInput,
} from "./types.js"
import { isPlainObject } from "./validation.js"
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
  if (Object.hasOwn(obj, from) && !Object.hasOwn(obj, to)) {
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
      isPlainObject(table) && typeof table.id === "string" ? table.id : null
    parts.push(stringifyStrict(table, tableId))
  }
  return `[${parts.join(",")}]`
}

function normalizeManifest(manifest: ProjectManifestInput): unknown {
  const rawManifest: unknown = manifest
  if (!isPlainObject(rawManifest)) {
    return rawManifest
  }
  const res: Record<string, unknown> = { ...rawManifest }
  renameKey(res, "modelName", "model_name")
  if (Array.isArray(res.sheets)) {
    res.sheets = res.sheets.map((sheet: unknown) => {
      if (!isPlainObject(sheet)) {
        return sheet
      }
      const normSheet: Record<string, unknown> = { ...sheet }
      renameKey(normSheet, "tabColor", "tab_color")
      renameKey(normSheet, "freezePanes", "freeze_panes")
      renameKey(normSheet, "showGridlines", "show_gridlines")
      if (isPlainObject(normSheet.layout)) {
        const layoutObj: Record<string, unknown> = { ...normSheet.layout }
        renameKey(layoutObj, "colWidth", "col_width")
        normSheet.layout = layoutObj
      }
      if (isPlainObject(normSheet.print)) {
        const printObj: Record<string, unknown> = { ...normSheet.print }
        renameKey(printObj, "paperSize", "paper_size")
        renameKey(printObj, "centerHorizontally", "center_horizontally")
        normSheet.print = printObj
      }
      if (Array.isArray(normSheet.bands)) {
        normSheet.bands = normSheet.bands.map((band: unknown) => {
          if (!isPlainObject(band)) {
            return band
          }
          const normBand: Record<string, unknown> = { ...band }
          renameKey(normBand, "laneGap", "lane_gap")
          renameKey(normBand, "pageBreakBefore", "page_break_before")
          if (Array.isArray(normBand.lanes)) {
            normBand.lanes = normBand.lanes.map((lane: unknown) => {
              if (!isPlainObject(lane)) {
                return lane
              }
              const normLane: Record<string, unknown> = { ...lane }
              renameKey(normLane, "tableGap", "table_gap")
              return normLane
            })
          }
          return normBand
        })
      }
      return normSheet
    })
  }
  return res
}

function normalizeTables(tables: readonly TableSpecInput[]): unknown {
  const rawTables: unknown = tables
  if (!Array.isArray(rawTables)) {
    return rawTables
  }
  return tables.map((t) => {
    if (!isPlainObject(t)) {
      return t
    }
    const normTable: Record<string, unknown> = { ...t }
    const rawSubtitles: unknown = t.subtitles
    if (Array.isArray(rawSubtitles)) {
      if (rawSubtitles.length > 0) {
        normTable.subtitles = [...rawSubtitles]
      } else {
        delete normTable.subtitles
      }
    }
    if (typeof t.currency === "string") {
      normTable.currency = t.currency.toLowerCase()
    }
    const rawColumns: unknown = t.columns
    if (Array.isArray(rawColumns)) {
      normTable.columns = rawColumns.map((c: unknown) => {
        if (
          isPlainObject(c) &&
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
      normTable.rows = rawRows.map((r: unknown) => {
        if (!isPlainObject(r)) {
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
          if (isPlainObject(r.cells)) {
            const normCells: Record<string, unknown> = {}
            let cellsModified = false
            for (const [colId, cell] of Object.entries(r.cells)) {
              if (isPlainObject(cell)) {
                const normalized = normalizeDetailedCellObject(
                  cell as DetailedCellInput
                )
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
