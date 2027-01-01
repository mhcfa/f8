# Function Reference

Authoritative call, typing, empty-cell, and `_` omission rules, runtime Excel errors, all 45 built-in functions (`f8`-specific constraints and Excel deltas), composition patterns for omitted functions, lookup modes, and `YEARFRAC` bases.

## 1. Call, Typing, Empty, Omission (`_`), and Error Rules

### Engine Parity & Formula Limits

- Numbers & exclusions: Evaluates in IEEE 754 `f64` (`-0.0 -> 0.0`, non-finite overflow -> `#NUM!`). Excludes volatile functions, dynamic-array spilling, implicit intersection, and wildcards (see Section 9 for omitted Excel functions and composition patterns).
- Strict integers: Every discrete integer parameter (`ROUND*` `num_digits`, `CHOOSE`/`INDEX` indices, lookup modes, `DATE`/`EDATE`/`EOMONTH`/`YEARFRAC`, TVM `type`) rejects fractional floats and magnitudes `|n| > 2^53 - 1` with `#NUM!` before `#VALUE!`/`#REF!` range checks run.
- Excel formula limits (`F8Error`): Caps function-call nesting depth at `64`, argument count per call at `255`, and quoted formula string literals at `255` UTF-16 code units (coordinate keys like `Table["<long-id>", "c1"]` are unrestricted; put long text in cells and reference them).
- Lowered formula length & `_xlfn.` prefixes: Caps emitted Excel formulas at `8,192` UTF-16 code units including leading `=` and automatic `_xlfn.` prefixes (`+6` units per call on the 6 built-in future functions: `STDEV.S`, `PERCENTILE.INC`, `NORM.S.DIST`, `NORM.S.INV`, `XLOOKUP`, and `XMATCH`; all other built-ins emit unprefixed).

### Compile-Time Validation (`F8Error`)

Static type, shape, and role checks run at `compile()` across both active and untaken lazy branches (`IF`, `IFERROR`, `CHOOSE`, `XLOOKUP`); empty-cell checks run on evaluated paths:

- Strict typing: Arithmetic and numeric params require `Number`; logical conditions (`IF`, `NOT`, `AND`, `OR`) and `NORM.S.DIST` `cumulative` require `Boolean`; relational ops (`=`, `<>`, `<`, `<=`, `>`, `>=`) require matching non-empty types (`Number`, ASCII case-insensitive `Text`, or `Boolean`). No implicit coercions; root formulas cannot evaluate to empty.
- Role policy: Aggregated range/series parameters of `SUM`, `AVERAGE`, `MIN`, `MAX`, `MEDIAN`, `STDEV.S`, `PERCENTILE.INC` (`array`), `COUNT`, `SUMPRODUCT`, `NPV` (`value1..`), `IRR` (`values`), `XNPV` (`values`, `dates`), and `XIRR` (`values`, `dates`) reject `descriptor` columns, `Text`, and `Boolean`. Vertical 1D slices on a single `descriptor` column (`Table["r1".."r2", "item"]`) are valid in `XLOOKUP`, `XMATCH`, `INDEX`, `AND`, and `OR` (horizontal slices across `descriptor` columns fail resolution; see `references/syntax-and-grid.md`). Scalar control parameters (`k`, `rate`, `guess`) accept any column role.
- Empty policy: Scalar args and single-cell non-slice refs reject empty across all functions. `NPV`/`IRR`/`XNPV`/`XIRR` also reject empty cells inside `start..end` slices (use explicit `0.0`), while math, statistical, and logical aggregations (`SUM`, `AVERAGE`, `MIN`, `MAX`, `MEDIAN`, `STDEV.S`, `PERCENTILE.INC`, `COUNT`, `SUMPRODUCT`, `AND`, `OR`) skip sparse empty cells inside syntactic `start..end` slices.
- Monomorphic branches: Result arms of `IF`, `CHOOSE`, `IFERROR`, and `XLOOKUP` (`return_array` + `if_not_found`) must unify to one scalar type and cannot evaluate to empty. `NA()` acts as a polymorphic bottom (`#N/A`) unifying with any arm type; runtime-error formulas preserve their static type downstream.
- Range-only slots & geometry: Rejects syntactic `start..end` slices in scalar contexts. Range-only slots (`COUNT`, `SUMPRODUCT`, `PERCENTILE.INC` `array`, `XLOOKUP`/`XMATCH`/`INDEX` arrays, `IRR`/`XNPV`/`XIRR` series) require `Table[...]` refs.
  - Shape rules: `SUMPRODUCT` and `XLOOKUP` require matching `(rows, cols)`; `XNPV` and `XIRR` require equal-length 1D ranges; `XLOOKUP`, `XMATCH`, `XNPV`, and `XIRR` require 1D ranges; 2D `INDEX` requires `col_num`.
  - Lookup homogeneity: Lookup and `INDEX` arrays must be type-homogeneous (`lookup_value` statically matches `lookup_array`), rejecting empty keys, single-cell non-slice empty refs, and selected empty return elements.
