import type {
  CellCompareRuleInput,
  CellComparisonOp,
  CellIsOptions,
  ColorScaleOptions,
  ConditionalFormatRuleInput,
  DiscreteFormatStyleInput,
  DivergingColorScaleOptions,
  HighestScaleAnchorInput,
  LowestScaleAnchorInput,
  NumberScaleAnchorInput,
  PercentileScaleAnchorInput,
  ScaleAnchorInput,
  ScaleDirection,
  SemanticTone,
  SequentialColorScaleOptions,
  TextThresholdInput,
  ThreeColorScaleRuleInput,
  ThresholdValueInput,
  ToneStyleMode,
  TwoColorScaleRuleInput,
} from "./types.js"
import {
  describeValueKind,
  findUnknownObjectKey,
  isPlainObject,
} from "./validation.js"

const MAX_EXCEL_FORMULA_STRING_UTF16 = 255

const VALID_TONES: ReadonlySet<string> = new Set([
  "positive",
  "negative",
  "warning",
  "neutral",
])
const VALID_MODES: ReadonlySet<string> = new Set([
  "fill_and_text",
  "fill_only",
  "text_only",
])
const VALID_OPS: ReadonlySet<string> = new Set([
  "equal",
  "not_equal",
  "greater_than",
  "greater_than_or_equal",
  "less_than",
  "less_than_or_equal",
])
const ORDERING_OPS: ReadonlySet<string> = new Set([
  "greater_than",
  "greater_than_or_equal",
  "less_than",
  "less_than_or_equal",
])
const VALID_DIRECTIONS: ReadonlySet<string> = new Set([
  "high_is_good",
  "low_is_good",
])
const VALID_PALETTES: ReadonlySet<string> = new Set(["diverging", "sequential"])

const ALLOWED_CELL_IS_OPTION_KEYS: ReadonlySet<string> = new Set([
  "tone",
  "mode",
  "stopIfTrue",
])
const ALLOWED_COLOR_SCALE_OPTION_KEYS: ReadonlySet<string> = new Set([
  "palette",
  "direction",
  "min",
  "mid",
  "max",
])
const ALLOWED_CELL_COMPARE_KEYS: ReadonlySet<string> = new Set([
  "kind",
  "op",
  "value",
  "style",
  "stopIfTrue",
])
const ALLOWED_TWO_COLOR_KEYS: ReadonlySet<string> = new Set([
  "kind",
  "direction",
  "min",
  "max",
])
const ALLOWED_THREE_COLOR_KEYS: ReadonlySet<string> = new Set([
  "kind",
  "direction",
  "min",
  "mid",
  "max",
])
const ALLOWED_STYLE_KEYS: ReadonlySet<string> = new Set(["tone", "mode"])
const ALLOWED_THRESHOLD_KEYS: ReadonlySet<string> = new Set(["kind", "value"])
const ALLOWED_UNIT_ANCHOR_KEYS: ReadonlySet<string> = new Set(["kind"])
const ALLOWED_VALUE_ANCHOR_KEYS: ReadonlySet<string> = new Set([
  "kind",
  "value",
])

type AnchorSlot = "min" | "mid" | "max"

function assertPlainKeys(
  value: unknown,
  label: string,
  allowed: ReadonlySet<string>
): Readonly<Record<string, unknown>> {
  if (!isPlainObject(value)) {
    throw new Error(
      `${label} must be a plain object, got ${describeValueKind(value)}`
    )
  }
  const unknownKey = findUnknownObjectKey(value, allowed)
  if (unknownKey !== null) {
    throw new Error(`Unknown ${label} key '${unknownKey}'`)
  }
  return value
}

function validateFiniteNumber(value: unknown, label: string): number {
  if (typeof value !== "number") {
    throw new Error(
      `${label} must be a finite number, got ${describeValueKind(value)}`
    )
  }
  if (!Number.isFinite(value)) {
    throw new Error(`${label} must be finite, got ${String(value)}`)
  }
  return value
}

function validateOp(op: unknown): CellComparisonOp {
  if (typeof op !== "string") {
    throw new Error(
      `Comparison operator 'op' must be a string, got ${describeValueKind(op)}`
    )
  }
  if (!VALID_OPS.has(op)) {
    throw new Error(`Invalid comparison operator '${op}'`)
  }
  return op as CellComparisonOp
}

function validateTone(tone: unknown): SemanticTone {
  if (typeof tone !== "string") {
    throw new Error(
      `Conditional format 'tone' must be a string, got ${describeValueKind(tone)}`
    )
  }
  if (!VALID_TONES.has(tone)) {
    throw new Error(`Invalid semantic tone '${tone}'`)
  }
  return tone as SemanticTone
}

