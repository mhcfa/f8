# Function Reference

## 1. Call, Typing, Empty, Omission (`_`), and Error Rules

### Engine Parity & Formula Limits

- IEEE 754 arithmetic: Evaluates in `f64` (`-0.0` normalizes to `0.0`; non-finite overflow yields `#NUM!`).
- Excluded Excel features: Omits volatile functions, dynamic-array spilling, implicit intersection, and wildcards (see Section 9).
- Strict integers: Integer params (`ROUND*` `num_digits`, `CHOOSE` and `INDEX` indices, lookup modes, date params, TVM `type`) reject floats or `|n| > 2^53 - 1` with `#NUM!`.
- Validation order: Strict-integer `#NUM!` checks run before `#VALUE!` or `#REF!` range checks.
- Call & literal limits (`F8Error`): Caps nesting depth at `64`, args per call at `255`, and quoted string literals at `255` UTF-16 code units.
- Long text & keys: Coordinate keys are unrestricted; store strings longer than `255` UTF-16 code units in cells and reference them.
- Lowered formula length (`F8Error`): Caps emitted formulas at `8,192` UTF-16 code units including `=` and automatic `_xlfn.` prefixes (`+6` units per call).
- Automatic `_xlfn.` prefixes: Emitted only on the 6 built-in future functions `STDEV.S`, `PERCENTILE.INC`, `NORM.S.DIST`, `NORM.S.INV`, `XLOOKUP`, and `XMATCH`; all other built-ins emit unprefixed.

### Compile-Time Validation (`F8Error`)

Static type, shape, and role checks run at `compile()` across both active and untaken lazy branches (`IF`, `IFERROR`, `CHOOSE`, `XLOOKUP`); empty-cell checks run on evaluated paths:

- Strict typing: Arithmetic and numeric params require `Number`; logical conditions (`IF`, `NOT`, `AND`, `OR`) and `NORM.S.DIST` `cumulative` require `Boolean`.
- No coercions: Cross-type operands never coerce implicitly, and root formulas cannot evaluate to empty.
- Relational operators: `=`, `<>`, `<`, `<=`, `>`, and `>=` require matching non-empty `Number`, ASCII case-insensitive `Text`, or `Boolean` operands.
- Role policy: Aggregated ranges of `SUM`, `AVERAGE`, `MIN`, `MAX`, `MEDIAN`, `STDEV.S`, `PERCENTILE.INC` (`array`), `COUNT`, `SUMPRODUCT`, `NPV`, `IRR`, `XNPV`, and `XIRR` reject `descriptor`, `Text`, and `Boolean`.
- Vertical descriptor slices: 1D slices on one `descriptor` column (`Table["r1".."r2", "item"]`) work in `XLOOKUP`, `XMATCH`, `INDEX`, `AND`, and `OR`; horizontal `descriptor` slices fail resolution.
- Scalar control params: Scalar controls like `k`, `rate`, and `guess` accept any column role.
- Scalar & financial empties: Scalar args, single-cell non-slice refs across all functions, and `NPV`, `IRR`, `XNPV`, and `XIRR` slices reject empty cells (use explicit `0.0`).
- Sparse aggregation empties: `SUM`, `AVERAGE`, `MIN`, `MAX`, `MEDIAN`, `STDEV.S`, `PERCENTILE.INC`, `COUNT`, `SUMPRODUCT`, `AND`, and `OR` skip sparse empties inside syntactic `start..end` slices.
- Monomorphic branches: Result arms of `IF`, `CHOOSE`, `IFERROR`, and `XLOOKUP` (`return_array` plus `if_not_found`) must unify to one non-empty scalar type.
- Polymorphic bottom & errors: `NA()` unifies with any scalar arm type, and runtime-error formulas preserve their static type downstream.
- Range-only slots: Rejects syntactic `start..end` slices in scalar contexts; `COUNT`, `SUMPRODUCT`, `PERCENTILE.INC` `array`, `XLOOKUP`, `XMATCH`, `INDEX`, `IRR`, `XNPV`, and `XIRR` range slots require `Table[...]` refs.
- Matching shapes: `SUMPRODUCT` and `XLOOKUP` require matching `(rows, cols)`; `XNPV` and `XIRR` require equal-length 1D ranges.
- Dimensionality: `XLOOKUP`, `XMATCH`, `XNPV`, and `XIRR` require 1D ranges; 2D `INDEX` requires `col_num`.
- Lookup homogeneity: Lookup and `INDEX` arrays must be type-homogeneous (`lookup_value` statically matches `lookup_array`), rejecting empty keys and selected empty return elements.
- Unique-cell aggregations: Direct `Table[...]` args inside one `SUM`, `AVERAGE`, `COUNT`, `MEDIAN`, or `STDEV.S` call cannot reference the same cell twice (active or dormant).
- Duplicate-cell exceptions: Derived expressions (`SUM(x, x / 2)`, `SUM(x, IF(c, x, 0))`) and `MAX`, `MIN`, `AND`, `OR`, `SUMPRODUCT`, `NPV`, or `CHOOSE` allow repeated cells.

