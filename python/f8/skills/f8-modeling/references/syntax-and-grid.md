# Syntax and Grid Reference

## 1. 2D Coordinate Addressing Grammar

Every formula cell reference uses explicit 2D bracket syntax:

`Table[RowSelector, ColSelector]` or `@table[RowSelector, ColSelector]`

### Coordinate Selectors

| Selector            | Syntax                                      | Semantics                          | Example                                             |
| :------------------ | :------------------------------------------ | :--------------------------------- | :-------------------------------------------------- |
| Active table        | `@table["row", @col]`                       | Current table (intra-table)        | `@table["rev", @col] - @table["cogs", @col]`        |
| Active column       | `Table["row", @col]`                        | Current evaluation column          | `IS["ebit", @col] * Assump["tax_rate", "val"]`      |
| Active row          | `Table[@row, "col"]`                        | Current evaluation row             | `Assump[@row, "price"] * Assump[@row, "vol"]`       |
| Absolute point      | `Table["row", "col"]`                       | Fixed cell (`$Col$Row`)            | `Assump["tax_rate", "val"]`                         |
| Column lag/lead (1) | `Table["row", col.prev]` / `col.next`       | Prior/next `measure` column        | `BS["cash", col.prev] + CF["net_cash", @col]`       |
| Column lag/lead (k) | `Table["row", col.prev(k)]` / `col.next(k)` | `k` `measure` cols (`1..=2^31-1`)  | `Rev["sales", col.prev(2)]`                         |
| Row lag/lead (1)    | `Table[row.prev, "col"]` / `row.next`       | Prior/next data row                | `Sched[row.prev, "col"] * (1 + Assump["g", "val"])` |
| Row lag/lead (k)    | `Table[row.prev(k), "col"]` / `row.next(k)` | `k` data rows (`1..=2^31-1`)       | `Sched[row.next(2), "col"]`                         |
| Column slice        | `Table["row", "c1".."c2"]`                  | Inclusive horizontal range         | `SUM(Rev["sales", "2023A".."2025E"])`               |
| Dynamic col slice   | `Table["row", "c1"..@col]`                  | Any two column endpoints           | `SUM(Debt["amort", "2024E"..col.prev])`             |
| Row slice (active)  | `Table["r1".."r2", @col]`                   | Inclusive vertical range at `@col` | `SUM(Opex["rd".."ga", @col])`                       |
| Dynamic row slice   | `Table["r1"..@row, @col]`                   | Any two row endpoints              | `SUM(Cohort["c1"..row.prev, @col])`                 |
| Row slice (fixed)   | `Table["r1".."r2", "col"]`                  | Vertical range at fixed column     | `SUM(Comps["p1".."p5", "ev"])`                      |
| 2D block slice      | `Table["r1".."r2", "c1".."c2"]`             | Inclusive 2D rectangular range     | `SUM(M["r1".."r3", "2023A".."2025E"])`              |

### Lexical Rules

- Table IDs: Use bare ASCII `[A-Za-z0-9_]+` with at least one letter or `_` (or `@table` before `[`); invalid IDs raise `SpecificationError`.
- Reserved table IDs: `TRUE`, `FALSE`, `_`, and scientific tokens like `1e5` are rejected as table IDs.
- Quoted keys: Double-quote row and column keys (`\"` and `\\` escapes); quoted tables, pure numeric table IDs, unquoted keys, or `Table.row` raise `FormulaParseError`.
- Numbers: Accept integers, decimals, and scientific notation within finite `f64` bounds; overflow or malformed tokens raise `FormulaParseError`.
- Case-sensitive tokens: Write function names (`[A-Z][A-Z0-9_]*(\.[A-Z][A-Z0-9_]*)*`) and booleans (`TRUE`, `FALSE`) in uppercase, and active selectors as `@col`, `@row`, `@table`.
- Rejected tokens (`FormulaParseError`): Lowercase functions or booleans, malformed dotted names (spaces around `.`, double or trailing dots, digit-leading segments), `null`, bare `@`, or standalone identifiers.
- Omitted arguments: `_` is valid only as a direct call argument (`PMT(r, n, pv, _, 1)`); elsewhere it raises `FormulaParseError` (see `references/functions.md` for semantics).