function validateMode(mode: unknown): ToneStyleMode {
  if (typeof mode !== "string") {
    throw new Error(
      `Conditional format 'mode' must be a string, got ${describeValueKind(mode)}`
    )
  }
  if (!VALID_MODES.has(mode)) {
    throw new Error(`Invalid tone style mode '${mode}'`)
  }
  return mode as ToneStyleMode
}

function validateDirection(direction: unknown): ScaleDirection {
  if (typeof direction !== "string") {
    throw new Error(
      `Color scale 'direction' must be a string, got ${describeValueKind(direction)}`
    )
  }
  if (!VALID_DIRECTIONS.has(direction)) {
    throw new Error(
      `Invalid scale direction '${direction}'; expected 'high_is_good' or 'low_is_good'`
    )
  }
  return direction as ScaleDirection
}

function validateTextThreshold(
  text: string,
  op: CellComparisonOp
): TextThresholdInput {
  if (ORDERING_OPS.has(op)) {
    throw new Error(
      `Text threshold cannot use ordering operator '${op}'; use 'equal' or 'not_equal'`
    )
  }
  if (text.length > MAX_EXCEL_FORMULA_STRING_UTF16) {
    throw new Error(
      `Text threshold length (${text.length} UTF-16 code units) exceeds Excel's maximum (${MAX_EXCEL_FORMULA_STRING_UTF16})`
    )
  }
  return { kind: "text", value: text }
}

function validateAnchorForSlot(
  anchor: unknown,
  slot: AnchorSlot
): ScaleAnchorInput {
  if (!isPlainObject(anchor)) {
    throw new Error(
      `Color scale '${slot}' anchor must be a ScaleAnchor object (e.g. cf.lowest(), cf.number(v), cf.percentile(v)), got ${describeValueKind(anchor)}`
    )
  }
  const kind = anchor.kind
  if (typeof kind !== "string") {
    throw new Error(`Color scale '${slot}' anchor requires a string 'kind'`)
  }

  if (kind === "lowest") {
    assertPlainKeys(anchor, `scale anchor '${slot}'`, ALLOWED_UNIT_ANCHOR_KEYS)
    if (slot !== "min") {
      throw new Error(
        `Scale anchor 'lowest' is only valid on 'min', not '${slot}'`
      )
    }
    return { kind: "lowest" }
  }

  if (kind === "highest") {
    assertPlainKeys(anchor, `scale anchor '${slot}'`, ALLOWED_UNIT_ANCHOR_KEYS)
    if (slot !== "max") {
      throw new Error(
        `Scale anchor 'highest' is only valid on 'max', not '${slot}'`
      )
    }
    return { kind: "highest" }
  }

  if (kind === "number") {
    assertPlainKeys(anchor, `scale anchor '${slot}'`, ALLOWED_VALUE_ANCHOR_KEYS)
    if (!Object.hasOwn(anchor, "value") || anchor.value === undefined) {
      throw new Error(`Number scale anchor '${slot}' requires 'value'`)
    }
    const val = validateFiniteNumber(
      anchor.value,
      `Scale anchor '${slot}' value`
    )
    return { kind: "number", value: val }
  }

  if (kind === "percentile") {
    assertPlainKeys(anchor, `scale anchor '${slot}'`, ALLOWED_VALUE_ANCHOR_KEYS)
    if (!Object.hasOwn(anchor, "value") || anchor.value === undefined) {
      throw new Error(`Percentile scale anchor '${slot}' requires 'value'`)
    }
    const val = validateFiniteNumber(
      anchor.value,
      `Scale anchor '${slot}' percentile`
    )
    if (val < 0 || val > 100) {
      throw new Error(
        `Scale anchor '${slot}' percentile must be in [0, 100], got ${String(val)}`
      )
    }
    return { kind: "percentile", value: val }
  }

  throw new Error(
    `Invalid scale anchor kind '${kind}' on '${slot}'; expected 'lowest', 'highest', 'number', or 'percentile'`
  )
}

function validateAnchorPair(
  lowerSlot: AnchorSlot,
  lower: ScaleAnchorInput,
  upperSlot: AnchorSlot,
  upper: ScaleAnchorInput
): void {
  if (
    (lower.kind === "number" && upper.kind === "number") ||
    (lower.kind === "percentile" && upper.kind === "percentile")
  ) {
    if (lower.value > upper.value) {
      throw new Error(
        `Inverted color scale bounds: '${lowerSlot}' (${String(lower.value)}) exceeds '${upperSlot}' (${String(upper.value)})`
      )
    }
  }
}

function lowest(): LowestScaleAnchorInput {
  return { kind: "lowest" }
}

function highest(): HighestScaleAnchorInput {
  return { kind: "highest" }
}

function number(value: number): NumberScaleAnchorInput {
  return {
    kind: "number",
    value: validateFiniteNumber(value, "Scale anchor number"),
  }
}