### Argument Omission (`_`)

- Intermediate optionals: Pass `_` before a later explicit arg (`PMT(r, n, pv, _, 1)`, `RATE(n, pmt, pv, _, _, 0.05)`, `XLOOKUP(k, look, ret, _, -1)`).
- Omission binding: `_` binds the parameter default (or lazy `if_not_found` -> `#N/A`) and lowers to `,,` in Excel.
- Trailing & required args: Drop trailing optionals directly rather than passing `_`; omitting required or trailing optional args with `_` throws `F8Error`.

### Runtime Excel Errors

Stored as cell values; propagate downstream unless trapped by `IFERROR`, inspected by `ISERROR`, ignored by `COUNT` or linear `XLOOKUP` / `XMATCH` scans, or inside an untaken lazy branch:

- `#DIV/0!`: `x / 0`, `0 ^ -k`, `MOD(x, 0)`, all-empty `AVERAGE`, `< 2` in `STDEV.S`, `NPV` `rate = -1.0`, `NPER` at `rate = 0, pmt = 0`.
- `#VALUE!`: `CHOOSE` `index_num` outside `1..=N`, all-empty `AND` or `OR` slice, unsupported `XLOOKUP` or `XMATCH` modes, or empty/unsorted binary-search `lookup_array` (errors bubble).
- `#REF!`: Out-of-bounds `INDEX` `row_num` or `col_num`.
- `#NUM!`: Overflow, `NaN`, `Inf`, `0 ^ 0`, negative fractional power, invalid strict integers (`|n| > 2^53 - 1`), serials outside `1..=2958465`, and solver failures.
- `#N/A`: `NA()`, unmatched `XLOOKUP` (without `if_not_found`), or unmatched `XMATCH`.

## 2. Math and Aggregation (13)

All parameters require `Number`; aggregations follow Section 1 `descriptor` and sparse-empty rules (skipping sparse empties in slices).

- `ABS(number)`: Scalar `Number`.
- `LN(number)`: `number <= 0` -> `#NUM!`.
- `EXP(number)`: Overflow (`> ~709.78`) -> `#NUM!`.
- `MOD(number, divisor)`: Floored remainder (divisor-sign rule); `divisor = 0` -> `#DIV/0!`; `|number / divisor| > 2^53 - 1` -> `#NUM!`.
- `SUM(number1, [number2], ...)`: All-empty slice -> `0.0`.
- `AVERAGE(number1, [number2], ...)`: All-empty slice -> `#DIV/0!`.
- `COUNT(value1, [value2], ...)`: Range-only `Table[...]` `measure` refs; ignores sparse empties and runtime error cells.
- `MAX(number1, [number2], ...)`: All-empty slice -> `0.0`.
- `MIN(number1, [number2], ...)`: All-empty slice -> `0.0`.
- `ROUND(number, num_digits)`: 15-sig-digit base-10 half-away-from-zero; strict integer `num_digits` (`#NUM!`).
- `ROUNDUP(number, num_digits)`: 15-sig-digit away from zero; strict integer `num_digits` (`#NUM!`).
- `ROUNDDOWN(number, num_digits)`: 15-sig-digit toward zero; strict integer `num_digits` (`#NUM!`).
- `SUMPRODUCT(array1, [array2], ...)`: Equal-dimension `(rows, cols)` `Table[...]` `measure` ranges; sparse empties contribute `0.0`.

