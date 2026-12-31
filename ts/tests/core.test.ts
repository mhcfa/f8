import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs"
import { tmpdir } from "node:os"
import { join } from "node:path"
import { describe, expect, it } from "vitest"
import {
  Cell,
  compile,
  CycleDetectedError,
  defaultTheme,
  EmissionError,
  F8Error,
  FormulaParseError,
  InspectionError,
  Model,
  ReferenceResolutionError,
  SpecificationError,
  VERSION,
} from "../src/index.js"
import type { ProjectManifestInput, TableSpecInput } from "../src/types.js"

describe("WebAssembly Core Bindings and TypeScript SDK", () => {
  it("exposes package version and default corporate_navy theme", () => {
    const pkg = JSON.parse(
      readFileSync(new URL("../../package.json", import.meta.url), "utf-8")
    ) as { version: string; engines: { node: string } }
    expect(VERSION).toBe(pkg.version)
    expect(pkg.engines.node).toBe(">=22.3.0")
    const theme = defaultTheme()
    expect(theme).toBeTypeOf("object")
    expect(theme["name"]).toBe("corporate_navy")
    expect(theme["palette"]).toMatchObject({
      table_title_fill: "#0B1F36",
      total_border_color: "#0B1F36",
      input_text: "#0F40FF",
    })
    expect(theme["borders"]).toMatchObject({
      subtotal_border_top: "thin",
      total_border_top: "thin",
      total_border_bottom: "double",
      col_subtotal_border_left: "dashed",
      col_total_border_left: "thin",
      col_total_border_right: "none",
    })
  })

  it("supports deterministic WASM disposal via dispose() and [Symbol.dispose]()", () => {
    const m = new Model({ name: "DisposableModel" })
    const t = m.addSheet("Main").addTable("T", "Table")
    t.addColumn("c1", { role: "measure", header: "Val" })
    t.addRow("r1", { cells: { c1: 100.0 } })

    const compiled = m.compile()
    expect(compiled.num("T", "r1", "c1")).toBe(100.0)

    compiled.dispose()
    // Idempotent second call
    compiled.dispose()
    compiled[Symbol.dispose]()

    expect(() => compiled.summary()).toThrow(F8Error)
    expect(() => compiled.value("T", "r1", "c1")).toThrow(F8Error)
    expect(() => compiled.num("T", "r1", "c1")).toThrow(F8Error)
    expect(() => compiled.formatted("T", "r1", "c1")).toThrow(F8Error)
    expect(() => compiled.inspectCell("T", "r1", "c1")).toThrow(F8Error)
    expect(() => compiled.inspectTable("T")).toThrow(F8Error)
    expect(() => compiled.inspectSheet("Main")).toThrow(F8Error)
    expect(() => compiled.precedentsOf("T", "r1", "c1")).toThrow(F8Error)
    expect(() => compiled.dependentsOf("T", "r1", "c1")).toThrow(F8Error)
    expect(() => compiled.emitWorkbook()).toThrow(F8Error)
  })

  describe("Scenario 1: Nominal compilation, scalar lookup, and inspection", () => {
    const manifest: ProjectManifestInput = {
      modelName: "FinancialModel",
      theme: "corporate_navy",
      sheets: [
        {
          name: "BalanceSheet",
          bands: [{ lanes: [{ tables: ["PPE"] }] }],
        },
      ],
    }

    const ppeTable: TableSpecInput = {
      id: "PPE",
      title: "Property, Plant & Equipment",
      columns: [
        {
          kind: "data",
          id: "line_item",
          role: "descriptor",
          headers: ["Line Item"],
        },
        {
          kind: "data",
          id: "2024A",
          role: "measure",
          headers: ["2024A"],
          format: "currency",
          decimals: 1,
        },
        {
          kind: "data",
          id: "2025A",
          role: "measure",
          headers: ["2025A"],
          format: "currency",
          decimals: 1,
        },
      ],
      rows: [
        {
          kind: "data",
          id: "beg_balance",
          format: "currency",
          decimals: 1,
          cells: {
            line_item: "Beginning Balance",
            "2024A": 100.0,
          },
          expr: 'PPE["end_balance", col.prev(1)]',
        },
        {
          kind: "data",
          id: "capex",
          format: "currency",
          decimals: 1,
          cells: {
            line_item: "Capital Expenditures",
            "2024A": 20.0,
            "2025A": 20.0,
          },
        },
        {
          kind: "data",
          id: "depreciation",
          format: "currency",
          decimals: 1,
          cells: {
            line_item: "Depreciation",
            "2024A": 20.0,
            "2025A": 10.0,
          },
        },
        {
          kind: "data",
          id: "end_balance",
          format: "currency",
          decimals: 1,
          expr: 'PPE["beg_balance", @col] + PPE["capex", @col] - PPE["depreciation", @col]',
          cells: {
            line_item: "Ending Balance",
          },
        },
        {
          kind: "data",
          id: "net_loss",
          format: "currency",
          decimals: 1,
          cells: {
            line_item: "Net Loss",
            "2024A": -50.0,
            "2025A": -50.0,
          },
        },
      ],
    }

    it("evaluates corkscrew table and verifies summary counts", () => {
      const model = compile(manifest, [ppeTable])
      const summary = model.summary()

      expect(summary.modelName).toBe("FinancialModel")
      expect(summary.themeName).toBe("corporate_navy")
      expect(summary.totalSheets).toBe(1)
      expect(summary.totalTables).toBe(1)
      expect(summary.totalCells).toBe(15)
      expect(summary.totalMeasureInputs).toBe(7)
      expect(summary.totalFormulaCells).toBe(3)
      expect(summary.totalDescriptorCells).toBe(5)
      expect(summary.totalEmptyCells).toBe(0)
      expect(summary.errorCount).toBe(0)
      expect(summary.rootErrorCount).toBe(0)
      expect(summary.warningCount).toBe(0)
      expect(summary.diagnosticsByCode).toEqual({})

      expect(summary.sheets).toHaveLength(1)
      expect(summary.sheets[0]?.name).toBe("BalanceSheet")
      expect(summary.sheets[0]?.tables[0]?.id).toBe("PPE")
      expect(summary.sheets[0]?.tables[0]?.rowCount).toBe(5)
      expect(summary.sheets[0]?.tables[0]?.colCount).toBe(3)
    })

    it("verifies scalar value and num lookups", () => {
      const model = compile(manifest, [ppeTable])

      // 2024A: 100 + 20 - 20 = 100.0
      // 2025A: beg_balance = 100.0, capex = 20.0, depreciation = 10.0 -> end_balance = 110.0
      expect(model.value('PPE["end_balance", "2025A"]')).toBe(110.0)
      expect(model.value("PPE", "end_balance", "2025A")).toBe(110.0)
      expect(model.num("PPE", "end_balance", "2025A")).toBe(110.0)
      expect(model.num('PPE["end_balance", "2025A"]')).toBe(110.0)
      expect(model.value("PPE", "beg_balance", "line_item")).toBe(
        "Beginning Balance"
      )
    })

    it("formats cell values with and without units and negative parenthesis handling", () => {
      const model = compile(manifest, [ppeTable])

      expect(model.formatted('PPE["end_balance", "2025A"]')).toBe("$110.0")
      expect(
        model.formatted('PPE["end_balance", "2025A"]', { unit: "M" })
      ).toBe("$110.0M")
      expect(
        model.formatted("PPE", "end_balance", "2025A", { unit: "M" })
      ).toBe("$110.0M")

      // Negative accounting string should splice unit inside closing parenthesis
      expect(model.formatted('PPE["net_loss", "2025A"]')).toBe("($50.0)")
      expect(model.formatted('PPE["net_loss", "2025A"]', { unit: "M" })).toBe(
        "($50.0M)"
      )
    })

    it("inspects cell, table, and sheet with camelCase contracts", () => {
      const model = compile(manifest, [ppeTable])

      const cell = model.inspectCell("PPE", "end_balance", "2025A")
      expect(cell.coordinate).toEqual({
        table: "PPE",
        row: "end_balance",
        col: "2025A",
      })
      expect(cell.sheet).toBe("BalanceSheet")
      expect(cell.physicalAddress).toBe("'BalanceSheet'!D8")
      expect(cell.evaluatedValue).toEqual({ Number: 110.0 })
      expect(cell.formattedValue).toBe("$110.0")
      expect(cell.isFormula).toBe(true)
      expect(cell.format).toBe("currency")
      expect(cell.decimals).toBe(1)
      expect(cell.precedents.length).toBeGreaterThan(0)
      expect(cell.precedents[0]?.cellId).toBeDefined()

      const table = model.inspectTable("PPE")
      expect(table.tableId).toBe("PPE")
      expect(table.sheet).toBe("BalanceSheet")
      expect(table.columns).toHaveLength(3)
      expect(table.columns[0]?.isDescriptor).toBe(true)
      expect(table.columns[0]?.style).toBe("data")
      expect(table.rows).toHaveLength(5)
      expect(table.cells['PPE["end_balance", "2025A"]']?.value).toEqual({
        Number: 110.0,
      })
      expect(Object.keys(table.cells).slice(0, 3)).toEqual([
        'PPE["beg_balance", "line_item"]',
        'PPE["beg_balance", "2024A"]',
        'PPE["beg_balance", "2025A"]',
      ])

      const sheet = model.inspectSheet("BalanceSheet")
      expect(sheet.sheetId).toBe("BalanceSheet")
      expect(sheet.tables).toEqual(["PPE"])
      expect(sheet.rows.length).toBeGreaterThan(0)
    })

    it("traces precedents and dependents trees", () => {
      const model = compile(manifest, [ppeTable])

      const precedents = model.precedentsOf("PPE", "end_balance", "2025A", {
        recursive: true,
      })
      expect(precedents.root).toEqual({
        table: "PPE",
        row: "end_balance",
        col: "2025A",
      })
      expect(precedents.directCount).toBe(3)
      expect(precedents.transitiveCount).toBeGreaterThanOrEqual(3)
      expect(precedents.nodes.length).toBeGreaterThan(0)

      const dependents = model.dependentsOf("PPE", "beg_balance", "2024A", {
        recursive: true,
      })
      expect(dependents.root).toEqual({
        table: "PPE",
        row: "beg_balance",
        col: "2024A",
      })
      expect(dependents.directCount).toBe(1)
    })

    it("enforces canonical lowercase ISO currency codes on raw compile() and rejects uppercase inputs", () => {
      const currencyManifest: ProjectManifestInput = {
        modelName: "CurrencyCanonicalModel",
        theme: "corporate_navy",
        sheets: [
          { name: "Currencies", bands: [{ lanes: [{ tables: ["FX"] }] }] },
        ],
      }

      const fxTable: TableSpecInput = {
        id: "FX",
        title: "FX Rates",
        currency: "usd",
        columns: [
          { kind: "data", id: "usd_col", currency: "usd" },
          { kind: "data", id: "eur_col", currency: "eur" },
          { kind: "data", id: "gbp_col", currency: "gbp" },
        ],
        rows: [
          {
            kind: "data",
            id: "r1",
            currency: "eur",
            cells: {
              usd_col: { value: 100, currency: "usd", format: "currency" },
              eur_col: { value: 200, currency: "eur", format: "currency" },
              gbp_col: { value: 300, currency: "gbp", format: "currency" },
            },
          },
          {
            kind: "data",
            id: "r2",
            currency: "gbp",
            cells: {
              usd_col: { expr: 'FX["r1", "usd_col"] * 2' },
              eur_col: { expr: 'FX["r1", "eur_col"] * 2' },
              gbp_col: { expr: 'FX["r1", "gbp_col"] * 2' },
            },
          },
        ],
      }

      const model = compile(currencyManifest, [fxTable])
      expect(model.num("FX", "r1", "usd_col")).toBe(100)
      expect(model.num("FX", "r1", "eur_col")).toBe(200)
      expect(model.num("FX", "r1", "gbp_col")).toBe(300)
      expect(model.num("FX", "r2", "usd_col")).toBe(200)
      expect(model.num("FX", "r2", "eur_col")).toBe(400)
      expect(model.num("FX", "r2", "gbp_col")).toBe(600)

      const cell = model.inspectCell("FX", "r1", "usd_col")
      expect(cell.currency).toBe("usd")

      // Raw compile() must reject uppercase currency codes at every spec tier
      const uppercaseTables: readonly TableSpecInput[] = [
        {
          id: "FX",
          title: "Table Upper",
          currency: "USD",
          columns: [{ kind: "data", id: "c1", format: "currency" }],
          rows: [{ kind: "data", id: "r1", cells: { c1: 100 } }],
        },
        {
          id: "FX",
          title: "Column Upper",
          columns: [
            { kind: "data", id: "c1", format: "currency", currency: "EUR" },
          ],
          rows: [{ kind: "data", id: "r1", cells: { c1: 100 } }],
        },
        {
          id: "FX",
          title: "Row Upper",
          columns: [{ kind: "data", id: "c1" }],
          rows: [
            {
              kind: "data",
              id: "r1",
              format: "currency",
              currency: "GBP",
              cells: { c1: 100 },
            },
          ],
        },
        {
          id: "FX",
          title: "Cell Upper",
          columns: [{ kind: "data", id: "c1" }],
          rows: [
            {
              kind: "data",
              id: "r1",
              cells: {
                c1: { value: 100, format: "currency", currency: "CAD" },
              },
            },
          ],
        },
      ] as unknown as readonly TableSpecInput[]

      for (const badTable of uppercaseTables) {
        expect(() => compile(currencyManifest, [badTable])).toThrow(
          SpecificationError
        )
      }
    })
  })

  describe("Scenario 2: In-memory .xlsx emission and disk save()", () => {
    const manifest: ProjectManifestInput = {
      modelName: "EmissionModel",
      theme: "corporate_navy",
      sheets: [{ name: "Sheet1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
    }

    const table: TableSpecInput = {
      id: "T1",
      title: "Table 1",
      columns: [
        {
          kind: "data",
          id: "desc",
          role: "descriptor",
          headers: ["Description"],
        },
        { kind: "data", id: "col1", headers: ["2024"] },
      ],
      rows: [
        {
          kind: "data",
          id: "r1",
          cells: { desc: "Item", col1: 42.0 },
        },
      ],
    }

    it("emits in-memory workbook buffer starting with PK zip magic bytes", () => {
      const model = compile(manifest, [table])
      const bytes = model.emitWorkbook()

      expect(bytes).toBeInstanceOf(Uint8Array)
      expect(bytes.length).toBeGreaterThan(100)
      // PK\x03\x04
      expect(bytes[0]).toBe(0x50)
      expect(bytes[1]).toBe(0x4b)
      expect(bytes[2]).toBe(0x03)
      expect(bytes[3]).toBe(0x04)
    })

    it("saves workbook to disk creating parent directories and verifies byte parity", () => {
      const model = compile(manifest, [table])
      const tempDir = mkdtempSync(join(tmpdir(), "f8-test-"))
      const targetFile = join(tempDir, "nested", "deeply", "workbook.xlsx")

      try {
        expect(existsSync(targetFile)).toBe(false)
        model.save(targetFile)
        expect(existsSync(targetFile)).toBe(true)

        const savedBytes = readFileSync(targetFile)
        const inMemoryBytes = model.emitWorkbook()
        expect(savedBytes).toEqual(Buffer.from(inMemoryBytes))
      } finally {
        rmSync(tempDir, { recursive: true, force: true })
      }
    })

    it("throws EmissionError when save fails due to invalid path", () => {
      const model = compile(manifest, [table])
      const tempDir = mkdtempSync(join(tmpdir(), "f8-test-"))

      try {
        // Trying to save directly to an existing directory path throws EmissionError
        let caught: unknown
        try {
          model.save(tempDir)
        } catch (err) {
          caught = err
        }
        expect(caught).toBeInstanceOf(EmissionError)
        expect(caught).toBeInstanceOf(F8Error)
        expect((caught as EmissionError).cause).toBeInstanceOf(Error)
      } finally {
        rmSync(tempDir, { recursive: true, force: true })
      }
    })
  })

  describe("Scenario 3: Structured compiler and inspection exceptions", () => {
    it("(a) throws CycleDetectedError with .cycle property on circular references", () => {
      const manifest: ProjectManifestInput = {
        modelName: "CycleModel",
        theme: "corporate_navy",
        sheets: [{ name: "S", bands: [{ lanes: [{ tables: ["T"] }] }] }],
      }
      const table: TableSpecInput = {
        id: "T",
        title: "Cycle Table",
        columns: [
          { kind: "data", id: "desc", role: "descriptor", headers: ["Desc"] },
          { kind: "data", id: "val", headers: ["Val"] },
        ],
        rows: [
          {
            kind: "data",
            id: "a",
            expr: 'T["b", @col]',
            cells: { desc: "Row A" },
          },
          {
            kind: "data",
            id: "b",
            expr: 'T["a", @col]',
            cells: { desc: "Row B" },
          },
        ],
      }

      try {
        compile(manifest, [table])
        expect.unreachable("Should have thrown CycleDetectedError")
      } catch (err) {
        expect(err).toBeInstanceOf(CycleDetectedError)
        expect(err).toBeInstanceOf(F8Error)
        const cycleErr = err as CycleDetectedError
        expect(cycleErr.cycle.length).toBeGreaterThanOrEqual(2)
      }
    })

    it("(b) throws ReferenceResolutionError on unknown column reference", () => {
      const manifest: ProjectManifestInput = {
        modelName: "RefModel",
        theme: "corporate_navy",
        sheets: [{ name: "S", bands: [{ lanes: [{ tables: ["T"] }] }] }],
      }
      const table: TableSpecInput = {
        id: "T",
        title: "Ref Table",
        columns: [
          { kind: "data", id: "desc", role: "descriptor", headers: ["Desc"] },
          { kind: "data", id: "val", headers: ["Val"] },
        ],
        rows: [
          {
            kind: "data",
            id: "a",
            expr: 'T["a", "unknown_col"]',
            cells: { desc: "Row A" },
          },
        ],
      }

      try {
        compile(manifest, [table])
        expect.unreachable("Should have thrown ReferenceResolutionError")
      } catch (err) {
        expect(err).toBeInstanceOf(ReferenceResolutionError)
        expect(err).toBeInstanceOf(F8Error)
        const refErr = err as ReferenceResolutionError
        expect(refErr.targetTable).toBe("T")
        expect(refErr.row).toBeNull()
        expect(refErr.col).toBe("unknown_col")
        expect(refErr.coordinate).toBe('T["a", "val"]')
      }
    })

    it("(c) throws SpecificationError on unassigned cell and duplicate table ID", () => {
      // 1. Unassigned measure cell throws SpecificationError with table and reason
      const unassignedManifest: ProjectManifestInput = {
        modelName: "UnassignedCellModel",
        theme: "corporate_navy",
        sheets: [
          { name: "S", bands: [{ lanes: [{ tables: ["T_Unassigned"] }] }] },
        ],
      }
      const unassignedTable: TableSpecInput = {
        id: "T_Unassigned",
        title: "Unassigned Cell Table",
        columns: [{ kind: "data", id: "c1", headers: ["Col 1"] }],
        rows: [{ kind: "data", id: "r1" }],
      }

      try {
        compile(unassignedManifest, [unassignedTable])
        expect.unreachable(
          "Should have thrown SpecificationError on unassigned cell"
        )
      } catch (err) {
        expect(err).toBeInstanceOf(SpecificationError)
        expect(err).toBeInstanceOf(F8Error)
        const specErr = err as SpecificationError
        expect(specErr.table).toBe("T_Unassigned")
        expect(specErr.reason.toLowerCase()).toContain("unassigned")
      }

      // 2. Duplicate table ID throws SpecificationError with table and reason
      const dupManifest: ProjectManifestInput = {
        modelName: "DupTableModel",
        theme: "corporate_navy",
        sheets: [{ name: "S", bands: [{ lanes: [{ tables: ["T_Dup"] }] }] }],
      }
      const dupTable1: TableSpecInput = {
        id: "T_Dup",
        title: "Table 1",
        columns: [{ kind: "data", id: "c1", headers: ["Col 1"] }],
        rows: [{ kind: "data", id: "r1", cells: { c1: 10 } }],
      }
      const dupTable2: TableSpecInput = {
        id: "T_Dup",
        title: "Table 2",
        columns: [{ kind: "data", id: "c1", headers: ["Col 1"] }],
        rows: [{ kind: "data", id: "r1", cells: { c1: 20 } }],
      }

      try {
        compile(dupManifest, [dupTable1, dupTable2])
        expect.unreachable(
          "Should have thrown SpecificationError on duplicate table ID"
        )
      } catch (err) {
        expect(err).toBeInstanceOf(SpecificationError)
        expect(err).toBeInstanceOf(F8Error)
        const specErr = err as SpecificationError
        expect(specErr.table).toBe("T_Dup")
        expect(specErr.reason.toLowerCase()).toContain("duplicate")
      }
    })

    it("(c2) enforces Pass 1 band/lane validation and unknown-key preservation (Scenario 7)", () => {
      const makeTbl = (id: string): TableSpecInput => ({
        id,
        title: id,
        columns: [{ kind: "data", id: "c1", headers: ["C1"] }],
        rows: [{ kind: "data", id: "r1", cells: { c1: 1.0 } }],
      })
      const t1 = makeTbl("T1")
      const t2 = makeTbl("T2")

      const expectSpecError = (
        manifest: unknown,
        tables: unknown,
        expectedTable: string | null,
        messageFragment: string
      ): void => {
        try {
          compile(
            manifest as ProjectManifestInput,
            tables as readonly TableSpecInput[]
          )
          expect.unreachable(
            `Expected SpecificationError containing '${messageFragment}'`
          )
        } catch (err) {
          expect(err).toBeInstanceOf(SpecificationError)
          const specErr = err as SpecificationError
          expect(specErr.table).toBe(expectedTable)
          expect(specErr.message.toLowerCase()).toContain(
            messageFragment.toLowerCase()
          )
        }
      }

      // (a) Empty band
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [] }] }],
        },
        [t1],
        null,
        "at least one lane"
      )

      // (b) Empty lane
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: [] }] }] }],
        },
        [t1],
        null,
        "at least one table"
      )

      // (c) Band 0 with gap (0 and 2)
      for (const badGap of [0, 2]) {
        expectSpecError(
          {
            modelName: "M",
            sheets: [
              {
                name: "S1",
                bands: [{ gap: badGap, lanes: [{ tables: ["T1"] }] }],
              },
            ],
          },
          [t1],
          null,
          "band 0 cannot specify 'gap'"
        )
      }

      // (d) 1-lane band with laneGap
      for (const badLaneGap of [0, 1]) {
        expectSpecError(
          {
            modelName: "M",
            sheets: [
              {
                name: "S1",
                bands: [{ laneGap: badLaneGap, lanes: [{ tables: ["T1"] }] }],
              },
            ],
          },
          [t1],
          null,
          "lane_gap"
        )
      }

      // (e) 1-table lane with tableGap
      for (const badTableGap of [0, 2]) {
        expectSpecError(
          {
            modelName: "M",
            sheets: [
              {
                name: "S1",
                bands: [{ lanes: [{ tables: ["T1"], tableGap: badTableGap }] }],
              },
            ],
          },
          [t1],
          null,
          "table_gap"
        )
      }

      // (f) Duplicate TableId within a sheet and across two sheets
      expectSpecError(
        {
          modelName: "M",
          sheets: [
            {
              name: "S1",
              bands: [
                { lanes: [{ tables: ["T1"] }] },
                { lanes: [{ tables: ["T1"] }] },
              ],
            },
          ],
        },
        [t1],
        "T1",
        "s1"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [
            { name: "SheetA", bands: [{ lanes: [{ tables: ["T1"] }] }] },
            { name: "SheetB", bands: [{ lanes: [{ tables: ["T1"] }] }] },
          ],
        },
        [t1, t2],
        "T1",
        "sheetb"
      )

      // (g) Legacy SheetSpec.tables and TableSpec.placement rejected via unknown-key preservation
      expectSpecError(
        { modelName: "M", sheets: [{ name: "S1", tables: ["T1"] }] },
        [t1],
        null,
        "tables"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [
            {
              name: "S1",
              bands: [{ lanes: [{ tables: ["T1"] }] }],
              tables: ["T1"],
            },
          ],
        },
        [t1],
        null,
        "tables"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        [{ ...t1, placement: { kind: "stack", gap: 2 } }],
        null,
        "placement"
      )

      // (h) Unknown fields on sheet, band, lane, table rejected
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [], bogusSheet: true }],
        },
        [],
        null,
        "bogussheet"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [
            {
              name: "S1",
              bands: [{ lanes: [{ tables: ["T1"] }], bogusBand: 1 }],
            },
          ],
        },
        [t1],
        null,
        "bogusband"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [
            {
              name: "S1",
              bands: [{ lanes: [{ tables: ["T1"], bogusLane: 1 }] }],
            },
          ],
        },
        [t1],
        null,
        "boguslane"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        [{ ...t1, bogusTable: true }],
        null,
        "bogustable"
      )

      // (i) Non-finite numeric inputs fail with SpecificationError (never silently coerced to null)
      for (const nonFinite of [
        Number.NaN,
        Number.POSITIVE_INFINITY,
        Number.NEGATIVE_INFINITY,
      ]) {
        expectSpecError(
          {
            modelName: "M",
            sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
          },
          [
            {
              ...t1,
              rows: [{ kind: "data", id: "r1", cells: { c1: nonFinite } }],
            },
          ],
          "T1",
          "finite"
        )
        expectSpecError(
          {
            modelName: "M",
            sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
          },
          [
            {
              ...t1,
              rows: [
                { kind: "data", id: "r1", cells: { c1: { value: nonFinite } } },
              ],
            },
          ],
          "T1",
          "finite"
        )
        expectSpecError(
          {
            modelName: "M",
            sheets: [
              {
                name: "S1",
                layout: { kind: "grid", colWidth: nonFinite },
                bands: [{ lanes: [{ tables: ["T1"] }] }],
              },
            ],
          },
          [t1],
          null,
          "finite"
        )
      }
      const nonFiniteTheme = defaultTheme()
      ;(nonFiniteTheme.typography as Record<string, unknown>).data_size =
        Number.NaN
      expectSpecError(
        {
          modelName: "M",
          theme: nonFiniteTheme,
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        [t1],
        null,
        "finite"
      )

      // (j) Malformed containers/fields raise SpecificationError with Serde diagnostics (not raw JS TypeError)
      expectSpecError(null, [], null, "invalid type")
      expectSpecError(undefined, [], null, "invalid type")
      expectSpecError({ modelName: "M", sheets: null }, [], null, "sequence")
      expectSpecError({ modelName: "M", sheets: [null] }, [], null, "")
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        null,
        null,
        "sequence"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        undefined,
        null,
        "invalid type"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        [{ ...t1, rows: [{ kind: "data", id: "r1", cells: { c1: 1n } }] }],
        "T1",
        "bigint"
      )
      const circularTheme: Record<string, unknown> = {}
      circularTheme.self = circularTheme
      expectSpecError(
        {
          modelName: "M",
          theme: circularTheme,
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        [t1],
        null,
        "circular"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        [null],
        null,
        ""
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        [{ ...t1, subtitles: null }],
        null,
        "sequence"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        [{ ...t1, currency: 123 }],
        null,
        "expected value"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        [{ ...t1, rows: [{ kind: "data", id: "r1", cells: null }] }],
        null,
        "map"
      )
      // Non-object sequence/map values hit Serde invalid_type rather than Reflect.get TypeError
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: "T1" }] }] }],
        },
        [t1],
        null,
        "invalid type"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: 123 }] }] }],
        },
        [t1],
        null,
        "invalid type"
      )
      // Nested struct deny_unknown_fields (e.g., Theme.palette) enforced via serde_json
      const badTheme = defaultTheme()
      ;(badTheme.palette as Record<string, unknown>).shade_accent_fill =
        "#112233"
      expectSpecError(
        {
          modelName: "M",
          theme: badTheme,
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        [t1],
        null,
        "shade_accent_fill"
      )

      // (k) Non-JSON JS values (functions, symbols, boxed primitives, Date/Map/Set, sparse arrays) fail strictly
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        [
          {
            ...t1,
            rows: [
              { kind: "data", id: "r1", expr: "100", cells: { c1: () => 1 } },
            ],
          },
        ],
        "T1",
        "function"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        [
          {
            ...t1,
            rows: [
              {
                kind: "data",
                id: "r1",
                expr: "100",
                cells: { c1: Symbol("x") },
              },
            ],
          },
        ],
        "T1",
        "symbol"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [
            {
              name: "S1",
              bands: [{ lanes: [{ tables: ["T1"] }] }],
              bogusFn: () => 1,
            },
          ],
        },
        [t1],
        null,
        "function"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [
            {
              name: "S1",
              bands: [{ lanes: [{ tables: ["T1"] }] }],
              bogusSym: Symbol("x"),
            },
          ],
        },
        [t1],
        null,
        "symbol"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        [
          {
            ...t1,
            rows: [
              { kind: "data", id: "r1", cells: { c1: Object(Number.NaN) } },
            ],
          },
        ],
        "T1",
        "finite"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        [
          {
            ...t1,
            rows: [{ kind: "data", id: "r1", cells: { c1: Object(42) } }],
          },
        ],
        "T1",
        "boxed number"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        [
          {
            ...t1,
            rows: [{ kind: "data", id: "r1", cells: { c1: new Date(0) } }],
          },
        ],
        "T1",
        "date"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        [
          {
            ...t1,
            rows: [
              {
                kind: "data",
                id: "r1",
                expr: "100",
                cells: new Map([["c1", 999]]),
              },
            ],
          },
        ],
        "T1",
        "map"
      )
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        [() => 1],
        null,
        "function"
      )
      const sparseTables: unknown[] = []
      sparseTables[0] = t1
      sparseTables.length = 2
      expectSpecError(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        sparseTables,
        null,
        "undefined"
      )

      // (l) emitWorkbook and toMarkdown enforce the same strict JSON boundary as compile()
      const validModel = compile(
        {
          modelName: "M",
          sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
        },
        [t1]
      )
      try {
        for (const [label, invoke, expectedSubstr] of [
          [
            "emitWorkbook NaN",
            () =>
              validModel.emitWorkbook({
                title: Number.NaN as unknown as string,
              }),
            "finite",
          ],
          [
            "emitWorkbook BigInt",
            () =>
              validModel.emitWorkbook({
                title: 1n as unknown as string,
              }),
            "bigint",
          ],
          [
            "toMarkdown NaN",
            () =>
              validModel.toMarkdown({
                sheets: [Number.NaN as unknown as string],
              }),
            "finite",
          ],
          [
            "toMarkdown BigInt",
            () =>
              validModel.toMarkdown({
                sheets: [1n as unknown as string],
              }),
            "bigint",
          ],
        ] as const) {
          let caught: unknown
          try {
            invoke()
          } catch (err) {
            caught = err
          }
          expect(caught, label).toBeInstanceOf(SpecificationError)
          const specErr = caught as SpecificationError
          expect(specErr.message.toLowerCase(), label).toContain(expectedSubstr)
        }
      } finally {
        validModel.dispose()
      }
    })

    it("(d) throws FormulaParseError on cell-level token syntax error", () => {
      const manifest: ProjectManifestInput = {
        modelName: "ParseErrorModel",
        theme: "corporate_navy",
        sheets: [{ name: "S", bands: [{ lanes: [{ tables: ["T"] }] }] }],
      }
      const table: TableSpecInput = {
        id: "T",
        title: "Parse Table",
        columns: [
          { kind: "data", id: "desc", role: "descriptor", headers: ["Desc"] },
          { kind: "data", id: "val", headers: ["Val"] },
        ],
        rows: [
          {
            kind: "data",
            id: "a",
            cells: {
              desc: "Row A",
              val: { expr: "100 + * 2" },
            },
          },
        ],
      }

      try {
        compile(manifest, [table])
        expect.unreachable("Should have thrown FormulaParseError")
      } catch (err) {
        expect(err).toBeInstanceOf(FormulaParseError)
        expect(err).toBeInstanceOf(F8Error)
        const parseErr = err as FormulaParseError
        expect(parseErr.table).toBe("T")
        expect(parseErr.row).toBe("a")
        expect(parseErr.col).toBe("val")
        expect(typeof parseErr.tokenOffset).toBe("number")
        expect(parseErr.tokenOffset).toBe(6)
      }
    })

    it("(e) throws InspectionError on unknown coordinate or entity", () => {
      const manifest: ProjectManifestInput = {
        modelName: "InspectErrorModel",
        theme: "corporate_navy",
        sheets: [{ name: "S", bands: [{ lanes: [{ tables: ["T"] }] }] }],
      }
      const table: TableSpecInput = {
        id: "T",
        title: "Table",
        columns: [
          { kind: "data", id: "desc", role: "descriptor", headers: ["Desc"] },
          { kind: "data", id: "val", headers: ["Val"] },
        ],
        rows: [
          {
            kind: "data",
            id: "r1",
            cells: { desc: "Desc", val: 10.0 },
          },
        ],
      }
      const model = compile(manifest, [table])

      try {
        model.inspectCell("NONEXISTENT", "r", "c")
        expect.unreachable("Should have thrown InspectionError")
      } catch (err) {
        expect(err).toBeInstanceOf(InspectionError)
        expect(err).toBeInstanceOf(F8Error)
        const inspErr = err as InspectionError
        expect(inspErr.entity).toContain("NONEXISTENT")
      }

      try {
        model.inspectTable("UNKNOWN_TABLE")
        expect.unreachable("Should have thrown InspectionError")
      } catch (err) {
        expect(err).toBeInstanceOf(InspectionError)
        expect(err).toBeInstanceOf(F8Error)
        const inspErr = err as InspectionError
        expect(inspErr.entity).toBe("UNKNOWN_TABLE")
      }
    })

    it("(f) throws standard JavaScript TypeError when num() is queried on a non-numeric cell", () => {
      const manifest: ProjectManifestInput = {
        modelName: "TypeErrorModel",
        theme: "corporate_navy",
        sheets: [{ name: "S", bands: [{ lanes: [{ tables: ["T"] }] }] }],
      }
      const table: TableSpecInput = {
        id: "T",
        title: "Table",
        columns: [
          { kind: "data", id: "desc", role: "descriptor", headers: ["Desc"] },
          { kind: "data", id: "val", headers: ["Val"] },
        ],
        rows: [
          {
            kind: "data",
            id: "r1",
            cells: { desc: "Text Only", val: 10.0 },
          },
        ],
      }
      const model = compile(manifest, [table])

      try {
        model.num("T", "r1", "desc")
        expect.unreachable("Should have thrown TypeError")
      } catch (err) {
        expect(err).toBeInstanceOf(TypeError)
        // TypeError should NOT be an instance of F8Error
        expect(err instanceof F8Error).toBe(false)
      }
    })

    it("(g) validates range slice contiguity and populates ReferenceResolutionError properties", () => {
      // 1. Contiguous sub-block and vertical single-descriptor slice succeed
      const okModel = new Model({
        name: "ContiguousOk",
        theme: "corporate_navy",
      })
      const okTable = okModel.addSheet("Main").addTable("T", "Summary")
      okTable
        .addColumn("line_item", { role: "descriptor", header: "Line Item" })
        .addColumnGutter()
        .addColumn("2024E", { role: "measure", header: "2024E" })
        .addColumn("2025E", { role: "measure", header: "2025E" })
      okTable.addSectionHeader("Revenue")
      okTable.addRow("r1", {
        cells: { line_item: "Product", "2024E": 10, "2025E": 20 },
      })
      okTable.addRow("r2", {
        cells: { line_item: "Rev", "2024E": 30, "2025E": 40 },
      })
      okTable.addRowGutter()
      okTable.addRow("tot", {
        cells: {
          line_item: new Cell({ expr: 'INDEX(@table["r1".."r2", @col], 2)' }),
        },
        expr: 'SUM(@table["r1".."r2", "2024E".."2025E"]) + XLOOKUP("Rev", @table["r1".."r2", "line_item"], @table["r1".."r2", @col])',
      })
      const compiled = okModel.compile()
      expect(compiled.num("T", "tot", "2024E")).toBe(130)
      expect(compiled.num("T", "tot", "2025E")).toBe(140)
      expect(compiled.value("T", "tot", "line_item")).toBe("Rev")
      expect(compiled.inspectCell("T", "tot", "2024E").excelFormula).toBe(
        '=SUM($D$6:$E$7)+XLOOKUP("Rev",$B$6:$B$7,D6:D7)'
      )
      expect(compiled.inspectCell("T", "tot", "line_item").excelFormula).toBe(
        "=INDEX(B6:B7,2)"
      )

      // 2. Row range spanning RowGutter -> ReferenceResolutionError (col === null, row === null)
      const rgModel = new Model({ name: "RowGutterFail" })
      const rgTable = rgModel.addSheet("Main").addTable("T", "T")
      rgTable.addColumn("2024E", { role: "measure", header: "2024E" })
      rgTable.addRow("r1", { cells: { "2024E": 10 } })
      rgTable.addRowGutter()
      rgTable.addRow("r2", { cells: { "2024E": 20 } })
      rgTable.addRow("tot", { expr: 'SUM(T["r1".."r2", @col])' })
      try {
        rgModel.compile()
        expect.unreachable("Should have thrown ReferenceResolutionError")
      } catch (err) {
        if (!(err instanceof ReferenceResolutionError)) {
          expect.unreachable("Expected ReferenceResolutionError")
        }
        expect(err).toBeInstanceOf(F8Error)
        expect(err.coordinate).toBe('T["tot", "2024E"]')
        expect(err.targetTable).toBe("T")
        expect(err.row).toBeNull()
        expect(err.col).toBeNull()
        expect(err.message).toContain("a gutter row")
      }

      // 3. Row range spanning SectionHeader -> ReferenceResolutionError (col === null, row === null)
      const shModel = new Model({ name: "SectionHeaderFail" })
      const shTable = shModel.addSheet("Main").addTable("T", "T")
      shTable.addColumn("2024E", { role: "measure", header: "2024E" })
      shTable.addRow("r1", { cells: { "2024E": 10 } })
      shTable.addSectionHeader("OpEx")
      shTable.addRow("r2", { cells: { "2024E": 20 } })
      shTable.addRow("tot", { expr: 'SUM(T["r1".."r2", @col])' })
      try {
        shModel.compile()
        expect.unreachable("Should have thrown ReferenceResolutionError")
      } catch (err) {
        if (!(err instanceof ReferenceResolutionError)) {
          expect.unreachable("Expected ReferenceResolutionError")
        }
        expect(err.coordinate).toBe('T["tot", "2024E"]')
        expect(err.targetTable).toBe("T")
        expect(err.row).toBeNull()
        expect(err.col).toBeNull()
        expect(err.message).toContain("section header 'OpEx'")
      }

      // 4. Column range spanning ColumnGutter -> ReferenceResolutionError (col === null, row === null)
      const cgModel = new Model({ name: "ColGutterFail" })
      const cgTable = cgModel.addSheet("Main").addTable("T", "T")
      cgTable
        .addColumn("2024E", { role: "measure", header: "2024E" })
        .addColumnGutter()
        .addColumn("2025E", { role: "measure", header: "2025E" })
      cgTable.addRow("r1", {
        cells: {
          "2024E": 10,
          "2025E": new Cell({ expr: 'SUM(T["r1", col.prev..@col])' }),
        },
      })
      try {
        cgModel.compile()
        expect.unreachable("Should have thrown ReferenceResolutionError")
      } catch (err) {
        if (!(err instanceof ReferenceResolutionError)) {
          expect.unreachable("Expected ReferenceResolutionError")
        }
        expect(err.coordinate).toBe('T["r1", "2025E"]')
        expect(err.targetTable).toBe("T")
        expect(err.row).toBeNull()
        expect(err.col).toBeNull()
        expect(err.message).toContain("a gutter column")
      }

      // 5. Column range spanning DescriptorColumn -> ReferenceResolutionError with col populated
      const dcModel = new Model({ name: "DescriptorColFail" })
      const dcTable = dcModel.addSheet("Main").addTable("T", "T")
      dcTable
        .addColumn("m1", { role: "measure", header: "M1" })
        .addColumn("notes", { role: "descriptor", header: "Notes" })
        .addColumn("m2", { role: "measure", header: "M2" })
      dcTable.addRow("r1", {
        cells: {
          m1: 10,
          notes: "memo",
          m2: new Cell({ expr: 'SUM(T["r1", col.prev..@col])' }),
        },
      })
      try {
        dcModel.compile()
        expect.unreachable("Should have thrown ReferenceResolutionError")
      } catch (err) {
        if (!(err instanceof ReferenceResolutionError)) {
          expect.unreachable("Expected ReferenceResolutionError")
        }
        expect(err.coordinate).toBe('T["r1", "m2"]')
        expect(err.targetTable).toBe("T")
        expect(err.row).toBeNull()
        expect(err.col).toBe("notes")
        expect(err.message).toContain("descriptor column 'notes'")
      }
    })

    it("(h) resolves cross-table relative offsets and populates mismatch/out-of-bounds ReferenceResolutionError", () => {
      // 1. Valid cross-table column & row offsets and range slices (Scenarios 1, 2, 3)
      const okModel = new Model({
        name: "CrossTableOffsets",
        theme: "corporate_navy",
      })
      const sheet = okModel.addSheet("Main")

      const history = sheet.addTable("History", "History")
      history
        .addColumn("2022A", { role: "measure", header: "2022A" })
        .addColumn("2023A", { role: "measure", header: "2023A" })
        .addColumn("2024E", { role: "measure", header: "2024E" })
      history.addRow("rev", {
        cells: {
          "2022A": 100,
          "2023A": 150,
          "2024E": new Cell({ expr: 'Forecast["rev", col.next]' }),
        },
      })

      const detail = sheet.addTable("Detail", "Detail")
      detail
        .addColumn("2022A", { role: "measure", header: "2022A" })
        .addColumn("notes", { role: "descriptor", header: "Notes" })
        .addColumnGutter()
        .addColumn("2023A", { role: "measure", header: "2023A" })
        .addColumn("2024E", { role: "measure", header: "2024E" })
      detail.addRow("rev", {
        cells: { "2022A": 80, notes: "audited", "2023A": 120, "2024E": 160 },
      })

      const forecast = sheet.addTable("Forecast", "Forecast")
      forecast
        .addColumn("2024E", { role: "measure", header: "2024E" })
        .addColumn("2025E", { role: "measure", header: "2025E" })
      forecast.addRow("rev", {
        cells: {
          "2024E": new Cell({ expr: 'History["rev", col.prev]' }),
          "2025E": 300,
        },
      })
      forecast.addRow("cum_hist", {
        cells: {
          "2024E": new Cell({ expr: 'SUM(History["rev", "2022A"..col.prev])' }),
          "2025E": 0,
        },
      })
      forecast.addRow("detail_lag", {
        cells: {
          "2024E": new Cell({ expr: 'Detail["rev", col.prev]' }),
          "2025E": 0,
        },
      })
      forecast.addRow("detail_lag2", {
        cells: {
          "2024E": new Cell({ expr: 'Detail["rev", col.prev(2)]' }),
          "2025E": 0,
        },
      })

      const schedule = sheet.addTable("Schedule", "Schedule")
      schedule.addColumn("2024E", { role: "measure", header: "2024E" })
      schedule.addRow("r0", { cells: { "2024E": 10 } })
      schedule.addSectionHeader("Sec")
      schedule.addRow("r1", { cells: { "2024E": 20 } })
      schedule.addRowGutter()
      schedule.addRow("r2", { cells: { "2024E": 30 } })
      schedule.addRow("r3", { cells: { "2024E": 40 } })

      const driver = sheet.addTable("DriverTable", "Drivers")
      driver.addColumn("2024E", { role: "measure", header: "2024E" })
      driver.addRow("r1", { expr: "Schedule[row.prev, @col]" })
      driver.addRow("r3", {
        expr: 'Schedule[row.prev, @col] + SUM(Schedule["r2"..row.prev, @col])',
      })

      const compiled = okModel.compile()
      expect(compiled.num("Forecast", "rev", "2024E")).toBe(150)
      expect(compiled.num("Forecast", "cum_hist", "2024E")).toBe(250)
      expect(compiled.num("History", "rev", "2024E")).toBe(300)
      expect(compiled.num("Forecast", "detail_lag", "2024E")).toBe(120)
      expect(compiled.num("Forecast", "detail_lag2", "2024E")).toBe(80)
      expect(compiled.num("DriverTable", "r1", "2024E")).toBe(10)
      expect(compiled.num("DriverTable", "r3", "2024E")).toBe(60)
      expect(
        compiled.inspectCell("Forecast", "cum_hist", "2024E").excelFormula
      ).toBe("=SUM($B$5:C$5)")

      // 2. Cross-table active column mismatch (scalar and range endpoint)
      for (const exprStr of [
        'Assumptions["tax", col.prev]',
        'SUM(Assumptions["tax", "val"..col.prev])',
      ]) {
        const colMm = new Model({ name: "ColMismatch" })
        const mmSheet = colMm.addSheet("Main")
        const assump = mmSheet.addTable("Assumptions", "Assumptions")
        assump.addColumn("val", { role: "measure", header: "Val" })
        assump.addRow("tax", { cells: { val: 0.21 } })
        const fcst = mmSheet.addTable("Forecast", "Forecast")
        fcst.addColumn("2024E", { role: "measure", header: "2024E" })
        fcst.addRow("ebitda", { expr: exprStr })
        try {
          colMm.compile()
          expect.unreachable("Should have thrown ReferenceResolutionError")
        } catch (err) {
          if (!(err instanceof ReferenceResolutionError)) {
            expect.unreachable("Expected ReferenceResolutionError")
          }
          expect(err.coordinate).toBe('Forecast["ebitda", "2024E"]')
          expect(err.targetTable).toBe("Assumptions")
          expect(err.col).toBe("2024E")
          expect(err.row).toBeNull()
        }
      }

      // 3. Cross-table active row mismatch (scalar and range endpoint)
      for (const exprStr of [
        'Assumptions[row.prev, "val"]',
        'SUM(Assumptions["tax"..row.prev, "val"])',
      ]) {
        const rowMm = new Model({ name: "RowMismatch" })
        const mmSheet = rowMm.addSheet("Main")
        const assump = mmSheet.addTable("Assumptions", "Assumptions")
        assump.addColumn("val", { role: "measure", header: "Val" })
        assump.addRow("tax", { cells: { val: 0.21 } })
        const fcst = mmSheet.addTable("Forecast", "Forecast")
        fcst.addColumn("2024E", { role: "measure", header: "2024E" })
        fcst.addRow("ebitda", { expr: exprStr })
        try {
          rowMm.compile()
          expect.unreachable("Should have thrown ReferenceResolutionError")
        } catch (err) {
          if (!(err instanceof ReferenceResolutionError)) {
            expect.unreachable("Expected ReferenceResolutionError")
          }
          expect(err.coordinate).toBe('Forecast["ebitda", "2024E"]')
          expect(err.targetTable).toBe("Assumptions")
          expect(err.row).toBe("ebitda")
          expect(err.col).toBeNull()
        }
      }

      // 4. Same-table and cross-table target out-of-bounds, target descriptor anchor,
      // multi-table disambiguation, and inverted range (Scenarios 3, 4, 5)
      const sameOobModel = new Model({ name: "SameTableOob" })
      const sameOobTbl = sameOobModel
        .addSheet("Main")
        .addTable("Origin", "Origin")
      sameOobTbl.addColumn("2024E", { role: "measure", header: "2024E" })
      sameOobTbl.addRow("r1", {
        cells: { "2024E": new Cell({ expr: '@table["r1", col.prev]' }) },
      })
      try {
        sameOobModel.compile()
        expect.unreachable("Should have thrown ReferenceResolutionError")
      } catch (err) {
        if (!(err instanceof ReferenceResolutionError)) {
          expect.unreachable("Expected ReferenceResolutionError")
        }
        const sameTargetTable: string = err.targetTable
        expect(sameTargetTable.toUpperCase()).toBe("ORIGIN")
        expect(sameTargetTable).toBe("Origin")
        expect(err.row).toBeNull()
        expect(err.col).toBeNull()
        expect(err.message).toContain(
          "Formula in cell 'Origin[\"r1\", \"2024E\"]' has temporal offset -1 which exceeds axis boundaries in table 'Origin'"
        )
      }

      for (const [originCol, exprStr, expectedOffsetStr] of [
        ["2024E", 'Target["r1", col.prev]', "-1"],
        ["2024E", 'Target[row.prev, "2024E"]', "-1"],
        ["label", 'Target["r1", col.prev]', "-1"],
        ["2024E", 'HistoryA["r1", col.prev] + Target["r1", col.prev]', "-1"],
        ["2025E", 'HistoryA["r1", col.next] + Target["r1", col.next]', "+1"],
        [
          "2024E",
          'HistoryA[row.prev, "2024E"] + Target[row.prev, "2024E"]',
          "-1",
        ],
        [
          "2024E",
          'HistoryA[row.next, "2024E"] + Target[row.next, "2024E"]',
          "+1",
        ],
        ["label", 'HistoryA["r1", col.prev] + Target["r1", col.prev]', "-1"],
      ] as const) {
        const oobModel = new Model({ name: "TargetOob" })
        const oobSheet = oobModel.addSheet("Main")

        const historyA = oobSheet.addTable("HistoryA", "History A")
        for (const colId of ["2023A", "label", "2024E", "2025E", "2026E"]) {
          historyA.addColumn(colId, { role: "measure", header: colId })
        }
        for (const [rowId, base] of [
          ["r0", 1],
          ["r1", 10],
          ["r2", 20],
        ] as const) {
          historyA.addRow(rowId, {
            cells: {
              "2023A": base,
              label: base + 1,
              "2024E": base + 2,
              "2025E": base + 3,
              "2026E": base + 4,
            },
          })
        }

        const targetTbl = oobSheet.addTable("Target", "Target")
        targetTbl
          .addColumn("label", { role: "descriptor", header: "Label" })
          .addColumn("2024E", { role: "measure", header: "2024E" })
          .addColumn("2025E", { role: "measure", header: "2025E" })
        targetTbl.addRow("r1", {
          cells: { label: "Item", "2024E": 10, "2025E": 20 },
        })

        const originTbl = oobSheet.addTable("Origin", "Origin")
        originTbl
          .addColumn("2023A", { role: "measure", header: "2023A" })
          .addColumn("label", { role: "descriptor", header: "Label" })
          .addColumn("2024E", { role: "measure", header: "2024E" })
          .addColumn("2025E", { role: "measure", header: "2025E" })
        originTbl.addRow("r0", {
          cells: { "2023A": 1, label: "Zero", "2024E": 2, "2025E": 3 },
        })
        const originCells: Record<string, number | string | Cell> = {
          "2023A": 4,
          label: "One",
          "2024E": 5,
          "2025E": 6,
        }
        originCells[originCol] = new Cell({ expr: exprStr })
        originTbl.addRow("r1", { cells: originCells })

        try {
          oobModel.compile()
          expect.unreachable("Should have thrown ReferenceResolutionError")
        } catch (err) {
          if (!(err instanceof ReferenceResolutionError)) {
            expect.unreachable("Expected ReferenceResolutionError")
          }
          const targetTableId: string = err.targetTable
          expect(targetTableId.toUpperCase()).toBe("TARGET")
          expect(targetTableId).toBe("Target")
          expect(err.coordinate).toBe(`Origin["r1", "${originCol}"]`)
          expect(err.row).toBeNull()
          expect(err.col).toBeNull()
          expect(err.message).toContain(
            `Formula in cell 'Origin["r1", "${originCol}"]' has temporal offset ${expectedOffsetStr} which exceeds axis boundaries in table 'Target'`
          )
        }
      }

      const invModel = new Model({ name: "TargetInverted" })
      const invSheet = invModel.addSheet("Main")
      const invTarget = invSheet.addTable("Target", "Target")
      invTarget
        .addColumn("label", { role: "descriptor", header: "Label" })
        .addColumn("2024E", { role: "measure", header: "2024E" })
        .addColumn("2025E", { role: "measure", header: "2025E" })
      invTarget.addRow("r1", {
        cells: { label: "Item", "2024E": 10, "2025E": 20 },
      })
      const invOrigin = invSheet.addTable("Origin", "Origin")
      invOrigin
        .addColumn("label", { role: "descriptor", header: "Label" })
        .addColumn("2024E", { role: "measure", header: "2024E" })
        .addColumn("2025E", { role: "measure", header: "2025E" })
      invOrigin.addRow("r1", {
        cells: {
          label: "Item",
          "2024E": 10,
          "2025E": new Cell({ expr: 'SUM(Target["r1", col.prev.."label"])' }),
        },
      })
      try {
        invModel.compile()
        expect.unreachable("Should have thrown ReferenceResolutionError")
      } catch (err) {
        if (!(err instanceof ReferenceResolutionError)) {
          expect.unreachable("Expected ReferenceResolutionError")
        }
        expect(err.coordinate).toBe('Origin["r1", "2025E"]')
        expect(err.targetTable).toBe("Target")
        expect(err.row).toBeNull()
        expect(err.col).toBeNull()
        expect(err.message.toLowerCase()).toContain("inverted range")
      }
    })

    it("(i) statically validates dormant lazy branches, propagates IFERROR FunctionError, and confines CallArg omission", () => {
      const invalidCallCases: readonly (readonly [string, string])[] = [
        ["IF(TRUE, 10, UNKNOWN_FN())", "unknown function 'UNKNOWN_FN'"],
        ["IF(FALSE, SUM(), 10)", "too few arguments for 'SUM'"],
        ["IF(TRUE, 10, ABS(1, 2))", "too many arguments for 'ABS'"],
        ["IF(TRUE, 10, IFS(TRUE, 1, FALSE, 2))", "unknown function 'IFS'"],
        [
          "IF(TRUE, 10, ABS(_))",
          "argument 'number' at position 1 of 'ABS' cannot be omitted",
        ],
        ["IFS(TRUE, 1, FALSE, 2)", "unknown function 'IFS'"],
        ["IFERROR(10, UNKNOWN_FN())", "unknown function 'UNKNOWN_FN'"],
        ["IFERROR(ABS(1, 2, 3), 0)", "too many arguments for 'ABS'"],
        ["IFNA(10, 0)", "unknown function 'IFNA'"],
        ['COUNTA(@table["k1".."k2", @col])', "unknown function 'COUNTA'"],
        ["DAYS(45474, 45292)", "unknown function 'DAYS'"],
        ['ISBLANK(@table["k1", @col])', "unknown function 'ISBLANK'"],
        ['ISNA(@table["k1", @col])', "unknown function 'ISNA'"],
        ["CHOOSE(1, 10, SUM())", "too few arguments for 'SUM'"],
        ["SWITCH(1, 1, 10, 20)", "unknown function 'SWITCH'"],
        ["IF(FALSE, SWITCH(1, 1, 10, 20), 0)", "unknown function 'SWITCH'"],
        [
          'SUMIFS(@table["v1".."v2", @col], @table["k1".."k2", @col], 1)',
          "unknown function 'SUMIFS'",
        ],
        [
          'COUNTIFS(@table["k1".."k2", @col], 1)',
          "unknown function 'COUNTIFS'",
        ],
        [
          'AVERAGEIFS(@table["v1".."v2", @col], @table["k1".."k2", @col], 1)',
          "unknown function 'AVERAGEIFS'",
        ],
        [
          'MINIFS(@table["v1".."v2", @col], @table["k1".."k2", @col], 1)',
          "unknown function 'MINIFS'",
        ],
        [
          'MAXIFS(@table["v1".."v2", @col], @table["k1".."k2", @col], 1)',
          "unknown function 'MAXIFS'",
        ],
        [
          'XLOOKUP(1, @table["k1".."k2", @col], @table["v1".."v2", @col], UNKNOWN_FN())',
          "unknown function 'UNKNOWN_FN'",
        ],
        ["IF((1 / 0) > 0, UNKNOWN_FN(), 10)", "unknown function 'UNKNOWN_FN'"],
        ["IF(TRUE, 10, -(1 + UNKNOWN_FN()))", "unknown function 'UNKNOWN_FN'"],
        ["IF(FALSE, 10)", "too few arguments for 'IF'"],
        [
          "IF(FALSE, 10, _)",
          "argument 'value_if_false' at position 3 of 'IF' cannot be omitted",
        ],
        [
          "IF(TRUE, 10, _)",
          "argument 'value_if_false' at position 3 of 'IF' cannot be omitted",
        ],
        [
          "IF(TRUE, 10, IF(FALSE, 1, _))",
          "argument 'value_if_false' at position 3 of 'IF' cannot be omitted",
        ],
        [
          'INDEX(@table["k1".."k2", @col], 2, _)',
          "trailing argument 'col_num' at position 3 of 'INDEX' cannot use '_'",
        ],
        [
          "YEARFRAC(45292, 45474, _)",
          "trailing argument 'basis' at position 3 of 'YEARFRAC' cannot use '_'",
        ],
        [
          'IRR(@table["k1".."k2", @col], _)',
          "trailing argument 'guess' at position 2 of 'IRR' cannot use '_'",
        ],
        [
          'XIRR(@table["v1".."v2", @col], @table["k1".."k2", @col], _)',
          "trailing argument 'guess' at position 3 of 'XIRR' cannot use '_'",
        ],
        [
          "PMT(0.05, 10, -1000, _)",
          "trailing argument 'fv' at position 4 of 'PMT' cannot use '_'",
        ],
        [
          "PMT(0.05, 10, -1000, _, _)",
          "trailing argument 'fv' at position 4 of 'PMT' cannot use '_'",
        ],
        [
          'XMATCH(1, @table["k1".."k2", @col], _)',
          "trailing argument 'match_mode' at position 3 of 'XMATCH' cannot use '_'",
        ],
        [
          'XLOOKUP(1, @table["k1".."k2", @col], @table["v1".."v2", @col], _)',
          "trailing argument 'if_not_found' at position 4 of 'XLOOKUP' cannot use '_'",
        ],
        [
          'XLOOKUP(1, @table["k1".."k2", @col], @table["v1".."v2", @col], _, 0, _)',
          "trailing argument 'search_mode' at position 6 of 'XLOOKUP' cannot use '_'",
        ],
        [
          "ROUND(1.5, _)",
          "argument 'num_digits' at position 2 of 'ROUND' cannot be omitted",
        ],
        [
          "IF(_, 10, _)",
          "argument 'logical_test' at position 1 of 'IF' cannot be omitted",
        ],
        [
          'INDEX(@table["k1".."k2", @col], _, 2)',
          "argument 'row_num' at position 2 of 'INDEX' cannot be omitted",
        ],
      ]

      for (const [formula, expectedSubstr] of invalidCallCases) {
        const errModel = new Model({ name: "InvalidCallModel" })
        const sheet = errModel.addSheet("Main")
        const tbl = sheet.addTable("T", "Table")
        tbl.addColumn("c1", { role: "measure", header: "C1" })
        tbl.addRow("k1", { cells: { c1: 1 } })
        tbl.addRow("k2", { cells: { c1: 2 } })
        tbl.addRow("v1", { cells: { c1: 100 } })
        tbl.addRow("v2", { cells: { c1: 200 } })
        tbl.addRow("target", { expr: formula })

        try {
          errModel.compile()
          expect.unreachable(`Expected F8Error for formula: ${formula}`)
        } catch (err) {
          if (!(err instanceof F8Error)) {
            expect.unreachable("Expected F8Error")
          }
          expect(err.constructor).toBe(F8Error)
          expect(err.message).toContain(expectedSubstr)
        }
      }

      // Valid IFERROR domain error trapping, 2-arg XMATCH, and intermediate CallArg::Omitted lowering
      const okModel = new Model({ name: "ValidCallArgModel" })
      const okSheet = okModel.addSheet("Main")
      const okTbl = okSheet.addTable("T", "Table")
      okTbl.addColumn("c1", { role: "measure", header: "C1" })
      okTbl.addRow("k1", { cells: { c1: 100 } })
      okTbl.addRow("k2", { cells: { c1: 200 } })
      okTbl.addRow("v1", { cells: { c1: 10 } })
      okTbl.addRow("v2", { cells: { c1: 20 } })
      okTbl.addRow("iferror_ok", { expr: "IFERROR(10 / 0, 42)" })
      okTbl.addRow("xmatch_2arg", {
        expr: 'XMATCH(200, @table["k1".."k2", @col])',
      })
      okTbl.addRow("pmt_skip", { expr: "PMT(0.05, 10, -1000, _, 1)" })
      okTbl.addRow("pmt_explicit", { expr: "PMT(0.05, 10, -1000, 0, 1)" })
      okTbl.addRow("xlookup_omitted", {
        expr: 'XLOOKUP(100, @table["k1".."k2", @col], @table["v1".."v2", @col], _, 0, 1)',
      })
      okTbl.addRow("xlookup_2skip", {
        expr: 'XLOOKUP(100, @table["k1".."k2", @col], @table["v1".."v2", @col], _, _, -1)',
      })

      const compiled = okModel.compile()
      expect(compiled.num("T", "iferror_ok", "c1")).toBe(42)
      expect(compiled.num("T", "xmatch_2arg", "c1")).toBe(2)
      expect(compiled.num("T", "pmt_skip", "c1")).toBe(
        compiled.num("T", "pmt_explicit", "c1")
      )
      expect(compiled.num("T", "xlookup_omitted", "c1")).toBe(10)
      expect(compiled.num("T", "xlookup_2skip", "c1")).toBe(10)

      const xmatchCell = compiled.inspectCell("T", "xmatch_2arg", "c1")
      expect(xmatchCell.evaluatedValue).toEqual({ Number: 2 })
      expect(xmatchCell.excelFormula).not.toBeNull()
      expect(xmatchCell.excelFormula?.startsWith("=XMATCH(200,")).toBe(true)

      const pmtCell = compiled.inspectCell("T", "pmt_skip", "c1")
      expect(pmtCell.excelFormula).toBe("=PMT(0.05,10,-1000,,1)")

      const xlookupCell = compiled.inspectCell("T", "xlookup_omitted", "c1")
      expect(xlookupCell.excelFormula).not.toBeNull()
      expect(xlookupCell.excelFormula?.startsWith("=XLOOKUP(100,")).toBe(true)
      expect(xlookupCell.excelFormula?.endsWith(",,0,1)")).toBe(true)

      const xlookup2SkipCell = compiled.inspectCell("T", "xlookup_2skip", "c1")
      expect(xlookup2SkipCell.excelFormula).not.toBeNull()
      expect(xlookup2SkipCell.excelFormula?.startsWith("=XLOOKUP(100,")).toBe(
        true
      )
      expect(xlookup2SkipCell.excelFormula?.endsWith(",,,-1)")).toBe(true)

      // Invalid bare `_` outside direct function argument positions throws FormulaParseError
      for (const badSyntax of [
        "_",
        "1 + _",
        "IF(TRUE, 10, _ + 1)",
        "IF(TRUE, 10, (_))",
      ]) {
        const syntaxModel = new Model({ name: "InvalidUnderscoreSyntax" })
        const syntaxSheet = syntaxModel.addSheet("Main")
        const syntaxTbl = syntaxSheet.addTable("T", "Table")
        syntaxTbl.addColumn("c1", { role: "measure", header: "C1" })
        syntaxTbl.addRow("r1", { expr: badSyntax })

        expect(() => syntaxModel.compile()).toThrow(FormulaParseError)
      }
    })

    it("(j) enforces Cluster A1 strict operator, scalar, slice, ISERROR, and NA contracts", () => {
      // 1. Grammar strictness: unary `+`, chained comparisons, and invalid prev/next offsets -> FormulaParseError
      for (const badParse of [
        "+10",
        "+TRUE",
        "1 = 1 = TRUE",
        "1 < 2 < 3",
        "@table[row.prev(0), @col]",
        "@table[@row, col.next(0)]",
        "@table[@row, col.prev(5000000000)]",
      ]) {
        const parseModel = new Model({ name: "ParseStrictModel" })
        const parseTbl = parseModel
          .addSheet("Main")
          .addTable("T", "Parse Strict")
        parseTbl.addColumn("c1", { role: "measure", header: "C1" })
        parseTbl.addRow("r1", { expr: badParse })

        let caught: unknown
        try {
          parseModel.compile()
        } catch (err: unknown) {
          caught = err
        }
        expect(caught).toBeInstanceOf(FormulaParseError)
      }

      // 2. Type, EmptyFormulaResult, EmptyArgument, SliceInScalarContext, and ParamKind::Range -> exact F8Error (never TypeError)
      for (const [badF8, expectedSubstr] of [
        ['@table["a", @col]', "formula cannot evaluate to an empty cell"],
        ['INDEX(@table["a".."a", @col], 1)', "evaluated to an empty cell"],
        [
          'XLOOKUP("match", @table["k".."k", @col], @table["a".."a", @col])',
          "evaluated to an empty cell",
        ],
        [
          'XLOOKUP("miss", @table["k".."k", @col], @table["a".."a", @col], @table["a", @col])',
          "evaluated to an empty cell",
        ],
        ['IF(TRUE, @table["a", @col], 1)', "evaluated to an empty cell"],
        ['CHOOSE(1, @table["a", @col], 1)', "evaluated to an empty cell"],
        ['IFERROR(@table["a", @col], 1)', "evaluated to an empty cell"],
        ['ISERROR(@table["a", @col])', "evaluated to an empty cell"],
        ['"5" + 1', "expected number, found text"],
        ["TRUE * 10", "expected number, found boolean"],
        ['@table["a", @col] + 1', "evaluated to an empty cell"],
        ["IF(1, 10, 20)", "expected boolean, found number"],
        ['AND(@table["a", @col], TRUE)', "evaluated to an empty cell"],
        ['100 < "1"', "cannot compare '<' operands of types number and text"],
        ['"" < FALSE', "cannot compare '<' operands of types text and boolean"],
        ['@table["a", @col] = ""', "evaluated to an empty cell"],
        ['@table["a", @col] = FALSE', "evaluated to an empty cell"],
        ['IFERROR(@table["a", @col] + 1, 0)', "evaluated to an empty cell"],
        ['@table["r1".."r2", @col]', "slice"],
        ['@table["r1".."r1", @col]', "slice"],
        ['ISERROR(@table["r1".."r1", @col])', "slice"],
        ["COUNT(10)", "expected range"],
        ['COUNT(@table["a", @col])', "evaluated to an empty cell"],
        ['SUMPRODUCT("abc")', "expected range"],
        ["SWITCH(1, 1, 10, 20)", "unknown function 'SWITCH'"],
      ] as const) {
        const errModel = new Model({ name: "StrictErrorModel" })
        const errTbl = errModel.addSheet("Main").addTable("T", "Strict Error")
        errTbl.addColumn("c1", { role: "measure", header: "C1" })
        errTbl.addRow("a", { cells: { c1: null } })
        errTbl.addRow("k", { cells: { c1: "match" } })
        errTbl.addRow("r1", { cells: { c1: 10 } })
        errTbl.addRow("r2", { cells: { c1: 20 } })
        errTbl.addRow("target", { expr: badF8 })

        let caught: unknown
        try {
          errModel.compile()
        } catch (err: unknown) {
          caught = err
        }
        expect(caught).toBeInstanceOf(F8Error)
        expect(
          caught instanceof F8Error && caught.constructor === F8Error
        ).toBe(true)
        expect(caught instanceof TypeError).toBe(false)
        if (caught instanceof F8Error) {
          expect(caught.message).toContain(expectedSubstr)
        }
      }

      // 3. Valid ISERROR, NA(), dormant empty branches, parenthesized comparisons, and sparse Slice AND
      const model = new Model({
        name: "IserrorAndNaModel",
        theme: "corporate_navy",
      })
      const tbl = model
        .addSheet("Main")
        .addTable("T", "Blank Guard & Information", { currency: "USD" })
      tbl.addColumn("c1", { role: "measure", header: "C1" })

      tbl.addRow("a", { cells: { c1: null }, format: "currency", decimals: 1 })
      tbl.addRow("k", { cells: { c1: "match" } })
      tbl.addRow("f1", { cells: { c1: null } })
      tbl.addRow("f2", { cells: { c1: true } })
      tbl.addRow("b", {
        expr: 'IF(FALSE, @table["a", @col], 0)',
        format: "currency",
        decimals: 1,
      })
      tbl.addRow("if_guard_a", {
        expr: 'IF(FALSE, @table["a", @col], "")',
        format: "currency",
        decimals: 1,
      })
      tbl.addRow("ie_guarded", { expr: 'ISERROR(@table["b", @col])' })
      tbl.addRow("ie_empty_str", { expr: 'ISERROR("")' })
      tbl.addRow("ie_div0", { expr: "ISERROR(1 / 0)" })
      tbl.addRow("na_cell", { expr: "NA()" })
      tbl.addRow("na_trapped", { expr: "IFERROR(IF(FALSE, 10, NA()), 0)" })
      tbl.addRow("paren_cmp", { expr: "(1 = 1) = TRUE" })
      tbl.addRow("and_sparse", { expr: 'AND(@table["f1".."f2", @col])' })
      tbl.addRow("b_eq_zero", { expr: '(@table["b", @col] = 0)' })
      tbl.addRow("count_a", { expr: 'COUNT(@table["a".."a", @col])' })
      tbl.addRow("count_b", { expr: 'COUNT(@table["b", @col])' })

      const compiled = model.compile()

      // Literal null cell remains Empty; .num() still throws host TypeError
      expect(compiled.value("T", "a", "c1")).toBeNull()
      expect(() => compiled.num("T", "a", "c1")).toThrow(TypeError)
      expect(compiled.formatted("T", "a", "c1")).toBe("")
      expect(compiled.inspectCell("T", "a", "c1").evaluatedValue).toBe("Empty")

      // Guarded formula cell evaluates to +0
      expect(Object.is(compiled.value("T", "b", "c1"), 0)).toBe(true)
      expect(Object.is(compiled.num("T", "b", "c1"), 0)).toBe(true)
      expect(compiled.formatted("T", "b", "c1")).toBe("$0.0")

      expect(compiled.value("T", "if_guard_a", "c1")).toBe("")
      expect(compiled.formatted("T", "if_guard_a", "c1")).toBe("")
      expect(compiled.value("T", "ie_guarded", "c1")).toBe(false)
      expect(compiled.value("T", "ie_empty_str", "c1")).toBe(false)
      expect(compiled.value("T", "ie_div0", "c1")).toBe(true)

      const naInfo = compiled.inspectCell("T", "na_cell", "c1")
      expect(compiled.value("T", "na_cell", "c1")).toBe("#N/A")
      expect(naInfo.excelFormula).toBe("=NA()")
      expect(() => compiled.num("T", "na_cell", "c1")).toThrow(TypeError)
      expect(compiled.num("T", "na_trapped", "c1")).toBe(0)

      expect(compiled.value("T", "paren_cmp", "c1")).toBe(true)
      expect(compiled.value("T", "and_sparse", "c1")).toBe(true)
      expect(compiled.value("T", "b_eq_zero", "c1")).toBe(true)
      expect(compiled.num("T", "count_a", "c1")).toBe(0)
      expect(compiled.num("T", "count_b", "c1")).toBe(1)
    })

    it("(k) normalizes negative zero to +0", () => {
      const model = new Model({ name: "NegZeroModel" })
      const tbl = model.addSheet("Main").addTable("T", "Neg Zero")
      tbl.addColumn("num", { role: "measure", header: "Number" })

      tbl.addRow("r1", { cells: { num: 42 } })
      tbl.addRow("r2", { cells: { num: -0 } })

      const compiled = model.compile()
      expect(Object.is(compiled.value("T", "r2", "num"), 0)).toBe(true)
    })

    it("(l) enforces Cluster A2 monomorphic branches, dormant memoized validation, and lookup/index strictness", () => {
      // 1. Stage A & Stage B rejections throw exact F8Error (never host TypeError or 'dormant')
      for (const badA2 of [
        "IF(TRUE, 10)",
        "SWITCH(1, 1, 10, 20)",
        "IF(FALSE, SWITCH(1, 1, 10, 20), 0)",
        'IF(TRUE, 10, "NM")',
        'IFERROR(10 / 0, "N/A")',
        'CHOOSE(1, 10, "NM")',
        'IF(FALSE, IF(TRUE, "a", "b") = IF(FALSE, 1, 2), TRUE)',
        'ROUND(10, IF(TRUE, "a", "b"))',
        'ROUND(10, IF(TRUE, 2, "bad"))',
        '1 + INDEX(@table["txt1".."txt2", @col], @table["dyn_oob_idx", @col])',
        '1 = XLOOKUP("Missing", @table["cat1".."cat2", @col], @table["txt1".."txt2", @col])',
        'ABS(XLOOKUP("Missing", @table["cat1".."cat2", @col], @table["txt1".."txt2", @col]))',
        'IF(XLOOKUP("Missing", @table["cat1".."cat2", @col], @table["txt1".."txt2", @col]), 10, 20)',
        'XMATCH(IF(FALSE, "Alpha", NA()), @table["num1".."num2", @col])',
        'XMATCH(INDEX(@table["txt1".."txt2", @col], @table["dyn_oob_idx", @col]), @table["num1".."num2", @col])',
        'XLOOKUP(XLOOKUP("Missing", @table["cat1".."cat2", @col], @table["txt1".."txt2", @col]), @table["num1".."num2", @col], @table["num1".."num2", @col])',
        '1 + XLOOKUP("Beta", @table["cat1".."cat2", @col], @table["num1".."num2", @col], "NM")',
        'IFERROR(@table["null_cell", @col], 1)',
        'IFERROR(1 / 0, @table["null_cell", @col])',
        'ISERROR(IFERROR(@table["null_cell", @col], 1))',
        'IF(TRUE, @table["num1", @col], @table["txt1", @col])',
        'IF(@table["flag_false", @col], @table["txt1", @col] + 5, 0)',
        'IF(@table["flag_false", @col], @table["num1", @col] < @table["txt1", @col], FALSE)',
        'IF(TRUE, 10, XLOOKUP("Beta", @table["cat1".."cat2", @col], @table["txt1".."txt2", @col]))',
        'IF(TRUE, 10, INDEX(@table["txt1".."txt2", @col], @table["dyn_idx", @col]))',
        'IFERROR(INDEX(@table["txt1".."txt2", @col], @table["dyn_oob_idx", @col]), 10)',
        'IFERROR(XLOOKUP("Missing", @table["cat1".."cat2", @col], @table["txt1".."txt2", @col]), 10)',
        'IFERROR(@table["err_txt", @col], 10)',
        'IFERROR(@table["err_oob_txt", @col], 10)',
        '1 + @table["err_txt", @col]',
        '@table["err_txt", @col] = 10',
        'IFERROR(@table["err_div0", @col], "fallback")',
        'AND(@table["c1".."err_txt", @col])',
        'AND(@table["err_txt".."err_txt", @col])',
        'IF(FALSE, AND(@table["c1".."err_txt", @col]), FALSE)',
        'XLOOKUP(10, @table["num_adj".."err_txt", @col], @table["txt1".."txt2", @col])',
        'XMATCH(10, @table["err_txt".."err_txt", @col])',
        'XMATCH(10, @table["err_txt".."err_txt", @col], 0, 2)',
        'INDEX(@table["num_adj".."err_txt", @col], 1)',
        'XLOOKUP("Alpha", @table["cat1".."cat2", @col], @table["num_adj".."err_txt", @col])',
        'IFERROR(INDEX(@table["err_div0".."err_div0_2", @col], 1), "fallback")',
        'XMATCH("Alpha", @table["txt1".."txt2", @col], "abc")',
        'INDEX(@table["num1".."txt1", @col], 1)',
      ]) {
        const errModel = new Model({ name: "ClusterA2ErrorModel" })
        const errTbl = errModel
          .addSheet("Main")
          .addTable("T", "Cluster A2 Error")
        errTbl.addColumn("c1", { role: "measure", header: "C1" })
        errTbl.addRow("null_cell", { cells: { c1: null } })
        errTbl.addRow("num1", { cells: { c1: 10 } })
        errTbl.addRow("num2", { cells: { c1: 20 } })
        errTbl.addRow("txt1", { cells: { c1: "Alpha" } })
        errTbl.addRow("txt2", { cells: { c1: "Beta" } })
        errTbl.addRow("cat1", { cells: { c1: "Alpha" } })
        errTbl.addRow("cat2", { cells: { c1: "Beta" } })
        errTbl.addRow("flag_false", { cells: { c1: false } })
        errTbl.addRow("flt_cell", { cells: { c1: 2.5 } })
        errTbl.addRow("dyn_idx", { expr: "1 + 0" })
        errTbl.addRow("dyn_oob_idx", { expr: "5 + 0" })
        if (badA2.includes('"c1".."err_txt"')) {
          errTbl.addRow("num_adj", { cells: { c1: 10 } })
          errTbl.addRow("c1", { cells: { c1: true } })
        } else {
          errTbl.addRow("c1", { cells: { c1: true } })
          errTbl.addRow("num_adj", { cells: { c1: 10 } })
        }
        errTbl.addRow("err_txt", {
          expr: 'XLOOKUP("Missing", @table["cat1".."cat2", @col], @table["txt1".."txt2", @col])',
        })
        errTbl.addRow("err_oob_txt", {
          expr: 'INDEX(@table["txt1".."txt2", @col], @table["dyn_oob_idx", @col])',
        })
        errTbl.addRow("err_div0", { expr: "1 / 0" })
        errTbl.addRow("err_div0_2", { expr: "2 / 0" })
        errTbl.addRow("unsort1", { cells: { c1: 10 } })
        errTbl.addRow("unsort2", { cells: { c1: 30 } })
        errTbl.addRow("unsort3", { cells: { c1: 20 } })
        errTbl.addRow("errk1", { cells: { c1: 10 } })
        errTbl.addRow("errk2", { expr: "1 / 0" })
        errTbl.addRow("target", { expr: badA2 })

        let caught: unknown
        try {
          errModel.compile()
        } catch (err: unknown) {
          caught = err
        }
        expect(caught).toBeInstanceOf(F8Error)
        expect(
          caught instanceof F8Error && caught.constructor === F8Error
        ).toBe(true)
        expect(caught instanceof TypeError).toBe(false)
        expect(
          caught instanceof F8Error && !caught.message.includes("dormant")
        ).toBe(true)
      }

      // 2. Valid monomorphic branches, taken integer arm, error ValueType provenance, and binary search
      const okModel = new Model({ name: "ClusterA2ValidModel" })
      const okTbl = okModel.addSheet("Main").addTable("T", "Cluster A2 Valid")
      okTbl.addColumn("c1", { role: "measure", header: "C1" })
      okTbl.addRow("null_cell", { cells: { c1: null } })
      okTbl.addRow("flt_cell", { cells: { c1: 2.5 } })
      okTbl.addRow("cat1", { cells: { c1: "Alpha" } })
      okTbl.addRow("cat2", { cells: { c1: "Beta" } })
      okTbl.addRow("txt1", { cells: { c1: "one" } })
      okTbl.addRow("txt2", { cells: { c1: "two" } })
      okTbl.addRow("sp1", { cells: { c1: 10 } })
      okTbl.addRow("sp2", { cells: { c1: null } })
      okTbl.addRow("sp3", { cells: { c1: 30 } })
      okTbl.addRow("asc1", { cells: { c1: 10 } })
      okTbl.addRow("asc2", { cells: { c1: 20 } })
      okTbl.addRow("asc3", { cells: { c1: 30 } })
      okTbl.addRow("asc4", { cells: { c1: 40 } })
      okTbl.addRow("desc1", { cells: { c1: 40 } })
      okTbl.addRow("desc2", { cells: { c1: 30 } })
      okTbl.addRow("desc3", { cells: { c1: 20 } })
      okTbl.addRow("desc4", { cells: { c1: 10 } })
      okTbl.addRow("if_text", { expr: 'IF(TRUE, "PASS", "FAIL")' })
      okTbl.addRow("if_na_bottom", { expr: "IF(10 > 0, 100 / 10, NA())" })
      okTbl.addRow("round_taken_lit", { expr: "ROUND(10, IF(TRUE, 2, 2.5))" })
      okTbl.addRow("round_taken_cell", {
        expr: 'ROUND(10, IF(TRUE, 2, @table["flt_cell", @col]))',
      })
      okTbl.addRow("round_guard_cell", {
        expr: 'IF(FALSE, ROUND(10, @table["flt_cell", @col]), 0)',
      })
      okTbl.addRow("helper_guard", {
        expr: 'IF(TRUE, 0, @table["null_cell", @col] + 5)',
      })
      okTbl.addRow("index_sparse", {
        expr: 'INDEX(@table["sp1".."sp3", @col], 3)',
      })
      okTbl.addRow("xmatch_bin_asc", {
        expr: 'XMATCH(30, @table["asc1".."asc4", @col], 0, 2)',
      })
      okTbl.addRow("xlookup_bin_desc", {
        expr: 'XLOOKUP(25, @table["desc1".."desc4", @col], @table["asc1".."asc4", @col], -1, -1, -2)',
      })
      okTbl.addRow("add_na", { expr: "1 + IF(FALSE, 10, NA())" })
      okTbl.addRow("xmatch_na", {
        expr: 'XMATCH(NA(), @table["asc1".."asc2", @col])',
      })
      okTbl.addRow("err_txt", {
        expr: 'XLOOKUP("Missing", @table["cat1".."cat2", @col], @table["txt1".."txt2", @col])',
      })
      okTbl.addRow("err_div0", { expr: "1 / 0" })
      okTbl.addRow("err_div0_2", { expr: "2 / 0" })
      okTbl.addRow("c1", { cells: { c1: true } })
      okTbl.addRow("err_na", { expr: "NA()" })
      okTbl.addRow("ok_iferr_txt", {
        expr: 'IFERROR(@table["err_txt", @col], "fallback")',
      })
      okTbl.addRow("ok_iferr_div0", {
        expr: 'IFERROR(@table["err_div0", @col], 0)',
      })
      okTbl.addRow("ok_iferr_idx_div0", {
        expr: 'IFERROR(INDEX(@table["err_div0".."err_div0_2", @col], 1), 0)',
      })
      okTbl.addRow("ok_add_div0", { expr: '1 + @table["err_div0", @col]' })
      okTbl.addRow("ok_iferr_na_num", {
        expr: 'IFERROR(@table["err_na", @col], 10)',
      })
      okTbl.addRow("ok_iferr_na_txt", {
        expr: 'IFERROR(@table["err_na", @col], "fallback")',
      })
      okTbl.addRow("ok_and_na_slice", {
        expr: 'AND(@table["c1".."err_na", @col])',
      })

      const compiled = okModel.compile()
      expect(compiled.value("T", "if_text", "c1")).toBe("PASS")
      expect(compiled.num("T", "if_na_bottom", "c1")).toBe(10)
      expect(compiled.num("T", "round_taken_lit", "c1")).toBe(10)
      expect(compiled.num("T", "round_taken_cell", "c1")).toBe(10)
      expect(compiled.num("T", "round_guard_cell", "c1")).toBe(0)
      expect(compiled.num("T", "helper_guard", "c1")).toBe(0)
      expect(compiled.num("T", "index_sparse", "c1")).toBe(30)
      expect(compiled.num("T", "xmatch_bin_asc", "c1")).toBe(3)
      expect(compiled.num("T", "xlookup_bin_desc", "c1")).toBe(30)
      expect(compiled.value("T", "add_na", "c1")).toBe("#N/A")
      expect(compiled.value("T", "xmatch_na", "c1")).toBe("#N/A")
      expect(compiled.value("T", "ok_iferr_txt", "c1")).toBe("fallback")
      expect(compiled.num("T", "ok_iferr_div0", "c1")).toBe(0)
      expect(compiled.num("T", "ok_iferr_idx_div0", "c1")).toBe(0)
      expect(compiled.value("T", "ok_add_div0", "c1")).toBe("#DIV/0!")
      expect(compiled.num("T", "ok_iferr_na_num", "c1")).toBe(10)
      expect(compiled.value("T", "ok_iferr_na_txt", "c1")).toBe("fallback")
      expect(compiled.value("T", "ok_and_na_slice", "c1")).toBe("#N/A")
    })

    it("(m) enforces Cluster B descriptor roles, sparse slice aggregation, and strict date/annuity/basis domains", () => {
      // 1. Stage A & Stage B rejections throw exact F8Error (never host TypeError or 'dormant')
      const badClusterB: readonly (readonly [string, string])[] = [
        // Scenario 1: Descriptor references in numeric/financial aggregations
        [
          'SUM(@table["r1".."r3", "line_item"])',
          "cannot reference descriptor column",
        ],
        [
          'SUM(@table["r1", "line_item"])',
          "cannot reference descriptor column",
        ],
        [
          'AVERAGE(@table["r1".."r3", "line_item"])',
          "cannot reference descriptor column",
        ],
        [
          'MIN(@table["r1".."r3", "line_item"])',
          "cannot reference descriptor column",
        ],
        [
          'MAX(@table["r1".."r3", "line_item"])',
          "cannot reference descriptor column",
        ],
        [
          'MEDIAN(@table["r1".."r3", "line_item"])',
          "cannot reference descriptor column",
        ],
        [
          'COUNT(@table["r1".."r3", "line_item"])',
          "cannot reference descriptor column",
        ],
        [
          'SUMPRODUCT(@table["r1".."r3", "line_item"], @table["r1".."r3", "c1"])',
          "cannot reference descriptor column",
        ],
        [
          'NPV(0.1, @table["r1".."r3", "line_item"])',
          "cannot reference descriptor column",
        ],
        [
          'IRR(@table["r1".."r3", "line_item"])',
          "cannot reference descriptor column",
        ],
        [
          'XNPV(0.1, @table["r1".."r3", "line_item"], @table["d1".."d3", "c1"])',
          "cannot reference descriptor column",
        ],
        [
          'XIRR(@table["cf1".."cf3", "c1"], @table["r1".."r3", "line_item"])',
          "cannot reference descriptor column",
        ],
        [
          'IF(FALSE, SUM(@table["r1".."r3", "line_item"]), 0)',
          "cannot reference descriptor column",
        ],
        // Scenario 2: Non-numeric cells, SingleCell Empty refs, and NPV/IRR/XNPV/XIRR Empty holes
        ['SUM(@table["txt1".."txt2", "c1"])', "expected number, found text"],
        [
          'SUM(@table["bool1".."bool2", "c1"])',
          "expected number, found boolean",
        ],
        ["SUM(TRUE, 5)", "expected number, found boolean"],
        ['SUM(@table["null1", "c1"])', "evaluated to an empty cell"],
        [
          'AVERAGE(@table["r1", "c1"], @table["null1", "c1"])',
          "evaluated to an empty cell",
        ],
        ['MIN(@table["txt1".."txt2", "c1"])', "expected number, found text"],
        ['MAX(@table["null1", "c1"])', "evaluated to an empty cell"],
        [
          'MEDIAN(@table["bool1".."bool2", "c1"])',
          "expected number, found boolean",
        ],
        ['COUNT(@table["txt1".."txt2", "c1"])', "expected number, found text"],
        ['COUNT(@table["null1", "c1"])', "evaluated to an empty cell"],
        [
          'SUMPRODUCT(@table["txt1".."txt2", "c1"], @table["r1".."r2", "c1"])',
          "expected number, found text",
        ],
        [
          'SUMPRODUCT(@table["bool1".."bool2", "c1"], @table["r1".."r2", "c1"])',
          "expected number, found boolean",
        ],
        [
          'IFERROR(SUM(@table["null1", "c1"]), 0)',
          "evaluated to an empty cell",
        ],
        [
          'NPV(0.1, @table["cf_hole1".."cf_hole3", "c1"])',
          "evaluated to an empty cell",
        ],
        [
          'IRR(@table["cf_hole1".."cf_hole3", "c1"])',
          "evaluated to an empty cell",
        ],
        [
          'XNPV(0.1, @table["cf_hole1".."cf_hole3", "c1"], @table["d1".."d3", "c1"])',
          "evaluated to an empty cell",
        ],
        [
          'XIRR(@table["cf1".."cf3", "c1"], @table["d_hole1".."d_hole3", "c1"])',
          "evaluated to an empty cell",
        ],
        // Scenario 5: ShapePolicy precedence
        [
          'XNPV(-2.0, @table["r1".."r2", "c1".."c2"], @table["r1".."r2", "c1".."c2"])',
          "requires a 1D slice, found 2x2",
        ],
        [
          'XNPV(0.1, @table["cf1".."cf3", "c1"], @table["zero_serial".."zero_serial", "c1"])',
          "length mismatch in 'XNPV'",
        ],
      ]

      for (const [formula, expectedSubstr] of badClusterB) {
        const errModel = new Model({ name: "ClusterBErrorModel" })
        const errTbl = errModel
          .addSheet("Main")
          .addTable("T", "Cluster B Error")
        errTbl
          .addColumn("line_item", { role: "descriptor", header: "Item" })
          .addColumn("c1", { role: "measure", header: "C1" })
          .addColumn("c2", { role: "measure", header: "C2" })
        errTbl.addRow("r1", { cells: { line_item: "Rev", c1: 10, c2: 1 } })
        errTbl.addRow("r2", { cells: { line_item: "Cost", c1: 20, c2: 2 } })
        errTbl.addRow("r3", { cells: { line_item: "OpEx", c1: 30, c2: 3 } })
        errTbl.addRow("txt1", {
          cells: { line_item: "T1", c1: "Alpha", c2: 0 },
        })
        errTbl.addRow("txt2", { cells: { line_item: "T2", c1: "Beta", c2: 0 } })
        errTbl.addRow("bool1", { cells: { line_item: "B1", c1: true, c2: 0 } })
        errTbl.addRow("bool2", { cells: { line_item: "B2", c1: false, c2: 0 } })
        errTbl.addRow("null1", { cells: { line_item: "N1", c1: null, c2: 0 } })
        errTbl.addRow("cf1", { cells: { line_item: "CF1", c1: -1000, c2: 0 } })
        errTbl.addRow("cf2", { cells: { line_item: "CF2", c1: 600, c2: 0 } })
        errTbl.addRow("cf3", { cells: { line_item: "CF3", c1: 600, c2: 0 } })
        errTbl.addRow("cf_hole1", {
          cells: { line_item: "CFH1", c1: -1000, c2: 0 },
        })
        errTbl.addRow("cf_hole2", {
          cells: { line_item: "CFH2", c1: null, c2: 0 },
        })
        errTbl.addRow("cf_hole3", {
          cells: { line_item: "CFH3", c1: 1200, c2: 0 },
        })
        errTbl.addRow("d1", { cells: { line_item: "D1", c1: 45292, c2: 0 } })
        errTbl.addRow("d2", { cells: { line_item: "D2", c1: 45658, c2: 0 } })
        errTbl.addRow("d3", { cells: { line_item: "D3", c1: 46023, c2: 0 } })
        errTbl.addRow("d_hole1", {
          cells: { line_item: "DH1", c1: 45292, c2: 0 },
        })
        errTbl.addRow("d_hole2", {
          cells: { line_item: "DH2", c1: null, c2: 0 },
        })
        errTbl.addRow("d_hole3", {
          cells: { line_item: "DH3", c1: 46023, c2: 0 },
        })
        errTbl.addRow("yr_ok", { cells: { line_item: "YOK", c1: 2024, c2: 0 } })
        errTbl.addRow("yr_24", { cells: { line_item: "Y24", c1: 24, c2: 0 } })
        errTbl.addRow("day_29", { cells: { line_item: "D29", c1: 29, c2: 0 } })
        errTbl.addRow("zero_serial", {
          cells: { line_item: "ZS", c1: 0, c2: 0 },
        })
        errTbl.addRow("target", {
          cells: {
            line_item: "Target",
            c1: new Cell({ expr: formula }),
            c2: 0,
          },
        })

        let caught: unknown
        try {
          errModel.compile()
        } catch (err: unknown) {
          caught = err
        }
        expect(caught).toBeInstanceOf(F8Error)
        expect(
          caught instanceof F8Error && caught.constructor === F8Error
        ).toBe(true)
        expect(caught instanceof TypeError).toBe(false)
        if (caught instanceof F8Error) {
          expect(caught.message.includes("dormant")).toBe(false)
          expect(caught.message).toContain(expectedSubstr)
        }
      }

      // 2. Valid descriptor lookups, sparse slices, COUNT error skipping, overflow #NUM!, and date parity
      const okModel = new Model({
        name: "ClusterBValidModel",
        theme: "corporate_navy",
      })
      const okTbl = okModel.addSheet("Main").addTable("T", "Cluster B Valid")
      okTbl
        .addColumn("line_item", { role: "descriptor", header: "Item" })
        .addColumn("c1", { role: "measure", header: "C1" })
        .addColumn("w", { role: "measure", header: "Weight" })

      okTbl.addRow("r1", { cells: { line_item: "Rev", c1: 10, w: 1 } })
      okTbl.addRow("r2", { cells: { line_item: "Cost", c1: 20, w: 2 } })
      okTbl.addRow("r3", { cells: { line_item: "OpEx", c1: 30, w: 3 } })

      okTbl.addRow("sp1", { cells: { line_item: "S1", c1: null, w: 5 } })
      okTbl.addRow("sp2", { cells: { line_item: "S2", c1: 0, w: 2 } })
      okTbl.addRow("sp3", { cells: { line_item: "S3", c1: 20, w: 4 } })
      okTbl.addRow("sp4", { cells: { line_item: "S4", c1: null, w: 9 } })

      okTbl.addRow("an1", { cells: { line_item: "AN1", c1: null, w: 0 } })
      okTbl.addRow("an2", { cells: { line_item: "AN2", c1: null, w: 0 } })

      okTbl.addRow("er1", { cells: { line_item: "E1", c1: 10, w: 0 } })
      okTbl.addRow("er2", {
        cells: { line_item: "E2", c1: new Cell({ expr: "1 / 0" }), w: 0 },
      })
      okTbl.addRow("er3", { cells: { line_item: "E3", c1: 20, w: 0 } })

      okTbl.addRow("big1", { cells: { line_item: "BG1", c1: 1e308, w: 1e200 } })
      okTbl.addRow("big2", { cells: { line_item: "BG2", c1: 1e308, w: 1e200 } })

      okTbl.addRow("yr_ok", { cells: { line_item: "Y", c1: 2024, w: 0 } })
      okTbl.addRow("mo_feb", { cells: { line_item: "M", c1: 2, w: 0 } })
      okTbl.addRow("day_29", { cells: { line_item: "D", c1: 29, w: 0 } })
      okTbl.addRow("type_1", { cells: { line_item: "T", c1: 1, w: 0 } })
      okTbl.addRow("basis_3", { cells: { line_item: "B", c1: 3, w: 0 } })
      okTbl.addRow("zero_date", {
        cells: { line_item: "ZD", c1: 0, w: 0 },
        format: "date",
      })

      const addCheck = (rowId: string, formula: string): void => {
        okTbl.addRow(rowId, {
          cells: { line_item: rowId, c1: new Cell({ expr: formula }), w: 0 },
        })
      }

      addCheck("desc_xmatch", 'XMATCH("OpEx", @table["r1".."r3", "line_item"])')
      addCheck(
        "desc_xlookup",
        'XLOOKUP("Rev", @table["r1".."r3", "line_item"], @table["r1".."r3", "c1"])'
      )
      addCheck("desc_index", 'INDEX(@table["r1".."r3", "line_item"], 2)')
      addCheck("guard_sum", 'IF(TRUE, 0, SUM(@table["sp1", "c1"]))')

      addCheck("sum_sparse", 'SUM(@table["sp1".."sp4", "c1"])')
      addCheck("avg_sparse", 'AVERAGE(@table["sp1".."sp4", "c1"])')
      addCheck("cnt_sparse", 'COUNT(@table["sp1".."sp4", "c1"])')
      addCheck(
        "sp_sparse",
        'SUMPRODUCT(@table["sp1".."sp4", "c1"], @table["sp1".."sp4", "w"])'
      )

      addCheck("sum_all_null", 'SUM(@table["an1".."an2", "c1"])')
      addCheck("avg_all_null", 'AVERAGE(@table["an1".."an2", "c1"])')
      addCheck("med_all_null", 'MEDIAN(@table["an1".."an2", "c1"])')
      addCheck("min_all_null", 'MIN(@table["an1".."an2", "c1"])')
      addCheck("max_all_null", 'MAX(@table["an1".."an2", "c1"])')
      addCheck("cnt_all_null", 'COUNT(@table["an1".."an2", "c1"])')

      addCheck("cnt_err_slice", 'COUNT(@table["er1".."er3", "c1"])')
      addCheck("sum_err_slice", 'SUM(@table["er1".."er3", "c1"])')

      addCheck("sum_ovf", 'SUM(@table["big1".."big2", "c1"])')
      addCheck(
        "sp_ovf",
        'SUMPRODUCT(@table["big1".."big1", "w"], @table["big2".."big2", "w"])'
      )
      addCheck("max_big", 'MAX(@table["big1".."big2", "c1"])')

      addCheck("date_1900_leap", "DATE(1900, 2, 29)")
      addCheck(
        "date_dyn",
        'DATE(@table["yr_ok", "c1"], @table["mo_feb", "c1"], @table["day_29", "c1"])'
      )
      addCheck("pmt_dyn", 'PMT(0.05, 10, -1000, 0, @table["type_1", "c1"])')
      addCheck("yf_dyn", 'YEARFRAC(45292, 45658, @table["basis_3", "c1"])')
      addCheck("yr_min", "YEAR(1)")
      addCheck("yr_max", "YEAR(2958465.9)")
      addCheck(
        "yr_guard",
        'IF(@table["zero_date", "c1"] >= 1, YEAR(@table["zero_date", "c1"]), 2024)'
      )
      addCheck("edate_udf", "EDATE(DATE(1900, 1, 15), -2)")
      addCheck("eomonth_ovf", "EOMONTH(DATE(9999, 12, 1), 2)")
      addCheck("yr_edate_bubble", "YEAR(EDATE(DATE(1900, 1, 15), -2))")
      addCheck("round_float", "ROUND(10, 2.5)")
      addCheck("date_yr24", "DATE(24, 1, 1)")
      addCheck("idx_oob", 'INDEX(@table["r1".."r3", "c1"], 5)')
      addCheck("choose_zero", "CHOOSE(0, 10, 20)")
      addCheck("xmatch_bad_mode", 'XMATCH(10, @table["r1".."r3", "c1"], 9)')

      const compiled = okModel.compile()
      expect(compiled.num("T", "desc_xmatch", "c1")).toBe(3)
      expect(compiled.num("T", "desc_xlookup", "c1")).toBe(10)
      expect(compiled.value("T", "desc_index", "c1")).toBe("Cost")
      expect(compiled.num("T", "guard_sum", "c1")).toBe(0)

      expect(compiled.num("T", "sum_sparse", "c1")).toBe(20)
      expect(compiled.num("T", "avg_sparse", "c1")).toBe(10)
      expect(compiled.num("T", "cnt_sparse", "c1")).toBe(2)
      expect(compiled.num("T", "sp_sparse", "c1")).toBe(80)

      expect(compiled.num("T", "sum_all_null", "c1")).toBe(0)
      expect(compiled.value("T", "avg_all_null", "c1")).toBe("#DIV/0!")
      expect(compiled.value("T", "med_all_null", "c1")).toBe("#NUM!")
      expect(compiled.num("T", "min_all_null", "c1")).toBe(0)
      expect(compiled.num("T", "max_all_null", "c1")).toBe(0)
      expect(compiled.num("T", "cnt_all_null", "c1")).toBe(0)

      expect(compiled.num("T", "cnt_err_slice", "c1")).toBe(2)
      expect(compiled.value("T", "sum_err_slice", "c1")).toBe("#DIV/0!")

      expect(compiled.value("T", "sum_ovf", "c1")).toBe("#NUM!")
      expect(compiled.value("T", "sp_ovf", "c1")).toBe("#NUM!")
      expect(compiled.num("T", "max_big", "c1")).toBe(1e308)

      expect(compiled.num("T", "date_1900_leap", "c1")).toBe(60)
      expect(compiled.num("T", "date_dyn", "c1")).toBe(45351)
      expect(compiled.num("T", "pmt_dyn", "c1")).toBeGreaterThan(120)
      expect(compiled.num("T", "yf_dyn", "c1")).toBeCloseTo(366 / 365, 10)
      expect(compiled.num("T", "yr_min", "c1")).toBe(1900)
      expect(compiled.num("T", "yr_max", "c1")).toBe(9999)
      expect(compiled.num("T", "yr_guard", "c1")).toBe(2024)
      expect(compiled.formatted("T", "zero_date", "c1")).toBe("1900-01-00")
      expect(compiled.value("T", "edate_udf", "c1")).toBe("#NUM!")
      expect(compiled.value("T", "eomonth_ovf", "c1")).toBe("#NUM!")
      expect(compiled.value("T", "yr_edate_bubble", "c1")).toBe("#NUM!")
      expect(compiled.value("T", "round_float", "c1")).toBe("#NUM!")
      expect(compiled.value("T", "date_yr24", "c1")).toBe("#NUM!")
      expect(compiled.value("T", "idx_oob", "c1")).toBe("#REF!")
      expect(compiled.value("T", "choose_zero", "c1")).toBe("#VALUE!")
      expect(compiled.value("T", "xmatch_bad_mode", "c1")).toBe("#VALUE!")
    })

    it("(n) rejects malformed dotted names, retired ERROR.TYPE, and evaluates ISERROR error introspection", () => {
      for (const badParse of ["ERROR . TYPE(1 / 0)", "error.type(1 / 0)"]) {
        const m = new Model({ name: "ParseCheck" })
        const t = m.addSheet("Main").addTable("T", "Parse")
        t.addColumn("c1", { role: "measure", header: "Val" })
        t.addRow("bad", { expr: badParse })
        expect(() => m.compile()).toThrow(FormulaParseError)
      }

      {
        const mRetired = new Model({ name: "RetiredDottedCheck" })
        const tRetired = mRetired.addSheet("Main").addTable("T", "Retired")
        tRetired.addColumn("c1", { role: "measure", header: "Val" })
        tRetired.addRow("bad", { expr: "ERROR.TYPE(1 / 0)" })
        let caught: unknown
        try {
          mRetired.compile()
        } catch (err: unknown) {
          caught = err
        }
        expect(caught).toBeInstanceOf(F8Error)
        expect(
          caught instanceof F8Error && caught.constructor === F8Error
        ).toBe(true)
      }

      for (const badIserror of [
        'ISERROR("5" + 1)',
        'ISERROR(@table["n", "c1"])',
      ]) {
        const mErr = new Model({ name: "IserrorTypeCheck" })
        const tErr = mErr.addSheet("Main").addTable("T", "Type Check")
        tErr.addColumn("c1", { role: "measure", header: "Val" })
        tErr.addRow("n", { cells: { c1: null } })
        tErr.addRow("target", { expr: badIserror })
        expect(() => mErr.compile()).toThrow(F8Error)
      }

      const okModel = new Model({ name: "ErrorIntrospectionOk" })
      const okTbl = okModel
        .addSheet("Main")
        .addTable("T", "Error Introspection")
      for (const colId of ["cat", "res"]) {
        okTbl.addColumn(colId, { role: "measure", header: colId })
      }

      okTbl.addRow("r1", { cells: { cat: "Alpha", res: 0 } })
      okTbl.addRow("r2", { cells: { cat: "Beta", res: 0 } })
      okTbl.addRow("r3", { cells: { cat: "Alpha", res: 0 } })
      okTbl.addRow("r4", { cells: { cat: "May", res: 0 } })

      const addRes = (rowId: string, formula: string): void => {
        okTbl.addRow(rowId, {
          cells: {
            cat: null,
            res: new Cell({ expr: formula }),
          },
        })
      }

      addRes("iserror_div0", "ISERROR(1 / 0)")
      addRes(
        "iserror_na",
        'ISERROR(XMATCH("Missing", @table["r1".."r4", "cat"]))'
      )
      addRes("iserror_non_err", "ISERROR(42)")

      const compiled = okModel.compile()
      expect(compiled.value("T", "iserror_div0", "res")).toBe(true)
      expect(compiled.value("T", "iserror_na", "res")).toBe(true)
      expect(compiled.value("T", "iserror_non_err", "res")).toBe(false)
      expect(
        compiled.inspectCell("T", "iserror_div0", "res").excelFormula
      ).toContain("ISERROR(")

      // CompiledModel.num() diagnostic uses 'number' terminology, and toF8Error wraps generic Error in F8Error
      expect(() => compiled.num("T", "r1", "cat")).toThrow(
        /did not evaluate to a number/
      )
    })

    it("(q) wraps generic non-F8Error Error instances in F8Error with preserved cause", async () => {
      const publicApi = await import("../src/index.js")
      expect("toF8Error" in publicApi).toBe(false)
      expect("stringifyStrict" in publicApi).toBe(false)

      const { toF8Error } = await import("../src/errors.js")
      const rawErr = new Error("wasm runtime trap")
      const wrapped = toF8Error(rawErr)
      expect(wrapped).toBeInstanceOf(F8Error)
      expect(wrapped.cause).toBe(rawErr)

      const malformedJson = toF8Error("{not-valid-json")
      expect(malformedJson).toBeInstanceOf(F8Error)
      expect(malformedJson.message).toBe("{not-valid-json")
    })

    it("(r) evaluates LN, EXP, and MOD nominal values, runtime errors, native lowering, and compile-time F8Error rejections", () => {
      const okModel = new Model({ name: "LnExpModOk" })
      const okTbl = okModel.addSheet("Main").addTable("T", "LN EXP MOD")
      okTbl.addColumn("c1", { role: "measure", header: "Val" })
      okTbl.addRow("base", { cells: { c1: 10 } })

      const addCase = (rowId: string, formula: string): void => {
        okTbl.addRow(rowId, { cells: { c1: new Cell({ expr: formula }) } })
      }

      addCase("ln_one", "LN(1)")
      addCase("ln_exp_one", "LN(EXP(1))")
      addCase("ln_ref", 'LN(@table["base", @col])')
      addCase("ln_half", "LN(0.5)")
      addCase("exp_zero", "EXP(0)")
      addCase("exp_one", "EXP(1)")
      addCase("exp_neg_one", "EXP(-1)")
      addCase("exp_709", "EXP(709)")
      addCase("exp_underflow", "EXP(-1000)")
      addCase("mod_pp", "MOD(7, 3)")
      addCase("mod_np", "MOD(-7, 3)")
      addCase("mod_pn", "MOD(7, -3)")
      addCase("mod_nn", "MOD(-7, -3)")
      addCase("mod_exact", "MOD(6, 3)")
      addCase("mod_neg_exact", "MOD(-6, 3)")
      addCase("mod_zero_neg", "MOD(0, -3)")
      addCase("mod_frac_pp", "MOD(5.5, 2)")
      addCase("mod_frac_np", "MOD(-5.5, 2)")
      addCase("mod_frac_pn", "MOD(5.5, -2)")
      addCase("mod_frac_unit", "MOD(3.25, 1)")
      addCase("mod_dec_1", "MOD(1, 0.1)")
      addCase("mod_dec_10", "MOD(10, 0.1)")
      addCase("mod_max_safe", "MOD(9007199254740991, 1)")
      addCase("mod_underflow_np", "MOD(-1e-200, 1e200)")
      addCase("mod_underflow_pn", "MOD(1e-200, -1e200)")
      addCase("mod_extreme_overflow", "MOD(-1.5e308, 1.0e308)")
      addCase("mod_ref", 'MOD(@table["base", @col], 3)')

      addCase("ln_zero_err", "LN(0)")
      addCase("ln_neg_err", "LN(-5)")
      addCase("ln_div0_bubble", "LN(1 / 0)")
      addCase("exp_overflow_err", "EXP(710)")
      addCase("exp_na_bubble", "EXP(NA())")
      addCase("mod_div0_err", "MOD(5, 0)")
      addCase("mod_zero_div0_err", "MOD(0, 0)")
      addCase("mod_na_left", "MOD(NA(), 0)")
      addCase("mod_na_right", "MOD(5, NA())")
      addCase("mod_huge_err", "MOD(1e20, 3)")
      addCase("mod_above_safe_err", "MOD(9007199254740992, 1)")

      const compiled = okModel.compile()

      for (const zeroRow of [
        "ln_one",
        "exp_underflow",
        "mod_exact",
        "mod_neg_exact",
        "mod_zero_neg",
        "mod_dec_1",
        "mod_dec_10",
        "mod_max_safe",
      ]) {
        expect(Object.is(compiled.num("T", zeroRow, "c1"), 0)).toBe(true)
      }

      expect(compiled.num("T", "ln_exp_one", "c1")).toBeCloseTo(1, 12)
      expect(compiled.num("T", "ln_ref", "c1")).toBeCloseTo(Math.log(10), 12)
      expect(compiled.num("T", "ln_half", "c1")).toBeCloseTo(Math.log(0.5), 12)
      expect(compiled.num("T", "exp_zero", "c1")).toBe(1)
      expect(compiled.num("T", "exp_one", "c1")).toBeCloseTo(Math.E, 12)
      expect(compiled.num("T", "exp_neg_one", "c1")).toBeCloseTo(
        Math.exp(-1),
        12
      )
      expect(compiled.num("T", "exp_709", "c1")).toBeCloseTo(
        Math.exp(709),
        -295
      )
      expect(compiled.num("T", "mod_pp", "c1")).toBe(1)
      expect(compiled.num("T", "mod_np", "c1")).toBe(2)
      expect(compiled.num("T", "mod_pn", "c1")).toBe(-2)
      expect(compiled.num("T", "mod_nn", "c1")).toBe(-1)
      expect(compiled.num("T", "mod_frac_pp", "c1")).toBe(1.5)
      expect(compiled.num("T", "mod_frac_np", "c1")).toBe(0.5)
      expect(compiled.num("T", "mod_frac_pn", "c1")).toBe(-0.5)
      expect(compiled.num("T", "mod_frac_unit", "c1")).toBe(0.25)
      expect(compiled.num("T", "mod_underflow_np", "c1")).toBe(1e200)
      expect(compiled.num("T", "mod_underflow_pn", "c1")).toBe(-1e200)
      expect(compiled.num("T", "mod_extreme_overflow", "c1")).toBe(0.5e308)
      expect(compiled.num("T", "mod_ref", "c1")).toBe(1)

      expect(compiled.value("T", "ln_zero_err", "c1")).toBe("#NUM!")
      expect(compiled.value("T", "ln_neg_err", "c1")).toBe("#NUM!")
      expect(compiled.value("T", "ln_div0_bubble", "c1")).toBe("#DIV/0!")
      expect(compiled.value("T", "exp_overflow_err", "c1")).toBe("#NUM!")
      expect(compiled.value("T", "exp_na_bubble", "c1")).toBe("#N/A")
      expect(compiled.value("T", "mod_div0_err", "c1")).toBe("#DIV/0!")
      expect(compiled.value("T", "mod_zero_div0_err", "c1")).toBe("#DIV/0!")
      expect(compiled.value("T", "mod_na_left", "c1")).toBe("#N/A")
      expect(compiled.value("T", "mod_na_right", "c1")).toBe("#N/A")
      expect(compiled.value("T", "mod_huge_err", "c1")).toBe("#NUM!")
      expect(compiled.value("T", "mod_above_safe_err", "c1")).toBe("#NUM!")

      for (const [rowId, prefix] of [
        ["ln_ref", "=LN("],
        ["exp_one", "=EXP("],
        ["mod_ref", "=MOD("],
      ] as const) {
        const formula =
          compiled.inspectCell("T", rowId, "c1").excelFormula ?? ""
        expect(formula.startsWith(prefix)).toBe(true)
        expect(formula).not.toContain("_xlfn.")
      }

      const badFormulas = [
        'LN("1")',
        "LN(TRUE)",
        "LN()",
        "LN(1, 2)",
        "LN(_)",
        'EXP("1")',
        "EXP(FALSE)",
        "EXP()",
        "EXP(1, 2)",
        "EXP(_)",
        'MOD("5", 2)',
        "MOD(5, TRUE)",
        "MOD(5)",
        "MOD(5, 2, 1)",
        "MOD(5, _)",
        'LN(@table["r1".."r2", "c1"])',
        'EXP(@table["r1".."r2", "c1"])',
        'MOD(@table["r1".."r2", "c1"], 2)',
        'LN(@table["empty", "c1"])',
        'EXP(@table["empty", "c1"])',
        'MOD(@table["empty", "c1"], 2)',
        'MOD(5, @table["empty", "c1"])',
      ]

      for (const formula of badFormulas) {
        const errModel = new Model({ name: "LnExpModErr" })
        const errTbl = errModel.addSheet("Main").addTable("T", "Err")
        errTbl.addColumn("c1", { role: "measure", header: "Val" })
        errTbl.addRow("r1", { cells: { c1: 1 } })
        errTbl.addRow("r2", { cells: { c1: 2 } })
        errTbl.addRow("empty", { cells: { c1: null } })
        errTbl.addRow("target", { expr: formula })
        let caught: unknown
        try {
          errModel.compile()
        } catch (err: unknown) {
          caught = err
        }
        expect(caught).toBeInstanceOf(F8Error)
        expect(
          caught instanceof F8Error && caught.constructor === F8Error
        ).toBe(true)
      }
    })

    it("(s) evaluates statistical functions (MEDIAN, STDEV.S, PERCENTILE.INC, NORM.S.DIST, NORM.S.INV), dotted grammar, and strict errors", () => {
      const okModel = new Model({ name: "StatisticalSuiteOk" })
      const okTbl = okModel.addSheet("Main").addTable("T", "Statistical Suite")
      okTbl.addColumn("label", { role: "descriptor", header: "Item" })
      okTbl.addColumn("val", { role: "measure", header: "Val" })
      okTbl.addColumn("sparse", { role: "measure", header: "Sparse" })

      okTbl.addRow("r1", { cells: { label: "A", val: 10, sparse: null } })
      okTbl.addRow("r2", { cells: { label: "B", val: 20, sparse: 42 } })
      okTbl.addRow("r3", { cells: { label: "C", val: 30, sparse: null } })
      okTbl.addRow("r4", { cells: { label: "D", val: 40, sparse: null } })

      const addCase = (rowId: string, formula: string): void => {
        okTbl.addRow(rowId, {
          cells: {
            label: rowId,
            val: new Cell({ expr: formula }),
            sparse: null,
          },
        })
      }

      addCase("med", 'MEDIAN(@table["r1".."r4", "val"])')
      addCase("stdev", 'STDEV.S(@table["r1".."r4", "val"])')
      addCase("stdev_const", "STDEV.S(0.1, 0.1, 0.1)")
      addCase(
        "stdev_shift",
        "STDEV.S(1000000000001, 1000000000002, 1000000000003)"
      )
      addCase("pct_25", 'PERCENTILE.INC(@table["r1".."r4", "val"], 0.25)')
      addCase("pct_sparse", 'PERCENTILE.INC(@table["r1".."r4", "sparse"], 0.5)')
      addCase("cdf_0", "NORM.S.DIST(0, TRUE)")
      addCase("cdf_tail", "NORM.S.DIST(-37, TRUE)")
      addCase("cdf_flush", "NORM.S.DIST(-38, TRUE)")
      addCase("pdf_0", "NORM.S.DIST(0, FALSE)")
      addCase("inv_975", "NORM.S.INV(0.975)")
      addCase("inv_half", "NORM.S.INV(0.5)")
      addCase("inv_tail", "NORM.S.INV(1e-100)")
      addCase("roundtrip", "NORM.S.DIST(NORM.S.INV(0.95), TRUE)")
      addCase("stdev_single_err", "STDEV.S(5)")
      addCase("pct_oob_err", 'PERCENTILE.INC(@table["r1".."r4", "val"], 1.5)')
      addCase("inv_zero_err", "NORM.S.INV(0)")
      addCase("pdf_ovf_err", "NORM.S.DIST(1e200, FALSE)")

      const compiled = okModel.compile()

      expect(compiled.num("T", "med", "val")).toBe(25)
      expect(compiled.num("T", "stdev", "val")).toBeCloseTo(
        12.909944487358056,
        12
      )
      expect(compiled.num("T", "stdev_const", "val")).toBe(0)
      expect(compiled.num("T", "stdev_shift", "val")).toBe(1)
      expect(compiled.num("T", "pct_25", "val")).toBe(17.5)
      expect(compiled.num("T", "pct_sparse", "val")).toBe(42)
      expect(compiled.num("T", "cdf_0", "val")).toBe(0.5)
      const tailVal = compiled.num("T", "cdf_tail", "val")
      expect(
        Math.abs(tailVal - 5.7255712225239266e-300) / 5.7255712225239266e-300
      ).toBeLessThan(1e-12)
      expect(compiled.num("T", "cdf_flush", "val")).toBe(0)
      expect(compiled.num("T", "pdf_0", "val")).toBeCloseTo(
        0.3989422804014327,
        12
      )
      expect(compiled.num("T", "inv_975", "val")).toBeCloseTo(
        1.9599639845400536,
        12
      )
      expect(compiled.num("T", "inv_half", "val")).toBe(0)
      expect(compiled.num("T", "inv_tail", "val")).toBeCloseTo(
        -21.27345356096532,
        12
      )
      expect(compiled.num("T", "roundtrip", "val")).toBeCloseTo(0.95, 12)

      expect(compiled.value("T", "stdev_single_err", "val")).toBe("#DIV/0!")
      expect(compiled.value("T", "pct_oob_err", "val")).toBe("#NUM!")
      expect(compiled.value("T", "inv_zero_err", "val")).toBe("#NUM!")
      expect(compiled.value("T", "pdf_ovf_err", "val")).toBe("#NUM!")

      for (const [rowId, prefix] of [
        ["med", "=MEDIAN("],
        ["stdev", "=STDEV.S("],
        ["pct_25", "=PERCENTILE.INC("],
        ["cdf_0", "=NORM.S.DIST("],
        ["inv_975", "=NORM.S.INV("],
      ] as const) {
        const formula =
          compiled.inspectCell("T", rowId, "val").excelFormula ?? ""
        expect(formula.startsWith(prefix)).toBe(true)
        expect(formula).not.toContain("_xlfn.")
      }

      const xlsxBytes = compiled.emitWorkbook()
      expect(xlsxBytes.slice(0, 4)).toEqual(
        new Uint8Array([0x50, 0x4b, 0x03, 0x04])
      )
      compiled.dispose()

      for (const badParse of [
        "STDEV . S(1, 2)",
        "STDEV. S(1, 2)",
        "STDEV .S(1, 2)",
        "NORM..DIST(0, TRUE)",
        "STDEV.(1)",
        "NORM.1(0)",
        "NORM.1A(0)",
        "norm.s.dist(0, TRUE)",
        "NORM.s.DIST(0, TRUE)",
      ]) {
        const parseModel = new Model({ name: "BadDottedParse" })
        const parseTbl = parseModel.addSheet("Main").addTable("T", "Parse")
        parseTbl.addColumn("val", { role: "measure", header: "Val" })
        parseTbl.addRow("bad", { expr: badParse })
        expect(() => parseModel.compile()).toThrow(FormulaParseError)
      }

      for (const badFormula of [
        "ERROR.TYPE(1 / 0)",
        "NORM.S.DIST(0, 1)",
        'STDEV.S(@table["r1".."r2", "label"])',
        'PERCENTILE.INC(@table["r1".."r2", "label"], 0.5)',
        "PERCENTILE.INC(10, 0.5)",
        'STDEV.S(@table["empty", "val"], 10)',
        'PERCENTILE.INC(@table["empty", "val"], 0.5)',
        'NORM.S.DIST(@table["empty", "val"], TRUE)',
        'NORM.S.INV(@table["empty", "val"])',
      ]) {
        const errModel = new Model({ name: "StatStrictErr" })
        const errTbl = errModel.addSheet("Main").addTable("T", "Err")
        errTbl.addColumn("label", { role: "descriptor", header: "Item" })
        errTbl.addColumn("val", { role: "measure", header: "Val" })
        errTbl.addRow("r1", { cells: { label: "A", val: 1 } })
        errTbl.addRow("r2", { cells: { label: "B", val: 2 } })
        errTbl.addRow("empty", { cells: { label: "E", val: null } })
        errTbl.addRow("target", {
          cells: { label: "T", val: new Cell({ expr: badFormula }) },
        })
        let caught: unknown
        try {
          errModel.compile()
        } catch (err: unknown) {
          caught = err
        }
        expect(caught).toBeInstanceOf(F8Error)
        expect(
          caught instanceof F8Error && caught.constructor === F8Error
        ).toBe(true)
      }
    })

    it("(t) evaluates financial TVM quintet (PMT, PV, FV, NPER, RATE), omission, native lowering, and strict errors", () => {
      const okModel = new Model({ name: "TvmQuintetOk" })
      const okTbl = okModel.addSheet("Main").addTable("T", "TVM Quintet")
      okTbl.addColumn("label", { role: "descriptor", header: "Item" })
      okTbl.addColumn("val", { role: "measure", header: "Val" })

      okTbl.addRow("nper_in", { cells: { label: "Nper", val: 10 } })
      okTbl.addRow("pmt_in", {
        cells: { label: "Pmt", val: -129.5045749654566 },
      })
      okTbl.addRow("pv_in", { cells: { label: "Pv", val: 1000 } })

      const addCase = (rowId: string, formula: string): void => {
        okTbl.addRow(rowId, {
          cells: {
            label: rowId,
            val: new Cell({ expr: formula }),
          },
        })
      }

      addCase("pmt_perp", "PMT(0.1, 10000, -1000)")
      addCase("pmt_tiny", "PMT(1e-12, 360, -10000)")
      addCase("pv_due_skip", "PV(0.05, 10, -100, _, 1)")
      addCase("pv_perp", "PV(0.1, 10000, -100)")
      addCase("pv_zero_cf", "PV(-0.1, 10000, 0, 0)")
      addCase("fv_due_skip", "FV(0.05, 10, -100, _, 1)")
      addCase("fv_zero_cf", "FV(0.1, 10000, 0, 0)")
      addCase("nper_due_skip", "NPER(0.05, -100, 810.7821675644059, _, 1)")
      addCase("nper_tiny", "NPER(1e-12, -100, 1000)")
      addCase("nper_zero", "NPER(0.1, -200, 1000, -1000)")
      addCase("rate_lump", "RATE(10, 0, -1000, 2000)")
      addCase(
        "rate_skip_guess",
        'RATE(@table["nper_in", "val"], @table["pmt_in", "val"], @table["pv_in", "val"], _, _, 0.05)'
      )
      addCase("rate_multi_low", "RATE(2, 2300, -1000, -3620, 0, 0.05)")
      addCase("rate_multi_high", "RATE(2, 2300, -1000, -3620, 0, 0.25)")
      addCase("rate_hard_zero", "RATE(10, -100, 1000, 0, 0, -0.999)")
      addCase("rate_huge_nper", "RATE(10000, -100, 1000)")

      addCase("rt_pmt", "PMT(0.06 / 12, 60, 50000, -15000, 1)")
      addCase("rt_pv", 'PV(0.06 / 12, 60, @table["rt_pmt", "val"], -15000, 1)')
      addCase("rt_fv", 'FV(0.06 / 12, 60, @table["rt_pmt", "val"], 50000, 1)')
      addCase(
        "rt_nper",
        'NPER(0.06 / 12, @table["rt_pmt", "val"], 50000, -15000, 1)'
      )
      addCase("rt_rate", 'RATE(60, @table["rt_pmt", "val"], 50000, -15000, 1)')

      addCase("nper_div0_err", "NPER(0, 0, 1000)")
      addCase("pv_rate_err", "PV(-1, 5, -100)")
      addCase("fv_type_err", "FV(0.05, 10, -100, 0, 2)")
      addCase("rate_n1_indet_err", "RATE(1, -100, 0, 100, 0)")
      addCase("rate_guess_err", "RATE(10, -100, 1000, 0, 0, -1)")
      addCase("rate_bubble_err", "RATE(0, 0, 0, 0, 2, 1 / 0)")

      const compiled = okModel.compile()

      expect(compiled.num("T", "pmt_perp", "val")).toBeCloseTo(100, 11)
      expect(compiled.num("T", "pmt_tiny", "val")).toBeCloseTo(
        27.777777782791667,
        11
      )
      expect(compiled.num("T", "pv_due_skip", "val")).toBeCloseTo(
        810.7821675644059,
        10
      )
      expect(compiled.num("T", "pv_perp", "val")).toBeCloseTo(1000, 10)
      expect(compiled.num("T", "pv_zero_cf", "val")).toBe(0)
      expect(compiled.num("T", "fv_due_skip", "val")).toBeCloseTo(
        1320.6787162326282,
        10
      )
      expect(compiled.num("T", "fv_zero_cf", "val")).toBe(0)
      expect(compiled.num("T", "nper_due_skip", "val")).toBeCloseTo(10, 11)
      expect(compiled.num("T", "nper_tiny", "val")).toBeCloseTo(
        10.000000000055001,
        11
      )
      expect(compiled.num("T", "nper_zero", "val")).toBe(0)
      expect(compiled.num("T", "rate_lump", "val")).toBeCloseTo(
        0.07177346253629316,
        12
      )
      expect(compiled.num("T", "rate_skip_guess", "val")).toBeCloseTo(0.05, 12)
      expect(compiled.num("T", "rate_multi_low", "val")).toBeCloseTo(0.1, 12)
      expect(compiled.num("T", "rate_multi_high", "val")).toBeCloseTo(0.2, 12)
      expect(compiled.num("T", "rate_hard_zero", "val")).toBe(0)
      expect(compiled.num("T", "rate_huge_nper", "val")).toBeCloseTo(0.1, 12)

      expect(compiled.num("T", "rt_pv", "val")).toBeCloseTo(50000, 8)
      expect(compiled.num("T", "rt_fv", "val")).toBeCloseTo(-15000, 8)
      expect(compiled.num("T", "rt_nper", "val")).toBeCloseTo(60, 10)
      expect(compiled.num("T", "rt_rate", "val")).toBeCloseTo(0.005, 12)

      expect(compiled.value("T", "nper_div0_err", "val")).toBe("#DIV/0!")
      expect(compiled.value("T", "pv_rate_err", "val")).toBe("#NUM!")
      expect(compiled.value("T", "fv_type_err", "val")).toBe("#NUM!")
      expect(compiled.value("T", "rate_n1_indet_err", "val")).toBe("#NUM!")
      expect(compiled.value("T", "rate_guess_err", "val")).toBe("#NUM!")
      expect(compiled.value("T", "rate_bubble_err", "val")).toBe("#DIV/0!")

      for (const [rowId, expectedPrefix] of [
        ["pmt_perp", "=PMT("],
        ["pv_due_skip", "=PV(0.05,10,-100,,1)"],
        ["fv_due_skip", "=FV(0.05,10,-100,,1)"],
        ["nper_due_skip", "=NPER(0.05,-100,810.7821675644059,,1)"],
        ["rate_skip_guess", "=RATE($C$5,$C$6,$C$7,,,0.05)"],
      ] as const) {
        const formula =
          compiled.inspectCell("T", rowId, "val").excelFormula ?? ""
        expect(formula.startsWith(expectedPrefix)).toBe(true)
        expect(formula).not.toContain("_xlfn.")
      }

      const xlsxBytes = compiled.emitWorkbook()
      expect(xlsxBytes.slice(0, 4)).toEqual(
        new Uint8Array([0x50, 0x4b, 0x03, 0x04])
      )
      compiled.dispose()

      for (const badFormula of [
        'PV("0.05", 10, -100)',
        "FV(0.05, TRUE, -100)",
        'NPER(0.05, -100, "1000")',
        "RATE(10, -100, 1000, 0, FALSE)",
        "PV(0.05, 10, -100, _)",
        "FV(0.05, 10, -100, _, _)",
        "NPER(0.05, -100, 1000, _)",
        "RATE(10, -100, 1000, _, _, _)",
        'PV(0.05, 10, @table["r1".."r2", "val"])',
        'RATE(10, @table["r1".."r2", "val"], 1000)',
        'PV(0.05, @table["empty", "val"], -100)',
        'FV(0.05, 10, @table["empty", "val"])',
        'NPER(0.05, -100, @table["empty", "val"])',
        'RATE(10, -100, 1000, 0, 0, @table["empty", "val"])',
        "IPMT(0.05, 1, 10, -1000)",
        "PPMT(0.05, 1, 10, -1000)",
        "CUMIPMT(0.05, 10, 1000, 1, 5, 0)",
        "EFFECT(0.06, 12)",
        "NOMINAL(0.06, 12)",
      ]) {
        const errModel = new Model({ name: "TvmStrictErr" })
        const errTbl = errModel.addSheet("Main").addTable("T", "Err")
        errTbl.addColumn("label", { role: "descriptor", header: "Item" })
        errTbl.addColumn("val", { role: "measure", header: "Val" })
        errTbl.addRow("r1", { cells: { label: "A", val: 1 } })
        errTbl.addRow("r2", { cells: { label: "B", val: 2 } })
        errTbl.addRow("empty", { cells: { label: "E", val: null } })
        errTbl.addRow("target", {
          cells: { label: "T", val: new Cell({ expr: badFormula }) },
        })
        let caught: unknown
        try {
          errModel.compile()
        } catch (err: unknown) {
          caught = err
        }
        expect(caught).toBeInstanceOf(F8Error)
        expect(
          caught instanceof F8Error && caught.constructor === F8Error
        ).toBe(true)
      }
    })

    it("rejects unknown option/manifest keys and non-object options strictly", () => {
      const t1: TableSpecInput = {
        id: "T1",
        title: "Strict Options Table",
        columns: [
          {
            kind: "data",
            id: "c1",
            role: "measure",
            headers: ["C1"],
            format: "currency",
            decimals: 1,
          },
        ],
        rows: [
          { kind: "data", id: "r1", cells: { c1: 100.0 } },
          { kind: "data", id: "r2", expr: 'T1["r1", @col] * 2' },
        ],
      }

      const validManifest: ProjectManifestInput = {
        modelName: "M",
        sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
      }

      const compileUntyped = compile as (
        manifest: unknown,
        tables: unknown
      ) => ReturnType<typeof compile>

      // Root manifest unknown keys, duplicate camelCase/snake_case keys, and non-plain objects
      expect(() =>
        compileUntyped({ ...validManifest, extra_root: true }, [t1])
      ).toThrow(SpecificationError)
      expect(() =>
        compileUntyped({ ...validManifest, extra_root: true }, [t1])
      ).toThrow(/extra_root/)
      expect(() =>
        compileUntyped({ ...validManifest, model_name: "M2" }, [t1])
      ).toThrow(SpecificationError)
      expect(() =>
        compileUntyped(
          {
            modelName: "M",
            sheets: [
              {
                name: "S1",
                tabColor: "#111111",
                tab_color: "#222222",
                bands: [{ lanes: [{ tables: ["T1"] }] }],
              },
            ],
          },
          [t1]
        )
      ).toThrow(SpecificationError)
      expect(() => compileUntyped(new Date(0), [t1])).toThrow(
        SpecificationError
      )

      const compiled = compile(validManifest, [t1])
      const recomputed = compiled.recompute({ 'T1["r1", "c1"]': 150.0 })
      const tempDir = mkdtempSync(join(tmpdir(), "f8-strict-opts-"))
      const savePath = join(tempDir, "nested", "out.xlsx")

      try {
        const untypedCompiled = compiled as unknown as {
          emitWorkbook(options?: unknown): Uint8Array
          save(path: string, options?: unknown): void
          toMarkdown(arg1?: unknown, arg2?: unknown): string
          precedentsOf(
            target: string,
            arg2?: unknown,
            arg3?: unknown,
            arg4?: unknown
          ): unknown
          dependentsOf(
            target: string,
            arg2?: unknown,
            arg3?: unknown,
            arg4?: unknown
          ): unknown
          formatted(
            target: string,
            arg2?: unknown,
            arg3?: unknown,
            arg4?: unknown
          ): string
        }
        const untypedRecomputed = recomputed as unknown as {
          formatted(
            target: string,
            arg2?: unknown,
            arg3?: unknown,
            arg4?: unknown
          ): string
        }

        // emitWorkbook & save
        for (const badEmitOpt of [
          { bogus: true },
          { values_only: true },
          { omit_formula_cache: true },
          { [Symbol("extra")]: true },
          123,
          null,
          false,
          "",
          [],
          new Date(0),
        ]) {
          expect(() => untypedCompiled.emitWorkbook(badEmitOpt)).toThrow(
            SpecificationError
          )
        }
        expect(() => untypedCompiled.save(savePath, { bogus: true })).toThrow(
          SpecificationError
        )
        expect(() => untypedCompiled.save(savePath, 123)).toThrow(
          SpecificationError
        )
        expect(existsSync(savePath)).toBe(false)

        // CompiledModel.toMarkdown
        for (const badMdOpt of [
          { bogus: 1 },
          { show_ids: false },
          { [Symbol("extra")]: 1 },
          123,
          null,
          false,
          [],
          new Date(0),
          { sheets: "S1" },
          { tables: 123 },
          { sheets: null },
          { showIds: "false" },
          { showIds: null },
        ]) {
          expect(() => untypedCompiled.toMarkdown(badMdOpt)).toThrow(
            SpecificationError
          )
        }
        expect(() =>
          untypedCompiled.toMarkdown("values", { detail: "layout" })
        ).toThrow(SpecificationError)
        expect(() =>
          untypedCompiled.toMarkdown("values", { bogus: 1 })
        ).toThrow(SpecificationError)
        expect(() => untypedCompiled.toMarkdown("values", 123)).toThrow(
          SpecificationError
        )
        expect(() =>
          untypedCompiled.toMarkdown({ detail: "values" }, { showIds: false })
        ).toThrow(SpecificationError)

        // precedentsOf & dependentsOf
        const coord = 'T1["r2", "c1"]'
        for (const badTraceOpt of [
          true,
          false,
          123,
          null,
          [],
          new Date(0),
          { recusive: true },
          { [Symbol("recursive")]: true },
          { recursive: "false" },
          { recursive: 1 },
          { recursive: null },
        ]) {
          expect(() =>
            untypedCompiled.precedentsOf(coord, badTraceOpt)
          ).toThrow(SpecificationError)
          expect(() =>
            untypedCompiled.precedentsOf("T1", "r2", "c1", badTraceOpt)
          ).toThrow(SpecificationError)
          expect(() =>
            untypedCompiled.dependentsOf(coord, badTraceOpt)
          ).toThrow(SpecificationError)
          expect(() =>
            untypedCompiled.dependentsOf("T1", "r1", "c1", badTraceOpt)
          ).toThrow(SpecificationError)
        }

        // CompiledModel.formatted & RecomputedModel.formatted
        for (const badFmtOpt of [
          { units: "M" },
          { [Symbol("unit")]: "M" },
          { unit: 123 },
          { unit: null },
          123,
          null,
          true,
          [],
          new Date(0),
        ]) {
          expect(() =>
            untypedCompiled.formatted('T1["r1", "c1"]', badFmtOpt)
          ).toThrow(SpecificationError)
          expect(() =>
            untypedCompiled.formatted("T1", "r1", "c1", badFmtOpt)
          ).toThrow(SpecificationError)
          expect(() =>
            untypedRecomputed.formatted('T1["r1", "c1"]', badFmtOpt)
          ).toThrow(SpecificationError)
          expect(() =>
            untypedRecomputed.formatted("T1", "r1", "c1", badFmtOpt)
          ).toThrow(SpecificationError)
        }
        expect(() => untypedCompiled.formatted("T1", "r1", "c1", "M")).toThrow(
          SpecificationError
        )
        expect(() =>
          untypedRecomputed.formatted("T1", "r1", "c1", "M")
        ).toThrow(SpecificationError)
      } finally {
        rmSync(tempDir, { recursive: true, force: true })
        recomputed.dispose()
        compiled.dispose()
      }
    })

    it("rejects non-string FFI string arguments before WASM boundary on CompiledModel while preserving disposal precedence and partial undefined semantics", () => {
      const m = new Model({ name: "FfiSafety" })
      const t = m.addSheet("Main").addTable("T", "Table")
      t.addColumn("c1", { header: "C1" })
      t.addRow("r1", { cells: { c1: 10.0 } })
      t.addRow("r2", { expr: 'T["r1", @col] * 2' })
      const compiled = m.compile()

      const untyped = compiled as unknown as {
        value(target: unknown, row?: unknown, col?: unknown): unknown
        num(target: unknown, row?: unknown, col?: unknown): unknown
        formatted(
          target: unknown,
          arg2?: unknown,
          arg3?: unknown,
          arg4?: unknown
        ): unknown
        inspectCell(target: unknown, row?: unknown, col?: unknown): unknown
        inspectTable(table: unknown): unknown
        table(table: unknown): unknown
        inspectSheet(sheet: unknown): unknown
        precedentsOf(
          target: unknown,
          arg2?: unknown,
          arg3?: unknown,
          arg4?: unknown
        ): unknown
        dependentsOf(
          target: unknown,
          arg2?: unknown,
          arg3?: unknown,
          arg4?: unknown
        ): unknown
      }

      const catchErr = (fn: () => unknown): unknown => {
        try {
          fn()
        } catch (err: unknown) {
          return err
        }
        throw new Error("Expected call to throw")
      }

      const expectSpecNullTable = (fn: () => unknown, label: string): void => {
        const err = catchErr(fn)
        expect(err, label).toBeInstanceOf(SpecificationError)
        expect(err, label).not.toBeInstanceOf(WebAssembly.RuntimeError)
        expect(err, label).not.toBeInstanceOf(TypeError)
        if (err instanceof SpecificationError) {
          expect(err.table, label).toBeNull()
        }
      }

      try {
        const badRequiredStrings: readonly unknown[] = [
          123,
          null,
          undefined,
          { length: 10 },
          new String("T"),
          Symbol("x"),
        ]
        for (const bad of badRequiredStrings) {
          const kind = String(typeof bad)
          expectSpecNullTable(() => untyped.value(bad), `value(${kind})`)
          expectSpecNullTable(() => untyped.num(bad), `num(${kind})`)
          expectSpecNullTable(
            () => untyped.formatted(bad),
            `formatted(${kind})`
          )
          expectSpecNullTable(
            () => untyped.inspectCell(bad),
            `inspectCell(${kind})`
          )
          expectSpecNullTable(
            () => untyped.inspectTable(bad),
            `inspectTable(${kind})`
          )
          expectSpecNullTable(() => untyped.table(bad), `table(${kind})`)
          expectSpecNullTable(
            () => untyped.inspectSheet(bad),
            `inspectSheet(${kind})`
          )
          expectSpecNullTable(
            () => untyped.precedentsOf(bad),
            `precedentsOf(${kind})`
          )
          expectSpecNullTable(
            () => untyped.dependentsOf(bad),
            `dependentsOf(${kind})`
          )
        }

        const badDefinedCoords: readonly unknown[] = [
          2024,
          null,
          { length: 10 },
          new String("r1"),
          Symbol("coord"),
        ]
        for (const bad of badDefinedCoords) {
          const kind = String(typeof bad)
          expectSpecNullTable(
            () => untyped.value("T", bad, "c1"),
            `value row ${kind}`
          )
          expectSpecNullTable(
            () => untyped.value("T", "r1", bad),
            `value col ${kind}`
          )
          expectSpecNullTable(
            () => untyped.num("T", bad, "c1"),
            `num row ${kind}`
          )
          expectSpecNullTable(
            () => untyped.num("T", "r1", bad),
            `num col ${kind}`
          )
          expectSpecNullTable(
            () => untyped.inspectCell("T", bad, "c1"),
            `inspectCell row ${kind}`
          )
          expectSpecNullTable(
            () => untyped.inspectCell("T", "r1", bad),
            `inspectCell col ${kind}`
          )
          expectSpecNullTable(
            () => untyped.formatted("T", bad, "c1"),
            `formatted row ${kind}`
          )
          expectSpecNullTable(
            () => untyped.formatted("T", "r1", bad),
            `formatted col ${kind}`
          )
          expectSpecNullTable(
            () => untyped.precedentsOf("T", bad, "c1"),
            `precedentsOf row ${kind}`
          )
          expectSpecNullTable(
            () => untyped.precedentsOf("T", "r1", bad),
            `precedentsOf col ${kind}`
          )
          expectSpecNullTable(
            () => untyped.dependentsOf("T", bad, "c1"),
            `dependentsOf row ${kind}`
          )
          expectSpecNullTable(
            () => untyped.dependentsOf("T", "r1", bad),
            `dependentsOf col ${kind}`
          )
        }

        // Partial undefined coordinates on value/num/inspectCell pass None to WASM -> InspectionError (zero UB)
        expect(() => untyped.value("T", undefined, "c1")).toThrow(
          InspectionError
        )
        expect(() => untyped.value("T", "r1", undefined)).toThrow(
          InspectionError
        )
        expect(() => untyped.num("T", undefined, "c1")).toThrow(InspectionError)
        expect(() => untyped.num("T", "r1", undefined)).toThrow(InspectionError)
        expect(() => untyped.inspectCell("T", undefined, "c1")).toThrow(
          InspectionError
        )
        expect(() => untyped.inspectCell("T", "r1", undefined)).toThrow(
          InspectionError
        )

        // formatted/precedentsOf/dependentsOf keep SpecificationError for ("T", undefined, "c1") and InspectionError for ("T", "r1", undefined)
        expect(() => untyped.formatted("T", undefined, "c1")).toThrow(
          SpecificationError
        )
        expect(() => untyped.precedentsOf("T", undefined, "c1")).toThrow(
          SpecificationError
        )
        expect(() => untyped.dependentsOf("T", undefined, "c1")).toThrow(
          SpecificationError
        )
        expect(() => untyped.formatted("T", "r1", undefined)).toThrow(
          InspectionError
        )
        expect(() => untyped.precedentsOf("T", "r1", undefined)).toThrow(
          InspectionError
        )
        expect(() => untyped.dependentsOf("T", "r1", undefined)).toThrow(
          InspectionError
        )

        // Model stays healthy and usable after rejected FFI inputs
        expect(compiled.num("T", "r2", "c1")).toBe(20.0)
        expect(compiled.inspectTable("T").tableId).toBe("T")
        expect(compiled.inspectSheet("Main").sheetId).toBe("Main")
      } finally {
        compiled.dispose()
      }

      // Disposed handle throws F8Error before argument validation across all entrypoints
      const expectDisposedFirst = (fn: () => unknown, label: string): void => {
        const err = catchErr(fn)
        expect(err, label).toBeInstanceOf(F8Error)
        expect(err, label).not.toBeInstanceOf(SpecificationError)
        if (err instanceof F8Error) {
          expect(err.message, label).toContain("disposed")
        }
      }
      expectDisposedFirst(() => untyped.value(123), "disposed value")
      expectDisposedFirst(() => untyped.num(null), "disposed num")
      expectDisposedFirst(
        () => untyped.formatted({ length: 10 }),
        "disposed formatted"
      )
      expectDisposedFirst(() => untyped.inspectCell(123), "disposed cell")
      expectDisposedFirst(() => untyped.inspectTable(123), "disposed tableRaw")
      expectDisposedFirst(() => untyped.table(123), "disposed table")
      expectDisposedFirst(() => untyped.inspectSheet(123), "disposed sheet")
      expectDisposedFirst(
        () => untyped.precedentsOf(123),
        "disposed precedentsOf"
      )
      expectDisposedFirst(
        () => untyped.dependentsOf(123),
        "disposed dependentsOf"
      )
    })

    it("enforces strict recursive serialization across compile, emitWorkbook, and toMarkdown while preserving DAG refs, null prototypes, and non-function toJSON keys", async () => {
      const publicApi = await import("../src/index.js")
      expect("assertPlainObjectForJson" in publicApi).toBe(false)
      expect("assertPlainArrayForJson" in publicApi).toBe(false)
      expect("defineDataProperty" in publicApi).toBe(false)

      const makeManifest = (): ProjectManifestInput => ({
        modelName: "StrictJson",
        sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
      })
      const makeTable = (): TableSpecInput => ({
        id: "T1",
        title: "Table 1",
        columns: [{ kind: "data", id: "c1", headers: ["C1"] }],
        rows: [{ kind: "data", id: "r1", cells: { c1: 10.0 } }],
      })

      const expectCompileSpecErr = (
        manifest: unknown,
        tables: unknown,
        expectedTable: string | null,
        substr?: string
      ): SpecificationError => {
        try {
          compile(
            manifest as ProjectManifestInput,
            tables as readonly TableSpecInput[]
          )
          expect.unreachable("Expected SpecificationError")
        } catch (err: unknown) {
          expect(err).toBeInstanceOf(SpecificationError)
          const specErr = err as SpecificationError
          expect(specErr.table).toBe(expectedTable)
          if (substr !== undefined) {
            expect(specErr.message.toLowerCase()).toContain(
              substr.toLowerCase()
            )
          }
          return specErr
        }
      }

      const withNonEnumToJson = <T extends object>(obj: T): T => {
        Object.defineProperty(obj, "toJSON", {
          value: () => ({ spoofed: true }),
          enumerable: false,
          configurable: true,
        })
        return obj
      }

      const withGetterToJson = <T extends object>(
        obj: T,
        getter: () => unknown
      ): T => {
        Object.defineProperty(obj, "toJSON", {
          get: getter,
          enumerable: false,
          configurable: true,
        })
        return obj
      }

      // 1. Custom toJSON (enumerable, non-enumerable, getter-backed, throwing getter) across containers
      expectCompileSpecErr(
        withNonEnumToJson({ ...makeManifest() }),
        [makeTable()],
        null,
        "tojson"
      )
      expectCompileSpecErr(
        {
          modelName: "M",
          sheets: [
            withNonEnumToJson({
              name: "S1",
              bands: [{ lanes: [{ tables: ["T1"] }] }],
            }),
          ],
        },
        [makeTable()],
        null,
        "tojson"
      )
      expectCompileSpecErr(
        {
          modelName: "M",
          sheets: [
            {
              name: "S1",
              layout: withNonEnumToJson({ kind: "auto" }),
              bands: [{ lanes: [{ tables: ["T1"] }] }],
            },
          ],
        },
        [makeTable()],
        null,
        "tojson"
      )
      expectCompileSpecErr(
        {
          modelName: "M",
          sheets: [
            {
              name: "S1",
              print: withNonEnumToJson({ paperSize: "letter" }),
              bands: [{ lanes: [{ tables: ["T1"] }] }],
            },
          ],
        },
        [makeTable()],
        null,
        "tojson"
      )
      expectCompileSpecErr(
        {
          modelName: "M",
          sheets: [
            {
              name: "S1",
              bands: [withNonEnumToJson({ lanes: [{ tables: ["T1"] }] })],
            },
          ],
        },
        [makeTable()],
        null,
        "tojson"
      )
      expectCompileSpecErr(
        {
          modelName: "M",
          sheets: [
            {
              name: "S1",
              bands: [{ lanes: [withNonEnumToJson({ tables: ["T1"] })] }],
            },
          ],
        },
        [makeTable()],
        null,
        "tojson"
      )
      expectCompileSpecErr(
        makeManifest(),
        withNonEnumToJson([makeTable()]),
        null,
        "tojson"
      )
      expectCompileSpecErr(
        makeManifest(),
        [withNonEnumToJson({ ...makeTable() })],
        "T1",
        "tojson"
      )
      expectCompileSpecErr(
        makeManifest(),
        [{ ...makeTable(), subtitles: withNonEnumToJson([] as string[]) }],
        "T1",
        "tojson"
      )
      expectCompileSpecErr(
        makeManifest(),
        [{ ...makeTable(), subtitles: withNonEnumToJson(["Sub"]) }],
        "T1",
        "tojson"
      )
      expectCompileSpecErr(
        makeManifest(),
        [
          {
            ...makeTable(),
            rows: [
              withNonEnumToJson({ kind: "sectionHeader", title: "Sec" }),
              { kind: "data", id: "r1", cells: { c1: 10 } },
            ],
          },
        ],
        "T1",
        "tojson"
      )
      expectCompileSpecErr(
        makeManifest(),
        [
          {
            ...makeTable(),
            rows: [
              withNonEnumToJson({ kind: "data", id: "r1", cells: { c1: 10 } }),
            ],
          },
        ],
        "T1",
        "tojson"
      )
      expectCompileSpecErr(
        makeManifest(),
        [
          {
            ...makeTable(),
            rows: [
              {
                kind: "data",
                id: "r1",
                cells: withNonEnumToJson({ c1: 10 }),
              },
            ],
          },
        ],
        "T1",
        "tojson"
      )
      expectCompileSpecErr(
        makeManifest(),
        [
          {
            ...makeTable(),
            conditionalFormats: [
              withNonEnumToJson({
                rows: ["r1"],
                cols: ["c1"],
                rule: {
                  kind: "cell_compare",
                  op: "greater_than",
                  value: { kind: "number", value: 0 },
                  style: { tone: "positive" },
                },
              }),
            ],
          },
        ],
        "T1",
        "tojson"
      )
      expectCompileSpecErr(
        makeManifest(),
        [
          {
            ...makeTable(),
            conditionalFormats: [
              {
                rows: ["r1"],
                cols: ["c1"],
                rule: withNonEnumToJson({
                  kind: "cell_compare",
                  op: "greater_than",
                  value: { kind: "number", value: 0 },
                  style: { tone: "positive" },
                }),
              },
            ],
          },
        ],
        "T1",
        "tojson"
      )
      // Enumerable & getter-backed toJSON on cell payload
      expectCompileSpecErr(
        makeManifest(),
        [
          {
            ...makeTable(),
            rows: [
              {
                kind: "data",
                id: "r1",
                cells: { c1: { value: 10, toJSON: () => 10 } },
              },
            ],
          },
        ],
        "T1",
        "tojson"
      )
      expectCompileSpecErr(
        makeManifest(),
        [
          {
            ...makeTable(),
            rows: [
              {
                kind: "data",
                id: "r1",
                cells: {
                  c1: withGetterToJson({ value: 10 }, () => () => 10),
                },
              },
            ],
          },
        ],
        "T1",
        "tojson"
      )
      const boom = new Error("toJSON getter boom")
      const boomErr = expectCompileSpecErr(
        makeManifest(),
        [
          {
            ...makeTable(),
            rows: [
              {
                kind: "data",
                id: "r1",
                cells: {
                  c1: withGetterToJson({ value: 10 }, () => {
                    throw boom
                  }),
                },
              },
            ],
          },
        ],
        "T1",
        "tojson getter boom"
      )
      expect(boomErr.cause).toBe(boom)

      // 2. Non-plain prototypes (WeakMap, WeakSet, Error, URL, custom class, Object.create({a:1}), Object.create(Number.prototype))
      class CustomBox {
        readonly value = 10
      }
      const protoBadValues: readonly [unknown, string][] = [
        [new WeakMap(), "weakmap"],
        [new WeakSet(), "weakset"],
        [new Error("boom"), "error"],
        [new URL("https://example.com"), "url"],
        [new CustomBox(), "custombox"],
        [Object.create({ a: 1 }) as unknown, "non-plain object"],
        [Object.create(Number.prototype) as unknown, "boxed number"],
        [new Number(Number.POSITIVE_INFINITY), "finite"],
      ]
      for (const [badVal, expectedSubstr] of protoBadValues) {
        expectCompileSpecErr(
          makeManifest(),
          [
            {
              ...makeTable(),
              rows: [{ kind: "data", id: "r1", cells: { c1: badVal } }],
            },
          ],
          "T1",
          expectedSubstr
        )
      }

      // 3. Array subclasses and anonymous array-prototype subclasses
      class SubArray<T> extends Array<T> {}
      const anonSubArray = Object.setPrototypeOf(
        ["Sub"],
        Object.create(Array.prototype) as object
      ) as unknown[]

      expectCompileSpecErr(
        {
          modelName: "M",
          sheets: new SubArray({
            name: "S1",
            bands: [{ lanes: [{ tables: ["T1"] }] }],
          }),
        },
        [makeTable()],
        null,
        "subarray"
      )
      expectCompileSpecErr(
        makeManifest(),
        new SubArray(makeTable()),
        null,
        "subarray"
      )
      expectCompileSpecErr(
        makeManifest(),
        [{ ...makeTable(), subtitles: new SubArray<string>() }],
        "T1",
        "subarray"
      )
      expectCompileSpecErr(
        makeManifest(),
        [{ ...makeTable(), subtitles: anonSubArray }],
        "T1",
        "array subclass"
      )

      // 4. Own enumerable Symbol keys on plain objects (including null-prototype) and arrays
      const sym = Symbol("hidden")
      const nullProtoWithSym = Object.create(null) as Record<
        PropertyKey,
        unknown
      >
      nullProtoWithSym.c1 = 10
      nullProtoWithSym[sym] = 99
      expectCompileSpecErr(
        makeManifest(),
        [
          {
            ...makeTable(),
            rows: [{ kind: "data", id: "r1", cells: nullProtoWithSym }],
          },
        ],
        "T1",
        "symbol"
      )
      const arrWithSym = Object.assign(["Sub"], { [sym]: 1 })
      expectCompileSpecErr(
        makeManifest(),
        [{ ...makeTable(), subtitles: arrWithSym }],
        "T1",
        "symbol"
      )
      expectCompileSpecErr(
        Object.assign(makeManifest(), { [sym]: 1 }),
        [makeTable()],
        null,
        "symbol"
      )

      // 5. Nested array undefined, sparse holes, and DataRowSpecInput.cells undefined entries
      const sparseSubtitles: string[] = []
      sparseSubtitles[0] = "First"
      sparseSubtitles.length = 2
      expectCompileSpecErr(
        makeManifest(),
        [{ ...makeTable(), subtitles: sparseSubtitles }],
        "T1",
        "undefined"
      )
      expectCompileSpecErr(
        makeManifest(),
        [
          {
            ...makeTable(),
            subtitles: ["First", undefined as unknown as string],
          },
        ],
        "T1",
        "undefined"
      )
      const sparseRows: unknown[] = []
      sparseRows[0] = { kind: "data", id: "r1", cells: { c1: 10 } }
      sparseRows.length = 2
      expectCompileSpecErr(
        makeManifest(),
        [{ ...makeTable(), rows: sparseRows }],
        "T1",
        "undefined"
      )
      expectCompileSpecErr(
        makeManifest(),
        [
          {
            ...makeTable(),
            rows: [{ kind: "data", id: "r1", cells: { c1: undefined } }],
          },
        ],
        "T1",
        "undefined"
      )

      // 6. CompiledModel.toMarkdown rejects Array subclasses, toJSON, symbol keys, and sparse holes on sheets/tables
      const valid = compile(makeManifest(), [makeTable()])
      try {
        const sheetsToJson = withNonEnumToJson(["S1"])
        const tablesToJson = withNonEnumToJson(["T1"])
        const sheetsSym = Object.assign(["S1"], { [sym]: 1 })
        const tablesSym = Object.assign(["T1"], { [sym]: 1 })
        const sparseSheets: string[] = []
        sparseSheets[0] = "S1"
        sparseSheets.length = 2
        const subSheets = new SubArray("S1")
        const subTables = new SubArray("T1")

        for (const badOpts of [
          { sheets: sheetsToJson },
          { tables: tablesToJson },
          { sheets: sheetsSym },
          { tables: tablesSym },
          { sheets: sparseSheets },
          { sheets: subSheets },
          { tables: subTables },
          { sheets: anonSubArray as string[] },
        ]) {
          expect(() => valid.toMarkdown(badOpts)).toThrow(SpecificationError)
        }
      } finally {
        valid.dispose()
      }

      // 7. Positive contracts: shared non-circular DAG refs, Object.create(null), non-function toJSON column key
      const sharedCell = { value: 42.0, format: "number" as const }
      const nullProtoCells = Object.create(null) as Record<string, unknown>
      nullProtoCells.toJSON = sharedCell
      nullProtoCells.c2 = sharedCell
      const nullProtoManifest = Object.assign(
        Object.create(null) as Record<string, unknown>,
        {
          modelName: "NullProtoDag",
          sheets: [
            Object.assign(Object.create(null) as Record<string, unknown>, {
              name: "S1",
              bands: [{ lanes: [{ tables: ["T1"] }] }],
            }),
          ],
        }
      )
      const okCompiled = compile(
        nullProtoManifest as unknown as ProjectManifestInput,
        [
          {
            id: "T1",
            title: "DAG & Null Proto",
            columns: [
              { kind: "data", id: "toJSON", headers: ["toJSON"] },
              { kind: "data", id: "c2", headers: ["C2"] },
            ],
            rows: [
              {
                kind: "data",
                id: "r1",
                cells: nullProtoCells as Record<string, number>,
              },
              {
                kind: "data",
                id: "r2",
                cells: {
                  toJSON: { value: undefined, expr: "18.5" },
                  c2: sharedCell,
                },
              },
            ],
          },
        ]
      )
      try {
        expect(okCompiled.num("T1", "r1", "toJSON")).toBe(42.0)
        expect(okCompiled.num("T1", "r1", "c2")).toBe(42.0)
        expect(okCompiled.num("T1", "r2", "toJSON")).toBe(18.5)
        expect(okCompiled.num("T1", "r2", "c2")).toBe(42.0)
      } finally {
        okCompiled.dispose()
      }
    })

    it("handles explicit undefined snake_case/camelCase aliases symmetrically in compile() renameKey", () => {
      const baseTable: TableSpecInput = {
        id: "T1",
        title: "T1",
        columns: [{ kind: "data", id: "c1", headers: ["C1"] }],
        rows: [{ kind: "data", id: "r1", cells: { c1: 10.0 } }],
      }
      const cfRule = {
        rows: ["r1"],
        cols: ["c1"],
        rule: {
          kind: "cell_compare",
          op: "greater_than",
          value: { kind: "number", value: 0 },
          style: { tone: "positive" },
        },
      }

      // Valid symmetric undefined alias pairs compile cleanly
      const validCases: readonly {
        readonly label: string
        readonly manifest: unknown
        readonly table: unknown
        readonly expectedName: string
      }[] = [
        {
          label: "modelName defined + model_name undefined",
          manifest: {
            modelName: "M_Camel",
            model_name: undefined,
            sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
          },
          table: baseTable,
          expectedName: "M_Camel",
        },
        {
          label: "modelName undefined + model_name defined",
          manifest: {
            modelName: undefined,
            model_name: "M_Snake",
            sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
          },
          table: baseTable,
          expectedName: "M_Snake",
        },
        {
          label: "tabColor defined + tab_color undefined",
          manifest: {
            modelName: "M_Tab1",
            sheets: [
              {
                name: "S1",
                tabColor: "#111111",
                tab_color: undefined,
                bands: [{ lanes: [{ tables: ["T1"] }] }],
              },
            ],
          },
          table: baseTable,
          expectedName: "M_Tab1",
        },
        {
          label: "tabColor undefined + tab_color undefined",
          manifest: {
            modelName: "M_Tab2",
            sheets: [
              {
                name: "S1",
                tabColor: undefined,
                tab_color: undefined,
                bands: [{ lanes: [{ tables: ["T1"] }] }],
              },
            ],
          },
          table: baseTable,
          expectedName: "M_Tab2",
        },
        {
          label:
            "conditionalFormats defined + conditional_formats undefined + stopIfTrue defined + stop_if_true undefined",
          manifest: {
            modelName: "M_CF1",
            sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
          },
          table: {
            ...baseTable,
            conditionalFormats: [
              {
                ...cfRule,
                rule: {
                  ...cfRule.rule,
                  stopIfTrue: true,
                  stop_if_true: undefined,
                },
              },
            ],
            conditional_formats: undefined,
          },
          expectedName: "M_CF1",
        },
        {
          label:
            "conditionalFormats undefined + conditional_formats defined + stopIfTrue undefined + stop_if_true defined",
          manifest: {
            modelName: "M_CF2",
            sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
          },
          table: {
            ...baseTable,
            conditionalFormats: undefined,
            conditional_formats: [
              {
                ...cfRule,
                rule: {
                  ...cfRule.rule,
                  stopIfTrue: undefined,
                  stop_if_true: true,
                },
              },
            ],
          },
          expectedName: "M_CF2",
        },
        {
          label: "conditionalFormats undefined + conditional_formats undefined",
          manifest: {
            modelName: "M_CF3",
            sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
          },
          table: {
            ...baseTable,
            conditionalFormats: undefined,
            conditional_formats: undefined,
          },
          expectedName: "M_CF3",
        },
      ]

      for (const tc of validCases) {
        const compiled = compile(
          tc.manifest as ProjectManifestInput,
          [tc.table] as unknown as readonly TableSpecInput[]
        )
        try {
          expect(compiled.summary().modelName, tc.label).toBe(tc.expectedName)
        } finally {
          compiled.dispose()
        }
      }

      // Dual defined values (including null on `to` or `from`) must remain intact and fail with SpecificationError
      const duplicateCases: readonly [string, unknown, unknown][] = [
        [
          "modelName + model_name both strings",
          {
            modelName: "A",
            model_name: "B",
            sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
          },
          baseTable,
        ],
        [
          "modelName string + model_name null",
          {
            modelName: "A",
            model_name: null,
            sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
          },
          baseTable,
        ],
        [
          "tabColor string + tab_color null",
          {
            modelName: "M",
            sheets: [
              {
                name: "S1",
                tabColor: "#111111",
                tab_color: null,
                bands: [{ lanes: [{ tables: ["T1"] }] }],
              },
            ],
          },
          baseTable,
        ],
        [
          "conditionalFormats [] + conditional_formats null",
          {
            modelName: "M",
            sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
          },
          {
            ...baseTable,
            conditionalFormats: [],
            conditional_formats: null,
          },
        ],
        [
          "stopIfTrue true + stop_if_true null",
          {
            modelName: "M",
            sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T1"] }] }] }],
          },
          {
            ...baseTable,
            conditionalFormats: [
              {
                ...cfRule,
                rule: {
                  ...cfRule.rule,
                  stopIfTrue: true,
                  stop_if_true: null,
                },
              },
            ],
          },
        ],
      ]
      for (const [label, manifest, table] of duplicateCases) {
        expect(
          () =>
            compile(
              manifest as ProjectManifestInput,
              [table] as unknown as readonly TableSpecInput[]
            ),
          label
        ).toThrow(SpecificationError)
      }
    })
  })
})