function percentile(value: number): PercentileScaleAnchorInput {
  const val = validateFiniteNumber(value, "Scale anchor percentile")
  if (val < 0 || val > 100) {
    throw new Error(
      `Scale anchor percentile must be in [0, 100], got ${String(val)}`
    )
  }
  return { kind: "percentile", value: val }
}

function cellIs(
  op: CellComparisonOp,
  value: number | string,
  options: CellIsOptions
): CellCompareRuleInput {
  const validatedOp = validateOp(op)
  const rawOptions = assertPlainKeys(
    options,
    "cf.cellIs options",
    ALLOWED_CELL_IS_OPTION_KEYS
  )
  if (!Object.hasOwn(rawOptions, "tone") || rawOptions.tone === undefined) {
    throw new Error("cf.cellIs options requires 'tone'")
  }
  const validatedTone = validateTone(rawOptions.tone)
  const validatedMode: ToneStyleMode =
    rawOptions.mode !== undefined
      ? validateMode(rawOptions.mode)
      : "fill_and_text"
  if (
    rawOptions.stopIfTrue !== undefined &&
    typeof rawOptions.stopIfTrue !== "boolean"
  ) {
    throw new Error(
      `'stopIfTrue' must be a boolean, got ${describeValueKind(rawOptions.stopIfTrue)}`
    )
  }

  let threshold: ThresholdValueInput
  if (typeof value === "number") {
    threshold = {
      kind: "number",
      value: validateFiniteNumber(value, "Conditional format threshold"),
    }
  } else if (typeof value === "string") {
    threshold = validateTextThreshold(value, validatedOp)
  } else {
    throw new Error(
      `Conditional format threshold must be a finite number or string, got ${describeValueKind(value)}`
    )
  }

  return {
    kind: "cell_compare",
    op: validatedOp,
    value: threshold,
    style: { tone: validatedTone, mode: validatedMode },
    ...(rawOptions.stopIfTrue === true ? { stopIfTrue: true } : {}),
  }
}

function colorScale(
  options: SequentialColorScaleOptions
): TwoColorScaleRuleInput
function colorScale(
  options?: DivergingColorScaleOptions
): ThreeColorScaleRuleInput
function colorScale(
  options?: ColorScaleOptions
): TwoColorScaleRuleInput | ThreeColorScaleRuleInput
function colorScale(
  options?: ColorScaleOptions
): TwoColorScaleRuleInput | ThreeColorScaleRuleInput {
  const rawOptions =
    options === undefined
      ? {}
      : assertPlainKeys(
          options,
          "cf.colorScale options",
          ALLOWED_COLOR_SCALE_OPTION_KEYS
        )

  const rawPalette =
    rawOptions.palette !== undefined ? rawOptions.palette : "diverging"
  if (typeof rawPalette !== "string") {
    throw new Error(
      `Color scale 'palette' must be a string, got ${describeValueKind(rawPalette)}`
    )
  }
  if (!VALID_PALETTES.has(rawPalette)) {
    throw new Error(
      `Invalid color scale palette '${rawPalette}'; expected 'diverging' or 'sequential'`
    )
  }

  const direction: ScaleDirection =
    rawOptions.direction !== undefined
      ? validateDirection(rawOptions.direction)
      : "high_is_good"

  const resolvedMin =
    rawOptions.min === undefined
      ? lowest()
      : validateAnchorForSlot(rawOptions.min, "min")
  const resolvedMax =
    rawOptions.max === undefined
      ? highest()
      : validateAnchorForSlot(rawOptions.max, "max")

  if (rawPalette === "sequential") {
    if (rawOptions.mid !== undefined) {
      throw new Error("Sequential (two-color) scale does not accept 'mid'")
    }
    validateAnchorPair("min", resolvedMin, "max", resolvedMax)
    return {
      kind: "two_color_scale",
      direction,
      min: resolvedMin,
      max: resolvedMax,
    }
  }

  const resolvedMid =
    rawOptions.mid === undefined
      ? percentile(50)
      : validateAnchorForSlot(rawOptions.mid, "mid")
  validateAnchorPair("min", resolvedMin, "mid", resolvedMid)
  validateAnchorPair("mid", resolvedMid, "max", resolvedMax)
  validateAnchorPair("min", resolvedMin, "max", resolvedMax)
  return {
    kind: "three_color_scale",
    direction,
    min: resolvedMin,
    mid: resolvedMid,
    max: resolvedMax,
  }
}

