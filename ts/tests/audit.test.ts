import { execFileSync } from "node:child_process"
import { describe, expect, it } from "vitest"
import {
  Cell,
  type CellError,
  compile,
  type CompiledModel,
  defaultTheme,
  F8Error,
  InspectionError,
  Model,
  SpecificationError,
  type SplitDict,
  TableAuditor,
  type TableViewMode,
  unboxCellValue,
} from "../src/index.js"

function buildTestModel(): CompiledModel {
  const model = new Model({ name: "PerformanceModel", theme: "corporate_navy" })
  const sheet = model.addSheet("Financials")
  const table = sheet.addTable("Performance", "Performance", {
    subtitle: "($ in Millions)",
    currency: "USD",
  })
  table.addColumn("line_item", { role: "descriptor", header: "Line Item" })
  table.addColumn("2023A", {
    role: "measure",
    header: "2023A",
    format: "currency",
    decimals: 1,
  })
  table.addColumn("2024E", {
    role: "measure",
    header: "2024E",
    format: "currency",
    decimals: 1,
  })
  table.addColumn("2025E", {
    role: "measure",
    header: "2025E",
    format: "currency",
    decimals: 1,
  })

  table.addSectionHeader("Revenue & Operations")
  table.addRow("revenue", {
    cells: { line_item: "Total Revenue", "2023A": 100.0 },
    expr: 'Performance["revenue", col.prev] * 1.15',
    format: "currency",
    decimals: 1,
  })
  table.addRow("cogs", {
    cells: {
      line_item: new Cell({ value: "Cost of Goods Sold", indent: 1 }),
      "2023A": 40.0,
    },
    expr: 'Performance["cogs", col.prev] * 1.10',
    format: "currency",
    decimals: 1,
  })
  table.addRow("gross_profit", {
    cells: { line_item: "Gross Profit" },
    expr: 'Performance["revenue", @col] - Performance["cogs", @col]',
    format: "currency",
    decimals: 1,
  })

  table.addSectionHeader("Other Metrics")
  table.addRow("div_zero", {
    cells: { line_item: "Error Row" },
    expr: "1.0 / 0.0",
  })
  table.addRow("sparse_row", {
    cells: {
      line_item: "Sparse Line",
      "2023A": 10.0,
      "2024E": null,
      "2025E": null,
    },
    format: "currency",
    decimals: 1,
  })

  return model.compile()
}

