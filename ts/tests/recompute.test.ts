import { describe, expect, it } from "vitest"
import {
  Cell,
  F8Error,
  InspectionError,
  Model,
  RecomputedModel,
  SpecificationError,
} from "../src/index.js"
import type { CellOverrides, CompiledModel, ModelView } from "../src/index.js"

function buildMultiTableModel(price = 50.0, taxRate = 0.25): CompiledModel {
  const m = new Model({ name: "RecomputeParity" })
  const s1 = m.addSheet("Inputs")
  const drivers = s1.addTable("Drivers", "Key Drivers")
  drivers.addColumn("item", { role: "descriptor", header: "Item" })
  drivers.addColumn("val", { header: "Value" })
  drivers.addRow("price", {
    format: "currency",
    decimals: 1,
    cells: { item: "Price", val: price },
  })
  drivers.addRow("volume", {
    format: "number",
    decimals: 0,
    cells: { item: "Volume", val: 100.0 },
  })
  drivers.addRow("tax_rate", {
    format: "percentage",
    decimals: 1,
    cells: { item: "Tax Rate", val: taxRate },
  })

  const s2 = m.addSheet("Summary")
  const inc = s2.addTable("Income", "Income Statement")
  inc.addColumn("y1", { header: "Y1" })
  inc.addColumn("y2", { header: "Y2" })
  inc.addRow("revenue", {
    format: "currency",
    decimals: 1,
    cells: {
      y1: new Cell({
        expr: 'Drivers["price", "val"] * Drivers["volume", "val"]',
      }),
      y2: new Cell({ expr: 'Income["revenue", col.prev(1)] * 1.1' }),
    },
  })
  inc.addRow("tax", {
    format: "currency",
    decimals: 1,
    expr: 'Income["revenue", @col] * Drivers["tax_rate", "val"]',
  })
  inc.addRow("net_income", {
    format: "currency",
    decimals: 1,
    expr: 'Income["revenue", @col] - Income["tax", @col]',
  })
  return m.compile()
}

function expectBaseF8Error(fn: () => unknown, pattern: RegExp): void {
  let caught: unknown
  try {
    fn()
  } catch (err: unknown) {
    caught = err
  }
  expect(caught).toBeInstanceOf(F8Error)
  if (caught instanceof F8Error) {
    expect(caught.constructor).toBe(F8Error)
    expect(caught.message).toMatch(pattern)
  }
}