function validateThresholdObject(
  value: unknown,
  op: CellComparisonOp
): ThresholdValueInput {
  const raw = assertPlainKeys(
    value,
    "cell_compare threshold",
    ALLOWED_THRESHOLD_KEYS
  )
  const kind = raw.kind
  if (!Object.hasOwn(raw, "value") || raw.value === undefined) {
    throw new Error("ThresholdValue requires 'value'")
  }
  if (kind === "number") {
    return {
      kind: "number",
      value: validateFiniteNumber(raw.value, "Number threshold value"),
    }
  }
  if (kind === "text") {
    if (typeof raw.value !== "string") {
      throw new Error(
        `Text threshold 'value' must be a string, got ${describeValueKind(raw.value)}`
      )
    }
    return validateTextThreshold(raw.value, op)
  }
  throw new Error(
    `Invalid threshold kind '${String(kind)}'; expected 'number' or 'text'`
  )
}

function validateStyleObject(style: unknown): DiscreteFormatStyleInput {
  const raw = assertPlainKeys(
    style,
    "conditional format style",
    ALLOWED_STYLE_KEYS
  )
  if (!Object.hasOwn(raw, "tone") || raw.tone === undefined) {
    throw new Error("Conditional format style requires 'tone'")
  }
  const tone = validateTone(raw.tone)
  if (raw.mode !== undefined) {
    return { tone, mode: validateMode(raw.mode) }
  }
  return { tone }
}

export function validateConditionalFormatRule(
  rule: unknown
): ConditionalFormatRuleInput {
  if (!isPlainObject(rule)) {
    throw new Error(
      `Conditional format 'rule' must be a plain object, got ${describeValueKind(rule)}`
    )
  }
  const kind = rule.kind
  if (typeof kind !== "string") {
    throw new Error("Conditional format rule requires a string 'kind'")
  }

  if (kind === "cell_compare") {
    assertPlainKeys(rule, "cell_compare rule", ALLOWED_CELL_COMPARE_KEYS)
    if (!Object.hasOwn(rule, "op") || rule.op === undefined) {
      throw new Error("cell_compare rule requires 'op'")
    }
    if (!Object.hasOwn(rule, "value") || rule.value === undefined) {
      throw new Error("cell_compare rule requires 'value'")
    }
    if (!Object.hasOwn(rule, "style") || rule.style === undefined) {
      throw new Error("cell_compare rule requires 'style'")
    }
    const op = validateOp(rule.op)
    const value = validateThresholdObject(rule.value, op)
    const style = validateStyleObject(rule.style)
    if (rule.stopIfTrue !== undefined && typeof rule.stopIfTrue !== "boolean") {
      throw new Error(
        `'stopIfTrue' must be a boolean, got ${describeValueKind(rule.stopIfTrue)}`
      )
    }
    return {
      kind: "cell_compare",
      op,
      value,
      style,
      ...(rule.stopIfTrue === true ? { stopIfTrue: true } : {}),
    }
  }

  if (kind === "two_color_scale") {
    assertPlainKeys(rule, "two_color_scale rule", ALLOWED_TWO_COLOR_KEYS)
    if (!Object.hasOwn(rule, "min") || rule.min === undefined) {
      throw new Error("two_color_scale rule requires 'min'")
    }
    if (!Object.hasOwn(rule, "max") || rule.max === undefined) {
      throw new Error("two_color_scale rule requires 'max'")
    }
    const min = validateAnchorForSlot(rule.min, "min")
    const max = validateAnchorForSlot(rule.max, "max")
    validateAnchorPair("min", min, "max", max)
    const direction =
      rule.direction !== undefined
        ? validateDirection(rule.direction)
        : undefined
    return {
      kind: "two_color_scale",
      ...(direction !== undefined ? { direction } : {}),
      min,
      max,
    }
  }

  if (kind === "three_color_scale") {
    assertPlainKeys(rule, "three_color_scale rule", ALLOWED_THREE_COLOR_KEYS)
    if (!Object.hasOwn(rule, "min") || rule.min === undefined) {
      throw new Error("three_color_scale rule requires 'min'")
    }
    if (!Object.hasOwn(rule, "mid") || rule.mid === undefined) {
      throw new Error("three_color_scale rule requires 'mid'")
    }
    if (!Object.hasOwn(rule, "max") || rule.max === undefined) {
      throw new Error("three_color_scale rule requires 'max'")
    }
    const min = validateAnchorForSlot(rule.min, "min")
    const mid = validateAnchorForSlot(rule.mid, "mid")
    const max = validateAnchorForSlot(rule.max, "max")
    validateAnchorPair("min", min, "mid", mid)
    validateAnchorPair("mid", mid, "max", max)
    validateAnchorPair("min", min, "max", max)
    const direction =
      rule.direction !== undefined
        ? validateDirection(rule.direction)
        : undefined
    return {
      kind: "three_color_scale",
      ...(direction !== undefined ? { direction } : {}),
      min,
      mid,
      max,
    }
  }

  throw new Error(
    `Invalid conditional format rule kind '${kind}'; expected 'cell_compare', 'two_color_scale', or 'three_color_scale'`
  )
}

export const cf = Object.freeze({
  cellIs,
  colorScale,
  lowest,
  highest,
  number,
  percentile,
})
