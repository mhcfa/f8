import { inflateRawSync } from "node:zlib"

import { describe, expect, it } from "vitest"

import {
  Cell,
  cf,
  compile,
  defaultTheme,
  F8Error,
  Model,
  SpecificationError,
  type ConditionalFormatRuleInput,
  type ProjectManifestInput,
  type TableSpecInput,
} from "../src/index.js"

function readZipEntry(bytes: Uint8Array, targetName: string): string {
  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  const decoder = new TextDecoder("utf-8")

  let eocdOffset = -1
  for (let i = bytes.length - 22; i >= Math.max(0, bytes.length - 65557); i--) {
    if (view.getUint32(i, true) === 0x06054b50) {
      eocdOffset = i
      break
    }
  }
  if (eocdOffset === -1) {
    throw new Error("Invalid ZIP archive: EOCD not found")
  }

  const totalEntries = view.getUint16(eocdOffset + 10, true)
  let cdOffset = view.getUint32(eocdOffset + 16, true)

  for (let i = 0; i < totalEntries; i++) {
    const compressionMethod = view.getUint16(cdOffset + 10, true)
    const compressedSize = view.getUint32(cdOffset + 20, true)
    const fileNameLen = view.getUint16(cdOffset + 28, true)
    const extraLen = view.getUint16(cdOffset + 30, true)
    const commentLen = view.getUint16(cdOffset + 32, true)
    const localHeaderOffset = view.getUint32(cdOffset + 42, true)

    const fileName = decoder.decode(
      bytes.subarray(cdOffset + 46, cdOffset + 46 + fileNameLen)
    )
    if (fileName === targetName) {
      const localNameLen = view.getUint16(localHeaderOffset + 26, true)
      const localExtraLen = view.getUint16(localHeaderOffset + 28, true)
      const dataStart = localHeaderOffset + 30 + localNameLen + localExtraLen
      const rawSlice = bytes.subarray(dataStart, dataStart + compressedSize)
      const content =
        compressionMethod === 0 ? rawSlice : inflateRawSync(rawSlice)
      return decoder.decode(content)
    }

    cdOffset += 46 + fileNameLen + extraLen + commentLen
  }
  throw new Error(`Missing ZIP entry '${targetName}'`)
}

function extractDxfs(stylesXml: string): string[] {
  const start = stylesXml.indexOf("<dxfs")
  const end = stylesXml.indexOf("</dxfs>", start) + "</dxfs>".length
  const block = stylesXml.slice(start, end)
  const out: string[] = []
  let pos = 0
  for (;;) {
    const idx = block.indexOf("<dxf>", pos)
    if (idx === -1) {
      break
    }
    const close = block.indexOf("</dxf>", idx) + "</dxf>".length
    out.push(block.slice(idx, close))
    pos = close
  }
  return out
}