For omitted conditional aggregations (`COUNTA`, `SUMIFS`..`MAXIFS`), see Section 9.

## 3. Statistical (5)

Range functions follow Section 1 `descriptor`, sparse-empty, and `_xlfn.` rules (`STDEV.S`, `PERCENTILE.INC`, `NORM.S.DIST`, `NORM.S.INV` emit `_xlfn.`; `MEDIAN` is unprefixed).

- `MEDIAN(number1, [number2], ...)`: All-empty slice -> `#NUM!`.
- `STDEV.S(number1, [number2], ...)`: Compensated two-pass sample standard deviation; `< 2` numeric observations -> `#DIV/0!`.
- `PERCENTILE.INC(array, k)`: Inclusive `k`-th percentile over a 1D or 2D `Table[...]` `measure` range (`k` in `[0, 1]`); all-empty slice or out-of-range `k` -> `#NUM!`.
- `NORM.S.DIST(z, cumulative)`: CDF if `TRUE` else PDF; strict `Boolean` `cumulative` (`0` or `1` throws `F8Error`); subnormals `< 2.225e-308` flush to `0.0`; PDF `z^2` overflow -> `#NUM!`.
- `NORM.S.INV(probability)`: Inverse standard normal CDF (`0 < probability < 1`, else `#NUM!`).

For omitted statistical aliases and wrappers, see Section 9.

## 4. Logical and Branching (6)

- `IF(logical_test, value_if_true, value_if_false)`: 3-arg required, short-circuiting, `Boolean` condition, monomorphic arms (`NA()` allowed).
- `IFERROR(value, value_if_error)`: Short-circuiting; traps runtime Excel errors only (`F8Error` propagates); monomorphic arms.
- `AND(logical1, [logical2], ...)`: `Boolean` only; skips sparse empties in slices; zero inputs -> `#VALUE!`.
- `OR(logical1, [logical2], ...)`: `Boolean` only; skips sparse empties in slices; zero inputs -> `#VALUE!`.
- `NOT(logical)`: Scalar `Boolean`.
- `CHOOSE(index_num, value1, [value2], ...)`: Short-circuiting 1-based; strict integer `index_num` (non-int -> `#NUM!`, outside `1..=N` -> `#VALUE!`); monomorphic arms.

For omitted logical functions (`IFS`, `SWITCH`), see Section 9.

## 5. Financial and Discounting (9)

Cash-flow and date slices reject empty cells (`F8Error`; use explicit `0.0`) and `descriptor` columns. TVM quintet (`PMT`, `PV`, `FV`, `NPER`, `RATE`) takes scalar `Number` args with defaults `fv = 0.0` (or `pv = 0.0` on `FV`), strict integer `type = 0` in `{0, 1}` (`0` end, `1` beginning), rejects `rate <= -1.0` uniformly (`#NUM!`), and emits unprefixed Excel formulas.

