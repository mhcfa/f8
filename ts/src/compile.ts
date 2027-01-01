import { SpecificationError, toF8Error } from "./errors.js"
import {
  assertPlainArrayForJson,
  assertPlainObjectForJson,
  stringifyStrict,
} from "./json.js"
import { CompiledModel } from "./model.js"
import type { ProjectManifestInput, TableSpecInput } from "./types.js"
import { isPlainObject } from "./validation.js"
import { compileWasm, defaultThemeJson } from "./wasm.js"

const COMPILE_STRINGIFY_OPTIONS = { omitUndefinedProperties: true } as const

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
  if (!Object.hasOwn(obj, from)) {
    return
  }
  const fromVal = obj[from]
  const hasTo = Object.hasOwn(obj, to)
  const toVal = hasTo ? obj[to] : undefined

  if (fromVal === undefined) {
    delete obj[from]
    if (hasTo && toVal === undefined) {
      delete obj[to]
    }
    return
  }

  if (!hasTo || toVal === undefined) {
    delete obj[from]
    obj[to] = fromVal
  }
}

function stringifyTables(tables: unknown): string {
  if (!Array.isArray(tables)) {
    return stringifyStrict(tables, null, COMPILE_STRINGIFY_OPTIONS)
  }
  assertPlainArrayForJson(tables, null)
  const parts: string[] = []
  for (let i = 0; i < tables.length; i++) {
    if (!Object.hasOwn(tables, i)) {
      const msg = "invalid type: undefined, expected a JSON-serializable value"
      throw new SpecificationError(msg, null, msg)
    }
    const table: unknown = tables[i]
    const tableId =
      isPlainObject(table) && typeof table.id === "string" ? table.id : null
    parts.push(stringifyStrict(table, tableId, COMPILE_STRINGIFY_OPTIONS))
  }
  return `[${parts.join(",")}]`
}

function normalizeManifest(manifest: ProjectManifestInput): unknown {
  const rawManifest: unknown = manifest
  if (!isPlainObject(rawManifest)) {
    return rawManifest
  }
  assertPlainObjectForJson(rawManifest, null)
  const res: Record<string, unknown> = { ...rawManifest }
  renameKey(res, "modelName", "model_name")
  if (Array.isArray(res.sheets)) {
    assertPlainArrayForJson(res.sheets, null)
    res.sheets = res.sheets.map((sheet: unknown) => {
      if (!isPlainObject(sheet)) {
        return sheet
      }
      assertPlainObjectForJson(sheet, null)
      const normSheet: Record<string, unknown> = { ...sheet }
      renameKey(normSheet, "tabColor", "tab_color")
      renameKey(normSheet, "freezePanes", "freeze_panes")
      renameKey(normSheet, "showGridlines", "show_gridlines")
      if (isPlainObject(normSheet.layout)) {
        assertPlainObjectForJson(normSheet.layout, null)
        const layoutObj: Record<string, unknown> = { ...normSheet.layout }
        renameKey(layoutObj, "colWidth", "col_width")
        normSheet.layout = layoutObj
      }
      if (isPlainObject(normSheet.print)) {
        assertPlainObjectForJson(normSheet.print, null)
        const printObj: Record<string, unknown> = { ...normSheet.print }
        renameKey(printObj, "paperSize", "paper_size")
        renameKey(printObj, "centerHorizontally", "center_horizontally")
        normSheet.print = printObj
      }
      if (Array.isArray(normSheet.bands)) {
        assertPlainArrayForJson(normSheet.bands, null)
        normSheet.bands = normSheet.bands.map((band: unknown) => {
          if (!isPlainObject(band)) {
            return band
          }
          assertPlainObjectForJson(band, null)
          const normBand: Record<string, unknown> = { ...band }
          renameKey(normBand, "laneGap", "lane_gap")
          renameKey(normBand, "pageBreakBefore", "page_break_before")
          if (Array.isArray(normBand.lanes)) {
            assertPlainArrayForJson(normBand.lanes, null)
            normBand.lanes = normBand.lanes.map((lane: unknown) => {
              if (!isPlainObject(lane)) {
                return lane
              }
              assertPlainObjectForJson(lane, null)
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
  assertPlainArrayForJson(rawTables, null)
  return rawTables.map((t: unknown) => {
    if (!isPlainObject(t)) {
      return t
    }
    const tableId = typeof t.id === "string" ? t.id : null
    assertPlainObjectForJson(t, tableId)
    const normTable: Record<string, unknown> = { ...t }
    const rawSubtitles: unknown = t.subtitles
    if (Array.isArray(rawSubtitles)) {
      assertPlainArrayForJson(rawSubtitles, tableId)
      if (rawSubtitles.length === 0) {
        delete normTable.subtitles
      }
    }
    const rawRows: unknown = t.rows
    if (Array.isArray(rawRows)) {
      assertPlainArrayForJson(rawRows, tableId)
      normTable.rows = rawRows.map((r: unknown) => {
        if (!isPlainObject(r)) {
          return r
        }
        if (r.kind === "sectionHeader") {
          assertPlainObjectForJson(r, tableId)
          return {
            ...r,
            kind: "section_header",
          }
        }
        if (isPlainObject(r.cells)) {
          assertPlainObjectForJson(r.cells, tableId)
          for (const [colId, cellVal] of Object.entries(r.cells)) {
            if (cellVal === undefined) {
              const msg = `Cell value for column '${colId}' cannot be undefined; use null for an explicit empty cell`
              throw new SpecificationError(msg, tableId, msg)
            }
          }
        }
        return r
      })
    }
    renameKey(normTable, "conditionalFormats", "conditional_formats")
    if (Array.isArray(normTable.conditional_formats)) {
      assertPlainArrayForJson(normTable.conditional_formats, tableId)
      normTable.conditional_formats = normTable.conditional_formats.map(
        (cfEntry: unknown) => {
          if (!isPlainObject(cfEntry)) {
            return cfEntry
          }
          assertPlainObjectForJson(cfEntry, tableId)
          const normEntry: Record<string, unknown> = { ...cfEntry }
          if (isPlainObject(normEntry.rule)) {
            assertPlainObjectForJson(normEntry.rule, tableId)
            const normRule: Record<string, unknown> = { ...normEntry.rule }
            renameKey(normRule, "stopIfTrue", "stop_if_true")
            normEntry.rule = normRule
          }
          return normEntry
        }
      )
    }
    return normTable
  })
}

export function compile(
  manifest: ProjectManifestInput,
  tables: readonly TableSpecInput[]
): CompiledModel {
  try {
    const manifestJson = stringifyStrict(
      normalizeManifest(manifest),
      null,
      COMPILE_STRINGIFY_OPTIONS
    )
    const tablesJson = stringifyTables(normalizeTables(tables))
    const model = compileWasm(manifestJson, tablesJson)
    return new CompiledModel(model)
  } catch (err: unknown) {
    throw toF8Error(err)
  }
}