describe("Value-Based Conditional Formatting (TypeScript SDK)", () => {
  it("Scenario 1: stacked cell_compare rules with priority, stopIfTrue, and ToneStyleMode", () => {
    const model = new Model({ name: "Covenants" })
    const t = model
      .addSheet("Main")
      .addTable("Covenants", "Debt Covenants")
      .addColumn("metric", { role: "descriptor", header: "Metric" })
      .addColumn("y1", { header: "2024E", format: "multiple" })
      .addColumn("y2", { header: "2025E", format: "multiple" })
      .addColumn("y3", { header: "2026E", format: "multiple" })
      .addRow("dscr", {
        cells: { metric: "DSCR", y1: 1.05, y2: 1.22, y3: 1.5 },
        style: "total",
      })
      .addConditionalFormat({
        rows: "dscr",
        rule: cf.cellIs("less_than", 1.15, {
          tone: "negative",
          mode: "fill_only",
          stopIfTrue: true,
        }),
      })
      .addConditionalFormat({
        rows: "dscr",
        rule: cf.cellIs("less_than", 1.3, {
          tone: "warning",
          stopIfTrue: true,
        }),
      })
      .addConditionalFormat({
        rows: "dscr",
        rule: cf.cellIs("greater_than_or_equal", 1.3, {
          tone: "positive",
          mode: "text_only",
        }),
      })

    void t
    using compiled = model.compile()
    const xlsx = compiled.emitWorkbook()
    const sheetXml = readZipEntry(xlsx, "xl/worksheets/sheet1.xml")
    const stylesXml = readZipEntry(xlsx, "xl/styles.xml")

    const r1 =
      '<cfRule type="cellIs" dxfId="0" priority="1" stopIfTrue="1" operator="lessThan"><formula>1.15</formula></cfRule>'
    const r2 =
      '<cfRule type="cellIs" dxfId="1" priority="2" stopIfTrue="1" operator="lessThan"><formula>1.3</formula></cfRule>'
    const r3 =
      '<cfRule type="cellIs" dxfId="2" priority="3" operator="greaterThanOrEqual"><formula>1.3</formula></cfRule>'

    expect(sheetXml.indexOf(r1)).toBeGreaterThan(-1)
    expect(sheetXml.indexOf(r2)).toBeGreaterThan(sheetXml.indexOf(r1))
    expect(sheetXml.indexOf(r3)).toBeGreaterThan(sheetXml.indexOf(r2))

    const dxfs = extractDxfs(stylesXml)
    expect(dxfs).toHaveLength(3)
    expect(dxfs[0]).toContain('<bgColor rgb="FFFEE2E2"/>')
    expect(dxfs[0]).not.toContain("<font>")
    expect(dxfs[1]).toContain('<color rgb="FF92400E"/>')
    expect(dxfs[1]).toContain('<bgColor rgb="FFFEF3C7"/>')
    expect(dxfs[2]).toContain('<color rgb="FF166534"/>')
    expect(dxfs[2]).not.toContain("<fill>")
    for (const dxf of dxfs) {
      expect(dxf).not.toContain("<b/>")
      expect(dxf).not.toContain("<border")
      expect(dxf).not.toContain("<numFmt")
    }
  })

  it("Scenario 2: exact text quoting and NA() formula tolerance", () => {
    const model = new Model({ name: "TextFlags" })
    const t = model
      .addSheet("Main")
      .addTable("Flags", "Status Flags")
      .addColumn("item", { role: "descriptor", header: "Item" })
      .addColumn("status", { header: "Status" })
      .addColumn("metric", { header: "Metric" })
      .addRow("r1", { cells: { item: "A", status: "OK", metric: 1.5 } })
      .addRow("r2", {
        cells: {
          item: "B",
          status: "FAIL",
          metric: new Cell({ expr: "NA()" }),
        },
      })
      .addRow("r3", { cells: { item: "C", status: "", metric: 2.0 } })
      .addRow("r4", { cells: { item: "D", status: '"quoted"', metric: 2.5 } })
      .addRow("r5", { cells: { item: "E", status: "123", metric: 3.0 } })

    const rows = { start: "r1", stop: "r5" }
    t.addConditionalFormat({
      rows,
      cols: "status",
      rule: cf.cellIs("equal", "FAIL", { tone: "negative" }),
    })
    t.addConditionalFormat({
      rows,
      cols: "status",
      rule: cf.cellIs("equal", "", { tone: "neutral" }),
    })
    t.addConditionalFormat({
      rows,
      cols: "status",
      rule: cf.cellIs("equal", '"quoted"', { tone: "warning" }),
    })
    t.addConditionalFormat({
      rows,
      cols: "status",
      rule: cf.cellIs("not_equal", "123", { tone: "positive" }),
    })
    t.addConditionalFormat({
      rows,
      cols: "metric",
      rule: cf.cellIs("greater_than", 2.0, { tone: "positive" }),
    })

    using compiled = model.compile()
    const sheetXml = readZipEntry(
      compiled.emitWorkbook(),
      "xl/worksheets/sheet1.xml"
    )
    expect(sheetXml).toContain('<formula>"FAIL"</formula>')
    expect(sheetXml).toContain('<formula>""</formula>')
    expect(sheetXml).toContain('<formula>"""quoted"""</formula>')
    expect(sheetXml).toContain('<formula>"123"</formula>')
    expect(sheetXml).toContain("<formula>2</formula>")
  })

  it("Scenario 3: TwoColorScale & ThreeColorScale multi-range packing under grid layout and raw camelCase compile()", () => {
    const model = new Model({ name: "Sensitivity" })
    const sheet = model.addSheet("Grid", { layout: "grid", colWidth: 12.0 })
    const t = sheet
      .addTable("Matrix", "IRR Sensitivity")
      .addColumn("row_label", { role: "descriptor", header: "WACC" })
      .addColumn("c1", { header: "8x" })
      .addColumn("c2", { header: "9x" })
      .addColumnGutter()
      .addColumn("mid_note", { role: "descriptor", header: "Notes" })
      .addColumn("c3", { header: "10x" })
      .addColumn("c4", { header: "11x" })

    const longNote =
      "Extended narrative forcing multi-column descriptor overflow span"
    t.addRow("r1", {
      cells: {
        row_label: "7%",
        c1: 10.0,
        c2: 12.0,
        mid_note: longNote,
        c3: 14.0,
        c4: 16.0,
      },
    })
    t.addSectionHeader("Downside")
    t.addRow("r2", {
      cells: {
        row_label: "9%",
        c1: 6.0,
        c2: 8.0,
        mid_note: "Low",
        c3: 10.0,
        c4: null,
      },
    })

    t.addConditionalFormat({
      rows: ["r2", "r1"],
      cols: ["c4", "c1", "c3", "c2"],
      rule: cf.colorScale({
        palette: "diverging",
        direction: "low_is_good",
        min: cf.lowest(),
        mid: cf.number(-0.0),
        max: cf.highest(),
      }),
    })
    t.addConditionalFormat({
      rows: ["r1", "r2"],
      cols: ["c1", "c2", "c3", "c4"],
      rule: cf.colorScale({
        palette: "sequential",
        min: cf.percentile(10),
        max: cf.percentile(90),
      }),
    })
    t.addConditionalFormat({
      rows: "r1",
      cols: "c1",
      rule: cf.cellIs("greater_than", 1e-20, { tone: "positive" }),
    })

    using compiled = model.compile()
    const sheetXml = readZipEntry(
      compiled.emitWorkbook(),
      "xl/worksheets/sheet1.xml"
    )
    const auditor = compiled.table("Matrix")
    const expectedSqref = [
      `${auditor.address("r1", "c1")}:${auditor.address("r1", "c2")}`,
      `${auditor.address("r1", "c3")}:${auditor.address("r1", "c4")}`,
      `${auditor.address("r2", "c1")}:${auditor.address("r2", "c2")}`,
      `${auditor.address("r2", "c3")}:${auditor.address("r2", "c4")}`,
    ].join(" ")

    expect(sheetXml).toContain(
      `<conditionalFormatting sqref="${expectedSqref}">`
    )
    expect(sheetXml).toContain('<cfvo type="num" val="0"/>')
    expect(sheetXml).toContain(
      '<color rgb="FFBBF7D0"/><color rgb="FFFFFFFF"/><color rgb="FFFECACA"/>'
    )
    expect(sheetXml).toContain(
      '<cfvo type="percentile" val="10"/><cfvo type="percentile" val="90"/>'
    )
    expect(sheetXml).toContain("<formula>1E-20</formula>")

    // Raw compile() camelCase normalization (`conditionalFormats` + `stopIfTrue`)
    const manifest: ProjectManifestInput = {
      modelName: "RawCamelCase",
      sheets: [{ name: "Main", bands: [{ lanes: [{ tables: ["T"] }] }] }],
    }
    const tables: readonly TableSpecInput[] = [
      {
        id: "T",
        title: "T",
        columns: [{ kind: "data", id: "v", headers: ["Val"] }],
        rows: [{ kind: "data", id: "r1", cells: { v: 1.0 } }],
        conditionalFormats: [
          {
            rows: ["r1"],
            cols: ["v"],
            rule: {
              kind: "cell_compare",
              op: "less_than",
              value: { kind: "number", value: 2.0 },
              style: { tone: "negative", mode: "fill_only" },
              stopIfTrue: true,
            },
          },
        ],
      },
    ]
    using rawCompiled = compile(manifest, tables)
    const rawXml = readZipEntry(
      rawCompiled.emitWorkbook(),
      "xl/worksheets/sheet1.xml"
    )
    expect(rawXml).toContain('stopIfTrue="1" operator="lessThan"')
  })

  it("Scenario 4: defaultTheme, legacy theme compatibility, and custom theme overrides", () => {
    const theme = defaultTheme()
    expect(theme.conditional_formats).toEqual({
      positive: { fill: "#DCFCE7", text: "#166534" },
      negative: { fill: "#FEE2E2", text: "#991B1B" },
      warning: { fill: "#FEF3C7", text: "#92400E" },
      neutral: { fill: "#F5F5F5", text: "#525252" },
      diverging_low: "#FECACA",
      diverging_mid: "#FFFFFF",
      diverging_high: "#BBF7D0",
      sequential_low: "#FFFFFF",
      sequential_high: "#BFDBFE",
    })

    // Legacy theme without conditional_formats
    const legacyTheme: Record<string, unknown> = structuredClone(theme)
    delete legacyTheme.conditional_formats
    const legacyModel = new Model({ name: "Legacy", theme: legacyTheme })
    legacyModel
      .addSheet("Main")
      .addTable("T", "T")
      .addColumn("v", { header: "V" })
      .addRow("r1", { cells: { v: 1.0 } })
      .addConditionalFormat({
        rows: "r1",
        rule: cf.cellIs("less_than", 2.0, { tone: "negative" }),
      })
    using legacyCompiled = legacyModel.compile()
    expect(
      readZipEntry(legacyCompiled.emitWorkbook(), "xl/styles.xml")
    ).toContain('<bgColor rgb="FFFEE2E2"/>')

    // Custom theme override
    const customTheme = structuredClone(theme) as Record<string, unknown>
    const customCf = customTheme.conditional_formats as Record<string, unknown>
    customCf.negative = { fill: "#102030", text: "#405060" }
    customCf.diverging_high = "#708090"

    const customModel = new Model({ name: "Custom", theme: customTheme })
    customModel
      .addSheet("Main")
      .addTable("T", "T")
      .addColumn("v", { header: "V" })
      .addRow("r1", { cells: { v: 1.0 } })
      .addConditionalFormat({
        rows: "r1",
        rule: cf.cellIs("less_than", 2.0, { tone: "negative" }),
      })
      .addConditionalFormat({
        rows: "r1",
        rule: cf.colorScale({ palette: "diverging" }),
      })
    using customCompiled = customModel.compile()
    const customXlsx = customCompiled.emitWorkbook()
    expect(readZipEntry(customXlsx, "xl/styles.xml")).toContain(
      '<bgColor rgb="FF102030"/>'
    )
    expect(readZipEntry(customXlsx, "xl/styles.xml")).toContain(
      '<color rgb="FF405060"/>'
    )
    expect(readZipEntry(customXlsx, "xl/worksheets/sheet1.xml")).toContain(
      '<color rgb="FF708090"/>'
    )
  })

  it("Scenario 5: eager TS builder validation and WASM Pass 1 / post-Pass-4 error pass-through", () => {
    // Booleans rejected
    expect(() =>
      cf.cellIs("equal", true as unknown as number, { tone: "positive" })
    ).toThrow(
      /Conditional format threshold must be a finite number or string, got boolean/
    )
    expect(() => cf.number(false as unknown as number)).toThrow(
      /Scale anchor number must be a finite number, got boolean/
    )
    expect(() => cf.percentile(true as unknown as number)).toThrow(
      /Scale anchor percentile must be a finite number, got boolean/
    )

    // Raw numeric anchors rejected in cf.colorScale
    expect(() =>
      cf.colorScale({
        palette: "diverging",
        min: 0 as unknown as ReturnType<typeof cf.number>,
      })
    ).toThrow(/Color scale 'min' anchor must be a ScaleAnchor object/)
    expect(() =>
      cf.colorScale({
        palette: "diverging",
        mid: 50 as unknown as ReturnType<typeof cf.percentile>,
      })
    ).toThrow(/Color scale 'mid' anchor must be a ScaleAnchor object/)

    // Sequential rejects mid; slot rules; inverted bounds; ordering on text; UTF-16 length > 255
    expect(() =>
      cf.colorScale({
        palette: "sequential",
        mid: cf.percentile(50),
      } as unknown as Parameters<typeof cf.colorScale>[0])
    ).toThrow(/mid/)
    expect(() =>
      cf.colorScale({ palette: "diverging", min: cf.highest() })
    ).toThrow(/Scale anchor 'highest' is only valid on 'max', not 'min'/)
    expect(() =>
      cf.colorScale({ palette: "diverging", mid: cf.lowest() })
    ).toThrow(/Scale anchor 'lowest' is only valid on 'min', not 'mid'/)
    expect(() =>
      cf.colorScale({ palette: "diverging", max: cf.lowest() })
    ).toThrow(/Scale anchor 'lowest' is only valid on 'min', not 'max'/)
    expect(() =>
      cf.colorScale({
        palette: "diverging",
        min: cf.number(10),
        mid: cf.percentile(50),
        max: cf.number(5),
      })
    ).toThrow(/Inverted/)
    expect(() =>
      cf.cellIs("greater_than", "ABC", { tone: "positive" })
    ).toThrow(/Text threshold cannot use ordering operator 'greater_than'/)
    expect(() =>
      cf.cellIs("equal", "\u{1F600}".repeat(128), { tone: "positive" })
    ).toThrow(
      /Text threshold length \(256 UTF-16 code units\) exceeds Excel's maximum \(255\)/
    )
    expect(() => cf.percentile(101)).toThrow(
      /Scale anchor percentile must be in \[0, 100\]/
    )
    expect(() => cf.number(Number.NaN)).toThrow(
      /Scale anchor number must be finite/
    )

    // Null palette and anchors rejected eagerly (not coerced to default)
    expect(() =>
      cf.colorScale({
        palette: null as unknown as "diverging",
      })
    ).toThrow(/palette/)
    expect(() =>
      cf.colorScale({
        palette: "diverging",
        direction: null as unknown as "high_is_good",
      })
    ).toThrow(/direction/)
    expect(() =>
      cf.colorScale({
        palette: "diverging",
        min: null as unknown as ReturnType<typeof cf.lowest>,
      })
    ).toThrow(/min/)

    // Unknown keys on cf options
    expect(() =>
      cf.cellIs("equal", 1, {
        tone: "positive",
        bold: true,
      } as unknown as Parameters<typeof cf.cellIs>[2])
    ).toThrow(/Unknown/)
    expect(() =>
      cf.colorScale({
        palette: "diverging",
        extra: 1,
      } as unknown as Parameters<typeof cf.colorScale>[0])
    ).toThrow(/Unknown/)

    // Table.addConditionalFormat eager checks
    const model = new Model({ name: "Validation" })
    const noMeasure = model
      .addSheet("NoM")
      .addTable("NoM", "No Measure")
      .addColumn("desc", { role: "descriptor", header: "Desc" })
      .addRow("r1", { cells: { desc: "hi" } })
    expect(() =>
      noMeasure.addConditionalFormat({
        rows: "r1",
        rule: cf.cellIs("equal", 1, { tone: "positive" }),
      })
    ).toThrow(/no measure columns/)

    const t = model
      .addSheet("Main")
      .addTable("T", "T")
      .addColumn("desc", { role: "descriptor", header: "Desc" })
      .addColumn("c1", { header: "C1" })
      .addRow("r1", { cells: { desc: "Row 1", c1: 1.0 } })

    expect(() =>
      t.addConditionalFormat({
        rows: "r1",
        rule: cf.cellIs("equal", 1, { tone: "positive" }),
        extra: 1,
      } as unknown as Parameters<typeof t.addConditionalFormat>[0])
    ).toThrow(/Unknown/)

    expect(() =>
      t.addConditionalFormat({
        rows: ["r1", "r1"],
        rule: cf.cellIs("equal", 1, { tone: "positive" }),
      })
    ).toThrow(/Duplicate row/)

    expect(() =>
      t.addConditionalFormat({
        rows: "r1",
        cols: ["c1", "c1"],
        rule: cf.cellIs("equal", 1, { tone: "positive" }),
      })
    ).toThrow(/Duplicate column/)

    expect(() =>
      t.addConditionalFormat({
        rows: "r1",
        cols: "desc",
        rule: cf.cellIs("equal", "Row 1", { tone: "positive" }),
      })
    ).toThrow(/descriptor/)

    expect(() =>
      t.addConditionalFormat({
        rows: "r1",
        cols: { start: "desc", stop: "c1" },
        rule: cf.colorScale({ palette: "sequential" }),
      })
    ).toThrow(/descriptor/)

    const badRules: unknown[] = [
      {
        kind: "two_color_scale",
        min: { kind: "lowest", value: 5 },
        max: { kind: "highest" },
      },
      {
        kind: "two_color_scale",
        min: { kind: "lowest" },
        max: { kind: "highest" },
        stopIfTrue: true,
      },
      {
        kind: "cell_compare",
        op: "equal",
        value: { kind: "number", value: 1, extra: 1 },
        style: { tone: "positive" },
      },
    ]
    for (const badRule of badRules) {
      expect(() =>
        t.addConditionalFormat({
          rows: "r1",
          cols: "c1",
          rule: badRule as ConditionalFormatRuleInput,
        })
      ).toThrow(/Unknown/)
    }

    // Core WASM Pass 1 SpecificationError & post-Pass-4 F8Error pass-through
    const manifest: ProjectManifestInput = {
      modelName: "RawErrors",
      sheets: [{ name: "Main", bands: [{ lanes: [{ tables: ["RawT"] }] }] }],
    }
    expect(() =>
      compile(manifest, [
        {
          id: "RawT",
          title: "RawT",
          columns: [{ kind: "data", id: "c1", headers: ["C1"] }],
          rows: [{ kind: "data", id: "r1", cells: { c1: 1.0 } }],
          conditionalFormats: [
            {
              rows: ["r1"],
              cols: ["c1"],
              rule: {
                kind: "two_color_scale",
                min: { kind: "lowest", value: 5 } as unknown as ReturnType<
                  typeof cf.lowest
                >,
                max: { kind: "highest" },
              },
            },
          ],
        },
      ])
    ).toThrow(SpecificationError)

    let caughtSpec: unknown
    try {
      compile(manifest, [
        {
          id: "RawT",
          title: "RawT",
          columns: [
            { kind: "data", id: "d", role: "descriptor", headers: ["D"] },
          ],
          rows: [{ kind: "data", id: "r1", cells: { d: "lbl" } }],
          conditionalFormats: [
            {
              rows: ["r1"],
              cols: ["d"],
              rule: cf.cellIs("equal", "lbl", { tone: "positive" }),
            },
          ],
        },
      ])
    } catch (err: unknown) {
      caughtSpec = err
    }
    expect(caughtSpec).toBeInstanceOf(SpecificationError)
    expect((caughtSpec as SpecificationError).table).toBe("RawT")

    // Post-Pass-4 static type mismatch -> exact base F8Error (not SpecificationError)
    const mMismatch = new Model({ name: "Mismatch" })
    mMismatch
      .addSheet("Main")
      .addTable("TM", "TM")
      .addColumn("c1", { header: "C1" })
      .addRow("r1", { cells: { c1: "text" } })
      .addConditionalFormat({
        rows: "r1",
        rule: cf.cellIs("greater_than", 0, { tone: "positive" }),
      })
    let caughtEval: unknown
    try {
      mMismatch.compile()
    } catch (err: unknown) {
      caughtEval = err
    }
    expect(caughtEval).toBeInstanceOf(F8Error)
    if (caughtEval instanceof F8Error) {
      expect(caughtEval.constructor).toBe(F8Error)
      expect(caughtEval.message).toMatch(
        /expects number target cells.*has static type text/
      )
    }

    // Post-Pass-4 ValueLiteral::Null target on cell_compare -> exact base F8Error
    const mNull = new Model({ name: "NullTarget" })
    mNull
      .addSheet("Main")
      .addTable("TN", "TN")
      .addColumn("c1", { header: "C1" })
      .addRow("r1", { cells: { c1: null } })
      .addConditionalFormat({
        rows: "r1",
        rule: cf.cellIs("equal", 0, { tone: "warning" }),
      })
    let caughtNull: unknown
    try {
      mNull.compile()
    } catch (err: unknown) {
      caughtNull = err
    }
    expect(caughtNull).toBeInstanceOf(F8Error)
    if (caughtNull instanceof F8Error) {
      expect(caughtNull.constructor).toBe(F8Error)
      expect(caughtNull.message).toMatch(/cannot target null cell/)
    }
  })

  it("Scenario 6: byte-for-bit determinism, inspection invariance, and valuesOnly preservation", () => {
    const build = (withCf: boolean): Model => {
      const m = new Model({ name: "Det" })
      const t = m
        .addSheet("Main")
        .addTable("T", "Performance")
        .addColumn("label", { role: "descriptor", header: "Item" })
        .addColumn("y1", { header: "2024E" })
        .addColumn("y2", { header: "2025E" })
        .addRow("rev", {
          cells: {
            label: "Rev",
            y1: 100.0,
            y2: new Cell({ expr: '@table["rev", "y1"] * 1.1' }),
          },
        })
      if (withCf) {
        t.addConditionalFormat({
          rows: "rev",
          rule: cf.cellIs("greater_than", 105.0, {
            tone: "positive",
            stopIfTrue: true,
          }),
        })
        t.addConditionalFormat({
          rows: "rev",
          rule: cf.colorScale({ palette: "sequential" }),
        })
      }
      return m
    }

    using plain = build(false).compile()
    using c1 = build(true).compile()
    using c2 = build(true).compile()

    expect(c1.summary()).toEqual(plain.summary())
    expect(c1.inspectTable("T")).toEqual(plain.inspectTable("T"))

    const live1 = c1.emitWorkbook()
    const live2 = c2.emitWorkbook()
    expect(live1).toEqual(live2)

    const val1 = c1.emitWorkbook({ valuesOnly: true })
    const val2 = c2.emitWorkbook({ valuesOnly: true })
    expect(val1).toEqual(val2)
    expect(readZipEntry(val1, "xl/worksheets/sheet1.xml")).toContain(
      "<conditionalFormatting"
    )
    expect(extractDxfs(readZipEntry(val1, "xl/styles.xml"))).toEqual(
      extractDxfs(readZipEntry(live1, "xl/styles.xml"))
    )
  })
})
