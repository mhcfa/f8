import { describe, expect, it } from "vitest"

import { Cell, cf, F8Error, Model, SpecificationError } from "../src/index.js"

function nestedIf(depth: number): string {
  let expr = "1"
  for (let i = 0; i < depth; i++) {
    expr = `IF(TRUE, ${expr}, 0)`
  }
  return expr
}

function padXlookupFormula(targetCleanLen: number): string {
  const base = 'XLOOKUP(1, T["k1".."k2", "c1"], T["k1".."k2", "c1"])'
  const probe = new Model({ name: "Probe" })
  probe
    .addSheet("Sheet1")
    .addTable("T", "Title")
    .addColumn("c1", { header: "C1" })
    .addRow("k1", { cells: { c1: 1 } })
    .addRow("k2", { cells: { c1: 2 } })
    .addRow("out", { cells: { c1: new Cell({ expr: base }) } })
  using compiledProbe = probe.compile()
  const lowered = compiledProbe.inspectCell("T", "out", "c1").excelFormula
  expect(lowered).not.toBeNull()
  let rem = targetCleanLen - (lowered ?? "").length

  const parts: string[] = [base]
  const chunkArgs = 250
  const chunkCost = 5 + chunkArgs * 10 + (chunkArgs - 1) + 1
  const chunkExpr = `SUM(${Array.from({ length: chunkArgs }, () => "1234567890").join(", ")})`
  while (rem >= chunkCost + 2) {
    parts.push(chunkExpr)
    rem -= chunkCost
  }
  if (rem >= 20) {
    const count = Math.min(Math.floor((rem - 6) / 11), 250)
    if (count >= 1) {
      const cost = 5 + count * 10 + (count - 1) + 1
      if (rem >= cost + 2 || rem === cost) {
        parts.push(
          `SUM(${Array.from({ length: count }, () => "1234567890").join(", ")})`
        )
        rem -= cost
      }
    }
  }
  while (rem > 0) {
    if (rem === 3) {
      parts.push("10")
      rem -= 3
    } else if (rem === 1) {
      const last = parts.pop() ?? "1"
      parts.push(`${last}0`)
      rem -= 1
    } else {
      parts.push("1")
      rem -= 2
    }
  }
  return parts.join(" + ")
}

function captureError(fn: () => void): unknown {
  try {
    fn()
  } catch (err: unknown) {
    return err
  }
  throw new Error("Expected function to throw, but it succeeded")
}