- Unique-cell aggregations: Direct `Table[...]` reference arguments (single cells or overlapping `start..end` slices) inside one `SUM`, `AVERAGE`, `COUNT`, `MEDIAN`, or `STDEV.S` call cannot reference the same cell twice (`F8Error`, active or dormant). Derived expressions (`SUM(x, x / 2)`, `SUM(x, IF(c, x, 0))`) and idempotent or positional functions (`MAX`, `MIN`, `AND`, `OR`, `SUMPRODUCT`, `NPV`, `CHOOSE`) remain valid.

### Argument Omission (`_`)

- Pass `_` to skip an intermediate optional parameter when followed by an explicit argument (`PMT(r, n, pv, _, 1)`, `RATE(n, pmt, pv, _, _, 0.05)`, `XLOOKUP(k, look, ret, _, -1)`), binding to the default (or lazy `if_not_found` -> `#N/A`) and lowering to `,,`.
- Drop trailing optionals directly rather than passing `_`; omitting required or trailing optional arguments with `_` throws `F8Error`.

### Runtime Excel Errors

Stored as cell values; propagate downstream unless trapped by `IFERROR`, inspected by `ISERROR`, ignored by `COUNT` or linear `XLOOKUP`/`XMATCH` `lookup_array` scans, or inside an untaken lazy branch:

- `#DIV/0!`: `x / 0`, `0 ^ -k`, `MOD(x, 0)`, all-empty `AVERAGE` slice, `< 2` numbers in `STDEV.S`, `NPV` `rate = -1.0`, `NPER` at `rate = 0, pmt = 0`.
- `#VALUE!`: `CHOOSE` `index_num` outside `1..=N`, all-empty `AND`/`OR` slice, unsupported `XLOOKUP`/`XMATCH` modes (including wildcard `2`), empty/unsorted binary-search `lookup_array` (errors in binary-search arrays bubble).
- `#REF!`: Out-of-bounds `INDEX` `row_num` or `col_num`.
- `#NUM!`: Arithmetic overflow/`NaN`/`Inf`, `0 ^ 0`, negative base with fractional exponent, non-integer or `|n| > 2^53 - 1` at strict-integer parameters, date serials outside `1..=2958465` (including `0`), plus function-specific domain and solver failures documented in Sections 2–7.
- `#N/A`: `NA()`, unmatched `XLOOKUP` (without `if_not_found`), or unmatched `XMATCH`.

## 2. Math and Aggregation (13)

All parameters require `Number`; aggregations follow Section 1 `descriptor` and sparse-empty rules.

- `ABS(number)`: Scalar `Number`.
- `LN(number)`: `number <= 0` -> `#NUM!`.
- `EXP(number)`: Overflow (`> ~709.78`) -> `#NUM!`.
- `MOD(number, divisor)`: Floored remainder (divisor-sign rule); `divisor = 0` -> `#DIV/0!`; `|number / divisor| > 2^53 - 1` -> `#NUM!`.
- `SUM(number1, [number2], ...)`: Sparse empties in slices -> `0.0`.
- `AVERAGE(number1, [number2], ...)`: Skips sparse empties; all-empty slice -> `#DIV/0!`.
- `COUNT(value1, [value2], ...)`: Range-only `Table[...]` `measure` refs; ignores sparse empties and runtime error cells.
- `MAX(number1, [number2], ...)`: Skips sparse empties; all-empty slice -> `0.0`.
- `MIN(number1, [number2], ...)`: Skips sparse empties; all-empty slice -> `0.0`.
- `ROUND(number, num_digits)`: 15-sig-digit base-10 half-away-from-zero; strict integer `num_digits` (`#NUM!`).
- `ROUNDUP(number, num_digits)`: 15-sig-digit away from zero; strict integer `num_digits` (`#NUM!`).
- `ROUNDDOWN(number, num_digits)`: 15-sig-digit toward zero; strict integer `num_digits` (`#NUM!`).
- `SUMPRODUCT(array1, [array2], ...)`: Equal-dimension `(rows, cols)` `Table[...]` `measure` ranges; sparse empties -> `0.0`.