### Operator Precedence

| Precedence  | Operators                       | Associativity   | Notes                                                                              |
| :---------- | :------------------------------ | :-------------- | :--------------------------------------------------------------------------------- |
| 1 (highest) | `^`                             | Right           | Binds tighter than unary `-`; `-2 ^ 2` evaluates to `-4` and lowers to `=-(2^2)`   |
| 2           | Unary `-`                       | Right           | Unary `+` raises `FormulaParseError`                                               |
| 3           | `*`, `/`                        | Left            | Numeric operands only                                                              |
| 4           | `+`, `-`                        | Left            | Numeric operands only                                                              |
| 5 (lowest)  | `=`, `<>`, `<`, `<=`, `>`, `>=` | Non-associative | Parenthesize chains (`(a = b) = c`); `==`, `!=`, and `&` raise `FormulaParseError` |

For operand type and empty-cell rules, see `references/functions.md`.

### Slices & Offsets

- Slice endpoints: `start..end` accepts quoted keys, `@col`, `@row`, or `prev` / `next` offsets with `start <= end` in declared order; inverted ranges raise `ReferenceResolutionError`.
- Slice contiguity: Row slices require contiguous data rows and horizontal slices require contiguous `measure` columns (no gutters, section headers, or `descriptor` cols), else `ReferenceResolutionError`.
- Vertical descriptor slices: 1D slices on one `descriptor` column (`Table["r1".."r2", "item"]`) are function-governed (see `Role policy` in `references/functions.md`).
- Column offsets: `col.prev` and `col.next` anchor the origin column ID in the target table and step across `measure` columns, skipping `descriptor` and gutter columns.
- Row offsets: `row.prev` and `row.next` anchor the origin row ID and step across data rows, skipping section headers and row gutters.
- Offset failures: Missing origin IDs, `descriptor`-anchored column offsets, or out-of-bounds steps raise `ReferenceResolutionError`.

### Excel A1 Lowering

- Pinning rule: `f8` has no `$` syntax; `$` pinning depends only on static keys versus dynamic selectors across both 1D rules and 0D overrides.
- Single cells: Static `Table["r", "c"]` lowers to `$B$5` even at the origin; any dynamic axis (`@col`, `@row`, `prev`, `next`) lowers to relative `B5`.
- Cross-sheet refs: Single-quote the sheet name (`'Sheet1'!$B$5`), escaping embedded `'` as `''`.
- Range slices: Static key endpoints pin their axis per endpoint (`Table["r", "c1"..@col]` -> `$C$5:E$5`; `Table["r1"..@row, @col]` -> `C$5:C8`).
- Dynamic orthogonal exception: 1D static slices paired with one dynamic orthogonal selector stay unpinned (`Table[@row, "c1".."c2"]` -> `C5:E5`; `Table["r1".."r2", @col]` -> `C5:C8`).

## 2. Core Containers (`Model`, `Sheet`, `Table`, `compile`)

Entrypoints: `f8.Model(...)`, `model.add_sheet(name, ...)`, `sheet.add_table(id, title, ...)`, and `f8.compile(manifest, tables)` (full signatures and `TypedDict`s in `f8.builder` and `f8.types`).

### Container Contracts

- `add_sheet`: Raises `ValueError` on case-insensitive duplicate `name`, invalid `freeze_panes` or `layout`, `col_width` with `"auto"`, or `col_width` outside `1.0..=255.0`, and `TypeError` on wrong argument types.
- `add_table`: Raises `ValueError` on duplicate `id` across the model or same sheet (including detached sheets), and `TypeError` on non-`bool` `collapsible`.
- Lookups: `get_sheet(name)` and `get_table(id)` raise `KeyError` when absent.
- Table order: `model.tables` and `sheet.tables` preserve `add_table` order; compiled outputs follow `bands -> lanes -> tables` order (`references/layout-and-print.md`).
- Compilation & serialization: `model.compile()` requires at least one sheet (`SpecificationError`); `sheet.__f8_spec__()` re-validates band partitions if `add_table` followed `set_bands`.
- Subtitles: `table.subtitles` (`list[str]`) stores normalized subtitle lines.

### Strict Schemas & Sheet Options