- `NPV(rate, value1, [value2], ...)`: Periodic starting at `t = 1`; `rate = -1.0` -> `#DIV/0!` (`rate < -1.0` allowed).
- `XNPV(rate, values, dates)`: Actual/365 over equal-length 1D `measure` ranges; requires `rate > 0.0`, serials `1..=2958465`, and `trunc(d_i) >= trunc(d_1)` (`#NUM!`).
- `IRR(values, [guess])`: `measure` range (`guess = 0.10`); `#NUM!` on `guess <= -1.0`, `< 2` flows, no sign alternation, or no root `> -1.0`.
- `XIRR(values, dates, [guess])`: `guess = 0.10`; Actual/365 over equal-length 1D `measure` ranges; `IRR` `#NUM!` rules (net alternation across distinct dates) plus bad dates or `trunc(d_i) < trunc(d_1)`.
- `PMT(rate, nper, pv, [fv], [type])`: Supports `rate = 0.0`, negative `nper`, tiny rates, and perpetuity-limit large `nper`; `nper = 0` -> `#NUM!`.
- `PV(rate, nper, pmt, [fv], [type])`: Supports `rate = 0.0`, `nper = 0` (`-fv`), negative `nper`, tiny rates, and perpetuity-limit large `nper`; overflow -> `#NUM!`.
- `FV(rate, nper, pmt, [pv], [type])`: Supports `rate = 0.0`, `nper = 0` (`-pv`), negative `nper`, tiny rates, and negative-rate large `nper`; overflow -> `#NUM!`.
- `NPER(rate, pmt, pv, [fv], [type])`: Continuous `f64` (including negative); `rate = 0, pmt = 0` -> `#DIV/0!`; perpetuity, indeterminate, or opposite-sign ratio -> `#NUM!`.
- `RATE(nper, pmt, pv, [fv], [type], [guess])`: `guess = 0.10`; supports fractional `nper > 0`, huge `nper`, roots in `(-1, 0)`, and multi-root `guess` affinity.
- `RATE` `#NUM!` triggers: `nper <= 0`, `guess <= -1.0`, indeterminate `nper = 1`, missing effective sign opposition, or no root `> -1.0`.

For omitted debt amortization and TVM helpers, see Section 9.

## 6. Lookup and Reference (3)

Emitted `.xlsx` formulas prefix `_xlfn.` on `XLOOKUP` and `XMATCH` (`INDEX` is unprefixed). Linear `XLOOKUP` and `XMATCH` scans skip sparse empties and runtime errors (single-cell non-slice empty refs throw `F8Error` per Section 1).

- `XLOOKUP(lookup_value, lookup_array, return_array, [if_not_found], [match_mode], [search_mode])`: Homogeneous 1D `Table[...]` arrays with matching `(rows, cols)`; monomorphic with lazy `if_not_found`; selected empty return or `if_not_found` throws `F8Error`; miss -> `if_not_found` or `#N/A`.
- `XMATCH(lookup_value, lookup_array, [match_mode], [search_mode])`: 1-based position in homogeneous 1D `Table[...]` matching `lookup_value` type; miss -> `#N/A`.
- `INDEX(array, row_num, [col_num])`: 1-based strict integer indices (`#NUM!` or `#REF!`) into homogeneous 1D or 2D `Table[...]`; selected empty throws `F8Error`.
- `INDEX` on 1D vectors: Omitting `col_num` indexes along `N x 1` or `1 x N`; passing `col_num` indexes 2D directly (`1 x N` needs `INDEX(arr, 1, col_num)`).
- `INDEX` on 2D matrices: `col_num` is required.

### `match_mode` and `search_mode` (`XLOOKUP`, `XMATCH`)

Both require strict integer `Number` (`#NUM!` on non-integer or out-of-safe-range; `#VALUE!` on unsupported code).

| `match_mode` | Semantics                                     |
| :----------- | :-------------------------------------------- |
| `0`          | Exact match (default; ASCII case-insensitive) |
| `-1`         | Exact match or next smaller item              |
| `1`          | Exact match or next larger item               |
| `2`          | Unsupported wildcard mode (`#VALUE!`)         |

| `search_mode` | Semantics                                          |
| :------------ | :------------------------------------------------- |
| `1`           | Linear first-to-last (default)                     |
| `-1`          | Linear last-to-first                               |
| `2`           | Binary ascending (first exact match on duplicates) |
| `-2`          | Binary descending (last exact match on duplicates) |