For omitted conditional aggregations (`COUNTA`, `SUMIFS`..`MAXIFS`) and composition patterns, see Section 9.

## 3. Statistical (5)

Range-accepting statistical functions follow Section 1 `descriptor`, sparse-empty, and `_xlfn.` rules (`STDEV.S`, `PERCENTILE.INC`, `NORM.S.DIST`, `NORM.S.INV` emit `_xlfn.`; `MEDIAN` is unprefixed).

- `MEDIAN(number1, [number2], ...)`: Skips sparse empties; all-empty slice -> `#NUM!`.
- `STDEV.S(number1, [number2], ...)`: Sample standard deviation (compensated two-pass centered); skips sparse empties; `< 2` numeric observations -> `#DIV/0!`.
- `PERCENTILE.INC(array, k)`: Inclusive `k`-th percentile over a 1D or 2D `Table[...]` `measure` range (`k` scalar `Number` in `[0, 1]`); skips sparse empties; all-empty slice or `k` outside `[0, 1]` -> `#NUM!`.
- `NORM.S.DIST(z, cumulative)`: Standard normal CDF (`cumulative = TRUE`) or PDF (`cumulative = FALSE`); strict `Boolean` `cumulative` (`0`/`1` throws `F8Error`); subnormal outputs `< 2.225e-308` flush to `0.0`; PDF `z^2` overflow -> `#NUM!`.
- `NORM.S.INV(probability)`: Inverse standard normal CDF (`0 < probability < 1`, else `#NUM!`).

For omitted statistical aliases and algebraic wrappers (`STDEV`, `VAR.S`, `QUARTILE.*`, `NORM.DIST`/`NORM.INV`, etc.), see Section 9.

## 4. Logical and Branching (6)

- `IF(logical_test, value_if_true, value_if_false)`: 3-arg required, short-circuiting, `Boolean` condition, monomorphic arms (`NA()` allowed).
- `IFERROR(value, value_if_error)`: Short-circuiting; traps runtime Excel errors only (`F8Error` propagates); monomorphic arms.
- `AND(logical1, [logical2], ...)`: `Boolean` only; skips sparse empties in slices; zero inputs -> `#VALUE!`.
- `OR(logical1, [logical2], ...)`: `Boolean` only; skips sparse empties in slices; zero inputs -> `#VALUE!`.
- `NOT(logical)`: Scalar `Boolean`.
- `CHOOSE(index_num, value1, [value2], ...)`: Short-circuiting 1-based; strict integer `index_num` (non-int -> `#NUM!`, outside `1..=N` -> `#VALUE!`); monomorphic arms.

For omitted logical functions (`IFS`, `SWITCH`), see Section 9.

## 5. Financial and Discounting (9)

Cash-flow and date slices reject empty cells (`F8Error`; use explicit `0.0`) and `descriptor` columns. TVM quintet (`PMT`, `PV`, `FV`, `NPER`, `RATE`) takes scalar `Number` arguments with strict integer `type` in `{0, 1}` (`0` end / `1` beginning), rejects `rate <= -1.0` uniformly (`#NUM!`), and emits native unprefixed Excel formulas.