- Strict compile schema (`SpecificationError`): Raw `f8.compile()` enforces `deny_unknown_fields` on every manifest, sheet, band, lane, table, column, row, and cell dict.
- Sheet `name` length (`SpecificationError`): Requires `1..=31` UTF-16 code units and case-insensitive uniqueness across the model.
- Sheet `name` characters (`SpecificationError`): Rejects `: \ / ? * [ ]`, control chars, `"`, leading or trailing `'`, and `"History"`.
- Sheet call-token guard (`SpecificationError`): Rejects uppercase future-function call tokens like `BASE(` or `FILTER(`; mixed-case or non-calling names like `Summary (Base)` remain valid.
- `tab_color` & `freeze_panes` (`SpecificationError`): `tab_color` accepts `#RGB`, `#RRGGBB`, or `#RRGGBBAA`; `freeze_panes=(row, col)` uses 0-indexed integers with `row < 1,048,576` and `col < 16,384`.
- Related options: See `references/layout-and-print.md` for `layout`, `col_width`, `print`, banners, and bands, and `references/styling-and-formatting.md` for `theme`, formats, styles, shades, currencies, and `cf`.

## 3. Columns and Rows (`add_column`, `add_row`)

Entrypoints: `table.add_column(id, ...)` and `table.add_row(id, ...)` (full parameter signatures in `f8.builder`).

### Column Roles & Vector Formulas

- `"measure"` (default): Calculable column participating in `row.expr` broadcasting and `col.prev` / `col.next` stepping.
- `"descriptor"`: Label column isolated from `row.expr` and `col.expr`; requires Tier-1 `cells` entries (see Section 5 for format isolation and `Role policy` in `references/functions.md`).
- Vector `expr`: `col.expr` broadcasts down data rows in `measure` columns; `row.expr` broadcasts across `measure` columns.
- First-column lag: Provide an explicit 0D entry in `cells` when `row.expr` uses `col.prev` on the first `measure` column.

### Headers & Group Banners

- Header input: Pass `header` or stacked `headers`, never both (raises `ValueError`).
- Group banner: `group` renders a Tier-0 `CenterAcross` banner across contiguous matching columns and is excluded from single-column width sizing.
- Header alignment: Columns with fewer header lines bottom-align to the table's max header depth (`0` header rows when ungrouped with no headers).
- Missing headers: Emit blank in `.xlsx`; `inspect_sheet` omits header rows at depth `0` and falls back to `col.id` on the bottom tier when headers exist.
- Markdown headers: `TableAuditor.to_markdown()` renders `group` if set without `headers`, falling back to `col.id` only when both are empty.

### Column & Row Validation

- Builder checks: Duplicate `id` or empty/whitespace `group` raises `ValueError` eagerly; empty `group` also raises `SpecificationError` in raw `f8.compile()`.
- Axis IDs (`SpecificationError`): Empty or whitespace `col.id` or `row.id` fails compilation.
- Minimum dimensions (`SpecificationError`): Tables require at least one data column and one data row (gutter-only or section-header-only tables fail).
- `row.cells` validation: Unknown column keys in `row.cells` raise `SpecificationError`.

## 4. 0D Cell Overrides (`Cell`, `set_cell`, `set_cells`)

Entrypoints: `f8.Cell(...)`, `table.set_cell(row, col, ...)`, and `table.set_cells(row, cols, ...)` accepting either a `CellInputValue` or `Cell` metadata kwargs (`Cell`, `CellOptionsDict`, `DetailedCellDict`, and `AxisSelector` in `f8.builder` and `f8.types`).

### Payload & Value Constraints

- Payload exclusivity: New cells set `value` XOR `expr` (`ValueError` in builders, `SpecificationError` at compile); pass `value=None` or `None` for an explicit empty cell.
- Cell dict keys: Unknown or non-string keys in cell dicts raise `ValueError` in builders and `SpecificationError` in raw `f8.compile()`.
- Numeric literals (`SpecificationError`): Rejects `NaN`, `±Inf`, and overflowing Python `int` values outside `f64`.
- String length cap (`SpecificationError`): Emitted table and cell strings (`title`, `subtitles`, `group`, `headers`, section-header `title`, cell string literals) cap at `32,767` UTF-16 code units.
- Note length cap (`SpecificationError`): Cell and section-header `note` strings cap at `32,713` UTF-16 code units.
- `indent` (`SpecificationError`): Integer `0..=255`; values `> 0` are valid only on `descriptor` cells and fail on `measure` cells.

