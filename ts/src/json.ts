import { F8Error, SpecificationError } from "./errors.js"

function describeDisallowedObject(val: unknown): string | null {
  if (val instanceof Date) {
    return "Date"
  }
  if (val instanceof Map) {
    return "Map"
  }
  if (val instanceof Set) {
    return "Set"
  }
  if (val instanceof RegExp) {
    return "RegExp"
  }
  if (val instanceof String) {
    return "boxed String"
  }
  if (val instanceof Boolean) {
    return "boxed Boolean"
  }
  if (val instanceof ArrayBuffer || ArrayBuffer.isView(val)) {
    return "binary buffer"
  }
  return null
}

function rejectNonJsonValue(val: unknown, table: string | null): void {
  if (typeof val === "number") {
    if (!Number.isFinite(val)) {
      const msg = `Numeric value '${String(val)}' must be finite`
      throw new SpecificationError(msg, table, msg)
    }
    return
  }
  if (val instanceof Number) {
    const primitive = val.valueOf()
    if (!Number.isFinite(primitive)) {
      const msg = `Numeric value '${String(primitive)}' must be finite`
      throw new SpecificationError(msg, table, msg)
    }
    const msg = "invalid type: boxed Number, expected a JSON-serializable value"
    throw new SpecificationError(msg, table, msg)
  }
  if (typeof val === "function" || typeof val === "symbol") {
    const msg = `invalid type: ${typeof val}, expected a JSON-serializable value`
    throw new SpecificationError(msg, table, msg)
  }
  const disallowed = describeDisallowedObject(val)
  if (disallowed !== null) {
    const msg = `invalid type: ${disallowed}, expected a JSON-serializable value`
    throw new SpecificationError(msg, table, msg)
  }
}

export function stringifyStrict(
  value: unknown,
  table: string | null = null
): string {
  try {
    const json = JSON.stringify(
      value,
      function (
        this: Record<string, unknown>,
        key: string,
        val: unknown
      ): unknown {
        const raw = Object.hasOwn(this, key) ? this[key] : val
        if (!Object.is(raw, val)) {
          rejectNonJsonValue(raw, table)
        }
        rejectNonJsonValue(val, table)
        return val
      }
    )
    if (json === undefined) {
      const msg = `invalid type: ${typeof value}, expected a JSON-serializable value`
      throw new SpecificationError(msg, table, msg)
    }
    return json
  } catch (err: unknown) {
    if (err instanceof F8Error) {
      throw err
    }
    const msg = err instanceof Error ? err.message : String(err)
    throw new SpecificationError(msg, table, msg, { cause: err })
  }
}
