import { toF8Error } from "./errors.js"
import { stringifyStrict } from "./json.js"
import { CompiledModel } from "./model.js"
import type { ProjectManifestInput, TableSpecInput } from "./types.js"
import { isPlainObject } from "./validation.js"
import { compileWasm, defaultThemeJson } from "./wasm.js"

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
    const rawRows: unknown = t.rows
    if (Array.isArray(rawRows)) {
      normTable.rows = rawRows.map((r: unknown) => {
        if (isPlainObject(r) && r.kind === "sectionHeader") {
          return {
            ...r,
            kind: "section_header",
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