### Create vs. Merge & `AxisSelector`

- Merging existing 0D entries: `set_cell` and `set_cells` merge non-`None` metadata while preserving existing `value` or `expr` unless a new payload is supplied.
- Omission vs. `value=None` on merge: Omitting `value` preserves the existing payload, whereas passing `value=None` replaces it with an explicit empty cell.
- Creating new 0D overrides: Cells without an existing 0D entry (including cells filled by `row.expr` or `col.expr`) require `value`, `expr`, or `cell`, else `ValueError`.
- `AxisSelector`: Accepts a single `str` ID, non-empty `Iterable[str]`, or inclusive `slice("start", "stop")` across declared data rows or columns, skipping gutters and section headers.
- Selector validation: Unknown IDs raise `KeyError`; open-ended, stepped, or inverted slices and empty iterables raise `ValueError`; `set_cells` validates every coordinate atomically before mutating.

```python
table.set_cells("amort", ["standalone", "adj"], value=None)
table.set_cells(
    slice("r1", "r2"), slice("c1", "c2"), expr='Table[@row, "base"] * Table["mult", @col]'
)
table.set_cell("r1", "c1", highlight=True, note="Patched existing 0D cell")
```

## 5. 3-Tier Specificity Lattice

Resolution order per `(row, col)`: `Tier 1 (0D Cell) > Tier 2 (1D Row/Col) > Tier 3 (Default)`.

| Attribute   | Tier 1 (0D Cell)                  | Tier 2 (`measure` Row vs. Col)         | Descriptor Col        | Tier 3 (Default)            |
| :---------- | :-------------------------------- | :------------------------------------- | :-------------------- | :-------------------------- |
| Payload     | `cell.value` / `cell.expr`        | `row.expr` XOR `col.expr`              | Tier 1 required       | Unassigned (error)          |
| `format`    | `cell.format`                     | `row.format` / `col.format`            | `cell` else `col`     | `None`                      |
| `decimals`  | `cell.decimals`                   | `row.decimals` / `col.decimals`        | `cell` else `col`     | Theme default (`None` raw)  |
| `currency`  | `cell.currency`                   | `row.currency` / `col.currency`        | `cell` else `col`     | `table.currency` or `"usd"` |
| `shade`     | `cell.shade` (`"none"` clears)    | `row.shade` / `col.shade`              | Same as `measure`     | `None`                      |
| `style`     | `"data"` resets; else overrides H | 2D pair `(h=row.style, v=col.style)`   | Same as `measure`     | `("data", "data")`          |
| `highlight` | `cell.highlight` (`False` clears) | `bool(row.highlight or col.highlight)` | Same as `measure`     | `False`                     |
| `indent`    | `cell.indent`                     | N/A                                    | `cell.indent` or `0`  | `0` (`> 0` on measure errs) |
| `note`      | `cell.note`                       | N/A                                    | `cell.note` or `None` | `None`                      |

- Lattice conflicts (`SpecificationError`): Setting both `row.expr` and `col.expr`, differing row and col `format`, `decimals`, `currency`, or non-`"none"` `shade`, unassigned cells, or missing Tier-1 descriptor entries.
- Descriptor isolation: `descriptor` columns ignore row-level `format`, `decimals`, and `currency`.
- Tier-3 defaults: `currency` defaults apply only when effective `format == "currency"`; Tier-3 `decimals` stays `None` raw while formatting and emission use theme defaults.
- `currency` validation (`SpecificationError`): Rejects non-`"currency"` `format` on the same level and 0D `cell.currency` when effective `format != "currency"`; inherited 1D `currency` clears to `None`.
- `decimals` validation (`SpecificationError`): Integer `0..=14`; rejects `"integer"`, `"date"`, or `"text"` on the same level or 0D overrides, while inherited 1D `decimals` clears to `None`.
- Null format with `decimals`: For `format=None` paired with explicit `decimals`, see `FormatPreset` in `references/styling-and-formatting.md`.