describe("TypeScript TableAuditor & Tabular Export", () => {
  it("Scenario 1: Table accessor on CompiledModel and metadata introspection", () => {
    const compiled = buildTestModel()

    const table = compiled.table("Performance")
    expect(table).toBeInstanceOf(TableAuditor)
    expect(table.id).toBe("Performance")
    expect(table.title).toBe("Performance")
    expect(table.subtitles).toEqual(["($ in Millions)"])
    expect(table.sheet).toBe("Financials")
    expect(table.columns).toEqual(["line_item", "2023A", "2024E", "2025E"])
    expect(table.measureColumns).toEqual(["2023A", "2024E", "2025E"])
    expect(table.rows).toEqual([
      "revenue",
      "cogs",
      "gross_profit",
      "div_zero",
      "sparse_row",
    ])
    expect(table.shape).toEqual([5, 4])
    expect(table.length).toBe(5)

    expect(() => compiled.table("NonExistent")).toThrow(InspectionError)
  })

  it("Scenario 2: Scalar and vector cell lookups and unboxCellValue", () => {
    const compiled = buildTestModel()
    const table = compiled.table("Performance")

    const rev2024 = table.value("revenue", "2024E")
    expect(typeof rev2024).toBe("number")
    expect(rev2024).toBeCloseTo(115.0)

    const formulaRev2024 = table.formula("revenue", "2024E")
    expect(formulaRev2024).not.toBeNull()
    expect(formulaRev2024?.startsWith("=")).toBe(true)

    expect(table.formula("revenue", "2023A")).toBeNull()

    expect(table.expr("revenue", "2024E")).toBe(
      'Performance["revenue", col.prev] * 1.15'
    )
    expect(table.expr("revenue", "2023A")).toBeNull()

    const addr = table.address("revenue", "2023A")
    expect(typeof addr).toBe("string")
    expect(addr.length).toBeGreaterThan(0)

    const cellInfo = table.cell("revenue", "2024E")
    expect(cellInfo.isFormula).toBe(true)
    expect(cellInfo.formulaExpr).toBe('Performance["revenue", col.prev] * 1.15')
    expect(cellInfo.excelFormula).toBe("=C7*1.15")
    expect(cellInfo.physicalA1).toBe("D7")
    expect(cellInfo.formattedValue).toBe("$115.0")

    expect(table.value("div_zero", "2024E")).toBe("#DIV/0!")
    expect(table.value("sparse_row", "2024E")).toBeNull()

    // Scalar num and formatted
    expect(table.num("revenue", "2024E")).toBeCloseTo(115.0)
    expect(table.formatted("revenue", "2024E")).toBe("$115.0")
    expect(table.formatted("revenue", "2024E", { unit: "M" })).toBe("$115.0M")
    expect(table.formatted("sparse_row", "2024E", { unit: "M" })).toBe("")

    const negModel = new Model()
    const negSheet = negModel.addSheet("S")
    const negTable = negSheet.addTable("Neg", "Neg", { currency: "USD" })
    negTable.addColumn("v", { header: "V", format: "currency", decimals: 1 })
    negTable.addRow("loss", { cells: { v: -50.0 } })
    negTable.addRow("flag", { cells: { v: true } })
    const negAuditor = negModel.compile().table("Neg")
    expect(negAuditor.formatted("loss", "v")).toBe("($50.0)")
    expect(negAuditor.formatted("loss", "v", { unit: "M" })).toBe("($50.0M)")
    expect(() => negAuditor.num("flag", "v")).toThrow(TypeError)

    // 1D rowValues and rowNums
    const revVals = table.rowValues("revenue")
    expect(revVals).toHaveLength(3)
    expect(revVals[0]).toBeCloseTo(100.0)
    expect(revVals[1]).toBeCloseTo(115.0)
    expect(revVals[2]).toBeCloseTo(132.25)

    expect(table.rowValues("revenue", ["line_item", "2023A"])).toEqual([
      "Total Revenue",
      100.0,
    ])
    expect(table.rowValues("sparse_row")).toEqual([10.0, null, null])

    const revNums = table.rowNums("revenue")
    expect(revNums).toHaveLength(3)
    expect(revNums[0]).toBeCloseTo(100.0)
    expect(revNums[1]).toBeCloseTo(115.0)
    expect(revNums[2]).toBeCloseTo(132.25)

    const revSubNums = table.rowNums("revenue", ["2023A", "2024E"])
    expect(revSubNums).toHaveLength(2)
    expect(revSubNums[0]).toBeCloseTo(100.0)
    expect(revSubNums[1]).toBeCloseTo(115.0)

    // Unknown coordinates, rows, or columns throw Error
    expect(() => table.cell("unknown_row", "2024E")).toThrow(
      "Coordinate ('unknown_row', '2024E') not found"
    )
    expect(() => table.value("unknown_row", "2024E")).toThrow(
      "Coordinate ('unknown_row', '2024E') not found"
    )
    expect(() => table.num("unknown", "2024E")).toThrow(
      "Coordinate ('unknown', '2024E') not found"
    )
    expect(() => table.formatted("unknown", "2024E")).toThrow(
      "Coordinate ('unknown', '2024E') not found"
    )
    expect(() => table.rowValues("unknown_row")).toThrow(
      "Row 'unknown_row' not found"
    )
    expect(() => table.rowValues("revenue", ["unknown_col"])).toThrow(
      "Coordinate ('revenue', 'unknown_col') not found"
    )
    expect(() => table.rowNums("unknown_row")).toThrow(
      "Row 'unknown_row' not found"
    )
    expect(() => table.rowNums("revenue", ["unknown_col"])).toThrow(
      "Coordinate ('revenue', 'unknown_col') not found"
    )

    // Non-numeric cells throw TypeError in num() and rowNums()
    expect(() => table.num("revenue", "line_item")).toThrow(TypeError)
    expect(() => table.num("sparse_row", "2024E")).toThrow(TypeError)
    expect(() => table.num("div_zero", "2024E")).toThrow(TypeError)
    expect(() => table.rowNums("sparse_row")).toThrow(TypeError)
    expect(() => table.rowNums("div_zero")).toThrow(TypeError)

    // unboxCellValue variants and raw primitives
    expect(unboxCellValue({ Number: 100.0 })).toBe(100.0)
    expect(unboxCellValue({ Number: 42 })).toBe(42.0)
    expect(unboxCellValue({ Number: true })).toBeNull()
    expect(unboxCellValue({ Number: false })).toBeNull()
    expect(unboxCellValue({ Number: "42" })).toBeNull()
    expect(unboxCellValue({ Number: null })).toBeNull()
    expect(unboxCellValue({ Text: "Hello" })).toBe("Hello")
    expect(unboxCellValue({ Text: "Empty" })).toBe("Empty")
    expect(unboxCellValue({ Text: "empty" })).toBe("empty")
    expect(unboxCellValue({ Boolean: true })).toBe(true)
    expect(unboxCellValue({ Boolean: false })).toBe(false)
    expect(unboxCellValue("Empty")).toBeNull()
    expect(unboxCellValue("empty")).toBe("empty")
    expect(unboxCellValue("EMPTY")).toBe("EMPTY")
    expect(unboxCellValue({ Empty: null })).toBeNull()
    expect(unboxCellValue(null)).toBeNull()
    expect(unboxCellValue(undefined)).toBeNull()
    expect(unboxCellValue(123.45)).toBe(123.45)
    expect(unboxCellValue(42)).toBe(42)
    expect(unboxCellValue("raw text")).toBe("raw text")
    expect(unboxCellValue(true)).toBe(true)
    expect(unboxCellValue(false)).toBe(false)

    // Unrecognized values return null uniformly
    expect(unboxCellValue([1, 2])).toBeNull()
    expect(unboxCellValue(new Date())).toBeNull()
    expect(unboxCellValue(Symbol("x"))).toBeNull()
    expect(unboxCellValue(10n)).toBeNull()
    expect(unboxCellValue(() => undefined)).toBeNull()
    expect(unboxCellValue({ Unknown: 1 })).toBeNull()
    expect(unboxCellValue({})).toBeNull()

    // Non-plain and prototype-inheriting objects with Serde tag keys return null;
    // null-prototype plain objects still unbox cleanly
    class TaggedNumber {
      readonly Number = 7
    }
    expect(unboxCellValue(Object.assign([1, 2], { Number: 7 }))).toBeNull()
    expect(unboxCellValue(Object.create({ Number: 7 }) as unknown)).toBeNull()
    expect(unboxCellValue(new TaggedNumber())).toBeNull()
    expect(
      unboxCellValue(
        Object.assign(Object.create(null) as Record<string, unknown>, {
          Number: 7,
        })
      )
    ).toBe(7)

    expect(unboxCellValue({ Error: "Div0" })).toBe("#DIV/0!")
    expect(unboxCellValue({ Error: "Value" })).toBe("#VALUE!")
    expect(unboxCellValue({ Error: "Ref" })).toBe("#REF!")
    expect(unboxCellValue({ Error: "Num" })).toBe("#NUM!")
    expect(unboxCellValue({ Error: "Na" })).toBe("#N/A")
    expect(unboxCellValue({ Error: "Name" })).toBe("#NAME?")
    expect(unboxCellValue({ Error: "toString" })).toBe("#toString!")
  })

  it("Scenario 3: Tabular dictionary exports (toDict)", () => {
    const compiled = buildTestModel()
    const table = compiled.table("Performance")

    // Default and explicit records orient
    const defaultRecords = table.toDict()
    const records = table.toDict("records")
    expect(defaultRecords).toEqual(records)
    expect(Array.isArray(records)).toBe(true)
    expect(records).toHaveLength(5)

    for (const rowDict of records) {
      expect(Object.keys(rowDict)).toEqual(table.columns)
    }

    const revRow = records[0]
    expect(revRow?.line_item).toBe("Total Revenue")
    expect(revRow?.["2023A"]).toBe(100.0)
    expect(revRow?.["2024E"]).toBeCloseTo(115.0)

    const sparseRow = records[4]
    expect(sparseRow?.line_item).toBe("Sparse Line")
    expect(sparseRow?.["2023A"]).toBe(10.0)
    expect(sparseRow?.["2024E"]).toBeNull()
    expect(sparseRow?.["2025E"]).toBeNull()

    // dict orient
    const colDict = table.toDict("dict")
    expect(Object.keys(colDict)).toEqual([
      "line_item",
      "2023A",
      "2024E",
      "2025E",
    ])
    for (const colName of table.columns) {
      expect(colDict[colName]).toHaveLength(table.rows.length)
    }
    expect(colDict.line_item?.[0]).toBe("Total Revenue")
    expect(colDict["2023A"]?.[0]).toBe(100.0)
    expect(colDict["2024E"]?.[0]).toBeCloseTo(115.0)

    // index orient
    const indexDict = table.toDict("index")
    expect(Object.keys(indexDict)).toEqual([
      "revenue",
      "cogs",
      "gross_profit",
      "div_zero",
      "sparse_row",
    ])
    expect(indexDict.revenue?.line_item).toBe("Total Revenue")
    expect(indexDict.revenue?.["2024E"]).toBeCloseTo(115.0)
    expect(indexDict.sparse_row?.["2025E"]).toBeNull()

    // split orient
    const splitRes: SplitDict = table.toDict("split")
    expect(splitRes.columns).toEqual(["line_item", "2023A", "2024E", "2025E"])
    expect(splitRes.index).toEqual([
      "revenue",
      "cogs",
      "gross_profit",
      "div_zero",
      "sparse_row",
    ])
    expect(splitRes.data).toHaveLength(5)
    expect(splitRes.data[0]).toHaveLength(4)
    expect(splitRes.data[0]?.[0]).toBe("Total Revenue")
    expect(splitRes.data[0]?.[1]).toBe(100.0)
    expect(splitRes.data[0]?.[2]).toBeCloseTo(115.0)
  })

  it("Scenario 4: GitHub-Flavored Markdown rendering (toMarkdown)", () => {
    const compiled = buildTestModel()
    const table = compiled.table("Performance")

    const mdValues = table.toMarkdown("values")
    expect(typeof mdValues).toBe("string")
    expect(mdValues.endsWith("\n")).toBe(true)
    expect(table.toMarkdown()).toBe(mdValues)
    expect(table.toMarkdown({ view: "values" })).toBe(mdValues)

    const lines = mdValues.split("\n").filter((l) => l.length > 0)
    expect(lines[0]).toContain("Line Item")
    expect(lines[0]).toContain("2023A")
    expect(lines[0]).toContain("2024E")
    expect(lines[1]).toContain(":---")
    expect(lines[1]).toContain("---:")

    expect(
      lines.some((line) => line.includes("**Revenue & Operations**"))
    ).toBe(true)
    expect(lines.some((line) => line.includes("**Other Metrics**"))).toBe(true)
    expect(lines.some((line) => line.includes("  Cost of Goods Sold"))).toBe(
      true
    )
    expect(lines.some((line) => line.includes("$100.0"))).toBe(true)
    expect(lines.some((line) => line.includes("$115.0"))).toBe(true)
    expect(
      lines.some((line) => line.includes("Sparse Line") && line.includes("—"))
    ).toBe(true)

    // Formulas mode
    const mdFormulas = table.toMarkdown("formulas")
    expect(table.toMarkdown({ view: "formulas" })).toBe(mdFormulas)
    expect(
      mdFormulas
        .split("\n")
        .some((line) => line.includes("=C") || line.includes("=B"))
    ).toBe(true)

    // Expr mode
    const mdExpr = table.toMarkdown("expr")
    expect(table.toMarkdown({ view: "expr" })).toBe(mdExpr)
    expect(
      mdExpr
        .split("\n")
        .some(
          (line) => line.includes("Performance") && line.includes("col.prev")
        )
    ).toBe(true)

    // Addresses mode
    const mdAddrs = table.toMarkdown("addresses")
    expect(table.toMarkdown({ view: "addresses" })).toBe(mdAddrs)
    expect(
      mdAddrs
        .split("\n")
        .some((line) => line.includes("C7") || line.includes("D7"))
    ).toBe(true)

    // Multi-tier headers, subtotal/total rows, subsetting, and showIds
    const model = new Model({
      name: "ThreeStatementModel",
      theme: "corporate_navy",
    })
    const sheet = model.addSheet("Model")
    const inc = sheet.addTable("IncomeStatement", "Income Statement", {
      currency: "USD",
    })
    inc.addColumn("line_item", { role: "descriptor", header: "Line Item" })
    inc.addColumn("y2023a", {
      role: "measure",
      group: "Historical Actuals",
      header: "2023A",
      format: "currency",
      decimals: 1,
    })
    inc.addColumnGutter()
    inc.addColumn("y2024e", {
      role: "measure",
      group: "Forecast Projections",
      header: "2024E",
      format: "currency",
      decimals: 1,
    })
    inc.addColumn("y2025e", {
      role: "measure",
      group: "Forecast Projections",
      header: "2025E",
      format: "currency",
      decimals: 1,
    })

    inc.addSectionHeader("Operating Expenses")
    inc.addRow("revenue", {
      cells: { line_item: "Revenue", y2023a: 100.0 },
      expr: 'IncomeStatement["revenue", col.prev] * 1.10',
      format: "currency",
      decimals: 1,
    })
    inc.addRowGutter()
    inc.addRow("sga", {
      cells: {
        line_item: new Cell({ value: "Salaries & SG&A Overhead", indent: 1 }),
        y2023a: 30.0,
      },
      expr: 'IncomeStatement["sga", col.prev] * 1.05',
      format: "currency",
      decimals: 1,
    })
    inc.addRow("net_income", {
      cells: { line_item: "Net Income" },
      expr: 'IncomeStatement["revenue", @col] - IncomeStatement["sga", @col]',
      style: "total",
      format: "currency",
      decimals: 1,
    })

    const isTable = model.compile().table("IncomeStatement")
    expect(isTable.sheet).toBe("Model")
    expect(isTable.shape).toEqual([3, 4])
    expect(isTable.columns).toEqual(["line_item", "y2023a", "y2024e", "y2025e"])
    expect(isTable.measureColumns).toEqual(["y2023a", "y2024e", "y2025e"])
    expect(isTable.rows).toEqual(["revenue", "sga", "net_income"])

    const md = isTable.toMarkdown("values")
    const isLines = md.split("\n").filter((l) => l.length > 0)
    expect(isLines[0]).toContain("Historical Actuals: 2023A")
    expect(isLines[0]).toContain("Forecast Projections: 2024E")
    expect(isLines[1]).toContain(":---")
    expect(isLines[1]).toContain("---:")
    expect(md).not.toContain("[y2023a]")
    expect(md).not.toContain("[net_income]")
    expect(md).toContain("**Operating Expenses**")
    expect(md).toContain("  Salaries & SG&A Overhead")
    expect(md).toContain("**Net Income**")
    expect(md).toContain("**$70.0**")

    // Subsetting rows and cols (retaining descriptor column and omitting section headers by default)
    const mdSub = isTable.toMarkdown({
      rows: ["revenue", "net_income"],
      cols: ["y2023a", "y2025e"],
    })
    const subLines = mdSub.split("\n").filter((l) => l.length > 0)
    expect(subLines).toHaveLength(4)
    expect(subLines[0]).toContain("Line Item")
    expect(subLines[0]).toContain("Historical Actuals: 2023A")
    expect(subLines[0]).toContain("Forecast Projections: 2025E")
    expect(mdSub).not.toContain("2024E")
    expect(mdSub).not.toContain("**Operating Expenses**")
    expect(mdSub).not.toContain("Salaries")

    // Subsetting rows with explicit includeSectionHeaders: true (both overload forms)
    const mdSubSec = isTable.toMarkdown({
      rows: ["revenue", "net_income"],
      cols: ["y2023a", "y2025e"],
      includeSectionHeaders: true,
    })
    expect(mdSubSec).toContain("**Operating Expenses**")
    expect(
      isTable.toMarkdown("values", {
        rows: ["revenue", "net_income"],
        cols: ["y2023a", "y2025e"],
        includeSectionHeaders: true,
      })
    ).toBe(mdSubSec)

    // Multi-section subsetting with includeSectionHeaders: true omits orphaned section headers
    const multiSecModel = new Model({
      name: "MultiSec",
      theme: "corporate_navy",
    })
    const multiSecSheet = multiSecModel.addSheet("Sheet1")
    const multiSecTbl = multiSecSheet.addTable("MultiSecTable", "Multi Section")
    multiSecTbl.addColumn("line_item", { role: "descriptor", header: "Metric" })
    multiSecTbl.addColumn("val", { role: "measure", header: "Value" })
    multiSecTbl.addSectionHeader("Section 1: Empty Match")
    multiSecTbl.addRow("r1", { cells: { line_item: "Row 1", val: 10.0 } })
    multiSecTbl.addSectionHeader("Section 2: Active Match")
    multiSecTbl.addRow("r2", { cells: { line_item: "Row 2", val: 20.0 } })
    multiSecTbl.addSectionHeader("Section 3: Trailing Empty Match")
    multiSecTbl.addRow("r3", { cells: { line_item: "Row 3", val: 30.0 } })
    const mdFilteredSec = multiSecModel
      .compile()
      .table("MultiSecTable")
      .toMarkdown({
        rows: ["r2"],
        includeSectionHeaders: true,
      })
    expect(mdFilteredSec).not.toContain("**Section 1: Empty Match**")
    expect(mdFilteredSec).toContain("**Section 2: Active Match**")
    expect(mdFilteredSec).toContain("Row 2")
    expect(mdFilteredSec).not.toContain("**Section 3: Trailing Empty Match**")

    // Unknown row or unknown col in toMarkdown throws Error
    expect(() => isTable.toMarkdown({ rows: ["unknown_row"] })).toThrow(
      "Row 'unknown_row' not found"
    )
    expect(() => isTable.toMarkdown({ cols: ["unknown_col"] })).toThrow(
      "Column 'unknown_col' not found"
    )

    // showIds: true appends [col_id] and [row_id] when display text differs from ID
    const mdIds = isTable.toMarkdown({ showIds: true })
    expect(mdIds).toContain("Historical Actuals: 2023A [y2023a]")
    expect(mdIds).toContain("Net Income [net_income]")

    // Group + multi-line stacked headers and ungrouped multi-line headers
    const lboModel = new Model({ name: "LboHeaders", theme: "corporate_navy" })
    const lboSheet = lboModel.addSheet("LBO")
    const lboTbl = lboSheet.addTable("Schedule", "LBO Schedule")
    lboTbl.addColumn("label", { role: "descriptor", header: "($ in millions)" })
    lboTbl.addColumn("mrq", {
      group: "Historical",
      headers: ["MRQ", "2012-03-31"],
    })
    lboTbl.addColumn("standalone", {
      headers: ["Standalone", "at Close", "2012-12-31"],
    })
    lboTbl.addColumn("group_only", { group: "Summary" })
    lboTbl.addRow("rev", {
      cells: {
        label: "Revenue",
        mrq: 100.0,
        standalone: 110.0,
        group_only: 120.0,
      },
    })
    const lboMd = lboModel.compile().table("Schedule").toMarkdown()
    const lboHeaderLine = lboMd.split("\n")[0]
    expect(lboHeaderLine).toContain("Historical: MRQ 2012-03-31")
    expect(lboHeaderLine).toContain("Standalone at Close 2012-12-31")
    expect(lboHeaderLine).toContain("Summary")
  })

  it("Scenario 5: row/col IDs with comma-quote and GFM Markdown pipe/newline escaping", () => {
    const model = new Model({ name: "SpecialChars", theme: "corporate_navy" })
    const sheet = model.addSheet("Sheet1")
    const tbl = sheet.addTable("T", "Special Table")
    const rowKey = 'rev", "sub'
    const colKey = 'val", "c'
    tbl.addColumn("label", {
      role: "descriptor",
      header: "Item | Name\nLine 2",
    })
    tbl.addColumn(colKey, { role: "measure", header: "Value | Col" })
    tbl.addSectionHeader("Sec | Header\nSub")
    tbl.addRow(rowKey, {
      cells: {
        label: "A | B\nC",
        [colKey]: 42.0,
      },
    })

    const compiled = model.compile()
    const auditor = compiled.table("T")

    const cellInfo = auditor.cell(rowKey, colKey)
    expect(cellInfo.row).toBe(rowKey)
    expect(cellInfo.col).toBe(colKey)
    expect(auditor.value(rowKey, colKey)).toBe(42.0)
    expect(auditor.toDict("index")[rowKey]?.[colKey]).toBe(42.0)

    const md = auditor.toMarkdown()
    const lines = md.split("\n").filter((l) => l.length > 0)
    expect(lines).toHaveLength(4)
    expect(lines[0]).toContain("Item \\| Name Line 2")
    expect(lines[0]).toContain("Value \\| Col")
    expect(lines[2]).toContain("**Sec \\| Header Sub**")
    expect(lines[3]).toContain("A \\| B C")

    const untypedAuditor: {
      toDict(orient: string): unknown
      toMarkdown(view: string): string
    } = auditor
    expect(() => untypedAuditor.toDict("invalid")).toThrow(/Invalid orient/)
    expect(() => untypedAuditor.toMarkdown("invalid")).toThrow(
      /Invalid view mode/
    )
  })
})

