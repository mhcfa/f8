import { execFileSync, spawnSync } from "node:child_process"
import {
  existsSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs"
import { tmpdir } from "node:os"
import { join, resolve } from "node:path"
import { fileURLToPath, pathToFileURL } from "node:url"

import { describe, expect, it, vi } from "vitest"

import * as f8 from "../src/index.js"
import * as wasmMod from "../wasm/f8_wasm.js"
import { version as wasmVersion } from "../wasm/f8_wasm.js"

const REPO_ROOT = resolve(fileURLToPath(new URL("../..", import.meta.url)))
const TS_SRC_DIR = join(REPO_ROOT, "ts", "src")
const DIST_SRC_DIR = join(REPO_ROOT, "dist", "src")
const DIST_WASM_DIR = join(REPO_ROOT, "dist", "wasm")
const TSC_BIN = join(REPO_ROOT, "node_modules", "typescript", "bin", "tsc")

function ensureDistBuilt(): void {
  const required = [
    join(DIST_SRC_DIR, "index.js"),
    join(DIST_SRC_DIR, "index.d.ts"),
    join(DIST_SRC_DIR, "audit.d.ts"),
    join(DIST_SRC_DIR, "model.d.ts"),
    join(DIST_SRC_DIR, "wasm.js"),
    join(DIST_SRC_DIR, "wasm.d.ts"),
    join(DIST_WASM_DIR, "f8_wasm_bg.wasm"),
    join(DIST_WASM_DIR, "version.js"),
    join(DIST_WASM_DIR, "version.d.ts"),
  ]
  if (required.some((path) => !existsSync(path))) {
    execFileSync("pnpm", ["build:ts"], { cwd: REPO_ROOT, stdio: "pipe" })
  }
}

function stripComments(source: string): string {
  return source
    .replace(/\/\*[\s\S]*?\*\//g, "")
    .replace(/(^|[^:\\])\/\/[^\n]*/g, "$1")
}

function isTypeOnlyNamedSpecifiers(specifiers: string): boolean {
  const parts = specifiers
    .split(",")
    .map((part) => part.trim())
    .filter((part) => part.length > 0)
  return parts.length > 0 && parts.every((part) => /^type\s+/.test(part))
}

function extractRuntimeLocalSpecifiers(source: string): string[] {
  const cleaned = stripComments(source)
  const specifiers: string[] = []

  // Static import / export-from statements (including multiline)
  const fromPattern =
    /(?:^|[\n;])\s*(import|export)\s+(?!type\b)([\s\S]*?)\s+from\s+["'](\.[^"']+)["']/g
  for (const match of cleaned.matchAll(fromPattern)) {
    const clause = (match[2] ?? "").trim()
    const target = match[3]
    if (target === undefined) {
      continue
    }
    if (clause.startsWith("{") && clause.endsWith("}")) {
      const inner = clause.slice(1, -1)
      if (isTypeOnlyNamedSpecifiers(inner)) {
        continue
      }
    }
    specifiers.push(target)
  }

  // Side-effect imports: import "./foo.js"
  const sideEffectPattern = /(?:^|[\n;])\s*import\s+["'](\.[^"']+)["']/g
  for (const match of cleaned.matchAll(sideEffectPattern)) {
    const target = match[1]
    if (target !== undefined) {
      specifiers.push(target)
    }
  }

  return specifiers
}

function findRuntimeImportCycles(srcDir: string): string[][] {
  const files = readdirSync(srcDir)
    .filter((name) => name.endsWith(".ts") && !name.endsWith(".d.ts"))
    .sort()
  const fileSet = new Set(files)
  const graph = new Map<string, string[]>()

  for (const file of files) {
    const source = readFileSync(join(srcDir, file), "utf-8")
    const deps: string[] = []
    for (const spec of extractRuntimeLocalSpecifiers(source)) {
      if (!spec.startsWith("./")) {
        continue
      }
      const normalized = spec.slice(2).replace(/\.js$/, ".ts")
      if (fileSet.has(normalized)) {
        deps.push(normalized)
      }
    }
    graph.set(file, deps)
  }

  const state = new Map<string, "visiting" | "visited">()
  const stack: string[] = []
  const cycles: string[][] = []

  function dfs(node: string): void {
    state.set(node, "visiting")
    stack.push(node)
    for (const next of graph.get(node) ?? []) {
      const nextState = state.get(next)
      if (nextState === "visiting") {
        const start = stack.indexOf(next)
        cycles.push([...stack.slice(start), next])
      } else if (nextState === undefined) {
        dfs(next)
      }
    }
    stack.pop()
    state.set(node, "visited")
  }

  for (const file of files) {
    if (!state.has(file)) {
      dfs(file)
    }
  }

  return cycles
}

describe("TypeScript SDK module hygiene and runtime safety", () => {
  it("has zero runtime ESM import cycles across ts/src/*.ts", () => {
    const cycles = findRuntimeImportCycles(TS_SRC_DIR)
    expect(cycles).toEqual([])
  })

  it("preserves all public runtime exports from ts/src/index.ts", () => {
    expect(typeof f8.compile).toBe("function")
    expect(typeof f8.defaultTheme).toBe("function")
    expect(typeof f8.ensureInitSync).toBe("function")
    expect(typeof f8.init).toBe("function")
    expect(typeof f8.unboxCellValue).toBe("function")
    expect(typeof f8.VERSION).toBe("string")
    expect(typeof f8.Cell).toBe("function")
    expect(typeof f8.cf).toBe("object")
    expect(typeof f8.cf.cellIs).toBe("function")
    expect(typeof f8.cf.colorScale).toBe("function")
    expect(typeof f8.cf.lowest).toBe("function")
    expect(typeof f8.cf.highest).toBe("function")
    expect(typeof f8.cf.number).toBe("function")
    expect(typeof f8.cf.percentile).toBe("function")
    expect(typeof f8.Model).toBe("function")
    expect(typeof f8.Sheet).toBe("function")
    expect(typeof f8.Table).toBe("function")
    expect(typeof f8.CheckReport).toBe("function")
    expect("createCheckReport" in f8).toBe(false)
    expect("renderCheckReportMarkdown" in f8).toBe(false)
    expect("renderCheckReportMarkdown" in wasmMod).toBe(false)
    expect(typeof f8.TableAuditor).toBe("function")
    expect(typeof f8.CompiledModel).toBe("function")
    expect(typeof f8.RecomputedModel).toBe("function")
    expect(typeof f8.F8Error).toBe("function")
    expect(typeof f8.CycleDetectedError).toBe("function")
    expect(typeof f8.ReferenceResolutionError).toBe("function")
    expect(typeof f8.SpecificationError).toBe("function")
    expect(typeof f8.FormulaParseError).toBe("function")
    expect(typeof f8.InspectionError).toBe("function")
    expect(typeof f8.EmissionError).toBe("function")
  })

  it("does not pollute global SymbolConstructor in ts/src/model.ts", () => {
    const modelSource = readFileSync(join(TS_SRC_DIR, "model.ts"), "utf-8")
    expect(modelSource).not.toMatch(/\bdeclare\s+global\b/)
    expect(modelSource).not.toMatch(/\binterface\s+SymbolConstructor\b/)
  })

  it("does not define a literal 'undefined' prototype method when Symbol.dispose is unavailable", async () => {
    const RealSymbol = globalThis.Symbol
    const FakeSymbol = function FakeSymbol(
      description?: string | number
    ): symbol {
      return RealSymbol(description)
    }
    for (const key of Reflect.ownKeys(RealSymbol)) {
      if (
        key === "dispose" ||
        key === "length" ||
        key === "name" ||
        key === "prototype"
      ) {
        continue
      }
      const desc = Object.getOwnPropertyDescriptor(RealSymbol, key)
      if (desc !== undefined) {
        Object.defineProperty(FakeSymbol, key, desc)
      }
    }

    vi.resetModules()
    Object.defineProperty(globalThis, "Symbol", {
      value: FakeSymbol,
      writable: true,
      configurable: true,
    })
    try {
      const modelMod = await import("../src/model.js")
      expect(Object.hasOwn(modelMod.CompiledModel.prototype, "undefined")).toBe(
        false
      )
      expect(
        Object.hasOwn(modelMod.RecomputedModel.prototype, "undefined")
      ).toBe(false)
      expect(
        Object.hasOwn(modelMod.CompiledModel.prototype, RealSymbol.dispose)
      ).toBe(false)
      expect(
        Object.hasOwn(modelMod.RecomputedModel.prototype, RealSymbol.dispose)
      ).toBe(false)
    } finally {
      Object.defineProperty(globalThis, "Symbol", {
        value: RealSymbol,
        writable: true,
        configurable: true,
      })
      vi.resetModules()
    }
  })

  it("attaches non-enumerable [Symbol.dispose] and supports explicit resource management (using)", () => {
    const compiledDesc = Object.getOwnPropertyDescriptor(
      f8.CompiledModel.prototype,
      Symbol.dispose
    )
    const recomputedDesc = Object.getOwnPropertyDescriptor(
      f8.RecomputedModel.prototype,
      Symbol.dispose
    )
    expect(compiledDesc?.enumerable).toBe(false)
    expect(typeof compiledDesc?.value).toBe("function")
    expect(recomputedDesc?.enumerable).toBe(false)
    expect(typeof recomputedDesc?.value).toBe("function")

    const m = new f8.Model({ name: "UsingDisposal" })
    const t = m.addSheet("Main").addTable("T", "Table")
    t.addColumn("c1", { role: "measure", header: "Val" })
    t.addRow("r1", { cells: { c1: 10.0 } })

    let escapedCompiled: f8.CompiledModel
    let escapedRecomputed: f8.RecomputedModel
    {
      using compiled = m.compile()
      using recomputed = compiled.recompute({ 'T["r1", "c1"]': 25.0 })
      expect(compiled.num("T", "r1", "c1")).toBe(10.0)
      expect(recomputed.num("T", "r1", "c1")).toBe(25.0)
      escapedCompiled = compiled
      escapedRecomputed = recomputed
    }

    expect(() => escapedCompiled.num("T", "r1", "c1")).toThrow(f8.F8Error)
    expect(() => escapedRecomputed.num("T", "r1", "c1")).toThrow(f8.F8Error)
  })

  it("exposes immutable VERSION matching package.json and WASM core before init()", () => {
    const pkg = JSON.parse(
      readFileSync(join(REPO_ROOT, "package.json"), "utf-8")
    ) as { readonly version: string }

    f8.ensureInitSync()
    expect(f8.VERSION).toBe(pkg.version)
    expect(f8.VERSION).toBe(wasmVersion())

    // ESM const binding must reject mutation attempts
    expect(() => {
      ;(f8 as { VERSION: string }).VERSION = "0.0.0-mutated"
    }).toThrow(TypeError)

    // Verify source does not declare mutable `export let VERSION`
    const wasmSource = readFileSync(join(TS_SRC_DIR, "wasm.ts"), "utf-8")
    expect(wasmSource).not.toMatch(/\bexport\s+let\s+VERSION\b/)

    ensureDistBuilt()

    const distIndexPath = join(DIST_SRC_DIR, "index.js")
    const distWasmVersionPath = join(DIST_WASM_DIR, "version.js")
    const distWasmDtsPath = join(DIST_SRC_DIR, "wasm.d.ts")
    const distAuditDtsPath = join(DIST_SRC_DIR, "audit.d.ts")
    const distModelDtsPath = join(DIST_SRC_DIR, "model.d.ts")

    expect(existsSync(distWasmVersionPath)).toBe(true)

    const wasmDts = readFileSync(distWasmDtsPath, "utf-8")
    expect(wasmDts).toMatch(/\bexport\s+declare\s+const\s+VERSION:\s*string\b/)
    expect(wasmDts).not.toMatch(/\bexport\s+declare\s+let\s+VERSION\b/)
    expect(wasmDts).not.toContain("renderCheckReportMarkdown")

    const auditDts = readFileSync(distAuditDtsPath, "utf-8")
    expect(auditDts).toContain("private constructor();")

    const modelDts = readFileSync(distModelDtsPath, "utf-8")
    expect(modelDts).not.toMatch(/\bdeclare\s+global\b/)
    expect(modelDts).not.toMatch(/\binterface\s+SymbolConstructor\b/)

    // Simulate browser environment (no Node process) against built public entrypoint
    const distWasmBgPath = join(DIST_WASM_DIR, "f8_wasm_bg.wasm")
    const script = [
      'import { readFileSync } from "node:fs";',
      `const wasmBytes = new Uint8Array(readFileSync(${JSON.stringify(distWasmBgPath)}));`,
      'Object.defineProperty(globalThis, "process", { value: undefined, configurable: true, writable: true });',
      `const mod = await import(${JSON.stringify(pathToFileURL(distIndexPath).href)});`,
      'const manifest = { modelName: "BrowserModel", sheets: [{ name: "Main", bands: [{ lanes: [{ tables: ["T"] }] }] }] };',
      'const tables = [{ id: "T", title: "T", columns: [{ kind: "data", id: "c1", headers: ["Val"] }], rows: [{ kind: "data", id: "r1", cells: { c1: 42 } }] }];',
      "function capture(fn) { try { fn(); return null; } catch (err) { return err; } }",
      "const preSyncErr = capture(() => mod.ensureInitSync());",
      "const preCompileErr = capture(() => mod.compile(manifest, tables));",
      "await mod.init(wasmBytes);",
      "mod.ensureInitSync();",
      "const compiled = mod.compile(manifest, tables);",
      "let val, xlsxLen, xlsxMagic, saveErr;",
      "try {",
      '  val = compiled.num("T", "r1", "c1");',
      "  const xlsx = compiled.emitWorkbook();",
      "  xlsxLen = xlsx.byteLength;",
      "  xlsxMagic = Array.from(xlsx.subarray(0, 4));",
      '  saveErr = capture(() => compiled.save("out.xlsx"));',
      "} finally {",
      "  compiled.dispose();",
      "}",
      "console.log(JSON.stringify({",
      "  version: mod.VERSION,",
      "  hasCompile: typeof mod.compile === 'function',",
      "  hasInit: typeof mod.init === 'function',",
      "  preSyncIsBaseF8: preSyncErr instanceof mod.F8Error && preSyncErr.constructor === mod.F8Error,",
      "  preSyncMsg: preSyncErr instanceof Error ? preSyncErr.message : String(preSyncErr),",
      "  preCompileIsBaseF8: preCompileErr instanceof mod.F8Error && preCompileErr.constructor === mod.F8Error,",
      "  preCompileMsg: preCompileErr instanceof Error ? preCompileErr.message : String(preCompileErr),",
      "  val,",
      "  xlsxLen,",
      "  xlsxMagic,",
      "  saveIsEmission: saveErr instanceof mod.EmissionError && saveErr instanceof mod.F8Error && saveErr.constructor === mod.EmissionError,",
      "  saveMsg: saveErr instanceof Error ? saveErr.message : String(saveErr),",
      "  saveCauseMsg: saveErr instanceof Error && saveErr.cause instanceof Error ? saveErr.cause.message : null,",
      "}));",
    ].join("\n")
    const res = spawnSync(
      process.execPath,
      ["--input-type=module", "-e", script],
      {
        encoding: "utf-8",
      }
    )
    expect(res.status).toBe(0)
    expect(res.stderr).toBe("")
    const browserResult = JSON.parse(res.stdout.trim()) as {
      version: string
      hasCompile: boolean
      hasInit: boolean
      preSyncIsBaseF8: boolean
      preSyncMsg: string
      preCompileIsBaseF8: boolean
      preCompileMsg: string
      val: number
      xlsxLen: number
      xlsxMagic: number[]
      saveIsEmission: boolean
      saveMsg: string
      saveCauseMsg: string | null
    }
    expect(browserResult.version).toBe(pkg.version)
    expect(browserResult.hasCompile).toBe(true)
    expect(browserResult.hasInit).toBe(true)
    expect(browserResult.preSyncIsBaseF8).toBe(true)
    expect(browserResult.preSyncMsg).toContain(
      "Synchronous WASM initialization requires Node.js, Bun, or Deno; call await init() in browser environments"
    )
    expect(browserResult.preCompileIsBaseF8).toBe(true)
    expect(browserResult.preCompileMsg).toContain(
      "Synchronous WASM initialization requires Node.js, Bun, or Deno; call await init() in browser environments"
    )
    expect(browserResult.val).toBe(42)
    expect(browserResult.xlsxLen).toBeGreaterThan(1000)
    expect(browserResult.xlsxMagic).toEqual([0x50, 0x4b, 0x03, 0x04])
    expect(browserResult.saveIsEmission).toBe(true)
    expect(browserResult.saveMsg).toContain(
      "Failed to save workbook to 'out.xlsx'"
    )
    expect(browserResult.saveCauseMsg).toBe(
      "save() requires filesystem support (node:fs)"
    )
  })

  it.each([
    { label: "ESNext,DOM", lib: ["ESNext", "DOM"] },
    { label: "ES2022,DOM", lib: ["ES2022", "DOM"] },
  ])(
    "emitted declarations typecheck cleanly with skipLibCheck: false under $label",
    ({ lib }) => {
      ensureDistBuilt()
      const tempDir = mkdtempSync(join(tmpdir(), "f8-tsc-consumer-"))
      try {
        const indexImport = join(DIST_SRC_DIR, "index.js").replace(/\\/g, "/")
        const modelImport = join(DIST_SRC_DIR, "model.js").replace(/\\/g, "/")
        const consumerSource = [
          `import { CheckReport, compile, init, VERSION, type CompiledModel, type RecomputedModel } from ${JSON.stringify(indexImport)}`,
          `import type { CompiledModel as DirectCompiledModel, RecomputedModel as DirectRecomputedModel } from ${JSON.stringify(modelImport)}`,
          "",
          "export function verifyDisposableConsumer(",
          "  m: CompiledModel & DirectCompiledModel,",
          "  r: RecomputedModel & DirectRecomputedModel",
          "): string {",
          "  const d1: Disposable = m",
          "  const d2: Disposable = r",
          "  using _m = d1",
          "  using _r = d2",
          "  const report: CheckReport = m.check()",
          "  const isReport = report instanceof CheckReport",
          "  void isReport",
          "  void report.toMarkdown()",
          "  void report.toJSON()",
          "  void compile",
          "  void init",
          "  return VERSION",
          "}",
          "",
        ].join("\n")

        const tsconfig = {
          compilerOptions: {
            target: "ES2022",
            lib,
            module: "NodeNext",
            moduleResolution: "NodeNext",
            strict: true,
            noEmit: true,
            skipLibCheck: false,
          },
          include: ["consumer.ts"],
        }

        writeFileSync(join(tempDir, "consumer.ts"), consumerSource, "utf-8")
        const tsconfigPath = join(tempDir, "tsconfig.json")
        writeFileSync(
          tsconfigPath,
          `${JSON.stringify(tsconfig, null, 2)}\n`,
          "utf-8"
        )

        const res = spawnSync(process.execPath, [TSC_BIN, "-p", tsconfigPath], {
          encoding: "utf-8",
        })
        expect(res.stdout).toBe("")
        expect(res.stderr).toBe("")
        expect(res.status).toBe(0)
      } finally {
        rmSync(tempDir, { recursive: true, force: true })
      }
    }
  )
})