- `NPV(rate, value1, [value2], ...)`: Periodic starting at `t = 1`; `rate = -1.0` -> `#DIV/0!` (`rate < -1.0` allowed).
- `XNPV(rate, values, dates)`: Actual/365 over equal-length 1D `measure` ranges; requires `rate > 0.0`, serials `1..=2958465`, and `trunc(d_i) >= trunc(d_1)` (else `#NUM!`).
- `IRR(values, [guess])`: `measure` range, default `guess = 0.10`; `#NUM!` on `guess <= -1.0`, `< 2` cash flows, no sign alternation, or no root `> -1.0`.
- `XIRR(values, dates, [guess])`: Actual/365 over equal-length 1D `measure` ranges, default `guess = 0.10`; `#NUM!` on `guess <= -1.0`, `< 2` cash flows, invalid dates, `trunc(d_i) < trunc(d_1)`, no net sign alternation across distinct dates, or no root `> -1.0`.
- `PMT(rate, nper, pv, [fv], [type])`: Defaults `fv = 0.0`, `type = 0`; supports `rate = 0.0`, negative `nper`, tiny rates, and perpetuity-limit large `nper`; invalid `type`, `rate <= -1.0`, or `nper = 0` -> `#NUM!`.
- `PV(rate, nper, pmt, [fv], [type])`: Defaults `fv = 0.0`, `type = 0`; supports `rate = 0.0`, `nper = 0` (`-fv`), negative `nper`, tiny rates, and perpetuity-limit large `nper`; invalid `type`, `rate <= -1.0`, or non-finite overflow -> `#NUM!`.
- `FV(rate, nper, pmt, [pv], [type])`: Defaults `pv = 0.0`, `type = 0`; supports `rate = 0.0`, `nper = 0` (`-pv`), negative `nper`, tiny rates, and negative-rate large `nper`; invalid `type`, `rate <= -1.0`, or non-finite overflow -> `#NUM!`.
- `NPER(rate, pmt, pv, [fv], [type])`: Defaults `fv = 0.0`, `type = 0`; returns continuous `f64` (including negative `nper`); `rate = 0, pmt = 0` -> `#DIV/0!`; invalid `type`, `rate <= -1.0`, perpetuity, indeterminate, or opposite-sign numerator/denominator -> `#NUM!`.
- `RATE(nper, pmt, pv, [fv], [type], [guess])`: Defaults `fv = 0.0`, `type = 0`, `guess = 0.10`; supports fractional `nper > 0`, huge `nper`, negative roots in `(-1, 0)`, and multi-root `guess` affinity; `#NUM!` on `nper <= 0`, `guess <= -1.0`, invalid `type`, indeterminate `nper = 1`, missing effective sign opposition, or no root `> -1.0`.

For omitted debt amortization and TVM helpers (`IPMT`, `PPMT`, `CUMIPMT`, `CUMPRINC`, `EFFECT`, `NOMINAL`), see Section 9.

## 6. Lookup and Reference (3)

Emitted `.xlsx` formulas automatically prefix `_xlfn.` on `XLOOKUP` and `XMATCH` (`INDEX` stays unprefixed).

- `XLOOKUP(lookup_value, lookup_array, return_array, [if_not_found], [match_mode], [search_mode])`: Homogeneous 1D `Table[...]` arrays of matching `(rows, cols)` (both vertical or both horizontal); `lookup_value` matches `lookup_array` type; monomorphic with lazy `if_not_found`.
  - Defaults `match_mode = 0`, `search_mode = 1`; linear search skips sparse empties and runtime errors; single-cell non-slice empty refs or selected empty return/`if_not_found` throw `F8Error`; miss -> `if_not_found` or `#N/A`.
- `XMATCH(lookup_value, lookup_array, [match_mode], [search_mode])`: 1-based position in homogeneous 1D `Table[...]` matching `lookup_value` type; defaults `match_mode = 0`, `search_mode = 1`; linear search skips sparse empties and runtime errors; single-cell non-slice empty refs throw `F8Error`; miss -> `#N/A`.
- `INDEX(array, row_num, [col_num])`: 1-based strict integer indices (`#NUM!` / `#REF!`) into homogeneous 1D or 2D `Table[...]`; single-cell non-slice empty `array` or selected empty throws `F8Error`.
  - On 1D vectors, omitting `col_num` indexes along the vector axis (`N x 1` or `1 x N`); passing `col_num` indexes 2D coordinates directly (`1 x N` requires `INDEX(arr, 1, col_num)`). On 2D matrices, `col_num` is required.