function buildParityModel(): CompiledModel {
  const model = new Model({ name: "ParityModel", theme: "corporate_navy" })

  const fin = model.addSheet("Financials")
  const inc = fin.addTable("IncomeStatement", "Income Statement", {
    subtitle: ["($ in Millions)", "Fiscal Year"],
    currency: "USD",
  })
  inc.addColumn("line_item", { role: "descriptor", header: "Line Item" })
  inc.addColumn("y2023a", {
    role: "measure",
    group: "Historical",
    header: "2023A",
    format: "currency",
    decimals: 1,
  })
  inc.addColumnGutter()
  inc.addColumn("2024E", {
    role: "measure",
    header: "2024E",
    format: "currency",
    decimals: 1,
  })

  inc.addSectionHeader("Revenue & Margin")
  inc.addRow("revenue", {
    cells: {
      line_item: "Revenue",
      y2023a: 100.0,
      "2024E": new Cell({
        expr: 'IncomeStatement["revenue", col.prev] * 1.15',
      }),
    },
  })
  inc.addRow("cogs", {
    cells: {
      line_item: new Cell({ value: "Cost | Goods\nSold", indent: 1 }),
      y2023a: 40.0,
      "2024E": 44.0,
    },
  })
  inc.addRow("sparse", {
    cells: { line_item: "Memo", y2023a: 5.0, "2024E": null },
  })
  inc.addRowGutter()
  inc.addRow("gross_profit", {
    style: "subtotal",
    cells: { line_item: "Gross Profit" },
    expr: 'IncomeStatement["revenue", @col] - IncomeStatement["cogs", @col]',
  })
  inc.addSectionHeader("Checks | Errors")
  inc.addRow("div_err", {
    style: "total",
    cells: {
      line_item: "Net | Check",
      y2023a: 10.0,
      "2024E": new Cell({ expr: "1 / 0" }),
    },
  })

  const pure = fin.addTable("PureMeasures", "PureMeasures")
  pure.addColumn("c1", { role: "measure", header: "c1" })
  pure.addColumn("c2", { role: "measure", header: "Col Two" })
  pure.addRow("r1", { cells: { c1: 1.0, c2: new Cell({ expr: "NA()" }) } })
  pure.addRow("r2", { style: "total", cells: { c1: 2.0, c2: 3.0 } })

  const val = model.addSheet("Valuation")
  const comps = val.addTable("Comps", "Trading Comps", { currency: "USD" })
  comps.addColumn("ticker", { role: "descriptor", header: "Ticker" })
  comps.addColumn("company", { role: "descriptor", header: "Company Name" })
  comps.addColumn("ev", {
    role: "measure",
    header: "EV",
    format: "currency",
    decimals: 1,
  })
  comps.addRow("aapl", {
    cells: { ticker: "AAPL", company: "Apple Inc.", ev: 3000.0 },
  })
  comps.addRow("msft_row", {
    cells: {
      ticker: "MSFT",
      company: "Microsoft",
      ev: new Cell({ expr: "LN(-1)" }),
    },
  })

  model.addSheet("Notes")
  return model.compile()
}

const EXPECTED_PARITY_VALUES_MD = [
  "# ParityModel",
  "Sheets: 3 | Tables: 3 | Cells: 25 (9 inputs, 6 formulas, 9 descriptors, 1 empty) | Errors: 2 | Warnings: 3",
  "",
  "## Runtime Errors",
  "",
  '- `IncomeStatement["div_err", "2024E"]` (`\'Financials\'!E15`): `#DIV/0!` (`=1/0`)',
  '- `Comps["msft_row", "ev"]` (`\'Valuation\'!D6`): `#NUM!` (`=LN(-1)`)',
  "",
  "## Sheet: Financials",
  "",
  "### `IncomeStatement` — Income Statement",
  "_($ in Millions)_",
  "_Fiscal Year_",
  "",
  "| Line Item [line_item] | Historical: 2023A [y2023a] | 2024E |",
  "| :--- | ---: | ---: |",
  "| **Revenue & Margin** | | |",
  "| Revenue | $100.0 | $115.0 |",
  "|   Cost \\| Goods Sold [cogs] | $40.0 | $44.0 |",
  "| Memo [sparse] | $5.0 | — |",
  "| **Gross Profit [gross_profit]** | **$60.0** | **$71.0** |",
  "| **Checks \\| Errors** | | |",
  "| **Net \\| Check [div_err]** | **$10.0** | **#DIV/0!** |",
  "",
  "### `PureMeasures`",
  "",
  "| Row | c1 | Col Two [c2] |",
  "| :--- | ---: | ---: |",
  "| r1 | 1 | #N/A |",
  "| **r2** | **2** | **3** |",
  "",
  "## Sheet: Valuation",
  "",
  "### `Comps` — Trading Comps",
  "",
  "| Ticker | Company Name [company] | EV |",
  "| :--- | :--- | ---: |",
  "| AAPL | Apple Inc. | $3,000.0 |",
  "| MSFT [msft_row] | Microsoft | #NUM! |",
  "",
  "## Sheet: Notes",
  "",
  "_(no tables)_",
  "",
].join("\n")

const EXPECTED_PARITY_INDEX_MD = [
  "# ParityModel",
  "Sheets: 3 | Tables: 3 | Cells: 25 (9 inputs, 6 formulas, 9 descriptors, 1 empty) | Errors: 2 | Warnings: 3",
  "",
  "## Runtime Errors",
  "",
  '- `IncomeStatement["div_err", "2024E"]` (`\'Financials\'!E15`): `#DIV/0!` (`=1/0`)',
  '- `Comps["msft_row", "ev"]` (`\'Valuation\'!D6`): `#NUM!` (`=LN(-1)`)',
  "",
  "## Sheet: Financials",
  "",
  "### `IncomeStatement` — Income Statement",
  "_($ in Millions)_",
  "_Fiscal Year_",
  "",
  "Columns: `line_item` (Line Item, descriptor), `y2023a` (Historical: 2023A), `2024E`",
  "Rows:",
  "- **Revenue & Margin**",
  "  - `revenue`",
  "  - `cogs`: Cost | Goods Sold",
  "  - `sparse`: Memo",
  "  - **`gross_profit`**: Gross Profit (subtotal)",
  "- **Checks | Errors**",
  "  - **`div_err`**: Net | Check (total)",
  "",
  "### `PureMeasures`",
  "",
  "Columns: `c1`, `c2` (Col Two)",
  "Rows:",
  "- `r1`",
  "- **`r2`** (total)",
  "",
  "## Sheet: Valuation",
  "",
  "### `Comps` — Trading Comps",
  "",
  "Columns: `ticker` (descriptor), `company` (Company Name, descriptor), `ev`",
  "Rows:",
  "- `aapl`: AAPL | Apple Inc.",
  "- `msft_row`: MSFT | Microsoft",
  "",
  "## Sheet: Notes",
  "",
  "_(no tables)_",
  "",
].join("\n")

const EXPECTED_PARITY_LAYOUT_MD = [
  "# ParityModel",
  "Sheets: 3 | Tables: 3 | Cells: 25 (9 inputs, 6 formulas, 9 descriptors, 1 empty) | Errors: 2 | Warnings: 3",
  "",
  "## Diagnostics",
  "",
  '- [error] `RUNTIME_ERROR` `IncomeStatement["div_err", "2024E"]` (`\'Financials\'!E15`): Root runtime error #DIV/0!',
  '- [error] `RUNTIME_ERROR` `Comps["msft_row", "ev"]` (`\'Valuation\'!D6`): Root runtime error #NUM!',
  "- [warning] `AUTO_MIXED_COLUMN_ROLES` sheet `Financials`: Column B mixes descriptor (IncomeStatement.line_item) and measure (PureMeasures.c1) roles, inflating width to 14.00 (measure-only 12.00)",
  "",
  "## Sheet: Financials",
  "Layout: auto | Bounds: B2:E22 (21r x 4c, w:40)",
  "Columns: A:2, B:14, C:12, D:2, E:12",
  "",
  "- Band 1 (R2:R15, 14r x cols B..E, w:40):",
  "  - `IncomeStatement` [B2:E15] 14r x 4c (w:40) | sub:2 hdr:R6:R7(grouped) body:R8:R15 | cols: desc B(1c), measure C(1c), gutter D(1c), measure E(1c) | wrap:1",
  "- Band 2 (R18:R22, 5r x cols B..C, w:26, gap:2r, right_empty:D..E (2c, w:14)):",
  "  - `PureMeasures` [B18:C22] 5r x 2c (w:26) | title->E (+2 empty) hdr:R20 body:R21:R22 | cols: measure B..C(2c)",
  "",
  "## Sheet: Valuation",
  "Layout: auto | Bounds: B2:D6 (5r x 3c, w:36)",
  "Columns: A:2, B..D:12",
  "",
  "- Band 1 (R2:R6, 5r x cols B..D, w:36):",
  "  - `Comps` [B2:D6] 5r x 3c (w:36) | hdr:R4 body:R5:R6 | cols: desc B..C(2c), measure D(1c)",
  "",
  "## Sheet: Notes",
  "",
  "_(no tables)_",
  "",
].join("\n")