- Binary search prerequisites (`2`, `-2`): Every `lookup_array` cell must be non-empty, non-error, and monotonically sorted (`#VALUE!` on empty or unsorted; errors bubble).
- Binary approximate misses: Return the duplicate adjacent to the insertion point.

## 7. Date and Time (7)

All input serials must lie in `1..=2958465` (`1900-01-01`..`9999-12-31`, rejecting `0`; else `#NUM!`). For `DAYS`, see Section 9.

- `DATE(year, month, day)`: Strict integers `year` `1900..=9999`, `month` `1..=12`, `day` `1..=days_in_month`; preserves `1900-02-29` -> `60.0`; rejects 2-digit years and rollovers (`#NUM!`).
- `EDATE(start_date, months)`: Strict integer `months` shift clamping month-end (`1900-02` -> `59.0`; outside `1900..=9999` -> `#NUM!`).
- `EOMONTH(start_date, months)`: Last Gregorian day strict integer `months` away (`1900-02` -> `59.0`; outside `1900..=9999` -> `#NUM!`).
- `YEARFRAC(start_date, end_date, [basis])`: Order-independent year fraction (truncates fractional serial time); default strict integer `basis = 0` in `0..=4`.
- `YEAR(serial_number)`: Extracts 4-digit year (`1900..=9999`).
- `MONTH(serial_number)`: Extracts month (`1..=12`).
- `DAY(serial_number)`: Extracts day (`1..=31`).

### `YEARFRAC` `basis` Codes

| `basis` | Day-count convention     |
| :------ | :----------------------- |
| `0`     | US NASD 30/360 (default) |
| `1`     | Actual/Actual            |
| `2`     | Actual/360               |
| `3`     | Actual/365               |
| `4`     | European 30/360          |

## 8. Information (2)

- `ISERROR(value)`: `TRUE` for runtime Excel errors (`#DIV/0!`, `#VALUE!`, `#REF!`, `#NAME?`, `#NUM!`, `#N/A`), `FALSE` for `Number`, `Text`, or `Boolean`; empty and compile-time errors fail with `F8Error`.
- `NA()`: Returns `#N/A` with polymorphic bottom type unifying with any typed branch arm (for example `IF(ebitda > 0, ev / ebitda, NA())`).

For omitted information functions (`ISBLANK`, `IFNA`, `ISNA`), see Section 9.

## 9. Omitted Excel Functions and Composition Patterns

All omitted Excel functions fail compilation with `F8Error`. Use the replacements and compositions below:

### Volatile & Dynamic-Array Functions

- Omitted functions: `NOW`, `TODAY`, `RAND`, `OFFSET`, `INDIRECT`, `FILTER`, `SORT`, and `UNIQUE` throw `F8Error` to preserve a pure static DAG and deterministic layout.
- Replacement: Supply explicit date or driver input cells and static 2D coordinate selectors instead.

### Logical & Information (`ISBLANK`, `IFS`, `SWITCH`, `IFNA`, `ISNA`)

| Omitted   | Replacement                                                     |
| :-------- | :-------------------------------------------------------------- |
| `ISBLANK` | Explicit non-empty modeling (scalar empty refs throw `F8Error`) |
| `IFS`     | Nested `IF`                                                     |
| `SWITCH`  | `CHOOSE` or nested `IF`                                         |
| `IFNA`    | `IFERROR`                                                       |
| `ISNA`    | `ISERROR`                                                       |

### Conditional Aggregations (`COUNTA`, `SUMIFS`, `COUNTIFS`, `AVERAGEIFS`, `MINIFS`, `MAXIFS`)

Choose between compile-time subsets (when membership is fixed at compile time) and live flag or helper formulas (when inclusion reacts to edited `.xlsx` inputs):