### `match_mode` and `search_mode` (`XLOOKUP`, `XMATCH`)

Both require strict integer `Number` (`#NUM!` on non-integer or out-of-safe-range; `#VALUE!` on unsupported code):

- `match_mode`: `0` (default) exact (ASCII case-insensitive for text), `-1` exact or next smaller, `1` exact or next larger (wildcard `2` unsupported -> `#VALUE!`).
- `search_mode`: `1` (default) first-to-last, `-1` last-to-first, `2` binary ascending (first exact match on duplicates), `-2` binary descending (last exact match on duplicates); approximate misses return the duplicate adjacent to the insertion point.
  - Binary modes (`2`, `-2`) require every `lookup_array` cell to be non-empty, non-error, and monotonically sorted (`#VALUE!` on empty/unsorted; errors bubble).

## 7. Date and Time (7)

All input serials must lie in `1..=2958465` (`1900-01-01`..`9999-12-31`, rejecting `0`; else `#NUM!`). For omitted date helpers (`DAYS`), see Section 9.

- `DATE(year, month, day)`: Strict integer `year` (`1900..=9999`), `month` (`1..=12`), `day` (`1..=days_in_month`); preserves `1900-02-29` -> `60.0`; rejects 2-digit years and rollovers (`#NUM!`).
- `EDATE(start_date, months)`: Strict integer `months` shift clamping month-end (`1900-02` -> `59.0`; outside `1900..=9999` -> `#NUM!`).
- `EOMONTH(start_date, months)`: Last Gregorian day strict integer `months` away (`1900-02` -> `59.0`; outside `1900..=9999` -> `#NUM!`).
- `YEARFRAC(start_date, end_date, [basis])`: Order-independent year fraction (truncates fractional serial time); default strict integer `basis = 0` in `0..=4`.
- `YEAR(serial_number)`: Extracts 4-digit year (`1900..=9999`).
- `MONTH(serial_number)`: Extracts month (`1..=12`).
- `DAY(serial_number)`: Extracts day (`1..=31`).

### `YEARFRAC` `basis` Codes

`0` (default) US NASD 30/360, `1` Actual/Actual, `2` Actual/360, `3` Actual/365, `4` European 30/360.

## 8. Information (2)

- `ISERROR(value)`: `TRUE` for any runtime Excel error (`#DIV/0!`, `#VALUE!`, `#REF!`, `#NAME?`, `#NUM!`, `#N/A`), `FALSE` for `Number`/`Text`/`Boolean` (empty throws `F8Error`; compile-time `F8Error`s still fail).
- `NA()`: Returns `#N/A` with polymorphic bottom type unifying with any typed branch arm (e.g. `IF(ebitda > 0, ev / ebitda, NA())`).

For omitted information functions (`ISBLANK`, `IFNA`, `ISNA`), see Section 9.

## 9. Omitted Excel Functions and Composition Patterns

All omitted Excel functions fail compilation with `F8Error`. Use the supported replacements and composition patterns below:

### Volatile & Dynamic-Array Functions

Volatile functions (`NOW`, `TODAY`, `RAND`, `OFFSET`, `INDIRECT`) and runtime dynamic-array spill functions (`FILTER`, `SORT`, `UNIQUE`) are omitted (throw `F8Error`) to preserve a pure static DAG and deterministic layout; supply explicit date or driver input cells and static 2D coordinate selectors instead.

### Logical & Information (`ISBLANK`, `IFS`, `SWITCH`, `IFNA`, `ISNA`)

`ISBLANK`, `IFS`, `SWITCH`, `IFNA`, and `ISNA` are omitted (throw `F8Error`): use nested `IF` for `IFS`, `CHOOSE` or nested `IF` for `SWITCH`, `IFERROR` for `IFNA`, `ISERROR` for `ISNA`, and explicit non-empty modeling rather than `ISBLANK` (empty cell references are disallowed in scalar expressions per Section 1).

### Conditional Aggregations (`COUNTA`, `SUMIFS`, `COUNTIFS`, `AVERAGEIFS`, `MINIFS`, `MAXIFS`)