describe("CompiledModel runtime error audit & workbook Markdown", () => {
  it("Scenarios 1-2: errors() on clean and multi-sheet errored workbooks", () => {
    const cleanModel = new Model({ name: "CleanModel" })
    const cleanSheet = cleanModel.addSheet("Summary")
    const cleanTbl = cleanSheet.addTable("KPIs", "KPIs")
    cleanTbl.addColumn("metric", { role: "descriptor", header: "Metric" })
    cleanTbl.addColumn("val", { role: "measure", header: "Value" })
    cleanTbl.addRow("rev", { cells: { metric: "Revenue", val: 100.0 } })
    const clean = cleanModel.compile()
    expect(clean.errors()).toEqual([])
    const cleanMd = clean.toMarkdown()
    expect(cleanMd).toContain("| Errors: 0 | Warnings: 0\n")
    expect(cleanMd).not.toContain("## Runtime Errors")

    const compiled = buildParityModel()
    const errs: CellError[] = compiled.errors()
    expect(errs).toEqual([
      {
        coordinate: {
          table: "IncomeStatement",
          row: "div_err",
          col: "2024E",
        },
        sheet: "Financials",
        physicalAddress: "'Financials'!E15",
        error: "#DIV/0!",
        origin: "root",
        rootCauses: [],
        formulaExpr: "1 / 0",
        excelFormula: "=1/0",
      },
      {
        coordinate: { table: "Comps", row: "msft_row", col: "ev" },
        sheet: "Valuation",
        physicalAddress: "'Valuation'!D6",
        error: "#NUM!",
        origin: "root",
        rootCauses: [],
        formulaExpr: "LN(-1)",
        excelFormula: "=LN(-1)",
      },
      {
        coordinate: { table: "PureMeasures", row: "r1", col: "c2" },
        sheet: "Financials",
        physicalAddress: "'Financials'!C21",
        error: "#N/A",
        origin: "root",
        rootCauses: [],
        formulaExpr: "NA()",
        excelFormula: "=NA()",
      },
    ])
  })

  it("Scenarios 3-8 & 10: toMarkdown values, index, filters, validation, and cross-language parity", () => {
    const compiled = buildParityModel()

    // Default values mode and overload parity
    expect(compiled.toMarkdown()).toBe(EXPECTED_PARITY_VALUES_MD)
    expect(compiled.toMarkdown({ detail: "values", showIds: true })).toBe(
      EXPECTED_PARITY_VALUES_MD
    )
    expect(compiled.toMarkdown("values", { showIds: true })).toBe(
      EXPECTED_PARITY_VALUES_MD
    )

    // Index mode (ignores showIds)
    expect(compiled.toMarkdown("index")).toBe(EXPECTED_PARITY_INDEX_MD)
    expect(compiled.toMarkdown({ detail: "index", showIds: false })).toBe(
      EXPECTED_PARITY_INDEX_MD
    )

    // Layout mode: cross-language byte-identical parity & determinism (ignores showIds)
    expect(compiled.toMarkdown("layout")).toBe(EXPECTED_PARITY_LAYOUT_MD)
    expect(compiled.toMarkdown({ detail: "layout", showIds: false })).toBe(
      EXPECTED_PARITY_LAYOUT_MD
    )
    expect(compiled.toMarkdown("layout", { showIds: false })).toBe(
      EXPECTED_PARITY_LAYOUT_MD
    )

    // Partial tables filter in layout mode tags unselected siblings (context) and omits non-layout warnings
    const mdLayoutPartial = compiled.toMarkdown("layout", {
      tables: ["PureMeasures"],
    })
    expect(mdLayoutPartial).toContain("## Sheet: Financials\n")
    expect(mdLayoutPartial).not.toContain("## Sheet: Valuation")
    expect(mdLayoutPartial).not.toContain("## Sheet: Notes")
    expect(mdLayoutPartial).toContain(
      "  - `IncomeStatement` (context) [B2:E15]"
    )
    expect(mdLayoutPartial).toContain("  - `PureMeasures` [B18:C22]")
    expect(mdLayoutPartial).not.toContain("`PureMeasures` (context)")
    expect(mdLayoutPartial).not.toContain("## Diagnostics")
    expect(mdLayoutPartial).not.toContain('PureMeasures["r1", "c2"]')
    expect(mdLayoutPartial).not.toContain('IncomeStatement["div_err", "2024E"]')

    const mdLayoutPartialErr = compiled.toMarkdown("layout", {
      tables: ["IncomeStatement"],
    })
    expect(mdLayoutPartialErr).toContain("## Diagnostics")
    expect(mdLayoutPartialErr).toContain('IncomeStatement["div_err", "2024E"]')
    expect(mdLayoutPartialErr).not.toContain('Comps["msft_row", "ev"]')

    // showIds: false omits synthetic Row column and inline IDs
    const mdNoIds = compiled.toMarkdown("values", { showIds: false })
    expect(mdNoIds).not.toContain("| Row |")
    expect(mdNoIds).toContain("| c1 | Col Two |")
    expect(mdNoIds).not.toContain("[msft_row]")
    expect(mdNoIds).toContain("| MSFT | Microsoft | #NUM! |")

    // Filtered runtime errors & empty sheet
    const mdValOnly = compiled.toMarkdown({ sheets: ["Valuation"] })
    expect(mdValOnly).toContain("| Errors: 2 | Warnings: 3\n")
    expect(mdValOnly).toContain("## Runtime Errors")
    expect(mdValOnly).toContain('Comps["msft_row", "ev"]')
    expect(mdValOnly).not.toContain("IncomeStatement")

    const mdNotesOnly = compiled.toMarkdown({ sheets: ["Notes"] })
    expect(mdNotesOnly).toContain("| Errors: 2 | Warnings: 3\n")
    expect(mdNotesOnly).not.toContain("## Runtime Errors")
    expect(mdNotesOnly).toContain("## Sheet: Notes\n\n_(no tables)_\n")

    // Union + dedup + canonical declaration order
    const mdUnion = compiled.toMarkdown({
      sheets: ["Valuation", "Valuation"],
      tables: ["Comps", "PureMeasures", "PureMeasures"],
    })
    expect(mdUnion.split("### `Comps`").length - 1).toBe(1)
    expect(mdUnion.split("### `PureMeasures`").length - 1).toBe(1)
    expect(mdUnion).not.toContain("### `IncomeStatement`")
    expect(mdUnion.indexOf("## Sheet: Financials")).toBeLessThan(
      mdUnion.indexOf("## Sheet: Valuation")
    )

    // Empty allowlists emit only the model header
    const expectedHeaderOnly =
      "# ParityModel\nSheets: 3 | Tables: 3 | Cells: 25 (9 inputs, 6 formulas, 9 descriptors, 1 empty) | Errors: 2 | Warnings: 3\n"
    expect(compiled.toMarkdown({ sheets: [] })).toBe(expectedHeaderOnly)
    expect(compiled.toMarkdown({ tables: [] })).toBe(expectedHeaderOnly)
    expect(compiled.toMarkdown({ sheets: [], tables: [] })).toBe(
      expectedHeaderOnly
    )
    expect(compiled.toMarkdown("layout", { sheets: [] })).toBe(
      expectedHeaderOnly
    )
    expect(compiled.toMarkdown("layout", { tables: [] })).toBe(
      expectedHeaderOnly
    )

    // Strict sheet/table not-found errors
    expect(() => compiled.toMarkdown({ sheets: ["UnknownSheet"] })).toThrow(
      InspectionError
    )
    expect(() => compiled.toMarkdown({ tables: ["UnknownTable"] })).toThrow(
      InspectionError
    )
    expect(() =>
      compiled.toMarkdown("layout", { sheets: ["UnknownSheet"] })
    ).toThrow(InspectionError)
    expect(() =>
      compiled.toMarkdown("layout", { tables: ["UnknownTable"] })
    ).toThrow(InspectionError)

    // Scenario 8: Invalid detail throws SpecificationError
    const untypedModel: {
      toMarkdown(arg: string | { detail: string }): string
    } = compiled
    for (const badArg of ["summary", { detail: "unknown" }]) {
      let caught: unknown = null
      try {
        untypedModel.toMarkdown(badArg)
      } catch (err: unknown) {
        caught = err
      }
      expect(caught).toBeInstanceOf(SpecificationError)
      const expectedDetail = typeof badArg === "string" ? badArg : badArg.detail
      if (caught instanceof Error) {
        expect(caught.message).toBe(
          `Invalid detail mode '${expectedDetail}'. Expected one of 'values', 'index', 'layout'.`
        )
      }
    }

    // Disposed model throws F8Error before detail validation
    compiled.dispose()
    expect(() => compiled.errors()).toThrow(F8Error)
    expect(() => untypedModel.toMarkdown("summary")).toThrow(F8Error)
  })

  it('toMarkdown("layout") grid lanes, width inflation, and auto chrome metadata', () => {
    const model = new Model({ name: "LayoutEndToEnd" })
    const dash = model.addSheet("Dashboard", {
      layout: "grid",
      colWidth: 12.0,
    })

    const t1 = dash.addTable("T1", "Top Left")
    t1.addColumn("item", { role: "descriptor", header: "Item" })
    t1.addColumn("v1", { header: "V1", format: "currency", decimals: 1 })
    t1.addRow("r1", { cells: { item: "Revenue", v1: 123_456_789.0 } })

    const t2 = dash.addTable("T2", "Bottom Left")
    t2.addColumn("item", { role: "descriptor", header: "Item" })
    t2.addColumn("v1", { header: "V1", format: "currency", decimals: 1 })
    t2.addRow("r1", { cells: { item: "Cost", v1: 50.0 } })

    const t3 = dash.addTable("T3", "Right Tall")
    t3.addColumn("item", { role: "descriptor", header: "Item" })
    t3.addColumn("v1", { header: "V1" })
    for (let idx = 1; idx <= 11; idx++) {
      t3.addRow(`r${idx}`, { cells: { item: `Row ${idx}`, v1: idx } })
    }
    dash.setBands([{ lanes: [{ tables: [t1, t2] }, { tables: [t3] }] }])

    const autoSheet = model.addSheet("Detail", {
      freezePanes: { row: 6, col: 2 },
      showGridlines: true,
      tabColor: "#1F4E79",
    })
    const tbl = autoSheet.addTable("Notes", "Notes Table", {
      subtitle: ["Line 1", "Line 2"],
      collapsible: true,
    })
    tbl.addColumn("item", { role: "descriptor", header: "Item" })
    tbl.addColumn("val", { group: "Grp", header: "Val" })
    tbl.addRow("r1", { cells: { item: "Multi\nLine", val: 10.0 } })

    const oneRow = autoSheet.addTable("Single", "", { collapsible: true })
    oneRow.addColumn("v")
    oneRow.addRow("r1", { cells: { v: 1.0 } })

    const compiled = model.compile()
    try {
      const md = compiled.toMarkdown("layout")
      expect(md).toContain("Layout: grid (W=15, base=12)")
      expect(md).toContain("  - Lane B..C (")
      expect(md).toContain("empty_below:")
      expect(md).toContain("    - `T1` ")
      expect(md).toContain("    - `T2` ")
      expect(md).toContain("    - `T3` ")
      expect(md).toContain(
        "| Freeze: C7 (R1:R6, A..B) | Gridlines: on | Tab: #1F4E79\n"
      )
      expect(md).toContain("sub:2 hdr:")
      expect(md).toContain("(grouped)")
      expect(md).toContain("collapsible | cols:")
      expect(md).toContain("| wrap:1\n")
      const singleLine = md
        .split("\n")
        .find((line) => line.includes("`Single`"))
      expect(singleLine).toBeDefined()
      expect(singleLine).toContain("untitled hdr:none body:")
      expect(singleLine).not.toContain("collapsible")
    } finally {
      compiled.dispose()
    }

    // Subtitle overflow indicator & grid descriptor req:W (cliff spill + lane-coupling victim)
    const diagModel = new Model({ name: "LayoutDiag" })
    const gridSheet = diagModel.addSheet("Grid", {
      layout: "grid",
      colWidth: 12.0,
    })

    const culprit = gridSheet.addTable("Culprit", "Culprit Table", {
      subtitle:
        "A long single-line subtitle that clearly overflows the narrow panel width",
    })
    culprit.addColumn("item", { role: "descriptor", header: "Item" })
    culprit.addColumn("val", { header: "Val" })
    culprit.addRow("r1", { cells: { item: "A".repeat(24), val: 1.0 } })

    const victim = gridSheet.addTable("Victim", "Victim Table", {
      subtitle: "($ in M)",
    })
    victim.addColumn("item", { role: "descriptor", header: "Item" })
    victim.addColumn("val", { header: "Val" })
    victim.addRow("r1", { cells: { item: "Revenue", val: 2.0 } })

    const diagCompiled = diagModel.compile()
    try {
      const diagMd = diagCompiled.toMarkdown("layout")
      expect(diagMd).toContain("## Diagnostics")
      expect(diagMd).toContain("SUBTITLE_OVERFLOW")
      const culpritLine = diagMd
        .split("\n")
        .find((line) => line.includes("`Culprit` ["))
      const victimLine = diagMd
        .split("\n")
        .find((line) => line.includes("`Victim` ["))
      expect(culpritLine).toContain("sub:1(73ch>w)")
      expect(culpritLine).toContain(
        "cols: desc B..D(3c, req:25), measure E(1c)"
      )
      expect(victimLine).toContain("sub:1 hdr:")
      expect(victimLine).not.toContain("ch>w")
      expect(victimLine).toContain("cols: desc B..D(3c, req:8), measure E(1c)")
    } finally {
      diagCompiled.dispose()
    }
  })

  it("Scenario 9: TableAuditor.toMarkdown compact mode and backward compatibility", () => {
    const compiled = buildParityModel()
    const inc = compiled.table("IncomeStatement")

    const views: readonly TableViewMode[] = [
      "values",
      "formulas",
      "expr",
      "addresses",
    ]
    for (const view of views) {
      const padded = inc.toMarkdown(view)
      const compact = inc.toMarkdown(view, { compact: true })
      expect(padded).toBe(inc.toMarkdown(view, { compact: false }))
      expect(compact.length).toBeLessThan(padded.length)

      const compactLines = compact.split("\n")
      expect(compactLines[1]).toBe("| :--- | ---: | ---: |")
      expect(padded.split("\n")[1]).not.toBe(compactLines[1])
    }

    const compactValues = inc.toMarkdown("values", {
      showIds: true,
      compact: true,
    })
    expect(compactValues).toBe(
      [
        "| Line Item [line_item] | Historical: 2023A [y2023a] | 2024E |",
        "| :--- | ---: | ---: |",
        "| **Revenue & Margin** | | |",
        "| Revenue | $100.0 | $115.0 |",
        "|   Cost \\| Goods Sold [cogs] | $40.0 | $44.0 |",
        "| Memo [sparse] | $5.0 | — |",
        "| **Gross Profit [gross_profit]** | **$60.0** | **$71.0** |",
        "| **Checks \\| Errors** | | |",
        "| **Net \\| Check [div_err]** | **$10.0** | **#DIV/0!** |",
        "",
      ].join("\n")
    )

    const compactFormulas = inc.toMarkdown("formulas", { compact: true })
    expect(compactFormulas).toContain("| Revenue | $100.0 | =C9*1.15 |")
    expect(compactFormulas).toContain("| Memo | $5.0 | |")
  })

  it('supports style: "bold" across rows, columns, cells, and Markdown rendering', () => {
    const model = new Model({ name: "BoldModel" })
    const sheet = model.addSheet("Summary")
    const tbl = sheet.addTable("KPIs", "Key Metrics", { currency: "USD" })
    tbl.addColumn("item", { role: "descriptor", header: "Metric" })
    tbl.addColumn("base", {
      header: "Base Case",
      style: "bold",
    })
    tbl.addColumn("upside", { header: "Upside" })

    tbl.addRow("rev", {
      format: "currency",
      cells: {
        item: "Revenue",
        base: new Cell({ value: 100.0, style: "bold" }),
        upside: 120.0,
      },
    })
    tbl.addRow("margin", {
      style: "bold",
      format: "percentage",
      cells: { item: "EBITDA Margin", base: 0.25, upside: 0.28 },
    })
    tbl.addRow("ebitda", {
      style: "subtotal",
      format: "currency",
      cells: { item: "EBITDA", base: 25.0, upside: 34.0 },
    })
    tbl.addRow("net_income", {
      style: "total",
      format: "currency",
      cells: { item: "Net Income", base: 18.0, upside: 24.0 },
    })

    const compiled = model.compile()
    try {
      const inspected = compiled.inspectTable("KPIs")
      expect(inspected.columns[1]?.style).toBe("bold")
      expect(inspected.rows[1]?.style).toBe("bold")

      const mdValues = compiled.toMarkdown("values", { showIds: false })
      expect(mdValues).toContain("| Revenue | $100 | $120 |\n")
      expect(mdValues).toContain(
        "| **EBITDA Margin** | **25.0%** | **28.0%** |\n"
      )
      expect(mdValues).toContain("| **EBITDA** | **$25** | **$34** |\n")
      expect(mdValues).toContain("| **Net Income** | **$18** | **$24** |\n")

      const mdIndex = compiled.toMarkdown("index")
      expect(mdIndex).toContain("- `margin`: EBITDA Margin\n")
      expect(mdIndex).not.toContain("(bold)")
      expect(mdIndex).not.toContain("**`margin`**")
      expect(mdIndex).toContain("- **`ebitda`** (subtotal)\n")
      expect(mdIndex).toContain("- **`net_income`**: Net Income (total)\n")

      const auditorCompact = compiled
        .table("KPIs")
        .toMarkdown("values", { compact: true })
      expect(auditorCompact).toContain("| Revenue | $100 | $120 |\n")
      expect(auditorCompact).toContain(
        "| **EBITDA Margin** | **25.0%** | **28.0%** |\n"
      )

      const xlsx = compiled.emitWorkbook()
      expect(xlsx[0]).toBe(0x50)
      expect(xlsx[1]).toBe(0x4b)
    } finally {
      compiled.dispose()
    }
  })

  it('Band/Lane toMarkdown("layout") cross-language golden parity (Scenario 9)', () => {
    const EXPECTED_FULL = [
      "# BandLaneParity",
      "Sheets: 3 | Tables: 9 | Cells: 25 (15 inputs, 0 formulas, 10 descriptors, 0 empty) | Errors: 0 | Warnings: 0",
      "",
      "## Sheet: DashAuto",
      "Layout: auto | Bounds: B2:F26 (25r x 5c, w:60)",
      "Columns: A:2, B..F:12",
      "",
      "- Band 1 (R2:R11, 10r x cols B..F, w:60):",
      "  - Lane B..D (3c, w:36, R2:R11 = 10r, table_gap:1r):",
      "    - `TL` [B2:C5] 4r x 2c (w:24) | title->D (+1 empty) hdr:R4 body:R5 | cols: desc B(1c), measure C(1c)",
      "    - `BL` [B7:D11] 5r x 3c (w:36) | hdr:R9 body:R10:R11 | cols: desc B(1c), measure C..D(2c)",
      "  - Lane E..F (2c, w:24, gap:0c, R2:R5 = 4r, empty_below:R6:R11 (6r)):",
      "    - `TR` [E2:F5] 4r x 2c (w:24) | hdr:R4 body:R5 | cols: desc E(1c), measure F(1c)",
      "- Band 2 (R12:R20, 9r x cols B..C, w:24, gap:0r, right_empty:D..F (3c, w:36), table_gap:1r):",
      "  - `S1` [B12:C15] 4r x 2c (w:24) | title->F (+3 empty) hdr:R14 body:R15 | cols: desc B(1c), measure C(1c)",
      "  - `S2` [B17:C20] 4r x 2c (w:24) | title->F (+3 empty) hdr:R19 body:R20 | cols: desc B(1c), measure C(1c)",
      "- Band 3 (R23:R26, 4r x cols B..E, w:48, gap:2r, right_empty:F (1c, w:12)):",
      "  - `Footer` [B23:E26] 4r x 4c (w:48) | title->F (+1 empty) hdr:R25 body:R26 | cols: desc B(1c), measure C..E(3c)",
      "",
      "## Sheet: DashGrid",
      "Layout: grid (W=12) | Bounds: B2:G11 (10r x 6c, w:72)",
      "Columns: A:2, B..G:12",
      "",
      "- Band 1 (R2:R5, 4r x cols B..G, w:72):",
      "  - Lane B..D (3c, w:36, R2:R5 = 4r):",
      "    - `GL` [B2:D5] 4r x 3c (w:36) | hdr:R4 body:R5 | cols: desc B..C(2c, req:19), measure D(1c)",
      "  - Lane F..G (2c, w:24, gap:1c (E, w:12), R2:R5 = 4r):",
      "    - `GR` [F2:G5] 4r x 2c (w:24) | hdr:R4 body:R5 | cols: desc F(1c), measure G(1c)",
      "- Band 2 (R8:R11, 4r x cols B..E, w:48, gap:2r, right_empty:F..G (2c, w:24)):",
      "  - `GB` [B8:E11] 4r x 4c (w:48) | title->G (+2 empty) hdr:R10 body:R11 | cols: desc B..C(2c, req:6), measure D..E(2c)",
      "",
      "## Sheet: EmptyNotes",
      "",
      "_(no tables)_",
      "",
    ].join("\n")

    const EXPECTED_PARTIAL = [
      "# BandLaneParity",
      "Sheets: 3 | Tables: 9 | Cells: 25 (15 inputs, 0 formulas, 10 descriptors, 0 empty) | Errors: 0 | Warnings: 0",
      "",
      "## Sheet: DashAuto",
      "Layout: auto | Bounds: B2:F26 (25r x 5c, w:60)",
      "Columns: A:2, B..F:12",
      "",
      "- Band 1 (R2:R11, 10r x cols B..F, w:60):",
      "  - Lane B..D (3c, w:36, R2:R11 = 10r, table_gap:1r):",
      "    - `TL` (context) [B2:C5] 4r x 2c (w:24) | title->D (+1 empty) hdr:R4 body:R5 | cols: desc B(1c), measure C(1c)",
      "    - `BL` [B7:D11] 5r x 3c (w:36) | hdr:R9 body:R10:R11 | cols: desc B(1c), measure C..D(2c)",
      "  - Lane E..F (2c, w:24, gap:0c, R2:R5 = 4r, empty_below:R6:R11 (6r)):",
      "    - `TR` (context) [E2:F5] 4r x 2c (w:24) | hdr:R4 body:R5 | cols: desc E(1c), measure F(1c)",
      "- Band 2 (R12:R20, 9r x cols B..C, w:24, gap:0r, right_empty:D..F (3c, w:36), table_gap:1r):",
      "  - `S1` (context) [B12:C15] 4r x 2c (w:24) | title->F (+3 empty) hdr:R14 body:R15 | cols: desc B(1c), measure C(1c)",
      "  - `S2` (context) [B17:C20] 4r x 2c (w:24) | title->F (+3 empty) hdr:R19 body:R20 | cols: desc B(1c), measure C(1c)",
      "- Band 3 (R23:R26, 4r x cols B..E, w:48, gap:2r, right_empty:F (1c, w:12)):",
      "  - `Footer` (context) [B23:E26] 4r x 4c (w:48) | title->F (+1 empty) hdr:R25 body:R26 | cols: desc B(1c), measure C..E(3c)",
      "",
      "## Sheet: DashGrid",
      "Layout: grid (W=12) | Bounds: B2:G11 (10r x 6c, w:72)",
      "Columns: A:2, B..G:12",
      "",
      "- Band 1 (R2:R5, 4r x cols B..G, w:72):",
      "  - Lane B..D (3c, w:36, R2:R5 = 4r):",
      "    - `GL` (context) [B2:D5] 4r x 3c (w:36) | hdr:R4 body:R5 | cols: desc B..C(2c, req:19), measure D(1c)",
      "  - Lane F..G (2c, w:24, gap:1c (E, w:12), R2:R5 = 4r):",
      "    - `GR` [F2:G5] 4r x 2c (w:24) | hdr:R4 body:R5 | cols: desc F(1c), measure G(1c)",
      "- Band 2 (R8:R11, 4r x cols B..E, w:48, gap:2r, right_empty:F..G (2c, w:24)):",
      "  - `GB` (context) [B8:E11] 4r x 4c (w:48) | title->G (+2 empty) hdr:R10 body:R11 | cols: desc B..C(2c, req:6), measure D..E(2c)",
      "",
    ].join("\n")

    const model = new Model({ name: "BandLaneParity" })
    const addSample = (
      sheet: ReturnType<Model["addSheet"]>,
      tid: string,
      title: string,
      descVal: string,
      measureCols: number,
      rows: number
    ) => {
      const t = sheet.addTable(tid, title)
      t.addColumn("item", { role: "descriptor", header: "Item" })
      for (let c = 1; c <= measureCols; c++) {
        t.addColumn(`m${c}`, { header: `M${c}` })
      }
      for (let r = 1; r <= rows; r++) {
        const cells: Record<string, string | number> = { item: descVal }
        for (let c = 1; c <= measureCols; c++) {
          cells[`m${c}`] = r * 10 + c
        }
        t.addRow(`r${r}`, { cells })
      }
      return t
    }

    const dashAuto = model.addSheet("DashAuto")
    const tl = addSample(dashAuto, "TL", "Top Left", "Short", 1, 1)
    const bl = addSample(dashAuto, "BL", "Bottom Left", "Short", 2, 2)
    const tr = addSample(dashAuto, "TR", "Top Right", "Short", 1, 1)
    const s1 = addSample(dashAuto, "S1", "Stack One", "Short", 1, 1)
    const s2 = addSample(dashAuto, "S2", "Stack Two", "Short", 1, 1)
    const footer = addSample(dashAuto, "Footer", "Footer", "Short", 3, 1)
    dashAuto.setBands([
      {
        lanes: [{ tables: [tl, bl], tableGap: 1 }, { tables: [tr] }],
        laneGap: 0,
      },
      { lanes: [{ tables: [s1, s2], tableGap: 1 }], gap: 0 },
      footer,
    ])

    const dashGrid = model.addSheet("DashGrid", {
      layout: "grid",
      colWidth: 12.0,
    })
    const gl = addSample(
      dashGrid,
      "GL",
      "Grid Left",
      "Eighteen Char Desc",
      1,
      1
    )
    const gr = addSample(dashGrid, "GR", "Grid Right", "Short", 1, 1)
    const gb = addSample(dashGrid, "GB", "Grid Bottom", "Short", 2, 1)
    dashGrid.setBands([{ lanes: [{ tables: [gl] }, { tables: [gr] }] }, gb])

    model.addSheet("EmptyNotes")

    const compiled = model.compile()
    try {
      expect(compiled.toMarkdown("layout")).toBe(EXPECTED_FULL)
      expect(compiled.toMarkdown("layout", { tables: ["BL", "GR"] })).toBe(
        EXPECTED_PARTIAL
      )
    } finally {
      compiled.dispose()
    }
  })

  it("applies typed unit suffixes only to finite non-date numbers across CompiledModel, RecomputedModel, and TableAuditor (including post-dispose)", () => {
    const theme = defaultTheme()
    const numFmts = theme["number_formats"]
    if (
      typeof numFmts === "object" &&
      numFmts !== null &&
      "defaults" in numFmts &&
      typeof numFmts.defaults === "object" &&
      numFmts.defaults !== null
    ) {
      Reflect.set(numFmts.defaults, "currency_decimals", 2)
    }

    const model = new Model({ name: "UnitSuffixSafety", theme })
    const sheet = model.addSheet("S1")
    const t = sheet.addTable("T", "T", { currency: "USD" })
    t.addColumn("item", { role: "descriptor", header: "Item" })
    t.addColumn("curr", { header: "Curr", format: "currency" })
    t.addColumn("dt", { header: "Date", format: "date" })

    t.addRow("pos", {
      cells: { item: "Revenue (Net)", curr: 100.0, dt: 45657.0 },
    })
    t.addRow("neg", {
      cells: { item: "Loss (Gross)", curr: -50.0, dt: -1.0 },
    })
    t.addRow("near_zero_neg", {
      cells: {
        item: "Near Zero",
        curr: new Cell({ value: -0.001, decimals: 0 }),
        dt: 0,
      },
    })
    t.addRow("non_num", {
      cells: { item: "Flags", curr: new Cell({ expr: "1 / 0" }), dt: true },
    })
    t.addRow("blank", {
      cells: { item: "Blank", curr: null, dt: null },
    })

    const compiled = model.compile()
    const recomputed = compiled.recompute({ 'T["neg", "curr"]': -75.0 })
    const auditor = compiled.table("T")
    const standaloneAuditor = new TableAuditor(compiled.inspectTable("T"))

    try {
      expect(compiled.formatted("T", "pos", "item", { unit: "M" })).toBe(
        "Revenue (Net)"
      )
      expect(recomputed.formatted("T", "pos", "item", { unit: "M" })).toBe(
        "Revenue (Net)"
      )
      expect(auditor.formatted("pos", "item", { unit: "M" })).toBe(
        "Revenue (Net)"
      )
      expect(standaloneAuditor.formatted("pos", "item", { unit: "M" })).toBe(
        "Revenue (Net)"
      )

      expect(compiled.formatted("T", "non_num", "curr", { unit: "M" })).toBe(
        "#DIV/0!"
      )
      expect(recomputed.formatted("T", "non_num", "curr", { unit: "M" })).toBe(
        "#DIV/0!"
      )
      expect(auditor.formatted("non_num", "curr", { unit: "M" })).toBe(
        "#DIV/0!"
      )
      expect(compiled.formatted("T", "non_num", "dt", { unit: "M" })).toBe(
        "TRUE"
      )
      expect(auditor.formatted("non_num", "dt", { unit: "M" })).toBe("TRUE")
      expect(compiled.formatted("T", "pos", "dt", { unit: "M" })).toBe(
        "2024-12-31"
      )
      expect(auditor.formatted("pos", "dt", { unit: "M" })).toBe("2024-12-31")
      expect(compiled.formatted("T", "neg", "dt", { unit: "M" })).toBe("#NUM!")
      expect(auditor.formatted("neg", "dt", { unit: "M" })).toBe("#NUM!")
      expect(
        compiled.formatted("T", "near_zero_neg", "dt", { unit: "M" })
      ).toBe("1900-01-00")
      expect(compiled.formatted("T", "blank", "curr", { unit: "M" })).toBe("")
      expect(auditor.formatted("blank", "curr", { unit: "M" })).toBe("")

      expect(compiled.formatted("T", "pos", "curr", { unit: "M" })).toBe(
        "$100.00M"
      )
      expect(auditor.formatted("pos", "curr", { unit: "M" })).toBe("$100.00M")
      expect(standaloneAuditor.formatted("pos", "curr", { unit: "M" })).toBe(
        "$100.00M"
      )
      expect(compiled.formatted("T", "neg", "curr", { unit: "M" })).toBe(
        "($50.00M)"
      )
      expect(auditor.formatted("neg", "curr", { unit: "M" })).toBe("($50.00M)")
      expect(standaloneAuditor.formatted("neg", "curr", { unit: "M" })).toBe(
        "($50.00M)"
      )
      expect(recomputed.formatted("T", "neg", "curr", { unit: "M" })).toBe(
        "($75.00M)"
      )
      expect(
        compiled.formatted("T", "near_zero_neg", "curr", { unit: "M" })
      ).toBe("$0M")
      expect(
        standaloneAuditor.formatted("near_zero_neg", "curr", { unit: "M" })
      ).toBe("$0M")
    } finally {
      recomputed.dispose()
      compiled.dispose()
    }

    // Both compiled.table() and standalone TableAuditor remain usable with custom theme format defaults after dispose()
    expect(auditor.formatted("pos", "curr", { unit: "M" })).toBe("$100.00M")
    expect(auditor.formatted("neg", "curr", { unit: "M" })).toBe("($50.00M)")
    expect(auditor.formatted("near_zero_neg", "curr", { unit: "M" })).toBe(
      "$0M"
    )
    expect(standaloneAuditor.formatted("pos", "curr", { unit: "M" })).toBe(
      "$100.00M"
    )
    expect(standaloneAuditor.formatted("neg", "curr", { unit: "M" })).toBe(
      "($50.00M)"
    )

    // Importing TableAuditor directly from dist/src/audit.js works without importing index.js first
    const auditModuleUrl = new URL("../../dist/src/audit.js", import.meta.url)
      .href
    const directOut = execFileSync(
      process.execPath,
      [
        "--input-type=module",
        "-e",
        `const { TableAuditor } = await import(${JSON.stringify(auditModuleUrl)});
         const a = new TableAuditor({
           tableId: "T",
           title: "T",
           subtitles: [],
           sheet: "S1",
           formatDefaults: { currencyDecimals: 2, numberDecimals: 0, percentageDecimals: 1, multipleDecimals: 1, basisPointsDecimals: 0 },
           columns: [{ id: "curr", group: null, headers: ["Curr"], isGutter: false, isDescriptor: false, style: "data", shade: null }],
           rows: [{ id: "neg", sectionTitle: null, isSectionHeader: false, isGutter: false, indent: 0, style: "data", shade: null }],
           cells: {
             'T["neg", "curr"]': {
               row: "neg",
               col: "curr",
               value: { Number: -50 },
               formattedValue: "($50.00)",
               isFormula: false,
               formulaExpr: null,
               excelFormula: null,
               physicalA1: "B3",
               format: "currency",
               decimals: null,
               currency: "usd"
             }
           }
         });
         process.stdout.write(a.formatted("neg", "curr", { unit: "M" }));`,
      ],
      { encoding: "utf-8" }
    )
    expect(directOut).toBe("($50.00M)")
  })

  it("rejects unknown option keys and non-object options on TableAuditor.toMarkdown and formatted", () => {
    const compiled = buildTestModel()
    try {
      const auditor = compiled.table("Performance")
      const untyped = auditor as unknown as {
        toMarkdown(arg1?: unknown, arg2?: unknown): string
        formatted(row: string, col: string, options?: unknown): string
      }

      const sparseRows: unknown[] = []
      sparseRows.length = 1
      for (const badMdOpt of [
        { bogus: 1 },
        { show_ids: true },
        { include_section_headers: false },
        { [Symbol("compact")]: true },
        123,
        null,
        false,
        [],
        new Date(0),
        { showIds: "false" },
        { compact: "false" },
        { includeSectionHeaders: "false" },
        { rows: "revenue" },
        { cols: "2023A" },
        { rows: [123] },
        { rows: sparseRows },
      ]) {
        expect(() => untyped.toMarkdown(badMdOpt)).toThrow(SpecificationError)
      }
      expect(() => untyped.toMarkdown("values", { view: "formulas" })).toThrow(
        SpecificationError
      )
      expect(() => untyped.toMarkdown("values", { bogus: 1 })).toThrow(
        SpecificationError
      )
      expect(() => untyped.toMarkdown("values", 123)).toThrow(
        SpecificationError
      )
      expect(() =>
        untyped.toMarkdown({ view: "values" }, { showIds: true })
      ).toThrow(SpecificationError)

      for (const badFmtOpt of [
        { units: "M" },
        { [Symbol("unit")]: "M" },
        { unit: 123 },
        { unit: null },
        "M",
        123,
        null,
        [],
        new Date(0),
      ]) {
        expect(() => untyped.formatted("revenue", "2024E", badFmtOpt)).toThrow(
          SpecificationError
        )
      }
    } finally {
      compiled.dispose()
    }
  })

  it("enforces maximum decimal precision bounds in WASM formatCellValue", () => {
    const makeSynthetic = (
      decimals: number | null,
      currencyDecimals: number
    ) => ({
      tableId: "T",
      title: "T",
      subtitles: [],
      sheet: "S1",
      formatDefaults: {
        currencyDecimals,
        numberDecimals: 0,
        percentageDecimals: 1,
        multipleDecimals: 1,
        basisPointsDecimals: 0,
      },
      columns: [
        {
          id: "c1",
          group: null,
          headers: ["C1"],
          isGutter: false,
          isDescriptor: false,
          style: "data" as const,
          shade: null,
        },
      ],
      rows: [
        {
          id: "r1",
          sectionTitle: null,
          isSectionHeader: false,
          isGutter: false,
          indent: 0,
          style: "data" as const,
          shade: null,
          note: null,
        },
      ],
      cells: {
        'T["r1", "c1"]': {
          row: "r1",
          col: "c1",
          value: { Number: 1.0 },
          formattedValue: null,
          isFormula: false,
          formulaExpr: null,
          excelFormula: null,
          physicalA1: "B2",
          format: "currency" as const,
          decimals,
          currency: "usd" as const,
          note: null,
        },
      },
    })

    // Boundary precision 14 succeeds
    const okAuditor = new TableAuditor(makeSynthetic(14, 0))
    expect(okAuditor.formatted("r1", "c1", { unit: "M" })).toBe(
      "$1.00000000000000M"
    )

    // Explicit cell decimals > 14 reject with SpecificationError (table = null)
    const badCellAuditor = new TableAuditor(makeSynthetic(15, 0))
    try {
      badCellAuditor.formatted("r1", "c1", { unit: "M" })
      expect.unreachable("Expected SpecificationError for decimals=15")
    } catch (err: unknown) {
      expect(err).toBeInstanceOf(SpecificationError)
      if (err instanceof SpecificationError) {
        expect(err.table).toBeNull()
        expect(err.message).toContain("maximum supported precision")
      }
    }

    // Out-of-bounds formatDefaults reject with SpecificationError (table = null)
    const badDefaultsAuditor = new TableAuditor(makeSynthetic(null, 15))
    try {
      badDefaultsAuditor.formatted("r1", "c1", { unit: "M" })
      expect.unreachable("Expected SpecificationError for currencyDecimals=15")
    } catch (err: unknown) {
      expect(err).toBeInstanceOf(SpecificationError)
      if (err instanceof SpecificationError) {
        expect(err.table).toBeNull()
        expect(err.message).toContain("maximum supported precision")
      }
    }
  })

  it("formats basis_points unscaled to match Excel number masks", () => {
    const model = new Model({ name: "BpsUnscaled" })
    const sheet = model.addSheet("Curve")
    const tbl = sheet.addTable("SpreadTable", "Spreads")
    tbl.addColumn("item", { role: "descriptor", header: "Metric" })
    tbl.addColumn("val", { header: "Spread", format: "basis_points" })
    tbl.addRow("pos", { cells: { item: "2s10s", val: 85 } })
    tbl.addRow("neg", { cells: { item: "5s30s", val: -25 } })
    tbl.addRow("dec", { decimals: 1, cells: { item: "OAS", val: 187.5 } })
    tbl.addRow("small", { cells: { item: "Tiny", val: 0.0085 } })

    const compiled = model.compile()
    try {
      const auditor = compiled.table("SpreadTable")
      const recomputed = compiled.recompute({
        'SpreadTable["pos", "val"]': 1250,
      })
      try {
        expect(compiled.formatted("SpreadTable", "pos", "val")).toBe("85 bps")
        expect(auditor.formatted("pos", "val")).toBe("85 bps")
        expect(recomputed.formatted("SpreadTable", "pos", "val")).toBe(
          "1,250 bps"
        )
        expect(compiled.formatted("SpreadTable", "neg", "val")).toBe("(25 bps)")
        expect(compiled.formatted("SpreadTable", "dec", "val")).toBe(
          "187.5 bps"
        )
        expect(compiled.formatted("SpreadTable", "small", "val")).toBe("0 bps")
      } finally {
        recomputed.dispose()
      }
    } finally {
      compiled.dispose()
    }
  })

  it("rejects non-finite decimals and non-finite or undefined formatDefaults in TableAuditor.formatted", () => {
    const makeSynthetic = (
      decimals: number | null,
      formatDefaults: {
        readonly currencyDecimals: number
        readonly numberDecimals: number
        readonly percentageDecimals: number
        readonly multipleDecimals: number
        readonly basisPointsDecimals: number
      }
    ) => ({
      tableId: "T",
      title: "T",
      subtitles: [],
      sheet: "S1",
      formatDefaults,
      columns: [
        {
          id: "c1",
          group: null,
          headers: ["C1"],
          isGutter: false,
          isDescriptor: false,
          style: "data" as const,
          shade: null,
        },
      ],
      rows: [
        {
          id: "r1",
          sectionTitle: null,
          isSectionHeader: false,
          isGutter: false,
          indent: 0,
          style: "data" as const,
          shade: null,
          note: null,
        },
      ],
      cells: {
        'T["r1", "c1"]': {
          row: "r1",
          col: "c1",
          value: { Number: 12.34 },
          formattedValue: null,
          isFormula: false,
          formulaExpr: null,
          excelFormula: null,
          physicalA1: "B2",
          format: "currency" as const,
          decimals,
          currency: "usd" as const,
          note: null,
        },
      },
    })

    const validDefaults = {
      currencyDecimals: 2,
      numberDecimals: 0,
      percentageDecimals: 1,
      multipleDecimals: 1,
      basisPointsDecimals: 0,
    }

    for (const badDec of [
      Number.NaN,
      Number.POSITIVE_INFINITY,
      Number.NEGATIVE_INFINITY,
    ]) {
      const auditor = new TableAuditor(makeSynthetic(badDec, validDefaults))
      expect(() => auditor.formatted("r1", "c1", { unit: "M" })).toThrow(
        SpecificationError
      )
    }

    for (const badDefaults of [
      { ...validDefaults, currencyDecimals: Number.NaN },
      { ...validDefaults, numberDecimals: Number.POSITIVE_INFINITY },
      {
        ...validDefaults,
        percentageDecimals: undefined as unknown as number,
      },
    ]) {
      const auditor = new TableAuditor(makeSynthetic(null, badDefaults))
      expect(() => auditor.formatted("r1", "c1", { unit: "M" })).toThrow(
        SpecificationError
      )
    }
  })

  it("exports '__proto__' row and column IDs safely across all TableAuditor.toDict() orients without prototype pollution", () => {
    const verifyAuditor = (compiled: CompiledModel): void => {
      const auditor = compiled.table("T")

      const records = auditor.toDict("records")
      expect(records).toHaveLength(2)
      const rec0 = records[0]
      expect(rec0).toBeDefined()
      if (rec0 !== undefined) {
        expect(Object.getPrototypeOf(rec0)).toBe(Object.prototype)
        expect(Object.hasOwn(rec0, "__proto__")).toBe(true)
        expect(Object.keys(rec0)).toEqual(["__proto__", "other"])
        expect(rec0["__proto__"]).toBe(42.0)
        expect(rec0.other).toBe(7.0)
      }

      const colDict = auditor.toDict("dict")
      expect(Object.getPrototypeOf(colDict)).toBe(Object.prototype)
      expect(Object.hasOwn(colDict, "__proto__")).toBe(true)
      expect(Object.keys(colDict)).toEqual(["__proto__", "other"])
      expect(colDict["__proto__"]).toEqual([42.0, 99.0])
      expect(colDict.other).toEqual([7.0, 8.0])

      const indexDict = auditor.toDict("index")
      expect(Object.getPrototypeOf(indexDict)).toBe(Object.prototype)
      expect(Object.hasOwn(indexDict, "__proto__")).toBe(true)
      expect(Object.keys(indexDict)).toEqual(["__proto__", "r2"])
      const protoRow = indexDict["__proto__"]
      expect(protoRow).toBeDefined()
      if (protoRow !== undefined) {
        expect(Object.getPrototypeOf(protoRow)).toBe(Object.prototype)
        expect(Object.hasOwn(protoRow, "__proto__")).toBe(true)
        expect(Object.keys(protoRow)).toEqual(["__proto__", "other"])
        expect(protoRow["__proto__"]).toBe(42.0)
        expect(protoRow.other).toBe(7.0)
      }

      const split = auditor.toDict("split")
      expect(split.columns).toEqual(["__proto__", "other"])
      expect(split.index).toEqual(["__proto__", "r2"])
      expect(split.data).toEqual([
        [42.0, 7.0],
        [99.0, 8.0],
      ])
    }

    // Via Table builder
    const model = new Model({ name: "ProtoAuditBuilder" })
    const tbl = model.addSheet("S1").addTable("T", "Proto")
    tbl.addColumn("__proto__", { header: "Proto" })
    tbl.addColumn("other", { header: "Other" })
    tbl.addRow("__proto__", { cells: { ["__proto__"]: 42.0, other: 7.0 } })
    tbl.addRow("r2", { cells: { ["__proto__"]: 99.0, other: 8.0 } })
    const fromBuilder = model.compile()
    try {
      expect(fromBuilder.num("T", "__proto__", "__proto__")).toBe(42.0)
      verifyAuditor(fromBuilder)
    } finally {
      fromBuilder.dispose()
    }

    // Via raw compile()
    const fromRaw = compile(
      {
        modelName: "ProtoAuditRaw",
        sheets: [{ name: "S1", bands: [{ lanes: [{ tables: ["T"] }] }] }],
      },
      [
        {
          id: "T",
          title: "Proto",
          columns: [
            { kind: "data", id: "__proto__", headers: ["Proto"] },
            { kind: "data", id: "other", headers: ["Other"] },
          ],
          rows: [
            {
              kind: "data",
              id: "__proto__",
              cells: { ["__proto__"]: 42.0, other: 7.0 },
            },
            {
              kind: "data",
              id: "r2",
              cells: { ["__proto__"]: 99.0, other: 8.0 },
            },
          ],
        },
      ]
    )
    try {
      expect(fromRaw.num("T", "__proto__", "__proto__")).toBe(42.0)
      verifyAuditor(fromRaw)
    } finally {
      fromRaw.dispose()
    }
    expect(Object.hasOwn(Object.prototype, "other")).toBe(false)
  })

  it("multi-descriptor parity and column permutations across CompiledModel and TableAuditor", () => {
    const model = new Model({ name: "MultiDescParity" })
    const sheet = model.addSheet("Main")
    const tbl = sheet.addTable("MultiDesc", "Multi Descriptor")
    tbl.addColumn("item", { role: "descriptor", header: "Item" })
    tbl.addColumn("unit", { role: "descriptor", header: "Unit" })
    tbl.addColumn("val", {
      role: "measure",
      header: "Value",
      format: "number",
      decimals: 0,
    })
    tbl.addColumn("m\n1", {
      role: "measure",
      header: "m 1",
      format: "number",
      decimals: 0,
    })

    tbl.addRow("revenue", {
      cells: {
        item: new Cell({ value: "  Revenue  ", indent: 2 }),
        unit: null,
        val: 100,
        "m\n1": 1,
      },
    })
    tbl.addRow("ws_sec", {
      cells: {
        item: new Cell({ value: "  Revenue  ", indent: 2 }),
        unit: "   ",
        val: 110,
        "m\n1": 2,
      },
    })
    tbl.addRow("ws_nl_sec", {
      cells: {
        item: new Cell({ value: "Line", indent: 1 }),
        unit: "  \n ",
        val: 120,
        "m\n1": 3,
      },
    })
    tbl.addRow("cogs_row", {
      cells: {
        item: new Cell({ value: "COGS", indent: 1 }),
        unit: "USD",
        val: 40,
        "m\n1": 4,
      },
    })
    tbl.addRow("empty_prim", {
      cells: {
        item: new Cell({ value: null, indent: 2 }),
        unit: null,
        val: 5,
        "m\n1": 5,
      },
    })
    tbl.addRow("bold_empty", {
      style: "total",
      cells: {
        item: new Cell({ value: null, indent: 1 }),
        unit: null,
        val: 10,
        "m\n1": 6,
      },
    })
    tbl.addRow("bold_both", {
      style: "total",
      cells: {
        item: new Cell({ value: "Total", indent: 1 }),
        unit: "$M",
        val: 150,
        "m\n1": 7,
      },
    })
    tbl.addRow("rev\n1", {
      cells: { item: "rev 1", unit: "EUR", val: 7, "m\n1": 8 },
    })

    const compiled = model.compile()
    try {
      const auditor = compiled.table("MultiDesc")
      for (const showIds of [false, true]) {
        const compiledLines = compiled
          .toMarkdown("values", { showIds })
          .split("\n")
          .filter((line) => line.startsWith("|"))
        const auditorCompact = auditor.toMarkdown("values", {
          showIds,
          compact: true,
        })
        expect(auditorCompact).toBe(`${compiledLines.join("\n")}\n`)
      }

      const expectedWithIds = [
        "| Item | Unit | Value [val] | m 1 |",
        "| :--- | :--- | ---: | ---: |",
        "|     Revenue | | 100 | 1 |",
        "|     Revenue [ws_sec] | | 110 | 2 |",
        "|   Line [ws_nl_sec] | | 120 | 3 |",
        "|   COGS [cogs_row] | USD | 40 | 4 |",
        "|     empty_prim | | 5 | 5 |",
        "|   **bold_empty** | | **10** | **6** |",
        "|   **Total [bold_both]** | **$M** | **150** | **7** |",
        "| rev 1 | EUR | 7 | 8 |",
      ]
      expect(
        auditor.toMarkdown("values", { showIds: true, compact: true })
      ).toBe(`${expectedWithIds.join("\n")}\n`)

      const paddedIds = auditor.toMarkdown("values", {
        showIds: true,
        compact: false,
      })
      const paddedLines = paddedIds.trimEnd().split("\n")
      expect(paddedIds).not.toContain("****")
      expect(paddedIds).not.toContain("USD [cogs_row]")
      expect(paddedIds).not.toContain("  USD")
      expect(paddedIds).not.toContain("  **$M**")
      expect(paddedLines[8]).toContain("**$M**")
      expect(paddedIds).not.toContain("rev 1 [rev 1]")
      expect(paddedLines[0]).not.toContain("m 1 [m 1]")

      // cols: ["unit", "val"] keeps auto-prepended "item" first
      const colsUnitVal = auditor
        .toMarkdown("values", {
          cols: ["unit", "val"],
          showIds: true,
          compact: true,
        })
        .trimEnd()
        .split("\n")
      expect(colsUnitVal[0]).toBe("| Item | Unit | Value [val] |")
      expect(colsUnitVal[5]).toBe("|   COGS [cogs_row] | USD | 40 |")
      expect(colsUnitVal[7]).toBe("|   **bold_empty** | | **10** |")

      // cols: ["unit", "item", "val"] makes "unit" first rendered descriptor
      const colsSwapped = auditor
        .toMarkdown("values", {
          cols: ["unit", "item", "val"],
          showIds: true,
          compact: true,
        })
        .trimEnd()
        .split("\n")
      expect(colsSwapped[0]).toBe("| Unit | Item | Value [val] |")
      expect(colsSwapped[2]).toBe("|     revenue | Revenue | 100 |")
      expect(colsSwapped[5]).toBe("|   USD [cogs_row] | COGS | 40 |")
      expect(colsSwapped[7]).toBe("|   **bold_empty** | | **10** |")
      expect(colsSwapped[8]).toBe(
        "|   **$M [bold_both]** | **Total** | **150** |"
      )

      // cols: ["val", "item"] auto-prepends unlisted "unit" before "val"
      const colsValItem = auditor
        .toMarkdown("values", {
          cols: ["val", "item"],
          showIds: true,
          compact: true,
        })
        .trimEnd()
        .split("\n")
      expect(colsValItem[0]).toBe("| Unit | Value [val] | Item |")
      expect(colsValItem[5]).toBe("|   USD [cogs_row] | 40 | COGS |")
    } finally {
      compiled.dispose()
    }

    // Single-descriptor table with cols: ["val", "item"]
    const oneDescModel = new Model({ name: "OneDescReordered" })
    const oneTbl = oneDescModel
      .addSheet("Main")
      .addTable("T", "Single Descriptor")
    oneTbl.addColumn("item", { role: "descriptor", header: "Item" })
    oneTbl.addColumn("val", {
      role: "measure",
      header: "Val",
      format: "number",
      decimals: 0,
    })
    oneTbl.addRow("r1", {
      cells: { item: new Cell({ value: "Sales", indent: 1 }), val: 10 },
    })
    oneTbl.addRow("r2", {
      cells: { item: new Cell({ value: null, indent: 2 }), val: 20 },
    })
    const oneCompiled = oneDescModel.compile()
    try {
      const reordered = oneCompiled
        .table("T")
        .toMarkdown("values", {
          cols: ["val", "item"],
          showIds: true,
          compact: true,
        })
        .trimEnd()
        .split("\n")
      expect(reordered).toEqual([
        "| Val | Item |",
        "| ---: | :--- |",
        "| 10 |   Sales [r1] |",
        "| 20 |     r2 |",
      ])
    } finally {
      oneCompiled.dispose()
    }
  })

  it("preserves caller rows order, duplicates, section transitions, and __proto__ safety", () => {
    const model = new Model({ name: "SectionTransitions" })
    const tbl = model.addSheet("Main").addTable("T", "Sections")
    tbl.addColumn("item", { role: "descriptor", header: "Item" })
    tbl.addColumn("val", {
      role: "measure",
      header: "Val",
      format: "number",
      decimals: 0,
    })

    tbl.addRow("intro", { cells: { item: "Intro", val: 1 } })
    tbl.addSectionHeader("Revenue")
    tbl.addRow("rev_a", { cells: { item: "Rev A", val: 10 } })
    tbl.addRow("rev_b", { cells: { item: "Rev B", val: 20 } })
    tbl.addSectionHeader("Unused")
    tbl.addSectionHeader("Costs")
    tbl.addRow("cogs", { cells: { item: "COGS", val: 5 } })
    tbl.addRow("opex", { cells: { item: "OpEx", val: 6 } })
    tbl.addSectionHeader("Costs")
    tbl.addRow("other_cost", { cells: { item: "Other Cost", val: 7 } })
    tbl.addRow("__proto__", { cells: { item: "Proto Row", val: 8 } })

    const compiled = model.compile()
    try {
      const auditor = compiled.table("T")
      for (const compact of [true, false]) {
        const bodyLabels = (rows: readonly string[]): string[] => {
          const lines = auditor
            .toMarkdown({ rows, includeSectionHeaders: true, compact })
            .trimEnd()
            .split("\n")
          expect(lines.length).toBeGreaterThanOrEqual(2)
          return lines.slice(2).map((line) => (line.split("|")[1] ?? "").trim())
        }

        expect(bodyLabels(["cogs", "rev_a"])).toEqual([
          "**Costs**",
          "COGS",
          "**Revenue**",
          "Rev A",
        ])
        expect(bodyLabels(["rev_a", "cogs", "rev_b"])).toEqual([
          "**Revenue**",
          "Rev A",
          "**Costs**",
          "COGS",
          "**Revenue**",
          "Rev B",
        ])
        expect(bodyLabels(["rev_a", "rev_a"])).toEqual([
          "**Revenue**",
          "Rev A",
          "Rev A",
        ])
        expect(bodyLabels(["cogs", "rev_a", "cogs"])).toEqual([
          "**Costs**",
          "COGS",
          "**Revenue**",
          "Rev A",
          "**Costs**",
          "COGS",
        ])
        expect(bodyLabels(["rev_a", "intro", "rev_b"])).toEqual([
          "**Revenue**",
          "Rev A",
          "Intro",
          "**Revenue**",
          "Rev B",
        ])
        expect(bodyLabels(["cogs", "other_cost"])).toEqual([
          "**Costs**",
          "COGS",
          "**Costs**",
          "Other Cost",
        ])
        expect(bodyLabels(["__proto__", "rev_a", "__proto__"])).toEqual([
          "**Costs**",
          "Proto Row",
          "**Revenue**",
          "Rev A",
          "**Costs**",
          "Proto Row",
        ])
        expect(bodyLabels([])).toEqual([])
      }
    } finally {
      compiled.dispose()
    }
  })

  it("validates cols array arguments in rowValues and rowNums before row lookup", () => {
    const model = new Model({ name: "ArrayValidation" })
    const tbl = model.addSheet("Main").addTable("T", "ArrayVal")
    tbl.addColumn("a", { header: "A" })
    tbl.addColumn("b", { header: "B" })
    tbl.addColumn("ab", { header: "AB" })
    tbl.addRow("r", { cells: { a: 1, b: 2, ab: 3 } })
    tbl.addRow("1", { cells: { a: 4, b: 5, ab: 6 } })
    tbl.addRow("r1", { cells: { a: 7, b: 8, ab: 9 } })

    const compiled = model.compile()
    try {
      const auditor = compiled.table("T")
      const sparse: string[] = []
      sparse[1] = "a"
      const badCols: unknown[] = ["ab", null, 123, {}, [123], sparse]

      for (const bad of badCols) {
        const castBad = bad as readonly string[]
        for (const fn of [
          () => auditor.rowValues("r1", castBad),
          () => auditor.rowValues("unknown_row", castBad),
          () => auditor.rowNums("r1", castBad),
          () => auditor.rowNums("unknown_row", castBad),
        ]) {
          try {
            fn()
            expect.unreachable("Expected SpecificationError")
          } catch (err: unknown) {
            expect(err).toBeInstanceOf(SpecificationError)
            expect(err).toBeInstanceOf(F8Error)
          }
        }
      }

      // Valid undefined / [] / arrays succeed; unknown IDs still throw InspectionError
      expect(auditor.rowValues("r1", undefined)).toEqual([7, 8, 9])
      expect(auditor.rowNums("r1", undefined)).toEqual([7, 8, 9])
      expect(auditor.rowValues("r1", [])).toEqual([])
      expect(auditor.rowNums("r1", [])).toEqual([])
      expect(auditor.rowValues("r1", ["ab"])).toEqual([9])
      expect(auditor.rowNums("r1", ["ab"])).toEqual([9])

      expect(() => auditor.rowValues("unknown_row", [])).toThrow(
        InspectionError
      )
      expect(() => auditor.rowNums("unknown_row", [])).toThrow(InspectionError)
      expect(() => auditor.rowValues("r1", ["unknown_col"])).toThrow(
        InspectionError
      )
      expect(() => auditor.rowNums("r1", ["unknown_col"])).toThrow(
        InspectionError
      )
    } finally {
      compiled.dispose()
    }
  })

  it("escapes GFM backslash runs before pipes identically across CompiledModel and TableAuditor", () => {
    const countUnescapedPipes = (line: string): number => {
      let unescaped = 0
      let backslashes = 0
      for (const ch of line) {
        if (ch === "\\") {
          backslashes += 1
        } else if (ch === "|") {
          if (backslashes % 2 === 0) {
            unescaped += 1
          }
          backslashes = 0
        } else {
          backslashes = 0
        }
      }
      return unescaped
    }

    const model = new Model({ name: "GfmEscape" })
    const tbl = model.addSheet("Main").addTable("Esc", "Escaping")
    tbl.addColumn("item", { role: "descriptor", header: "A\\|B" })
    tbl.addColumn("m1", { role: "measure", header: "C\\\\|D" })
    tbl.addSectionHeader("Sec\\|One\\\\|Two")
    tbl.addRow("r1", { cells: { item: "|", m1: "\\|" } })
    tbl.addRow("r2", { cells: { item: "A | B", m1: "A\\|B" } })
    tbl.addRow("r3", { cells: { item: "A\\\\|B", m1: "A\\|\\|B" } })
    tbl.addRow("r4", { cells: { item: "A\\\n|B", m1: "A\r\nB" } })
    tbl.addRow("r5", { cells: { item: "A\rB", m1: "A\\" } })
    tbl.addRow("r6", {
      cells: { item: "C:\\Users\\name", m1: 'T["a\\"b", "c"]' },
    })
    tbl.addRow("r7", {
      cells: {
        item: "Formula",
        m1: new Cell({ expr: 'IF(TRUE, "A\\\\|B", "x")' }),
      },
    })

    const compiled = model.compile()
    try {
      const auditor = compiled.table("Esc")
      const compiledTable = `${compiled
        .toMarkdown("values", { showIds: false })
        .split("\n")
        .filter((line) => line.startsWith("|"))
        .join("\n")}\n`
      const auditorCompact = auditor.toMarkdown("values", {
        showIds: false,
        compact: true,
      })
      expect(auditorCompact).toBe(compiledTable)

      expect(auditorCompact.trimEnd().split("\n")).toEqual([
        "| A\\\\\\|B | C\\\\\\\\\\|D |",
        "| :--- | ---: |",
        "| **Sec\\\\\\|One\\\\\\\\\\|Two** | |",
        "| \\| | \\\\\\| |",
        "| A \\| B | A\\\\\\|B |",
        "| A\\\\\\\\\\|B | A\\\\\\|\\\\\\|B |",
        "| A\\ \\|B | A B |",
        "| A B | A\\ |",
        '| C:\\Users\\name | T["a\\"b", "c"] |',
        "| Formula | A\\\\\\|B |",
      ])

      for (const modeMd of [
        auditorCompact,
        auditor.toMarkdown("values", { showIds: false, compact: false }),
        auditor.toMarkdown("expr", { showIds: false, compact: true }),
        auditor.toMarkdown("formulas", { showIds: false, compact: true }),
      ]) {
        for (const line of modeMd.trimEnd().split("\n")) {
          expect(countUnescapedPipes(line), `broken GFM row: ${line}`).toBe(3)
        }
      }

      const exprLines = auditor
        .toMarkdown("expr", { showIds: false, compact: true })
        .trimEnd()
        .split("\n")
      expect(exprLines.at(-1)).toBe(
        '| Formula | IF(TRUE, "A\\\\\\\\\\|B", "x") |'
      )
    } finally {
      compiled.dispose()
    }
  })

  it("handles empty and whitespace-padded section headers consistently across all renderers", () => {
    const model = new Model({ name: "SectionHeaderParity" })
    const sheet = model.addSheet("Main")

    const multi = sheet.addTable("Multi", "Multi")
    multi.addColumn("item", { role: "descriptor", header: "Item" })
    multi.addColumn("m1", {
      role: "measure",
      header: "M1",
      format: "number",
      decimals: 0,
    })
    multi.addSectionHeader("Revenue")
    multi.addRow("r1", { cells: { item: "Sales", m1: 10 } })
    multi.addSectionHeader("")
    multi.addRow("r_empty", { cells: { item: "Top1", m1: 20 } })
    multi.addSectionHeader("   ")
    multi.addRow("r_space", { cells: { item: "Top2", m1: 30 } })
    multi.addSectionHeader("\t")
    multi.addSectionHeader("  \r\n  ")
    multi.addRow("r_ws", { cells: { item: "Top3", m1: 40 } })
    multi.addSectionHeader(" Costs ")
    multi.addRow("r_cost", { cells: { item: "COGS", m1: 50 } })
    multi.addSectionHeader("A | B\nC")
    multi.addSectionHeader("A\\|B")
    multi.addRow("r_last", { cells: { item: "End", m1: 60 } })

    const single = sheet.addTable("Single", "Single")
    single.addColumn("m1", {
      role: "measure",
      header: "M1",
      format: "number",
      decimals: 0,
    })
    single.addSectionHeader("")
    single.addSectionHeader("   ")
    single.addSectionHeader("\t")
    single.addSectionHeader("  \r\n  ")
    single.addSectionHeader(" Costs ")
    single.addRow("r1", { cells: { m1: 1 } })

    const compiled = model.compile()
    try {
      for (const [tableId, cols] of [
        ["Multi", undefined],
        ["Single", ["m1"]],
      ] as const) {
        const compiledLines = compiled
          .toMarkdown("values", { tables: [tableId], showIds: false })
          .split("\n")
          .filter((line) => line.startsWith("|"))
        const auditor = compiled.table(tableId)
        const compactMd = auditor.toMarkdown("values", {
          ...(cols !== undefined ? { cols } : {}),
          compact: true,
        })
        const paddedMd = auditor.toMarkdown("values", {
          ...(cols !== undefined ? { cols } : {}),
          compact: false,
        })
        expect(compactMd).toBe(`${compiledLines.join("\n")}\n`)
        expect(compactMd).not.toContain("****")
        expect(paddedMd).not.toContain("****")
        expect(compactMd).not.toContain("** Costs **")
        expect(paddedMd).not.toContain("** Costs **")
      }

      expect(
        compiled
          .table("Single")
          .toMarkdown("values", { cols: ["m1"], compact: true })
          .trimEnd()
          .split("\n")
      ).toEqual([
        "| M1 |",
        "| ---: |",
        "| |",
        "| |",
        "| |",
        "| |",
        "| **Costs** |",
        "| 1 |",
      ])

      expect(
        compiled
          .table("Single")
          .toMarkdown("values", { cols: ["m1"], compact: false })
          .trimEnd()
          .split("\n")
          .slice(2, 7)
      ).toEqual(["| |", "| |", "| |", "| |", "| **Costs** |"])

      const indexMd = compiled.toMarkdown("index", { tables: ["Multi"] })
      expect(indexMd).not.toContain("****")
      expect(indexMd).toContain(
        [
          "- **Revenue**",
          "  - `r1`: Sales",
          "- `r_empty`: Top1",
          "- `r_space`: Top2",
          "- `r_ws`: Top3",
          "- **Costs**",
          "  - `r_cost`: COGS",
          "- **A | B C**",
          "- **A\\|B**",
          "  - `r_last`: End",
        ].join("\n")
      )
    } finally {
      compiled.dispose()
    }
  })
})
