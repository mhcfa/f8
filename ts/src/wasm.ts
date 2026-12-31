import { F8Error, toF8Error } from "./errors.js"
import { stringifyStrict } from "./json.js"
import type { WasmCompiledModelBinding } from "./model.js"
import type {
  CellValueDict,
  CurrencyCode,
  FormatDefaults,
  FormatPreset,
} from "./types.js"
import initWasm, {
  compile as wasmCompile,
  defaultTheme as wasmDefaultTheme,
  formatCellValue as wasmFormatCellValue,
  initSync as initWasmSync,
  renderCheckReportMarkdown as wasmRenderCheckReportMarkdown,
  type InitInput,
  type InitOutput,
} from "../wasm/f8_wasm.js"
import { VERSION as PACKAGE_VERSION } from "../wasm/version.js"

export interface CellFormatRequest {
  readonly value: CellValueDict | undefined
  readonly format: FormatPreset | null | undefined
  readonly decimals: number | null | undefined
  readonly currency: CurrencyCode | null | undefined
  readonly unit: string
  readonly formatDefaults: FormatDefaults | null | undefined
}

let initialized = false
let autoInitError: unknown = null

function getNodeFs(): typeof import("node:fs") | undefined {
  if (
    typeof process !== "undefined" &&
    typeof process.getBuiltinModule === "function"
  ) {
    return process.getBuiltinModule("node:fs")
  }
  return undefined
}

function findWasmPath(fs: typeof import("node:fs")): URL {
  const primary = new URL("../wasm/f8_wasm_bg.wasm", import.meta.url)
  const candidates = [
    primary,
    new URL("./wasm/f8_wasm_bg.wasm", import.meta.url),
    new URL("./f8_wasm_bg.wasm", import.meta.url),
  ]
  for (const url of candidates) {
    if (fs.existsSync(url)) {
      return url
    }
  }
  return primary
}

function isNodeLikeEnvironment(): boolean {
  return (
    typeof process !== "undefined" &&
    process !== null &&
    typeof process.versions === "object" &&
    process.versions !== null &&
    (Boolean(process.versions.node) ||
      Boolean(process.versions.bun) ||
      Boolean((process.versions as Record<string, unknown>).deno))
  )
}

// Module-load auto-initialization only runs in server runtimes (Node.js, Bun, Deno)
if (isNodeLikeEnvironment()) {
  try {
    const fs = getNodeFs()
    if (!fs) {
      throw new Error("node:fs builtin module unavailable")
    }
    const wasmPath = findWasmPath(fs)
    const bytes = fs.readFileSync(wasmPath)
    initWasmSync({ module: bytes })
    initialized = true
  } catch (err: unknown) {
    // If auto-init cannot locate or load the wasm binary at import time,
    // record the error; explicit ensureInitSync() will report it with cause.
    autoInitError = err
  }
}

export const VERSION: string = PACKAGE_VERSION

export function ensureInitSync(): void {
  if (initialized) {
    return
  }
  try {
    const fs = getNodeFs()
    if (!fs) {
      throw new Error(
        "Synchronous WASM initialization requires Node.js, Bun, or Deno; call await init() in browser environments"
      )
    }
    const wasmPath = findWasmPath(fs)
    const bytes = fs.readFileSync(wasmPath)
    initWasmSync({ module: bytes })
    initialized = true
    autoInitError = null
  } catch (err: unknown) {
    const causeErr = autoInitError ?? err
    const msg = causeErr instanceof Error ? causeErr.message : String(causeErr)
    throw new F8Error(
      `Failed to synchronously initialize WASM core module: ${msg}`,
      {
        cause: causeErr,
      }
    )
  }
}

export async function init(
  moduleOrPath?: InitInput | Promise<InitInput>
): Promise<InitOutput> {
  const options =
    moduleOrPath !== undefined ? { module_or_path: moduleOrPath } : undefined
  const res = await initWasm(options)
  initialized = true
  autoInitError = null
  return res
}

export function defaultThemeJson(): string {
  ensureInitSync()
  try {
    return wasmDefaultTheme()
  } catch (err: unknown) {
    throw toF8Error(err)
  }
}

export function compileWasm(
  manifestJson: string,
  tablesJson: string
): WasmCompiledModelBinding {
  ensureInitSync()
  try {
    return wasmCompile(manifestJson, tablesJson)
  } catch (err: unknown) {
    throw toF8Error(err)
  }
}

export function formatCellValue(req: CellFormatRequest): string {
  ensureInitSync()
  const payload: Record<string, unknown> = {
    unit: req.unit,
    format_defaults:
      req.formatDefaults !== null && req.formatDefaults !== undefined
        ? {
            currency_decimals: req.formatDefaults.currencyDecimals,
            number_decimals: req.formatDefaults.numberDecimals,
            percentage_decimals: req.formatDefaults.percentageDecimals,
            multiple_decimals: req.formatDefaults.multipleDecimals,
            basis_points_decimals: req.formatDefaults.basisPointsDecimals,
          }
        : null,
  }
  if (req.value !== undefined) {
    payload.value = req.value
  }
  if (req.format !== undefined) {
    payload.format = req.format
  }
  if (req.decimals !== undefined) {
    payload.decimals = req.decimals
  }
  if (req.currency !== undefined) {
    payload.currency = req.currency
  }
  try {
    return wasmFormatCellValue(stringifyStrict(payload))
  } catch (err: unknown) {
    throw toF8Error(err)
  }
}

export function renderCheckReportMarkdown(reportJson: string): string {
  ensureInitSync()
  try {
    return wasmRenderCheckReportMarkdown(reportJson)
  } catch (err: unknown) {
    throw toF8Error(err)
  }
}