`COUNTA`, `SUMIFS`, `COUNTIFS`, `AVERAGEIFS`, `MINIFS`, and `MAXIFS` are omitted (throw `F8Error`). Choose between compile-time subsets (when membership is known at compile time) and live flag/helper formulas (when inclusion must react to edited inputs in `.xlsx`):

- Compile-time subset (`SUM`/`AVERAGE`/`COUNT`/`MEDIAN`/`STDEV.S`/`MIN`/`MAX`, plus single-slice `PERCENTILE.INC`): Supported compile-time patterns are contiguous slices (`T["r1".."r2", @col]`), variadic point refs (`MEDIAN(T["p1", "ev"], T["p3", "ev"])`), or sparse `null` cells inside a wider `start..end` slice (skipped with zero errors or warnings per Section 1).
  - Mechanical trade-offs: Static 0D text labels (such as `"NM"`) in formatted `measure` columns must remain outside numeric slices (including text inside a numeric slice throws `F8Error`) and can trigger `GRID_MEASURE_TEXT_INFLATION` on `grid` sheets; variadic lists exceeding `20` AST references trigger the non-blocking `FORMULA_COMPLEXITY` warning (each `start..end` slice counts as 1 reference).
- Live conditional sum: Helper `IF(cond, value, 0)` + `SUM(...)`, or `0`/`1` flag `IF(cond, 1, 0)` + `SUMPRODUCT(values, flags)`.
- Live conditional count: `0`/`1` flag `IF(cond, 1, 0)` (combine via `AND`/`OR`) + `SUM(flags)`.
- Live conditional average: `SUMPRODUCT(values, flags) / SUM(flags)` for finite values, or `SUM(zeroed_helper) / SUM(flags)` when excluded cells may be `NA()` (`SUMPRODUCT` propagates `#N/A` even against `0`; `SUM(flags) = 0` -> `#DIV/0!`).
- Live conditional `MIN`/`MAX`/`MEDIAN`: Dynamic conditional `MIN`/`MAX` can use a sentinel helper (`IF(flag = 1, value, sentinel)` above/below the metric's range) paired with an empty-match guard (`IF(SUM(flag) > 0, MIN(helper), NA())`), but sentinels silently fail if live inputs cross the bound and inline sentinels outside `{0, 1, 2, -1, -2}` trigger the non-blocking `FORMULA_HARDCODED_LITERAL` warning (use a labeled input cell for the sentinel, or a compile-time subset / `recompute()` when membership is fixed). Dynamic conditional `MEDIAN` has no non-array Excel equivalent.

### Statistical Legacy Aliases & Algebraic Wrappers

Omitted legacy aliases and algebraic wrappers (`STDEV`, `STDEVP`, `STDEV.P`, `VAR.S`, `PERCENTILE`, `PERCENTILE.EXC`, `QUARTILE.*`, `NORM.DIST`, `NORM.INV`, `NORMSDIST`, `NORMSINV`) throw `F8Error`; compose `NORM.DIST(x, mu, sigma, TRUE)` as `NORM.S.DIST((x - mu) / sigma, TRUE)` (divide PDF by `sigma`), `NORM.INV(p, mu, sigma)` as `mu + sigma * NORM.S.INV(p)`, and `QUARTILE.INC(r, q)` as `PERCENTILE.INC(r, q / 4)`.

### Debt Amortization & TVM Helpers (`IPMT`, `PPMT`, `CUMIPMT`, `CUMPRINC`, `EFFECT`, `NOMINAL`)

`IPMT`, `PPMT`, `CUMIPMT`, `CUMPRINC`, `EFFECT`, and `NOMINAL` are omitted (`F8Error`). Model per-period interest and principal with `PMT` on a 2D balance schedule: `scheduled_pmt = PMT(rate, nper, -opening_principal)`, `opening_balance = @table["closing_balance", col.prev]`, `interest = opening_balance * rate`, `principal = scheduled_pmt - interest` (or `MIN(opening_balance, scheduled_pmt - interest)`), `closing_balance = opening_balance - principal`. Compose `EFFECT(r, m)` as `(1 + r / m)^m - 1` and `NOMINAL(e, m)` as `m * ((1 + e)^(1 / m) - 1)`.

### Date Helpers (`DAYS`)

`DAYS` is omitted (`F8Error`); subtract date serials directly (`end_date - start_date`).
