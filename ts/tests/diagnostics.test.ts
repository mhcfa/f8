import { describe, expect, it } from "vitest"

import {
  Cell,
  CheckReport,
  EmissionError,
  F8Error,
  InspectionError,
  Model,
  SpecificationError,
  type DependencyTraceFormat,
  type DiagnosticCode,
  type DiagnosticSeverity,
  type ModelView,
} from "../src/index.js"

describe("Increment 1 diagnostics, audit fixes, and TypeScript SDK parity", () => {
  it("Scenario 1: AST error-origin tracing and canonical ordering", () => {
    const model = new Model({ name: "OriginTS" })
    const sheet = model.addSheet("Main")
    const tbl = sheet.addTable("T", "Origin")
    tbl.addColumn("c1", { header: "C1" })
    tbl.addRow("err_div0", { cells: { c1: new Cell({ expr: "1 / 0" }) } })
    tbl.addRow("guarded_na", { cells: { c1: new Cell({ expr: "NA()" }) } })
    tbl.addRow("ret", { cells: { c1: 42 } })
    tbl.addRow("case_a", {
      cells: {
        c1: new Cell({ expr: 'IF(TRUE, LN(-1), T["err_div0", @col])' }),
      },
    })
    tbl.addRow("case_b", {
      cells: { c1: new Cell({ expr: 'IFERROR(T["err_div0", @col], 1) / 0' }) },
    })
    tbl.addRow("case_c", {
      cells: {
        c1: new Cell({
          expr: 'COUNT(T["err_div0".."err_div0", @col]) + LN(-1)',
        }),
      },
    })
    tbl.addRow("case_d", {
      cells: { c1: new Cell({ expr: '(1 / 0) + T["guarded_na", @col]' }) },
    })
    tbl.addRow("case_e", {
      cells: {
        c1: new Cell({
          expr: 'XLOOKUP(999, T["err_div0".."err_div0", @col], T["ret".."ret", @col])',
        }),
      },
    })
    tbl.addRow("case_f", {
      cells: { c1: new Cell({ expr: 'T["err_div0", @col] + 5' }) },
    })

    const compiled = model.compile()
    try {
      const diags = compiled.diagnostics({ codes: ["RUNTIME_ERROR"] })
      const byRow = new Map(
        diags
          .filter((d) => d.coordinate !== null)
          .map((d) => [d.coordinate?.row ?? "", d])
      )

      for (const row of [
        "err_div0",
        "case_a",
        "case_b",
        "case_c",
        "case_d",
        "case_e",
      ]) {
        const d = byRow.get(row)
        expect(d?.origin).toBe("root")
        expect(d?.rootCauses).toEqual([])
        expect(d?.severity).toBe("error")
      }
      expect(byRow.get("case_f")?.origin).toBe("propagated")
      expect(byRow.get("case_f")?.rootCauses).toEqual([
        { table: "T", row: "err_div0", col: "c1" },
      ])
      expect(byRow.get("guarded_na")?.severity).toBe("warning")
      expect(byRow.get("guarded_na")?.isExplicitNa).toBe(true)

      // diagnostics(): error roots -> error propagated -> warning NA()
      expect(diags[diags.length - 1]?.coordinate?.row).toBe("guarded_na")
      const propIdx = diags.findIndex((d) => d.origin === "propagated")
      expect(propIdx).toBeGreaterThan(0)
      for (const d of diags.slice(0, propIdx)) {
        expect(d.origin).toBe("root")
        expect(d.severity).toBe("error")
      }

      // errors(): all roots before propagated
      const errs = compiled.errors()
      const errPropIdx = errs.findIndex((e) => e.origin === "propagated")
      expect(errPropIdx).toBeGreaterThan(0)
      expect(errs[errPropIdx - 1]?.coordinate.row).toBe("guarded_na")
    } finally {
      compiled.dispose()
    }
  })

  it("Scenario 2 & 5: Explicit NA() severity, escalation invariant, and strict emission", () => {
    const build = (withAvg: boolean) => {
      const m = new Model({ name: "NaTS" })
      const s = m.addSheet("Main")
      const t = s.addTable("Val", "Valuation")
      t.addColumn("c1", { header: "C1" })
      t.addRow("ev", { cells: { c1: 100 } })
      t.addRow("ebitda", { cells: { c1: -5 } })
      t.addRow("mult", {
        cells: {
          c1: new Cell({
            expr: 'IF(Val["ebitda", @col] > 0, Val["ev", @col] / Val["ebitda", @col], NA())',
          }),
        },
      })
      t.addRow("trapped", {
        cells: { c1: new Cell({ expr: 'IFERROR(Val["mult", @col], 0)' }) },
      })
      if (withAvg) {
        t.addRow("avg_m", {
          cells: {
            c1: new Cell({ expr: 'AVERAGE(Val["mult".."mult", @col])' }),
          },
        })
      }
      return m.compile()
    }

    const m1 = build(false)
    const m2 = build(true)
    try {
      const r1 = m1.check()
      expect(r1).toBeInstanceOf(CheckReport)
      expect(r1.status).toBe("warnings")
      expect(r1.errorCount).toBe(0)
      expect(r1.rootErrorCount).toBe(0)
      expect(r1.warningCount).toBe(1)
      expect(m1.hasErrors()).toBe(false)
      expect(m1.emitWorkbook({ strict: true }).length).toBeGreaterThan(0)

      const r2 = m2.check()
      expect(r2.status).toBe("errors")
      expect(r2.errorCount).toBe(2)
      expect(r2.rootErrorCount).toBe(1)
      expect(r2.warningCount).toBe(0)
      expect(m2.hasErrors()).toBe(true)
      const roots = m2.diagnostics({ severity: "error", rootsOnly: true })
      expect(roots).toHaveLength(1)
      expect(roots[0]?.coordinate).toEqual({
        table: "Val",
        row: "mult",
        col: "c1",
      })
      expect(roots[0]?.isExplicitNa).toBe(true)

      // Default emission succeeds; strict emission throws EmissionError
      expect(m2.emitWorkbook().length).toBeGreaterThan(0)
      expect(() => m2.emitWorkbook({ strict: true })).toThrow(EmissionError)
      expect(() => m2.emitWorkbook({ strict: true })).toThrow(
        "2 runtime error(s) (1 root(s))"
      )
    } finally {
      m1.dispose()
      m2.dispose()
    }
  })

  it("Scenario 3: Bounded check() triage, CheckReport.toJSON(), and TypeScript toMarkdown()", () => {
    const model = new Model({ name: "TriageTS" })
    const sErr = model.addSheet("Errors")
    const tErr = sErr.addTable("Errs", "Cascades")
    for (const c of ["r", "p1", "p2", "p3"]) {
      tErr.addColumn(c, { header: c.toUpperCase() })
    }
    for (let i = 1; i <= 10; i++) {
      const id = `row_${String(i).padStart(2, "0")}`
      tErr.addRow(id, {
        cells: {
          r: new Cell({ expr: "1 / 0" }),
          p1: new Cell({ expr: 'Errs[@row, "r"] + 1' }),
          p2: new Cell({ expr: 'Errs[@row, "p1"] + 1' }),
          p3: new Cell({ expr: 'Errs[@row, "p2"] + 1' }),
        },
      })
    }

    const sWide = model.addSheet("WidePrint", {
      print: { paperSize: "letter", orientation: "portrait", fit: "fit_width" },
    })
    const tWide = sWide.addTable("Wide", "Wide")
    const wideCells: Record<string, number> = {}
    for (let c = 1; c <= 20; c++) {
      tWide.addColumn(`c${c}`, { header: `Col${c}` })
      wideCells[`c${c}`] = c
    }
    tWide.addRow("r1", { cells: wideCells })

    const compiled = model.compile()
    try {
      const report = compiled.check()
      expect(report.status).toBe("errors")
      expect(report.errorCount).toBe(40)
      expect(report.rootErrorCount).toBe(10)
      expect(report.warningCount).toBeGreaterThanOrEqual(1)

      const rtItem = report.items.find(
        (i) => i.code === "RUNTIME_ERROR" && i.severity === "error"
      )
      expect(rtItem?.count).toBe(40)
      expect(rtItem?.rootCount).toBe(10)
      expect(rtItem?.affectedTargets).toHaveLength(5)
      expect(rtItem?.truncatedCount).toBe(5)
      expect(rtItem?.nextAction).toEqual({
        kind: "diagnostics",
        codes: ["RUNTIME_ERROR"],
        severity: "error",
        rootsOnly: true,
        sheets: [],
        tables: [],
      })

      // CheckReport is deeply frozen at runtime; toJSON() returns detached mutable copies
      expect(Object.isFrozen(report)).toBe(true)
      expect(Object.isFrozen(report.items)).toBe(true)
      expect(Object.isFrozen(rtItem)).toBe(true)
      expect(Object.isFrozen(rtItem?.affectedTargets)).toBe(true)
      expect(Object.isFrozen(rtItem?.nextAction)).toBe(true)
      if (rtItem?.nextAction.kind === "diagnostics") {
        expect(Object.isFrozen(rtItem.nextAction.codes)).toBe(true)
        expect(Object.isFrozen(rtItem.nextAction.sheets)).toBe(true)
        expect(Object.isFrozen(rtItem.nextAction.tables)).toBe(true)
      }

      const json = report.toJSON()
      expect(json.status).toBe("errors")
      expect(json.errorCount).toBe(40)
      const firstJsonItem = json.items[0]
      expect(firstJsonItem).toBeDefined()
      if (firstJsonItem !== undefined) {
        ;(firstJsonItem.affectedTargets as string[]).push("MUTATED")
      }
      expect(report.items[0]?.affectedTargets).toHaveLength(5)
      const roundtrip = new CheckReport(report.toJSON())
      expect(roundtrip.toMarkdown()).toBe(report.toMarkdown())

      const md = report.toMarkdown()
      expect(md).toContain(
        'model.diagnostics({ codes: ["RUNTIME_ERROR"], severity: "error", rootsOnly: true })'
      )
      expect(md).toContain(
        'model.toMarkdown("layout", { sheets: ["WidePrint"] })'
      )
      expect(md).toContain("(+5 more)")
    } finally {
      compiled.dispose()
    }
  })

  it("Scenario 4: RecomputedModel symmetry, ModelView, and disposal guards", () => {
    const model = new Model({ name: "RecompTS" })
    const sheet = model.addSheet("Main", {
      print: { paperSize: "letter", orientation: "portrait", fit: "fit_width" },
    })
    const tbl = sheet.addTable("Calc", "Calc")
    const nums: Record<string, number> = {}
    const dens: Record<string, number> = {}
    for (let c = 1; c <= 20; c++) {
      tbl.addColumn(`c${c}`, { header: `C${c}` })
      nums[`c${c}`] = 100
      dens[`c${c}`] = 4
    }
    tbl.addRow("num", { cells: nums })
    tbl.addRow("den", { cells: dens })
    tbl.addRow("rat", { expr: 'Calc["num", @col] / Calc["den", @col]' })
    tbl.addRow("dbl", { expr: 'Calc["rat", @col] * 2' })

    const compiled = model.compile()
    const baseView: ModelView = compiled
    const noop = baseView.recompute({})
    const div0 = baseView.recompute({ 'Calc["den", "c1"]': 0 })
    try {
      const baseReport = baseView.check()
      expect(baseReport.status).toBe("warnings")
      expect(baseView.hasErrors()).toBe(false)
      expect(noop.check().toJSON()).toEqual(baseReport.toJSON())
      expect(noop.hasErrors()).toBe(false)

      const div0View: ModelView = div0
      expect(div0View.hasErrors()).toBe(true)
      const div0Report = div0View.check()
      expect(div0Report.status).toBe("errors")
      expect(div0Report.errorCount).toBe(2)
      expect(div0Report.rootErrorCount).toBe(1)
      expect(div0Report.warningCount).toBe(baseReport.warningCount)
      expect(baseView.hasErrors()).toBe(false)

      // Disposal guards on new methods
      div0.dispose()
      expect(() => div0.check()).toThrow(F8Error)
      expect(() => div0.diagnostics()).toThrow(F8Error)
      expect(() => div0.hasErrors()).toThrow(F8Error)

      compiled.dispose()
      expect(() => compiled.check()).toThrow(F8Error)
      expect(() => compiled.diagnostics()).toThrow(F8Error)
      expect(() => compiled.hasErrors()).toThrow(F8Error)
      expect(() => compiled.unreferencedInputs()).toThrow(F8Error)
    } finally {
      noop.dispose()
      div0.dispose()
      compiled.dispose()
    }
  })

  it("Scenario 6, 7, & 8: Layout diagnostics, lints, unreferencedInputs, summary, and notes", () => {
    const model = new Model({ name: "AuditTS" })
    const sGrid = model.addSheet("Grid", { layout: "grid", colWidth: 12 })
    const tGrid = sGrid.addTable("GridInf", "Grid")
    tGrid.addColumn("item", { role: "descriptor", header: "Item" })
    tGrid.addColumn("m1", {
      group: "Very Long Group Banner Label",
      header: "M1",
    })
    tGrid.addRow("r_txt", {
      cells: { item: "A", m1: "Twenty Five Char Text Val" },
    })

    const sMain = model.addSheet("Main")
    const tNotes = sMain.addTable("SumTbl", "Summary")
    tNotes.addColumn("desc", { role: "descriptor", header: "Desc" })
    tNotes.addColumn("m1", { header: "M1" })
    tNotes.addColumn("m2", { header: "M2" })
    tNotes.addSectionHeader("Sec", { note: "Section note" })
    tNotes.addRow("r1", { cells: { desc: "Label", m1: 10, m2: "Txt" } })
    tNotes.addRow("r2", { cells: { desc: null, m1: true, m2: null } })
    tNotes.addRow("r3", {
      cells: {
        desc: new Cell({ expr: '"Dyn"' }),
        m1: new Cell({ expr: 'SumTbl["r1", "m1"] * 2', note: "Cell note" }),
        m2: new Cell({ expr: "1 / 0" }),
      },
    })

    const tInp = sMain.addTable("Inputs", "Inputs")
    tInp.addColumn("v", { header: "V" })
    tInp.addRow("used", { cells: { v: 10 } })
    tInp.addRow("unused", { cells: { v: 20 } })

    const tDisp = sMain.addTable("Display", "Display")
    tDisp.addColumn("v", { header: "V" })
    tDisp.addRow("out", {
      cells: { v: new Cell({ expr: 'Inputs["used", "v"] * 2' }) },
    })

    const tVo = sMain.addTable("VO", "VO")
    tVo.addColumn("m1", { header: "M1" })
    tVo.addColumn("m2", { header: "M2" })
    tVo.addColumn("m3", { header: "M3" })
    tVo.addColumn("m4", { header: "M4" })
    tVo.addRow("f0d_l_finh", {
      expr: "10",
      cells: { m1: new Cell({ expr: "1 + 1" }), m2: 99 },
    })
    tVo.addRow("f0d_finh_l_finh", {
      expr: "10",
      cells: { m1: new Cell({ expr: "1 + 1" }), m3: 66 },
    })
    tVo.addRow("all_overridden", {
      expr: "10",
      cells: {
        m1: new Cell({ expr: "1 + 1" }),
        m2: 77,
        m3: new Cell({ expr: "3 + 3" }),
        m4: new Cell({ expr: "4 + 4" }),
      },
    })

    const compiled = model.compile()
    try {
      expect(
        compiled.diagnostics({ codes: ["HEADER_CLIP"] }).map((d) => d.table)
      ).toEqual(["GridInf"])
      expect(
        compiled
          .diagnostics({ codes: ["GRID_MEASURE_TEXT_INFLATION"] })
          .map((d) => d.coordinate)
      ).toEqual([{ table: "GridInf", row: "r_txt", col: "m1" }])
      expect(compiled.unreferencedInputs({ tables: ["Inputs"] })).toEqual([
        { table: "Inputs", row: "unused", col: "v" },
      ])
      expect(compiled.diagnostics({ codes: ["UNREFERENCED_INPUT"] })).toEqual(
        []
      )

      const unrefDiags = compiled.diagnostics({
        codes: ["UNREFERENCED_INPUT"],
        inputTables: ["Inputs"],
      })
      expect(unrefDiags).toHaveLength(1)
      expect(unrefDiags[0]?.code).toBe("UNREFERENCED_INPUT")
      expect(unrefDiags[0]?.severity).toBe("warning")
      expect(unrefDiags[0]?.table).toBe("Inputs")
      expect(unrefDiags[0]?.coordinate).toEqual({
        table: "Inputs",
        row: "unused",
        col: "v",
      })
      expect(
        compiled
          .diagnostics({ inputTables: ["Inputs"] })
          .some(
            (d) =>
              d.code === "UNREFERENCED_INPUT" &&
              d.coordinate?.table === "Inputs" &&
              d.coordinate.row === "unused"
          )
      ).toBe(true)

      const unrefReport = compiled.check({ inputTables: ["Inputs"] })
      const unrefItem = unrefReport.items.find(
        (item) => item.code === "UNREFERENCED_INPUT"
      )
      expect(unrefItem).toBeDefined()
      expect(unrefItem?.severity).toBe("warning")
      expect(unrefItem?.count).toBe(1)
      expect(unrefItem?.affectedTargets).toEqual(['Inputs["unused", "v"]'])
      expect(unrefItem?.nextAction).toEqual({
        kind: "unreferenced_inputs",
        tables: ["Inputs"],
      })
      expect(Object.isFrozen(unrefItem?.nextAction)).toBe(true)
      if (unrefItem?.nextAction.kind === "unreferenced_inputs") {
        expect(Object.isFrozen(unrefItem.nextAction.tables)).toBe(true)
      }

      // CheckReport.toJSON() defensive copy and toMarkdown() round-trip for unreferenced_inputs
      const unrefJson = unrefReport.toJSON()
      const unrefJsonItem = unrefJson.items.find(
        (item) => item.code === "UNREFERENCED_INPUT"
      )
      expect(unrefJsonItem).toBeDefined()
      if (unrefJsonItem?.nextAction.kind === "unreferenced_inputs") {
        ;(unrefJsonItem.nextAction.tables as string[]).push("MUTATED")
      }
      expect(unrefItem?.nextAction).toEqual({
        kind: "unreferenced_inputs",
        tables: ["Inputs"],
      })
      const unrefRoundtrip = new CheckReport(unrefReport.toJSON())
      expect(unrefRoundtrip.toJSON()).toEqual(unrefReport.toJSON())
      expect(unrefRoundtrip.toMarkdown()).toBe(unrefReport.toMarkdown())
      expect(unrefReport.toMarkdown()).toContain(
        'model.unreferencedInputs({ tables: ["Inputs"] })'
      )

      expect(
        compiled
          .diagnostics({ codes: ["VECTOR_LITERAL_OVERRIDE"] })
          .map((d) => d.coordinate)
      ).toEqual([{ table: "VO", row: "f0d_finh_l_finh", col: "m3" }])

      const summary = compiled.summary()
      const sumTbl = summary.sheets[1]?.tables[0]
      expect(sumTbl?.cellCount).toBe(9)
      expect(sumTbl?.measureInputs).toBe(3)
      expect(sumTbl?.formulaCells).toBe(3)
      expect(sumTbl?.descriptorCells).toBe(1)
      expect(sumTbl?.emptyCells).toBe(2)
      expect(summary.errorCount).toBe(1)
      expect(summary.rootErrorCount).toBe(1)
      expect(summary.diagnosticsByCode.RUNTIME_ERROR).toBe(1)

      const inspected = compiled.inspectTable("SumTbl")
      expect(inspected.rows[0]?.note).toBe("Section note")
      expect(inspected.rows[1]?.note).toBeNull()
      expect(inspected.cells['SumTbl["r3", "m1"]']?.note).toBe("Cell note")
      expect(inspected.cells['SumTbl["r3", "m2"]']?.note).toBeNull()
    } finally {
      compiled.dispose()
    }
  })

  it("Scenario 6 & 7 parity: SUBTITLE_OVERFLOW, FORMULA_COMPLEXITY, and RecomputedModel inputTables", () => {
    const model = new Model({ name: "ParityDiagsTS" })

    const sSub = model.addSheet("Subs")
    const tClip = sSub.addTable("SubClip", "SubClip", {
      subtitle: "A".repeat(30),
    })
    tClip.addColumn("c1", { header: "C1" })
    tClip.addColumn("c2", { header: "C2" })
    tClip.addRow("r1", { cells: { c1: 1, c2: 2 } })

    const tRight = sSub.addTable("SubRight", "SubRight")
    tRight.addColumn("c1", { header: "C1" })
    tRight.addRow("r1", { cells: { c1: 1 } })

    const tClean = sSub.addTable("SubClean", "SubClean", {
      subtitle: "B".repeat(20),
    })
    tClean.addColumn("c1", { header: "C1" })
    tClean.addRow("r1", { cells: { c1: 1 } })

    sSub.setBands([
      { lanes: [{ tables: [tClip] }, { tables: [tRight] }] },
      tClean,
    ])

    const sMain = model.addSheet("Main")
    const fc = sMain.addTable("FC", "FC")
    fc.addColumn("c1", { header: "C1" })
    for (let i = 1; i <= 50; i++) {
      fc.addRow(`r${i}`, { cells: { c1: i } })
    }
    fc.addRow("sum50", {
      cells: { c1: new Cell({ expr: 'SUM(FC["r1".."r50", @col])' }) },
    })
    const chain = Array.from(
      { length: 21 },
      (_, idx) => `FC["r${idx + 1}", @col]`
    ).join(" + ")
    fc.addRow("chain21", { cells: { c1: new Cell({ expr: chain }) } })

    const inp = sMain.addTable("Inputs", "Inputs")
    inp.addColumn("v", { header: "V" })
    inp.addRow("used", { cells: { v: 10 } })
    inp.addRow("unused", { cells: { v: 20 } })

    const disp = sMain.addTable("Display", "Display")
    disp.addColumn("v", { header: "V" })
    disp.addRow("out", {
      cells: { v: new Cell({ expr: 'Inputs["used", "v"] * 2' }) },
    })

    const compiled = model.compile()
    const recomp = compiled.recompute({ 'Inputs["used", "v"]': 15 })
    try {
      const subDiags = compiled.diagnostics({ codes: ["SUBTITLE_OVERFLOW"] })
      expect(subDiags.map((d) => d.table)).toEqual(["SubClip"])
      const layoutMd = compiled.toMarkdown("layout")
      expect(layoutMd).toContain("## Diagnostics")
      expect(layoutMd).toContain("SUBTITLE_OVERFLOW")

      const fcDiags = compiled.diagnostics({ codes: ["FORMULA_COMPLEXITY"] })
      expect(fcDiags.map((d) => d.coordinate)).toEqual([
        { table: "FC", row: "chain21", col: "c1" },
      ])
      expect(fcDiags[0]?.message).toContain("21 syntactic references")

      expect(recomp.check({ inputTables: ["Inputs"] }).toJSON()).toEqual(
        compiled.check({ inputTables: ["Inputs"] }).toJSON()
      )
      expect(
        recomp.diagnostics({
          codes: ["UNREFERENCED_INPUT"],
          inputTables: ["Inputs"],
        })
      ).toEqual(
        compiled.diagnostics({
          codes: ["UNREFERENCED_INPUT"],
          inputTables: ["Inputs"],
        })
      )
    } finally {
      recomp.dispose()
      compiled.dispose()
    }
  })

  it("Scenario 9 & 10: DependencyTree fixes, validation, and TS TableAuditor/toMarkdown error normalization", () => {
    const model = new Model({ name: "DagTS" })
    const sheet = model.addSheet("Main")
    const tbl = sheet.addTable("Dag", "Dag")
    tbl.addColumn("v", { header: "V" })
    tbl.addRow("a", { cells: { v: 10 } })
    tbl.addRow("b", { cells: { v: new Cell({ expr: 'Dag["a", "v"] + 1' }) } })
    tbl.addRow("c", { cells: { v: new Cell({ expr: 'Dag["a", "v"] + 2' }) } })
    tbl.addRow("d", {
      cells: { v: new Cell({ expr: 'Dag["b", "v"] + Dag["c", "v"]' }) },
    })
    tbl.addRow("e", { cells: { v: new Cell({ expr: 'Dag["d", "v"] * 2' }) } })

    const compiled = model.compile()
    try {
      const direct = compiled.precedentsOf("Dag", "e", "v", {
        recursive: false,
      })
      expect(direct.transitiveCount).toBe(4)
      expect(direct.nodes[0]?.depth).toBe(1)
      expect(direct.nodes[0]?.truncation).toBe("max_depth")
      expect(direct.nodes[0]?.formulaExpr).toBe('Dag["b", "v"] + Dag["c", "v"]')

      const dRec = compiled.precedentsOf("Dag", "d", "v", { recursive: true })
      expect(dRec.transitiveCount).toBe(3)
      expect(dRec.nodes[0]?.children[0]?.truncation).toBe("none")
      expect(dRec.nodes[1]?.children[0]?.truncation).toBe("already_expanded")

      const flat = compiled.precedentsOf("Dag", "e", "v", {
        maxDepth: 2,
        format: "flat",
      })
      expect(flat.transitiveCount).toBe(4)
      expect(
        flat.nodes.map((n) => [n.cellId.row, n.depth, n.truncation])
      ).toEqual([
        ["d", 1, "none"],
        ["b", 2, "max_depth"],
        ["c", 2, "max_depth"],
      ])
      expect(flat.nodes.every((n) => n.children.length === 0)).toBe(true)

      // Strict maxDepth & option validation
      for (const badDepth of [
        0,
        -1,
        1.5,
        Number.NaN,
        Number.POSITIVE_INFINITY,
        "2",
        true,
      ]) {
        expect(() =>
          compiled.precedentsOf("Dag", "e", "v", {
            maxDepth: badDepth as number,
          })
        ).toThrow(SpecificationError)
      }
      expect(() =>
        compiled.precedentsOf("Dag", "e", "v", {
          recursive: false,
          maxDepth: 2,
        })
      ).toThrow(SpecificationError)
      expect(() =>
        compiled.precedentsOf("Dag", "e", "v", {
          format: "graph" as DependencyTraceFormat,
        })
      ).toThrow(SpecificationError)
      expect(() =>
        compiled.diagnostics({
          codes: ["BAD_CODE" as DiagnosticCode],
        })
      ).toThrow(SpecificationError)
      expect(() =>
        compiled.diagnostics({
          severity: "fatal" as DiagnosticSeverity,
        })
      ).toThrow(SpecificationError)
      expect(() =>
        compiled.check({ unknownKey: true } as unknown as {
          inputTables?: readonly string[]
        })
      ).toThrow(SpecificationError)
      expect(() => compiled.diagnostics({ sheets: ["Missing"] })).toThrow(
        InspectionError
      )
      expect(() => compiled.diagnostics({ tables: ["Missing"] })).toThrow(
        InspectionError
      )
      expect(() => compiled.check({ inputTables: ["Missing"] })).toThrow(
        InspectionError
      )
      expect(() =>
        compiled.unreferencedInputs({ sheets: ["Missing"] })
      ).toThrow(InspectionError)

      // TableAuditor & CompiledModel.toMarkdown error normalization
      const auditor = compiled.table("Dag")
      expect(() => auditor.cell("missing", "v")).toThrow(InspectionError)
      try {
        auditor.cell('r"q\\b', 'c"x')
        expect.unreachable("expected InspectionError")
      } catch (err: unknown) {
        expect(err).toBeInstanceOf(InspectionError)
        if (err instanceof InspectionError) {
          expect(err.entity).toBe('Dag["r\\"q\\\\b", "c\\"x"]')
        }
      }
      expect(() => auditor.rowValues("missing")).toThrow(InspectionError)
      expect(() => auditor.rowNums("missing")).toThrow(InspectionError)
      expect(() => auditor.toMarkdown({ cols: ["missing"] })).toThrow(
        InspectionError
      )
      expect(() => auditor.toMarkdown({ rows: ["missing"] })).toThrow(
        InspectionError
      )
      expect(() => auditor.toDict("bad" as "records")).toThrow(
        SpecificationError
      )
      expect(() => auditor.toMarkdown("bad" as "values")).toThrow(
        SpecificationError
      )
      expect(() => compiled.toMarkdown("bad" as "values")).toThrow(
        SpecificationError
      )
    } finally {
      compiled.dispose()
    }
  })

  it("Increment 3 Scenario 7: All 5 targeted static diagnostics, chained recompute, strict emission, and layout parity", () => {
    const model = new Model({ name: "AllFiveModel" })
    const sheet = model.addSheet("Main")

    const top = sheet.addTable("TopTbl", "Top Table")
    top.addColumn("item", { role: "descriptor", header: "Line Item" })
    top.addColumn("y1", { header: "Y1" })
    top.addColumn("y2", { header: "Y2" })
    top.addRow("a", {
      cells: {
        item: "Very Long Operating Line Item Description",
        y1: 10,
        y2: 20,
      },
    })
    top.addRow("b", {
      cells: { item: "Second Component", y1: 30, y2: 40 },
    })
    top.addRow("sub", {
      style: "subtotal",
      cells: { item: "Subtotal" },
      expr: 'SUM(TopTbl["a".."b", @col])',
    })
    top.addRow("bad_total", {
      cells: { item: "Double Counted Total" },
      expr: 'SUM(TopTbl["a".."sub", @col])',
    })
    top.addRow("ratio", {
      cells: { item: "Guarded Ratio" },
      expr: 'IFERROR(TopTbl["a", @col] / TopTbl["b", @col], 0)',
    })
    top.addRow("avg_ratio", {
      cells: { item: "Average Ratio" },
      expr: 'AVERAGE(TopTbl["ratio", "y1".."y2"])',
    })
    top.addRow("dead_row", {
      expr: "1 + 1",
      cells: { item: "Dead Row", y1: 1, y2: 2 },
    })

    const bottom = sheet.addTable("BottomTbl", "Bottom Table")
    bottom.addColumn("y1", { header: "Y1" })
    bottom.addColumn("y2", { header: "Y2" })
    bottom.addRow("r1", { cells: { y1: 5, y2: 6 } })

    const compiled = model.compile()
    const recomp1 = compiled.recompute({ 'TopTbl["a", "y1"]': 99 })
    const recomp2 = recomp1.recompute({ 'TopTbl["b", "y2"]': 88 })
    try {
      expect(compiled.hasErrors()).toBe(false)
      const bytes = compiled.emitWorkbook({ strict: true })
      expect(bytes[0]).toBe(0x50)
      expect(bytes[1]).toBe(0x4b)

      const expectedCodes: readonly DiagnosticCode[] = [
        "AUTO_MIXED_COLUMN_ROLES",
        "STACKED_COLUMN_MISALIGNMENT",
        "SUBTOTAL_DOUBLE_COUNT",
        "IFERROR_ZERO_IN_DISTRIBUTION",
        "DEAD_VECTOR_EXPR",
      ]

      const report = compiled.check()
      expect(report.status).toBe("warnings")
      expect(report.errorCount).toBe(0)
      expect(report.rootErrorCount).toBe(0)
      expect(report.warningCount).toBe(7)
      expect(report.items.map((item) => item.code)).toEqual(expectedCodes)
      expect(report.items.map((item) => item.severity)).toEqual([
        "warning",
        "warning",
        "warning",
        "warning",
        "warning",
      ])
      expect(report.items.map((item) => item.count)).toEqual([1, 1, 2, 2, 1])
      expect(report.items.map((item) => item.affectedTargets)).toEqual([
        ["Main"],
        ["BottomTbl"],
        ['TopTbl["bad_total", "y1"]', 'TopTbl["bad_total", "y2"]'],
        ['TopTbl["avg_ratio", "y1"]', 'TopTbl["avg_ratio", "y2"]'],
        ["TopTbl"],
      ])

      const summary = compiled.summary()
      expect(summary.errorCount).toBe(0)
      expect(summary.warningCount).toBe(7)
      expect(summary.diagnosticsByCode).toEqual({
        AUTO_MIXED_COLUMN_ROLES: 1,
        STACKED_COLUMN_MISALIGNMENT: 1,
        SUBTOTAL_DOUBLE_COUNT: 2,
        IFERROR_ZERO_IN_DISTRIBUTION: 2,
        DEAD_VECTOR_EXPR: 1,
      })

      for (const code of expectedCodes) {
        const filtered = compiled.diagnostics({ codes: [code] })
        expect(filtered).toHaveLength(summary.diagnosticsByCode[code] ?? 0)
        expect(
          filtered.every((d) => d.code === code && d.severity === "warning")
        ).toBe(true)
      }

      // Chained RecomputedModel mirrors all 5 warning codes identically
      expect(recomp2.hasErrors()).toBe(false)
      expect(recomp2.check().toJSON()).toEqual(report.toJSON())
      expect(recomp2.diagnostics()).toEqual(compiled.diagnostics())

      const expectedLayoutMd = [
        "# AllFiveModel",
        "Sheets: 1 | Tables: 2 | Cells: 23 (8 inputs, 8 formulas, 7 descriptors, 0 empty) | Errors: 0 | Warnings: 7",
        "",
        "## Diagnostics",
        "",
        "- [warning] `AUTO_MIXED_COLUMN_ROLES` sheet `Main`: Column B mixes descriptor (TopTbl.item) and measure (BottomTbl.y1) roles, inflating width to 41.00 (measure-only 12.00)",
        "- [warning] `STACKED_COLUMN_MISALIGNMENT` `BottomTbl` (sheet `Main`): Shared measure columns misaligned with stacked table 'TopTbl': y1 (B != C), y2 (C != D)",
        "",
        "## Sheet: Main",
        "Layout: auto | Bounds: B2:D17 (16r x 3c, w:65)",
        "Columns: A:2, B:41, C..D:12",
        "",
        "- Band 1 (R2:R11, 10r x cols B..D, w:65):",
        "  - `TopTbl` [B2:D11] 10r x 3c (w:65) | hdr:R4 body:R5:R11 | cols: desc B(1c), measure C..D(2c)",
        "- Band 2 (R14:R17, 4r x cols B..C, w:53, gap:2r, right_empty:D (1c, w:12)):",
        "  - `BottomTbl` [B14:C17] 4r x 2c (w:53) | title->D (+1 empty) hdr:R16 body:R17 | cols: measure B..C(2c)",
        "",
      ].join("\n")
      expect(compiled.toMarkdown("layout")).toBe(expectedLayoutMd)
    } finally {
      recomp2.dispose()
      recomp1.dispose()
      compiled.dispose()
    }
  })

  it("emits BASIS_POINTS_ROUNDED_ZERO warnings across CompiledModel and RecomputedModel", () => {
    const model = new Model({ name: "BpsWarningModel" })
    const assump = model.addSheet("Assumptions")
    const rates = assump.addTable("Rates", "Rate Inputs")
    rates.addColumn("item", { role: "descriptor", header: "Input" })
    rates.addColumn("v", { header: "Value" })
    rates.addRow("r_hi", { cells: { item: "High rate", v: 0.055 } })
    rates.addRow("r_lo", { cells: { item: "Low rate", v: 0.0495 } })
    rates.addRow("p1", { cells: { item: "Point one", v: 0.1 } })
    rates.addRow("p2", { cells: { item: "Point two", v: 0.2 } })
    rates.addRow("p3", { cells: { item: "Point three", v: 0.3 } })
    rates.addRow("bps_scale", { cells: { item: "Bps scale", v: 10000 } })

    const sheet = model.addSheet("Curve")
    const tbl = sheet.addTable("Spreads", "Credit Spreads")
    tbl.addColumn("item", { role: "descriptor", header: "Metric" })
    tbl.addColumn("val", { header: "Spread", format: "basis_points" })
    tbl.addRow("ok_bps", { cells: { item: "Scaled", val: 55 } })
    tbl.addRow("decimal_input", {
      cells: { item: "Unscaled decimal", val: 0.005506 },
    })
    tbl.addRow("decimal_formula", {
      cells: {
        item: "Unscaled diff",
        val: { expr: 'Rates["r_hi", "v"] - Rates["r_lo", "v"]' },
      },
    })
    tbl.addRow("dec1_clean", {
      decimals: 1,
      cells: { item: "Quarter bp", val: 0.25 },
    })
    tbl.addRow("dec1_warn", {
      decimals: 1,
      cells: { item: "Sub-tenth bp", val: 0.005506 },
    })
    tbl.addRow("fp_noise", {
      cells: {
        item: "Float dust",
        val: {
          expr: '(Rates["p1", "v"] + Rates["p2", "v"] - Rates["p3", "v"]) * Rates["bps_scale", "v"]',
        },
      },
    })
    tbl.addRow("exact_zero", { cells: { item: "Zero", val: 0 } })

    const compiled = model.compile()
    const recomp = compiled.recompute({
      'Spreads["decimal_input", "val"]': 55.06,
      'Spreads["decimal_formula", "val"]': 55,
      'Spreads["dec1_warn", "val"]': 55.1,
      'Spreads["ok_bps", "val"]': 0.018,
    })
    const recompClean = recomp.recompute({
      'Spreads["ok_bps", "val"]': 180,
    })
    try {
      expect(compiled.hasErrors()).toBe(false)
      expect(compiled.emitWorkbook({ strict: true })[0]).toBe(0x50)

      const report = compiled.check()
      expect(report.status).toBe("warnings")
      expect(report.errorCount).toBe(0)
      expect(report.warningCount).toBe(3)
      expect(report.items).toHaveLength(1)
      expect(report.items[0]?.code).toBe("BASIS_POINTS_ROUNDED_ZERO")
      expect(report.items[0]?.severity).toBe("warning")
      expect(report.items[0]?.count).toBe(3)
      expect(report.items[0]?.affectedTargets).toEqual([
        'Spreads["decimal_input", "val"]',
        'Spreads["decimal_formula", "val"]',
        'Spreads["dec1_warn", "val"]',
      ])
      expect(report.toMarkdown()).toContain(
        'model.diagnostics({ codes: ["BASIS_POINTS_ROUNDED_ZERO"] })'
      )

      const summary = compiled.summary()
      expect(summary.warningCount).toBe(3)
      expect(summary.diagnosticsByCode).toEqual({
        BASIS_POINTS_ROUNDED_ZERO: 3,
      })

      const diags = compiled.diagnostics({
        codes: ["BASIS_POINTS_ROUNDED_ZERO"],
      })
      expect(diags).toHaveLength(3)
      expect(diags[0]?.message).toContain('rounds to "0 bps"')
      expect(diags[0]?.message).toContain("increase decimals")
      expect(diags[2]?.message).toContain('rounds to "0.0 bps"')

      expect(recomp.hasErrors()).toBe(false)
      const recompReport = recomp.check()
      expect(recompReport.status).toBe("warnings")
      expect(recompReport.warningCount).toBe(1)
      expect(recompReport.items[0]?.code).toBe("BASIS_POINTS_ROUNDED_ZERO")
      expect(recompReport.items[0]?.affectedTargets).toEqual([
        'Spreads["ok_bps", "val"]',
      ])

      const cleanReport = recompClean.check()
      expect(cleanReport.status).toBe("clean")
      expect(cleanReport.warningCount).toBe(0)
      expect(compiled.check().warningCount).toBe(3)
    } finally {
      recompClean.dispose()
      recomp.dispose()
      compiled.dispose()
    }
  })

  it("emits FORMULA_HARDCODED_LITERAL warnings with cross-stack parity and recompute symmetry", () => {
    const code: DiagnosticCode = "FORMULA_HARDCODED_LITERAL"

    const cleanModel = new Model({ name: "CleanHardcodedTS" })
    const cleanSheet = cleanModel.addSheet("Main")
    const inp = cleanSheet.addTable("Inputs", "Inputs")
    inp.addColumn("v", { header: "V" })
    inp.addColumn("c2", { header: "C2" })
    inp.addColumn("c3", { header: "C3" })
    inp.addRow("x", { cells: { v: 100, c2: 10, c3: 100 } })
    inp.addRow("y", { cells: { v: 50, c2: 20, c3: 200 } })
    inp.addRow("z", { cells: { v: 1.96, c2: 30, c3: 300 } })
    inp.addRow("g", { cells: { v: 0.05, c2: 0, c3: 0 } })
    inp.addRow("n", { cells: { v: 10, c2: 0, c3: 0 } })
    inp.addRow("pv", { cells: { v: -1000, c2: 0, c3: 0 } })
    inp.addRow("pmt", { cells: { v: 120, c2: 0, c3: 0 } })
    inp.addRow("k", { cells: { v: 20, c2: 0, c3: 0 } })
    inp.addRow("cond", { cells: { v: true, c2: 0, c3: 0 } })
    inp.addRow("d1", {
      cells: { v: new Cell({ expr: "DATE(2024, 1, 1)" }), c2: 0, c3: 0 },
    })
    inp.addRow("d2", {
      cells: { v: new Cell({ expr: "DATE(2025, 12, 31)" }), c2: 0, c3: 0 },
    })

    const ok = cleanSheet.addTable("CleanFormulas", "Clean Formulas")
    ok.addColumn("v", { header: "V" })
    ok.addRow("one_plus_g", {
      cells: { v: new Cell({ expr: '1 + Inputs["g", "v"]' }) },
    })
    ok.addRow("midpoint", {
      cells: {
        v: new Cell({ expr: '(Inputs["x", "v"] + Inputs["y", "v"]) / 2' }),
      },
    })
    ok.addRow("sqrt_pow", {
      cells: { v: new Cell({ expr: 'Inputs["x", "v"] ^ (1 / 2)' }) },
    })
    ok.addRow("inv_sq", {
      cells: { v: new Cell({ expr: 'Inputs["y", "v"] ^ -2' }) },
    })
    ok.addRow("double_neg_one", { cells: { v: new Cell({ expr: "--1" }) } })
    ok.addRow("neg_zero", {
      cells: { v: new Cell({ expr: 'Inputs["x", "v"] + -0.0' }) },
    })
    ok.addRow("round_pos", {
      cells: { v: new Cell({ expr: 'ROUND(Inputs["x", "v"], 3)' }) },
    })
    ok.addRow("round_neg", {
      cells: { v: new Cell({ expr: 'ROUND(Inputs["x", "v"], -3)' }) },
    })
    ok.addRow("pmt_omit", {
      cells: {
        v: new Cell({
          expr: 'PMT(Inputs["g", "v"], Inputs["n", "v"], Inputs["pv", "v"], _, 1)',
        }),
      },
    })
    ok.addRow("rate_omit_guess", {
      cells: {
        v: new Cell({
          expr: 'RATE(Inputs["n", "v"], Inputs["pmt", "v"], Inputs["pv", "v"], _, _, 0.05)',
        }),
      },
    })
    ok.addRow("yearfrac_basis3", {
      cells: {
        v: new Cell({
          expr: 'YEARFRAC(Inputs["d1", "v"], Inputs["d2", "v"], 3)',
        }),
      },
    })
    ok.addRow("xlookup_omit", {
      cells: {
        v: new Cell({
          expr: 'XLOOKUP(Inputs["k", "v"], Inputs["x".."z", "c2"], Inputs["x".."z", "c3"], _, -1)',
        }),
      },
    })
    ok.addRow("index_3", {
      cells: { v: new Cell({ expr: 'INDEX(Inputs["x".."z", "c3"], 3)' }) },
    })
    ok.addRow("pct_75", {
      cells: {
        v: new Cell({ expr: 'PERCENTILE.INC(Inputs["x".."z", "c3"], 0.75)' }),
      },
    })
    ok.addRow("eomonth_0", {
      cells: { v: new Cell({ expr: 'EOMONTH(Inputs["d1", "v"], 0)' }) },
    })
    ok.addRow("edate_1", {
      cells: { v: new Cell({ expr: 'EDATE(Inputs["d1", "v"], 1)' }) },
    })
    ok.addRow("str_lit", {
      cells: {
        v: new Cell({ expr: 'IF(Inputs["cond", "v"], "NM", "N/A")' }),
      },
    })
    ok.addRow("bool_lit", {
      cells: { v: new Cell({ expr: 'NORM.S.DIST(Inputs["z", "v"], TRUE)' }) },
    })

    const warnModel = new Model({ name: "FlaggedHardcodedTS" })
    const warnSheet = warnModel.addSheet("Main")

    const t1 = warnSheet.addTable("T1", "Constants & Assumptions")
    t1.addColumn("v", { header: "V" })
    t1.addRow("x", { cells: { v: 100 } })
    t1.addRow("y", { cells: { v: 50 } })
    t1.addRow("rev", { cells: { v: 600000 } })
    t1.addRow("d", { cells: { v: new Cell({ expr: "DATE(2025, 1, 15)" }) } })
    t1.addRow("unit_conv", {
      cells: { v: new Cell({ expr: 'T1["x", @col] * 2.47105' }) },
    })
    t1.addRow("unary_neg", {
      cells: { v: new Cell({ expr: 'T1["x", @col] * -0.21' }) },
    })
    t1.addRow("dedup_tax", {
      cells: {
        v: new Cell({ expr: 'T1["x", @col] * 0.21 + T1["y", @col] * 0.21' }),
      },
    })
    t1.addRow("half_assump", {
      cells: { v: new Cell({ expr: 'T1["x", @col] * 0.5' }) },
    })

    const t2 = warnSheet.addTable("T2", "Nested & Non-Exempt Slots")
    t2.addColumn("v", { header: "V" })
    t2.addRow("date_nested", {
      cells: {
        v: new Cell({ expr: 'DATE(YEAR(T1["d", @col]) + 5, 12, 31)' }),
      },
    })
    t2.addRow("index_nested", {
      cells: {
        v: new Cell({
          expr: 'INDEX(T1["x".."rev", @col], IF(T1["rev", @col] > 500000, 1, 2))',
        }),
      },
    })
    t2.addRow("round_nested", {
      cells: { v: new Cell({ expr: 'ROUND(T1["x", @col] * 1.05, 3)' }) },
    })
    t2.addRow("edate_12", {
      cells: { v: new Cell({ expr: 'EDATE(T1["d", @col], 12)' }) },
    })
    t2.addRow("norm_inv", {
      cells: { v: new Cell({ expr: "NORM.S.INV(0.95)" }) },
    })

    const cleanCompiled = cleanModel.compile()
    const compiled = warnModel.compile()
    const recomp = compiled.recompute({ 'T1["x", "v"]': 250 })
    try {
      expect(cleanCompiled.check().status).toBe("clean")
      expect(cleanCompiled.diagnostics({ codes: [code] })).toEqual([])

      expect(compiled.hasErrors()).toBe(false)
      expect(compiled.emitWorkbook({ strict: true })[0]).toBe(0x50)

      const diags = compiled.diagnostics({ codes: [code] })
      expect(diags.map((d) => [d.table, d.coordinate?.row ?? null])).toEqual([
        ["T1", "unit_conv"],
        ["T1", "unary_neg"],
        ["T1", "dedup_tax"],
        ["T1", "half_assump"],
        ["T2", "date_nested"],
        ["T2", "index_nested"],
        ["T2", "round_nested"],
        ["T2", "edate_12"],
        ["T2", "norm_inv"],
      ])
      expect(diags[0]?.message).toContain("2.47105")
      expect(diags[1]?.message).toContain(": -0.21;")
      expect(diags[2]?.message).toContain(": 0.21;")
      expect(diags[3]?.message).toContain(": 0.5;")
      expect(diags[4]?.message).toContain(": 5;")
      expect(diags[5]?.message).toContain(": 500000;")
      expect(diags[6]?.message).toContain(": 1.05;")
      expect(diags[7]?.message).toContain(": 12;")
      expect(diags[8]?.message).toContain(": 0.95;")

      const report = compiled.check()
      expect(report.status).toBe("warnings")
      expect(report.errorCount).toBe(0)
      expect(report.warningCount).toBe(9)
      expect(report.items).toHaveLength(1)
      const item = report.items[0]
      expect(item?.code).toBe(code)
      expect(item?.severity).toBe("warning")
      expect(item?.count).toBe(9)
      expect(item?.rootCount).toBeNull()
      expect(item?.truncatedCount).toBe(4)
      expect(item?.affectedTargets).toEqual([
        'T1["unit_conv", "v"]',
        'T1["unary_neg", "v"]',
        'T1["dedup_tax", "v"]',
        'T2["date_nested", "v"]',
        'T2["index_nested", "v"]',
      ])
      expect(item?.nextAction).toEqual({
        kind: "diagnostics",
        codes: [code],
        severity: null,
        rootsOnly: false,
        sheets: [],
        tables: [],
      })
      expect(report.toMarkdown()).toContain(
        'model.diagnostics({ codes: ["FORMULA_HARDCODED_LITERAL"] })'
      )
      expect(report.toMarkdown()).toContain("(+4 more)")

      const summary = compiled.summary()
      expect(summary.warningCount).toBe(9)
      expect(summary.diagnosticsByCode).toEqual({
        FORMULA_HARDCODED_LITERAL: 9,
      })

      const layoutMd = compiled.toMarkdown("layout")
      expect(layoutMd).toContain("| Errors: 0 | Warnings: 9\n")
      expect(layoutMd).not.toContain("FORMULA_HARDCODED_LITERAL")

      expect(recomp.hasErrors()).toBe(false)
      expect(recomp.check().toJSON()).toEqual(report.toJSON())
      expect(recomp.diagnostics({ codes: [code] })).toEqual(diags)
    } finally {
      recomp.dispose()
      compiled.dispose()
      cleanCompiled.dispose()
    }
  })

  it("enforces strict JSON serialization in CheckReport.toMarkdown() on non-finite and undefined fields", () => {
    const baseItem = {
      code: "RUNTIME_ERROR" as const,
      severity: "error" as const,
      count: 2,
      rootCount: 1 as number | null,
      affectedTargets: ['T["r1", "c1"]'],
      truncatedCount: 0,
      nextAction: {
        kind: "diagnostics" as const,
        codes: ["RUNTIME_ERROR" as const],
        severity: "error" as const,
        rootsOnly: true,
        sheets: [],
        tables: [],
      },
    }

    const validReport = new CheckReport({
      status: "errors",
      errorCount: 2,
      rootErrorCount: 1,
      warningCount: 0,
      items: [{ ...baseItem, rootCount: null }],
    })
    expect(validReport.toMarkdown()).toContain("RUNTIME_ERROR")

    const invalidReports: readonly [string, CheckReport, string][] = [
      [
        "errorCount Infinity",
        new CheckReport({
          status: "errors",
          errorCount: Number.POSITIVE_INFINITY,
          rootErrorCount: 1,
          warningCount: 0,
          items: [baseItem],
        }),
        "finite",
      ],
      [
        "rootErrorCount NaN",
        new CheckReport({
          status: "errors",
          errorCount: 2,
          rootErrorCount: Number.NaN,
          warningCount: 0,
          items: [baseItem],
        }),
        "finite",
      ],
      [
        "warningCount -Infinity",
        new CheckReport({
          status: "errors",
          errorCount: 2,
          rootErrorCount: 1,
          warningCount: Number.NEGATIVE_INFINITY,
          items: [baseItem],
        }),
        "finite",
      ],
      [
        "errorCount undefined",
        new CheckReport({
          status: "errors",
          errorCount: undefined as unknown as number,
          rootErrorCount: 1,
          warningCount: 0,
          items: [baseItem],
        }),
        "undefined",
      ],
      [
        "item rootCount NaN",
        new CheckReport({
          status: "errors",
          errorCount: 2,
          rootErrorCount: 1,
          warningCount: 0,
          items: [{ ...baseItem, rootCount: Number.NaN }],
        }),
        "finite",
      ],
      [
        "item rootCount undefined",
        new CheckReport({
          status: "errors",
          errorCount: 2,
          rootErrorCount: 1,
          warningCount: 0,
          items: [{ ...baseItem, rootCount: undefined as unknown as null }],
        }),
        "undefined",
      ],
      [
        "item count Infinity",
        new CheckReport({
          status: "errors",
          errorCount: 2,
          rootErrorCount: 1,
          warningCount: 0,
          items: [{ ...baseItem, count: Number.POSITIVE_INFINITY }],
        }),
        "finite",
      ],
      [
        "item truncatedCount NaN",
        new CheckReport({
          status: "errors",
          errorCount: 2,
          rootErrorCount: 1,
          warningCount: 0,
          items: [{ ...baseItem, truncatedCount: Number.NaN }],
        }),
        "finite",
      ],
    ]

    for (const [label, report, expectedSubstr] of invalidReports) {
      try {
        report.toMarkdown()
        expect.unreachable(`Expected SpecificationError for ${label}`)
      } catch (err: unknown) {
        expect(err, label).toBeInstanceOf(SpecificationError)
        if (err instanceof SpecificationError) {
          expect(err.message.toLowerCase(), label).toContain(expectedSubstr)
        }
      }
    }
  })

  it("fences backticks and normalizes newlines in CheckReport.toMarkdown and CompiledModel.toMarkdown", () => {
    const model = new Model({ name: "BacktickAndNewline" })
    const s1 = model.addSheet("P&L `24")
    const t1 = s1.addTable("T1", "Backtick Table", {
      subtitle:
        "Intentionally very long subtitle to trigger SUBTITLE_OVERFLOW on a backtick sheet",
    })
    t1.addColumn("item", { role: "descriptor", header: "Item" })
    t1.addColumn("c\r\n1", { role: "measure", header: "C1" })
    t1.addColumn(" c2 ", { role: "measure", header: "C2" })
    t1.addRow("rev\n1", {
      cells: {
        item: "Err",
        "c\r\n1": new Cell({ expr: 'IF("`" = "`", 1 / 0, 0)' }),
        " c2 ": 1,
      },
    })
    t1.addRow("a``b", {
      style: "total",
      cells: { item: "Double", "c\r\n1": 2, " c2 ": 3 },
    })

    const s2 = model.addSheet("`24")
    const t2 = s2.addTable("T2", "Edge Sheet", {
      subtitle:
        "Another intentionally very long subtitle to trigger SUBTITLE_OVERFLOW on edge backtick sheet",
    })
    t2.addColumn("v", { header: "V" })
    t2.addRow(" rev ", { cells: { v: 1 } })

    const compiled = model.compile()
    try {
      const report = compiled.check()
      const rtItem = report.items.find((item) => item.code === "RUNTIME_ERROR")
      expect(rtItem?.affectedTargets).toEqual(['T1["rev\n1", "c\r\n1"]'])

      const reportLines = report.toMarkdown().trimEnd().split("\n")
      expect(reportLines).toHaveLength(4)
      expect(reportLines[2]).toContain('`T1["rev 1", "c 1"]`')
      expect(reportLines[3]).toContain(
        'next: ``model.toMarkdown("layout", { sheets: ["P&L `24", "`24"] })``'
      )

      const valuesMd = compiled.toMarkdown("values")
      expect(valuesMd).toContain(
        '- `T1["rev 1", "c 1"]` (``\'P&L `24\'!C6``): `#DIV/0!` (``=IF("`"="`",1/0,0)``)'
      )

      const indexMd = compiled.toMarkdown("index")
      expect(indexMd).toContain("`c 1` (C1), `  c2  ` (C2)")
      expect(indexMd).toContain("- **```a``b```**: Double (total)")
      expect(indexMd).toContain("- `  rev  `")

      const layoutMd = compiled.toMarkdown("layout")
      expect(layoutMd).toContain(
        "- [warning] `SUBTITLE_OVERFLOW` `T1` (sheet ``P&L `24``):"
      )
      expect(layoutMd).toContain(
        "- [warning] `SUBTITLE_OVERFLOW` `T2` (sheet `` `24 ``):"
      )
    } finally {
      compiled.dispose()
    }

    const synthetic = new CheckReport({
      status: "warnings",
      errorCount: 0,
      rootErrorCount: 0,
      warningCount: 3,
      items: [
        {
          code: "PRINT_LOW_SCALE",
          severity: "warning",
          count: 3,
          rootCount: null,
          affectedTargets: ["Line1\r\nLine2", "`tick`", " rev "],
          truncatedCount: 0,
          nextAction: { kind: "layout", sheets: ["P&L `24"] },
        },
      ],
    })
    expect(synthetic.items[0]?.affectedTargets[0]).toBe("Line1\r\nLine2")
    expect(synthetic.toMarkdown().trimEnd().split("\n")[2]).toBe(
      "- [warning] `PRINT_LOW_SCALE` x3: `Line1 Line2`, `` `tick` ``, `  rev  ` | " +
        'next: ``model.toMarkdown("layout", { sheets: ["P&L `24"] })``'
    )
  })
})