describe("Tier-1 Hard Compiler Safety (TypeScript/WASM parity, Scenario 8)", () => {
  it("Pass 1 rejects degenerate tables with SpecificationError", () => {
    const mCols = new Model({ name: "DegenerateCols" })
    mCols
      .addSheet("Main")
      .addTable("T", "Gutter Only Cols")
      .addColumnGutter()
      .addRow("r1")
    const errCols = captureError(() => {
      using _compiled = mCols.compile()
    })
    expect(errCols).toBeInstanceOf(SpecificationError)
    if (errCols instanceof SpecificationError) {
      expect(errCols.table).toBe("T")
      expect(errCols.message).toContain("no data columns")
    }

    const mRows = new Model({ name: "DegenerateRows" })
    mRows
      .addSheet("Main")
      .addTable("T", "No Data Rows")
      .addColumn("c1", { header: "C1" })
      .addSectionHeader("Section")
      .addRowGutter()
    const errRows = captureError(() => {
      using _compiled = mRows.compile()
    })
    expect(errRows).toBeInstanceOf(SpecificationError)
    if (errRows instanceof SpecificationError) {
      expect(errRows.table).toBe("T")
      expect(errRows.message).toContain("no data rows")
    }
  })

  it("Pass 1 and recompute reject oversized notes (32,714 UTF-16) and strings (32,768 UTF-16) with SpecificationError", () => {
    const mNote = new Model({ name: "LongNote" })
    mNote
      .addSheet("Main")
      .addTable("T", "Long Note")
      .addColumn("c1", { header: "C1" })
      .addRow("r1", {
        cells: {
          c1: new Cell({ value: 1, note: "\u{1F600}".repeat(16_357) }),
        },
      })
    const errNote = captureError(() => {
      using _compiled = mNote.compile()
    })
    expect(errNote).toBeInstanceOf(SpecificationError)
    if (errNote instanceof SpecificationError) {
      expect(errNote.table).toBe("T")
      expect(errNote.message).toContain("32714")
      expect(errNote.message).toContain("32713")
    }

    const mStr = new Model({ name: "LongString" })
    mStr
      .addSheet("Main")
      .addTable("T", "Long String")
      .addColumn("c1", { header: "C1" })
      .addRow("r1", { cells: { c1: "a".repeat(32_768) } })
    const errStr = captureError(() => {
      using _compiled = mStr.compile()
    })
    expect(errStr).toBeInstanceOf(SpecificationError)
    if (errStr instanceof SpecificationError) {
      expect(errStr.table).toBe("T")
      expect(errStr.message).toContain("32768")
    }

    const mOk = new Model({ name: "RecomputeLongString" })
    mOk
      .addSheet("Main")
      .addTable("T", "OK")
      .addColumn("c1", { header: "C1" })
      .addRow("r1", { cells: { c1: "ok" } })
    using compiled = mOk.compile()
    const errRecomp = captureError(() => {
      using _recomputed = compiled.recompute({
        'T["r1", "c1"]': "\u{1F600}".repeat(16_384),
      })
    })
    expect(errRecomp).toBeInstanceOf(SpecificationError)
    if (errRecomp instanceof SpecificationError) {
      expect(errRecomp.table).toBe("T")
      expect(errRecomp.message).toContain("32768")
    }
  })

  it("Pass 1 rejects shadowed CellCompare conditional formats with SpecificationError", () => {
    const m = new Model({ name: "ShadowedCF" })
    m.addSheet("Main")
      .addTable("T", "CF")
      .addColumn("c1", { header: "C1" })
      .addRow("r1", { cells: { c1: 15 } })
      .addConditionalFormat({
        rows: "r1",
        rule: cf.cellIs("greater_than", 0, { tone: "positive" }),
      })
      .addConditionalFormat({
        rows: "r1",
        rule: cf.cellIs("greater_than", 10, { tone: "warning" }),
      })
    const err = captureError(() => {
      using _compiled = m.compile()
    })
    expect(err).toBeInstanceOf(SpecificationError)
    if (err instanceof SpecificationError) {
      expect(err.table).toBe("T")
      expect(err.message).toContain("completely shadowed")
      expect(err.message).toContain("#0")
    }
  })

  it("Pass 4a rejects duplicate aggregation references with F8Error", () => {
    const m = new Model({ name: "DupAgg" })
    m.addSheet("Main")
      .addTable("T", "Agg")
      .addColumn("c1", { header: "C1" })
      .addRow("r1", { cells: { c1: 10 } })
      .addRow("r2", { cells: { c1: 20 } })
      .addRow("r3", { cells: { c1: 30 } })
      .addRow("out", {
        cells: {
          c1: new Cell({
            expr: 'SUM(T["r1".."r2", @col], T["r2".."r3", @col])',
          }),
        },
      })
    const err = captureError(() => {
      using _compiled = m.compile()
    })
    expect(err).toBeInstanceOf(F8Error)
    expect(err).not.toBeInstanceOf(SpecificationError)
    if (err instanceof F8Error) {
      expect(err.message).toContain("duplicate cell reference")
    }
  })

  it("Pass 4a rejects AST Excel limits (nesting 65, string literal 256 UTF-16, args 256) with F8Error", () => {
    const mNest = new Model({ name: "DeepNest" })
    mNest
      .addSheet("Main")
      .addTable("T", "Nest")
      .addColumn("c1", { header: "C1" })
      .addRow("r1", { cells: { c1: new Cell({ expr: nestedIf(65) }) } })
    const errNest = captureError(() => {
      using _compiled = mNest.compile()
    })
    expect(errNest).toBeInstanceOf(F8Error)
    expect(errNest).not.toBeInstanceOf(SpecificationError)
    if (errNest instanceof F8Error) {
      expect(errNest.message).toContain("nesting depth (65)")
    }

    const mLit = new Model({ name: "LongFormulaLit" })
    mLit
      .addSheet("Main")
      .addTable("T", "Lit")
      .addColumn("c1", { header: "C1" })
      .addRow("r1", {
        cells: {
          c1: new Cell({ expr: `"${"\u{1F600}".repeat(128)}"` }),
        },
      })
    const errLit = captureError(() => {
      using _compiled = mLit.compile()
    })
    expect(errLit).toBeInstanceOf(F8Error)
    expect(errLit).not.toBeInstanceOf(SpecificationError)
    if (errLit instanceof F8Error) {
      expect(errLit.message).toContain("256 UTF-16")
    }

    const mArgs = new Model({ name: "TooManyArgs" })
    mArgs
      .addSheet("Main")
      .addTable("T", "Args")
      .addColumn("c1", { header: "C1" })
      .addRow("r1", {
        cells: {
          c1: new Cell({
            expr: `SUM(${Array.from({ length: 256 }, () => "1").join(", ")})`,
          }),
        },
      })
    const errArgs = captureError(() => {
      using _compiled = mArgs.compile()
    })
    expect(errArgs).toBeInstanceOf(F8Error)
    expect(errArgs).not.toBeInstanceOf(SpecificationError)
    if (errArgs instanceof F8Error) {
      expect(errArgs.message).toContain("expected at most 255, found 256")
    }
  })

  it("Pass 6a enforces 8,192 UTF-16 lowered formula limit including _xlfn. overhead with F8Error", () => {
    const mOk = new Model({ name: "ExactFormulaLen" })
    mOk
      .addSheet("Sheet1")
      .addTable("T", "Title")
      .addColumn("c1", { header: "C1" })
      .addRow("k1", { cells: { c1: 1 } })
      .addRow("k2", { cells: { c1: 2 } })
      .addRow("out", {
        cells: { c1: new Cell({ expr: padXlookupFormula(8_186) }) },
      })
    using compiled = mOk.compile()
    expect(compiled.emitWorkbook().byteLength).toBeGreaterThan(0)

    const mOver = new Model({ name: "OverFormulaLen" })
    mOver
      .addSheet("Sheet1")
      .addTable("T", "Title")
      .addColumn("c1", { header: "C1" })
      .addRow("k1", { cells: { c1: 1 } })
      .addRow("k2", { cells: { c1: 2 } })
      .addRow("out", {
        cells: { c1: new Cell({ expr: padXlookupFormula(8_190) }) },
      })
    const errOver = captureError(() => {
      using _compiled = mOver.compile()
    })
    expect(errOver).toBeInstanceOf(F8Error)
    expect(errOver).not.toBeInstanceOf(SpecificationError)
    if (errOver instanceof F8Error) {
      expect(errOver.message).toContain("8196 UTF-16")
      expect(errOver.message).toContain("8192")
    }
  })
})