describe("Value-Only In-Memory Recompute (WASM + TypeScript SDK)", () => {
  it("Scenario 1: literal driver override matches fresh compile and preserves base immutability", () => {
    const compiled = buildMultiTableModel(50.0, 0.25)
    const fresh = buildMultiTableModel(75.0, 0.2)

    // Also verify null-prototype plain objects are accepted
    const overrides = Object.create(null) as Record<string, number>
    overrides['Drivers["price", "val"]'] = 75.0
    overrides["Drivers[tax_rate, val]"] = 0.2

    const recomputed = compiled.recompute(overrides)
    expect(recomputed).toBeInstanceOf(RecomputedModel)

    const coords: readonly [string, string, string][] = [
      ["Drivers", "price", "val"],
      ["Drivers", "volume", "val"],
      ["Drivers", "tax_rate", "val"],
      ["Income", "revenue", "y1"],
      ["Income", "revenue", "y2"],
      ["Income", "tax", "y1"],
      ["Income", "net_income", "y1"],
      ["Income", "net_income", "y2"],
    ]
    for (const [t, r, c] of coords) {
      expect(recomputed.value(t, r, c)).toBe(fresh.value(t, r, c))
      expect(recomputed.num(t, r, c)).toBe(fresh.num(t, r, c))
      expect(recomputed.formatted(t, r, c)).toBe(fresh.formatted(t, r, c))
    }

    // Original CompiledModel remains unchanged
    expect(compiled.num("Drivers", "price", "val")).toBe(50.0)
    expect(compiled.num("Income", "revenue", "y1")).toBe(5000.0)
    expect(compiled.num("Income", "net_income", "y1")).toBe(3750.0)

    recomputed.dispose()
    fresh.dispose()
    compiled.dispose()
  })

  it("Scenario 2: formula-cell pinning overrides formula node and updates dependents", () => {
    const m = new Model({ name: "Chain" })
    const t = m.addSheet("S1").addTable("T", "Chain")
    t.addColumn("c1", { header: "C1" })
    t.addRow("a", { cells: { c1: 10.0 } })
    t.addRow("b", { expr: 'T["a", @col] * 2' })
    t.addRow("c", { expr: 'T["b", @col] + 5' })
    const compiled = m.compile()

    const recomputed = compiled.recompute({ 'T["b", "c1"]': 100.0 })
    expect(recomputed.num("T", "a", "c1")).toBe(10.0)
    expect(recomputed.num("T", "b", "c1")).toBe(100.0)
    expect(recomputed.num("T", "c", "c1")).toBe(105.0)
    expect(compiled.num("T", "b", "c1")).toBe(20.0)
    expect(compiled.num("T", "c", "c1")).toBe(25.0)

    recomputed.dispose()
    compiled.dispose()
  })

  it("Scenario 3: chained recompute preserves prior pins and isolates sibling branches", () => {
    const m = new Model({ name: "Diamond" })
    const t = m.addSheet("S1").addTable("D", "Diamond")
    t.addColumn("c1", { header: "C1" })
    t.addRow("a", { cells: { c1: 10.0 } })
    t.addRow("b", { expr: 'D["a", @col] * 2' })
    t.addRow("d", { expr: 'D["a", @col] * 3' })
    t.addRow("c", { expr: 'D["b", @col] + D["d", @col]' })
    const compiled = m.compile()

    const r1 = compiled.recompute({ 'D["b", "c1"]': 50.0 })
    const r2 = r1.recompute({ 'D["a", "c1"]': 100.0 })
    const r3 = r1.recompute({ 'D["b", "c1"]': 60.0 })

    expect(r2.num("D", "a", "c1")).toBe(100.0)
    expect(r2.num("D", "b", "c1")).toBe(50.0)
    expect(r2.num("D", "d", "c1")).toBe(300.0)
    expect(r2.num("D", "c", "c1")).toBe(350.0)

    expect(r3.num("D", "a", "c1")).toBe(10.0)
    expect(r3.num("D", "b", "c1")).toBe(60.0)
    expect(r3.num("D", "d", "c1")).toBe(30.0)
    expect(r3.num("D", "c", "c1")).toBe(90.0)

    // r1 untouched
    expect(r1.num("D", "a", "c1")).toBe(10.0)
    expect(r1.num("D", "b", "c1")).toBe(50.0)
    expect(r1.num("D", "c", "c1")).toBe(80.0)

    r3.dispose()
    r2.dispose()
    r1.dispose()
    compiled.dispose()
  })

  it("Scenario 4: no-op pin persistence, -0.0 normalization, and empty overrides", () => {
    const m = new Model({ name: "NegZero" })
    const t = m.addSheet("S1").addTable("Z", "Zero")
    t.addColumn("c1", { header: "C1" })
    t.addRow("a", { cells: { c1: 0.0 } })
    t.addRow("b", { expr: 'Z["a", @col] * 2' })
    t.addRow("c", { expr: 'Z["b", @col] + 5' })
    const compiled = m.compile()

    const r1 = compiled.recompute({ 'Z["b", "c1"]': -0.0 })
    expect(Object.is(r1.num("Z", "b", "c1"), 0)).toBe(true)

    const r2 = r1.recompute({ 'Z["a", "c1"]': 10.0 })
    expect(Object.is(r2.num("Z", "b", "c1"), 0)).toBe(true)
    expect(r2.num("Z", "c", "c1")).toBe(5.0)

    const r0 = compiled.recompute({})
    expect(r0.num("Z", "a", "c1")).toBe(compiled.num("Z", "a", "c1"))
    expect(r0.num("Z", "b", "c1")).toBe(compiled.num("Z", "b", "c1"))
    expect(r0.num("Z", "c", "c1")).toBe(compiled.num("Z", "c", "c1"))

    r0.dispose()
    r2.dispose()
    r1.dispose()
    compiled.dispose()
  })

  it("Scenario 5: runtime Excel domain errors and canonical errors() audit", () => {
    const m = new Model({ name: "Errors" })
    const s1 = m.addSheet("SheetA")
    const ta = s1.addTable("TA", "Table A")
    ta.addColumn("c1", { header: "C1" })
    ta.addColumn("c2", { header: "C2" })
    ta.addRow("num", { cells: { c1: 10.0, c2: 20.0 } })
    ta.addRow("denom", { cells: { c1: 2.0, c2: 0.0 } })
    ta.addRow("ratio", { expr: 'TA["num", @col] / TA["denom", @col]' })

    const s2 = m.addSheet("SheetB")
    const tb = s2.addTable("TB", "Table B")
    tb.addColumn("c1", { header: "C1" })
    tb.addRow("x", { cells: { c1: 4.0 } })
    tb.addRow("log_x", { expr: 'LN(TB["x", @col])' })

    const compiled = m.compile()
    expect(compiled.errors()).toHaveLength(1)

    const rErr = compiled.recompute({
      'TA["denom", "c1"]': 0.0,
      'TB["x", "c1"]': -1.0,
    })
    expect(rErr.value("TA", "ratio", "c1")).toBe("#DIV/0!")
    expect(rErr.formatted("TA", "ratio", "c1")).toBe("#DIV/0!")
    expect(() => rErr.num("TA", "ratio", "c1")).toThrow(TypeError)

    const errs = rErr.errors()
    expect(
      errs.map((e) => [
        e.coordinate.table,
        e.coordinate.row,
        e.coordinate.col,
        e.error,
      ])
    ).toEqual([
      ["TA", "ratio", "c1", "#DIV/0!"],
      ["TA", "ratio", "c2", "#DIV/0!"],
      ["TB", "log_x", "c1", "#NUM!"],
    ])

    const rClear = compiled.recompute({ 'TA["denom", "c2"]': 4.0 })
    expect(rClear.errors()).toEqual([])
    expect(rClear.num("TA", "ratio", "c2")).toBe(5.0)

    rClear.dispose()
    rErr.dispose()
    compiled.dispose()
  })

  it("Scenario 6: type-changing and null overrides enforce Stage A and Stage B parity", () => {
    const m = new Model({ name: "Types" })
    const t = m.addSheet("S1").addTable("T", "Types")
    t.addColumn("c1", { header: "C1" })
    t.addRow("x", { cells: { c1: 10.0 } })
    t.addRow("y", { cells: { c1: 20.0 } })
    t.addRow("null_cell", { cells: { c1: null } })
    t.addRow("flag", { cells: { c1: false } })
    t.addRow("arith", { expr: 'T["x", @col] + 1' })
    t.addRow("dormant", { expr: 'IF(TRUE, 1, T["x", @col])' })
    t.addRow("opt", { expr: 'SUM(T["x".."y", @col])' })
    t.addRow("lazy", {
      expr: 'IF(T["flag", @col], T["null_cell", @col], 5)',
    })
    const compiled = m.compile()

    expectBaseF8Error(
      () => compiled.recompute({ 'T["x", "c1"]': "bad" }),
      /invalid operand type for '\+': expected number, found text/
    )
    expectBaseF8Error(
      () => compiled.recompute({ 'T["x", "c1"]': null }),
      /operand for '\+' evaluated to an empty cell/
    )
    expectBaseF8Error(
      () => compiled.recompute({ 'T["flag", "c1"]': true }),
      /argument for parameter 'value_if_true' at position 2 of 'IF' evaluated to an empty cell/
    )
    compiled.dispose()

    // AllowInSlice SUM: null <-> finite number succeeds with compile parity
    const m2 = new Model({ name: "SliceNull" })
    const t2 = m2.addSheet("S1").addTable("T", "Slice")
    t2.addColumn("c1", { header: "C1" })
    t2.addRow("x", { cells: { c1: null } })
    t2.addRow("y", { cells: { c1: 20.0 } })
    t2.addRow("opt", { expr: 'SUM(T["x".."y", @col])' })
    const compiled2 = m2.compile()

    const rNum = compiled2.recompute({ 'T["x", "c1"]': 15.0 })
    expect(rNum.num("T", "opt", "c1")).toBe(35.0)
    const rNull = rNum.recompute({ 'T["y", "c1"]': null })
    expect(rNull.num("T", "opt", "c1")).toBe(15.0)
    expect(rNull.value("T", "y", "c1")).toBeNull()

    rNull.dispose()
    rNum.dispose()
    compiled2.dispose()
  })

  it("Scenario 7: strict override validation rejects bad coords, duplicates, undefined, non-plain containers, and non-literals", () => {
    const m = new Model({ name: "Validation" })
    const t = m.addSheet("S1").addTable("T", "T")
    t.addColumn("c1", { header: "C1" })
    t.addRow("r1", { cells: { c1: 10.0 } })
    const compiled = m.compile()

    const callDyn = (overrides: unknown): RecomputedModel =>
      compiled.recompute(overrides as CellOverrides)

    // Malformed & unknown coordinates -> InspectionError
    expect(() => compiled.recompute({ not_a_coord: 1.0 })).toThrow(
      InspectionError
    )
    expect(() => compiled.recompute({ 'T["missing", "c1"]': 1.0 })).toThrow(
      InspectionError
    )

    // Duplicate resolved CellIds -> SpecificationError
    expect(() =>
      compiled.recompute({
        'T["r1", "c1"]': 1.0,
        "T[r1, c1]": 2.0,
      })
    ).toThrow(SpecificationError)

    // Non-finite numbers -> SpecificationError
    for (const badNum of [
      Number.NaN,
      Number.POSITIVE_INFINITY,
      Number.NEGATIVE_INFINITY,
    ]) {
      expect(() => compiled.recompute({ 'T["r1", "c1"]': badNum })).toThrow(
        SpecificationError
      )
    }

    // Non-plain containers -> SpecificationError
    class CustomBox {
      readonly 'T["r1", "c1"]' = 1.0
    }
    const nonEnumToJson: Record<string, number> = { 'T["r1", "c1"]': 1.0 }
    Object.defineProperty(nonEnumToJson, "toJSON", {
      value: () => ({ 'T["r1", "c1"]': 2.0 }),
      enumerable: false,
    })
    const symKeyObj = { [Symbol("k")]: 1.0 }

    for (const badContainer of [
      [],
      null,
      undefined,
      "T[r1, c1]",
      42,
      true,
      new Map([['T["r1", "c1"]', 1.0]]),
      new Date(),
      new CustomBox(),
      { toJSON: () => ({ 'T["r1", "c1"]': 1.0 }) },
      nonEnumToJson,
      symKeyObj,
    ]) {
      expect(() => callDyn(badContainer)).toThrow(SpecificationError)
    }

    // Invalid values (including undefined, boxed primitives, nested objects, arrays, bigint, symbols, functions, toJSON objects) -> SpecificationError
    for (const badVal of [
      undefined,
      [1.0],
      () => 1.0,
      Symbol("x"),
      10n,
      new Number(1.0),
      new String("a"),
      new Boolean(true),
      { nested: 1.0 },
      { toJSON: () => 1.0 },
      new Date(),
    ]) {
      expect(() => callDyn({ 'T["r1", "c1"]': badVal })).toThrow(
        SpecificationError
      )
    }

    compiled.dispose()
  })

  it("Scenario 8: formatting parity, parent dispose independence, and post-dispose guards", () => {
    const compiled = buildMultiTableModel(50.0, 0.25)
    const r1 = compiled.recompute({ 'Drivers["price", "val"]': -1.5 })

    // Disposing parent CompiledModel must leave derived RecomputedModel valid (Arc<CompiledModel>)
    compiled.dispose()
    expectBaseF8Error(() => compiled.recompute({}), /already been disposed/)

    expect(r1.formatted("Income", "revenue", "y1")).toBe("($150.0)")
    expect(r1.formatted("Income", "revenue", "y1", { unit: "M" })).toBe(
      "($150.0M)"
    )
    expect(r1.formatted('Income["revenue", "y1"]', { unit: "M" })).toBe(
      "($150.0M)"
    )

    // Chaining from r1 after parent compiled.dispose() also works
    const r2 = r1.recompute({ 'Drivers["price", "val"]': 2.0 })
    expect(r2.num('Income["revenue", "y1"]')).toBe(200.0)

    // Disposal lifecycle & idempotence on RecomputedModel
    r1.dispose()
    r1.dispose()
    r1[Symbol.dispose]()

    expectBaseF8Error(() => r1.recompute({}), /already been disposed/)
    expectBaseF8Error(() => r1.errors(), /already been disposed/)
    expectBaseF8Error(
      () => r1.value("Income", "revenue", "y1"),
      /already been disposed/
    )
    expectBaseF8Error(
      () => r1.num("Income", "revenue", "y1"),
      /already been disposed/
    )
    expectBaseF8Error(
      () => r1.formatted("Income", "revenue", "y1"),
      /already been disposed/
    )

    // r2 stays valid after sibling/ancestor r1 is disposed
    expect(r2.num("Income", "revenue", "y1")).toBe(200.0)
    r2[Symbol.dispose]()
    expectBaseF8Error(
      () => r2.num("Income", "revenue", "y1"),
      /already been disposed/
    )
  })

  it("Scenario 9: RecomputedModel errors, accessors, atomicity, getter toJSON, and chaining edge cases", () => {
    const m = new Model({ name: "RecomputedEdges" })
    const t = m.addSheet("S1").addTable("T", "Edges")
    t.addColumn("c1", { header: "C1" })
    t.addRow("a", { cells: { c1: 10.0 } })
    t.addRow("b", { expr: 'T["a", @col] * 2' })
    t.addRow("denom", { cells: { c1: 0.0 } })
    t.addRow("ratio", { expr: 'T["a", @col] / T["denom", @col]' })
    t.addRow("label", { cells: { c1: "ok" } })
    t.addRow("flag", { cells: { c1: false } })
    t.addRow("blank", { cells: { c1: null } })
    const compiled = m.compile()

    const r1 = compiled.recompute({ 'T["b", "c1"]': 50.0 })
    const callChainedDyn = (overrides: unknown): RecomputedModel =>
      r1.recompute(overrides as CellOverrides)

    // Getter-based toJSON rejected with SpecificationError
    const getterToJson: Record<string, number> = { 'T["a", "c1"]': 1.0 }
    Object.defineProperty(getterToJson, "toJSON", {
      get: () => () => ({ 'T["a", "c1"]': 2.0 }),
      enumerable: false,
    })

    // Chained RecomputedModel.recompute validation errors leave r1 intact
    expect(() => r1.recompute({ not_a_coord: 1.0 })).toThrow(InspectionError)
    expect(() => r1.recompute({ 'T["missing", "c1"]': 1.0 })).toThrow(
      InspectionError
    )
    expect(() => r1.recompute({ 'T["a", "c1"]': Number.NaN })).toThrow(
      SpecificationError
    )
    expect(() => callChainedDyn(getterToJson)).toThrow(SpecificationError)
    expectBaseF8Error(
      () => r1.recompute({ 'T["a", "c1"]': "bad" }),
      /invalid operand type for '\/': expected number, found text/
    )

    // r1 remains valid and returns all scalar types via 1-arg coordinate syntax
    expect(r1.num("T", "b", "c1")).toBe(50.0)
    expect(r1.value('T["a", "c1"]')).toBe(10.0)
    expect(r1.value('T["label", "c1"]')).toBe("ok")
    expect(r1.value('T["flag", "c1"]')).toBe(false)
    expect(r1.value('T["blank", "c1"]')).toBeNull()

    // Accessor error paths on RecomputedModel
    expect(() => r1.value("T", "missing", "c1")).toThrow(InspectionError)
    expect(() => r1.value("bad_coord")).toThrow(InspectionError)
    expect(() => r1.num("T", "missing", "c1")).toThrow(InspectionError)
    expect(() => r1.formatted("T", "missing", "c1")).toThrow(InspectionError)
    expect(() => r1.num("T", "label", "c1")).toThrow(TypeError)
    expect(() => r1.num("T", "flag", "c1")).toThrow(TypeError)
    expect(() => r1.num("T", "blank", "c1")).toThrow(TypeError)

    // Full CellError payload shape on RecomputedModel.errors() & direct error-cell pinning
    const baseErrs = compiled.errors()
    const errs = r1.errors()
    expect(errs).toHaveLength(1)
    const err = errs[0]
    expect(err?.sheet).toBe("S1")
    expect(err?.error).toBe("#DIV/0!")
    expect(err?.physicalAddress.startsWith("'S1'!")).toBe(true)
    expect(err?.physicalAddress).toBe(baseErrs[0]?.physicalAddress)
    expect(err?.formulaExpr).toBe('T["a", @col] / T["denom", @col]')
    expect(err?.excelFormula?.startsWith("=")).toBe(true)
    expect(err?.excelFormula).toBe(baseErrs[0]?.excelFormula)

    const rPinnedErr = r1.recompute({ 'T["ratio", "c1"]': 42.0 })
    expect(rPinnedErr.errors()).toEqual([])
    expect(rPinnedErr.num("T", "ratio", "c1")).toBe(42.0)

    // Non-zero -> -0.0 normalizes to positive 0
    const rNeg0 = r1.recompute({ 'T["a", "c1"]': -0.0 })
    expect(Object.is(rNeg0.num("T", "a", "c1"), 0)).toBe(true)

    // Chained empty override preserves prior pins
    const rEmpty = r1.recompute({})
    const rAfterEmpty = rEmpty.recompute({ 'T["a", "c1"]': 99.0 })
    expect(rAfterEmpty.num("T", "b", "c1")).toBe(50.0)

    rAfterEmpty.dispose()
    rEmpty.dispose()
    rNeg0.dispose()
    rPinnedErr.dispose()
    r1.dispose()
    compiled.dispose()
  })

  it("Scenario 10: special-character coordinates, 0D formatting, lookup/IFERROR, and persisted error static types", () => {
    // 10a. Escaped special-character coordinates & 0D per-cell formatting preservation
    const m1 = new Model({ name: "SpecialCoords" })
    const t1 = m1.addSheet("S1").addTable("T", "Special")
    t1.addColumn("col 1", { header: "Col 1" })
    t1.addRow('row", "y', {
      cells: {
        "col 1": new Cell({
          value: 100.0,
          format: "currency",
          decimals: 2,
          currency: "eur",
        }),
      },
    })
    t1.addRow("doubled", { expr: 'T["row\\", \\"y", "col 1"] * 2' })
    const c1 = m1.compile()

    const irKey = 'T["row\\", \\"y", "col 1"]'
    const r1 = c1.recompute({ [irKey]: -1234.5 })
    expect(r1.formatted("T", 'row", "y', "col 1")).toBe("(€1,234.50)")
    expect(r1.formatted(irKey)).toBe("(€1,234.50)")
    expect(r1.num("T", "doubled", "col 1")).toBe(-2469.0)
    expect(() => c1.recompute({ [irKey]: 1.0, [` ${irKey} `]: 2.0 })).toThrow(
      SpecificationError
    )
    r1.dispose()
    c1.dispose()

    // 10b. XLOOKUP descriptor override, IFERROR trapping, and persisted Error(Div0) static type check
    const m2 = new Model({ name: "LookupAndErrorTypes" })
    const s = m2.addSheet("S1")
    const cat = s.addTable("Cat", "Catalog")
    cat.addColumn("code", { role: "descriptor", header: "Code" })
    cat.addColumn("price", { header: "Price" })
    cat.addRow("r1", { cells: { code: "A", price: 10.0 } })
    cat.addRow("r2", { cells: { code: "B", price: 20.0 } })
    cat.addRow("r3", { cells: { code: "C", price: null } })

    const q = s.addTable("Q", "Query")
    q.addColumn("v", { header: "Val" })
    q.addRow("key", { cells: { v: "A" } })
    q.addRow("found", {
      expr: 'XLOOKUP(Q["key", @col], Cat["r1".."r3", "code"], Cat["r1".."r3", "price"], 0)',
    })
    q.addRow("d", { cells: { v: 0.0 } })
    q.addRow("ratio", { expr: '10 / Q["d", @col]' })
    q.addRow("safe", { expr: 'IFERROR(Q["ratio", @col], 99)' })
    q.addRow("x", { cells: { v: null } })
    q.addRow("pick", { expr: 'IF(TRUE, Q["ratio", @col], Q["x", @col])' })

    const c2 = m2.compile()
    expect(c2.num("Q", "safe", "v")).toBe(99.0)

    const rDesc = c2.recompute({
      'Cat["r2", "code"]': "Z",
      'Q["key", "v"]': "Z",
    })
    expect(rDesc.num("Q", "found", "v")).toBe(20.0)
    rDesc.dispose()

    // Selecting Null row via XLOOKUP fails Stage B with exact base F8Error
    expectBaseF8Error(
      () => c2.recompute({ 'Q["key", "v"]': "C" }),
      /argument for parameter 'return_array' at position 3 of 'XLOOKUP' evaluated to an empty cell/
    )

    // Persisted static Some(Number) on base Error(Div0) ratio rejects x="hello" in Stage A
    expectBaseF8Error(
      () => c2.recompute({ 'Q["x", "v"]': "hello" }),
      /incompatible branch return types in 'IF'.*expected number, found text/
    )
    c2.dispose()
  })

  it("Scenario 11: shared ModelView interface accepts both CompiledModel and RecomputedModel", () => {
    const extractSnapshot = (view: ModelView, shockPrice: number) => {
      const baseVal1 = view.value('Income["revenue", "y1"]')
      const baseVal3 = view.value("Income", "revenue", "y1")
      const baseNum1 = view.num('Income["net_income", "y1"]')
      const baseNum3 = view.num("Income", "net_income", "y1")
      const baseFmt1 = view.formatted('Income["revenue", "y1"]', { unit: "M" })
      const baseFmt3 = view.formatted("Income", "revenue", "y1", { unit: "M" })
      const errCount = view.errors().length

      const shocked = view.recompute({ 'Drivers["price", "val"]': shockPrice })
      try {
        return {
          baseVal1,
          baseVal3,
          baseNum1,
          baseNum3,
          baseFmt1,
          baseFmt3,
          errCount,
          shockedNetIncome: shocked.num("Income", "net_income", "y1"),
        }
      } finally {
        shocked.dispose()
      }
    }

    const compiled = buildMultiTableModel(50.0, 0.25)
    const recomputed = compiled.recompute({ 'Drivers["tax_rate", "val"]': 0.2 })

    const baseSnap = extractSnapshot(compiled, 60.0)
    expect(baseSnap).toEqual({
      baseVal1: 5000.0,
      baseVal3: 5000.0,
      baseNum1: 3750.0,
      baseNum3: 3750.0,
      baseFmt1: "$5,000.0M",
      baseFmt3: "$5,000.0M",
      errCount: 0,
      shockedNetIncome: 4500.0,
    })

    const recSnap = extractSnapshot(recomputed, 60.0)
    expect(recSnap).toEqual({
      baseVal1: 5000.0,
      baseVal3: 5000.0,
      baseNum1: 4000.0,
      baseNum3: 4000.0,
      baseFmt1: "$5,000.0M",
      baseFmt3: "$5,000.0M",
      errCount: 0,
      shockedNetIncome: 4800.0,
    })

    recomputed.dispose()
    compiled.dispose()
  })

  it("Scenario 12: validation error precedence and SpecificationError.table parity across CompiledModel and RecomputedModel", () => {
    const m = new Model({ name: "Precedence" })
    const t = m.addSheet("S1").addTable("T", "T")
    t.addColumn("c1", { header: "C1" })
    t.addRow("r1", { cells: { c1: 10.0 } })
    const compiled = m.compile()
    const recomputed = compiled.recompute({ 'T["r1", "c1"]': 20.0 })

    const catchError = (fn: () => unknown): unknown => {
      try {
        fn()
      } catch (err: unknown) {
        return err
      }
      throw new Error("Expected function to throw")
    }

    const targets: readonly ModelView[] = [compiled, recomputed]

    for (const view of targets) {
      const callDyn = (overrides: unknown): RecomputedModel =>
        view.recompute(overrides as CellOverrides)

      // 1. Malformed coordinate precedes invalid value -> InspectionError
      for (const badVal of [Number.NaN, [1], undefined]) {
        const err = catchError(() => callDyn({ not_a_coord: badVal }))
        expect(err).toBeInstanceOf(InspectionError)
        if (err instanceof InspectionError) {
          expect(err.entity).toBe("not_a_coord")
        }
      }

      const trailingBadCoord = catchError(() =>
        callDyn({ 'T["r1", "c1"]': 1.0, not_a_coord: Number.NaN })
      )
      expect(trailingBadCoord).toBeInstanceOf(InspectionError)

      const protoKeyOverrides = Object.create(null) as Record<string, unknown>
      protoKeyOverrides["__proto__"] = Number.NaN
      expect(catchError(() => callDyn(protoKeyOverrides))).toBeInstanceOf(
        InspectionError
      )

      // 2. Duplicate coordinate precedes value validation on the duplicate entry -> SpecificationError(table="T")
      for (const dupBadVal of [Number.NaN, undefined, [1]]) {
        const err = catchError(() =>
          callDyn({ 'T["r1", "c1"]': 1, "T[r1, c1]": dupBadVal })
        )
        expect(err).toBeInstanceOf(SpecificationError)
        if (err instanceof SpecificationError) {
          expect(err.table).toBe("T")
          expect(err.message).toMatch(/duplicate/i)
        }
      }

      // 3. Invalid value for valid coordinate syntax -> SpecificationError(table="T")
      for (const badVal of [
        Number.NaN,
        Number.POSITIVE_INFINITY,
        Number.NEGATIVE_INFINITY,
        undefined,
        [1],
        { a: 1 },
        10n,
        () => 1.0,
        Symbol("x"),
        new Number(1.0),
        new String("a"),
        new Boolean(true),
        { toJSON: () => 1.0 },
        new Date(),
      ]) {
        const err = catchError(() => callDyn({ 'T["r1", "c1"]': badVal }))
        expect(err).toBeInstanceOf(SpecificationError)
        if (err instanceof SpecificationError) {
          expect(err.table).toBe("T")
        }
      }

      // Missing cell with valid syntax + invalid value still reports table="T" (Python parity)
      const missingNanErr = catchError(() =>
        callDyn({ 'T["missing", "c1"]': Number.NaN })
      )
      expect(missingNanErr).toBeInstanceOf(SpecificationError)
      if (missingNanErr instanceof SpecificationError) {
        expect(missingNanErr.table).toBe("T")
      }

      // Entry order parity: valid-syntax invalid value before malformed key fails on first entry
      const firstEntryInvalidErr = catchError(() =>
        callDyn({ 'T["r1", "c1"]': Number.NaN, not_a_coord: 1.0 })
      )
      expect(firstEntryInvalidErr).toBeInstanceOf(SpecificationError)
      if (firstEntryInvalidErr instanceof SpecificationError) {
        expect(firstEntryInvalidErr.table).toBe("T")
      }

      // 4. Non-plain overrides containers -> SpecificationError(table=null)
      for (const badContainer of [
        null,
        [],
        123,
        new Date(),
        { [Symbol("k")]: 1 },
        { toJSON: () => ({ 'T["r1", "c1"]': 1 }) },
      ]) {
        const err = catchError(() => callDyn(badContainer))
        expect(err).toBeInstanceOf(SpecificationError)
        if (err instanceof SpecificationError) {
          expect(err.table).toBeNull()
        }
      }
    }

    recomputed.dispose()
    compiled.dispose()
  })

  it("Scenario 13: RecomputedModel rejects non-string FFI string arguments before WASM while preserving disposal precedence", () => {
    const m = new Model({ name: "RecompFfiSafety" })
    const t = m.addSheet("S1").addTable("T", "T")
    t.addColumn("c1", { header: "C1" })
    t.addRow("r1", { cells: { c1: 10.0 } })
    const compiled = m.compile()
    const recomputed = compiled.recompute({ 'T["r1", "c1"]': 25.0 })

    const untyped = recomputed as unknown as {
      value(target: unknown, row?: unknown, col?: unknown): unknown
      num(target: unknown, row?: unknown, col?: unknown): unknown
      formatted(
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
      for (const bad of [
        123,
        null,
        undefined,
        { length: 10 },
        new String("T"),
        Symbol("x"),
      ]) {
        const kind = String(typeof bad)
        expectSpecNullTable(() => untyped.value(bad), `value(${kind})`)
        expectSpecNullTable(() => untyped.num(bad), `num(${kind})`)
        expectSpecNullTable(() => untyped.formatted(bad), `formatted(${kind})`)
      }

      for (const bad of [
        2024,
        null,
        { length: 10 },
        new String("c1"),
        Symbol("c"),
      ]) {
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
          () => untyped.formatted("T", bad, "c1"),
          `formatted row ${kind}`
        )
        expectSpecNullTable(
          () => untyped.formatted("T", "r1", bad),
          `formatted col ${kind}`
        )
      }

      // Partial undefined coordinates
      expect(() => untyped.value("T", undefined, "c1")).toThrow(InspectionError)
      expect(() => untyped.value("T", "r1", undefined)).toThrow(InspectionError)
      expect(() => untyped.num("T", undefined, "c1")).toThrow(InspectionError)
      expect(() => untyped.num("T", "r1", undefined)).toThrow(InspectionError)
      expect(() => untyped.formatted("T", undefined, "c1")).toThrow(
        SpecificationError
      )
      expect(() => untyped.formatted("T", "r1", undefined)).toThrow(
        InspectionError
      )

      // Both models remain healthy afterward
      expect(recomputed.num("T", "r1", "c1")).toBe(25.0)
      expect(compiled.num("T", "r1", "c1")).toBe(10.0)
    } finally {
      recomputed.dispose()
      compiled.dispose()
    }

    // Disposed RecomputedModel throws F8Error before argument validation
    for (const fn of [
      () => untyped.value(123),
      () => untyped.num(null),
      () => untyped.formatted({ length: 10 }),
    ]) {
      const err = catchErr(fn)
      expect(err).toBeInstanceOf(F8Error)
      expect(err).not.toBeInstanceOf(SpecificationError)
    }
  })
})