- Compile-time subsets: `SUM`, `AVERAGE`, `COUNT`, `MEDIAN`, `STDEV.S`, `MIN`, `MAX`, and single-slice `PERCENTILE.INC` accept contiguous slices, variadic point refs, or sparse `null` cells inside `start..end` slices.
- Static `"NM"` trade-offs: 0D text labels in `measure` columns must stay outside numeric slices (`F8Error` inside slices) and can trigger `GRID_MEASURE_TEXT_INFLATION` on `grid` sheets.
- Variadic ref cap: Variadic lists exceeding `20` AST refs emit non-blocking `FORMULA_COMPLEXITY` (each `start..end` slice counts as `1` ref).
- Live conditional sum: Helper `IF(cond, value, 0)` plus `SUM(...)`, or `0` / `1` flag `IF(cond, 1, 0)` plus `SUMPRODUCT(values, flags)`.
- Live conditional count: `0` / `1` flag `IF(cond, 1, 0)` (combined via `AND` or `OR`) plus `SUM(flags)`.
- Live conditional average: `SUMPRODUCT(values, flags) / SUM(flags)` for finite values, or `SUM(zeroed_helper) / SUM(flags)` when excluded cells may be `NA()`.
- Average error notes: `SUMPRODUCT` propagates `#N/A` even against `0`, and `SUM(flags) = 0` evaluates to `#DIV/0!`.
- Live conditional `MIN` / `MAX`: Pair sentinel helper `IF(flag = 1, value, sentinel)` with empty-match guard `IF(SUM(flag) > 0, MIN(helper), NA())`.
- Sentinel caveats: Sentinels fail silently if live inputs cross the bound; non-exempt inline sentinels emit `FORMULA_HARDCODED_LITERAL` (use an input cell, subset, or `recompute()`).
- Live conditional `MEDIAN`: Has no non-array Excel equivalent.

### Statistical Legacy Aliases & Algebraic Wrappers

Omitted: `STDEV`, `STDEVP`, `STDEV.P`, `VAR.S`, `PERCENTILE`, `PERCENTILE.EXC`, `QUARTILE.*`, `NORM.DIST`, `NORM.INV`, `NORMSDIST`, `NORMSINV`.

| Omitted                          | Composition                                    |
| :------------------------------- | :--------------------------------------------- |
| `NORM.DIST(x, mu, sigma, TRUE)`  | `NORM.S.DIST((x - mu) / sigma, TRUE)`          |
| `NORM.DIST(x, mu, sigma, FALSE)` | `NORM.S.DIST((x - mu) / sigma, FALSE) / sigma` |
| `NORM.INV(p, mu, sigma)`         | `mu + sigma * NORM.S.INV(p)`                   |
| `QUARTILE.INC(r, q)`             | `PERCENTILE.INC(r, q / 4)`                     |

### Debt Amortization & TVM Helpers (`IPMT`, `PPMT`, `CUMIPMT`, `CUMPRINC`, `EFFECT`, `NOMINAL`)

Model per-period interest and principal with `PMT` on a 2D balance schedule, and compose rate conversions directly:

| Metric / Omitted  | Composition                                                                      |
| :---------------- | :------------------------------------------------------------------------------- |
| `scheduled_pmt`   | `PMT(rate, nper, -opening_principal)`                                            |
| `opening_balance` | `@table["closing_balance", col.prev]`                                            |
| `interest`        | `opening_balance * rate`                                                         |
| `principal`       | `scheduled_pmt - interest` (or `MIN(opening_balance, scheduled_pmt - interest)`) |
| `closing_balance` | `opening_balance - principal`                                                    |
| `EFFECT(r, m)`    | `(1 + r / m)^m - 1`                                                              |
| `NOMINAL(e, m)`   | `m * ((1 + e)^(1 / m) - 1)`                                                      |

### Date Helpers (`DAYS`)

- `DAYS`: Subtract date serials directly (`end_date - start_date`).
