import { F8Error, SpecificationError } from "./errors.js"
import { describeValueKind, isPlainObject } from "./validation.js"

export interface StringifyStrictOptions {
  readonly omitUndefinedProperties?: boolean
}

function wrapJsonError(err: unknown, table: string | null): SpecificationError {
  if (err instanceof SpecificationError) {
    return err
  }
  const msg = err instanceof Error ? err.message : String(err)
  return new SpecificationError(msg, table, msg, { cause: err })
}

function describeDisallowedObject(val: object, table: string | null): string {
  if (val instanceof Number) {
    let primitive: number | undefined
    let isBoxedNumber = false
    try {
      primitive = Number.prototype.valueOf.call(val)
      isBoxedNumber = true
    } catch {
      isBoxedNumber = false
    }
    if (
      isBoxedNumber &&
      primitive !== undefined &&
      !Number.isFinite(primitive)
    ) {
      const msg = `Numeric value '${String(primitive)}' must be finite`
      throw new SpecificationError(msg, table, msg)
    }
    return "boxed Number"
  }
  if (val instanceof String) {
    return "boxed String"
  }
  if (val instanceof Boolean) {
    return "boxed Boolean"
  }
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
  if (val instanceof ArrayBuffer || ArrayBuffer.isView(val)) {
    return "binary buffer"
  }
  if (Array.isArray(val)) {
    const ctor: unknown = Reflect.get(val, "constructor")
    if (
      typeof ctor === "function" &&
      ctor.name.length > 0 &&
      ctor.name !== "Array"
    ) {
      return ctor.name
    }
    return "Array subclass"
  }
  const kind = describeValueKind(val)
  return kind === "Object" || kind === "object" ? "non-plain object" : kind
}

function assertNoToJsonMethod(value: object, table: string | null): void {
  const desc = Object.getOwnPropertyDescriptor(value, "toJSON")
  if (desc === undefined) {
    return
  }
  let propVal: unknown
  if ("get" in desc && typeof desc.get === "function") {
    try {
      propVal = desc.get.call(value)
    } catch (err: unknown) {
      if (err instanceof F8Error) {
        throw err
      }
      throw wrapJsonError(err, table)
    }
  } else {
    propVal = desc.value
  }
  if (typeof propVal === "function") {
    const msg =
      "invalid type: object with custom toJSON method, expected a JSON-serializable value"
    throw new SpecificationError(msg, table, msg)
  }
}

function assertNoEnumerableSymbolKeys(
  value: object,
  table: string | null
): void {
  const symbols = Object.getOwnPropertySymbols(value)
  for (const sym of symbols) {
    if (Object.prototype.propertyIsEnumerable.call(value, sym)) {
      const msg = `invalid type: symbol key '${String(sym)}', expected string keys`
      throw new SpecificationError(msg, table, msg)
    }
  }
}

export function assertPlainObjectForJson(
  value: object,
  table: string | null = null
): void {
  try {
    if (!isPlainObject(value)) {
      const kind = describeDisallowedObject(value, table)
      const msg = `invalid type: ${kind}, expected a JSON-serializable value`
      throw new SpecificationError(msg, table, msg)
    }
    assertNoToJsonMethod(value, table)
    assertNoEnumerableSymbolKeys(value, table)
  } catch (err: unknown) {
    if (err instanceof F8Error) {
      throw err
    }
    throw wrapJsonError(err, table)
  }
}

export function assertPlainArrayForJson(
  value: readonly unknown[],
  table: string | null = null
): void {
  try {
    if (
      !Array.isArray(value) ||
      Object.getPrototypeOf(value) !== Array.prototype
    ) {
      const kind = describeDisallowedObject(value, table)
      const msg = `invalid type: ${kind}, expected a JSON-serializable value`
      throw new SpecificationError(msg, table, msg)
    }
    assertNoToJsonMethod(value, table)
    assertNoEnumerableSymbolKeys(value, table)
  } catch (err: unknown) {
    if (err instanceof F8Error) {
      throw err
    }
    throw wrapJsonError(err, table)
  }
}

export function stringifyStrict(
  value: unknown,
  table: string | null = null,
  options?: StringifyStrictOptions
): string {
  const omitUndefinedProperties = options?.omitUndefinedProperties === true
  const ancestors = new Set<object>()

  const serialize = (val: unknown): string => {
    if (val === null) {
      return "null"
    }
    if (typeof val === "boolean") {
      return val ? "true" : "false"
    }
    if (typeof val === "string") {
      return JSON.stringify(val)
    }
    if (typeof val === "number") {
      if (!Number.isFinite(val)) {
        const msg = `Numeric value '${String(val)}' must be finite`
        throw new SpecificationError(msg, table, msg)
      }
      return JSON.stringify(val)
    }
    if (typeof val === "object") {
      if (ancestors.has(val)) {
        const msg = "Converting circular structure to JSON"
        throw new SpecificationError(msg, table, msg)
      }
      if (Array.isArray(val)) {
        assertPlainArrayForJson(val, table)
        ancestors.add(val)
        try {
          const parts: string[] = []
          for (let i = 0; i < val.length; i++) {
            if (!Object.hasOwn(val, i)) {
              const msg =
                "invalid type: undefined, expected a JSON-serializable value"
              throw new SpecificationError(msg, table, msg)
            }
            parts.push(serialize(val[i]))
          }
          return `[${parts.join(",")}]`
        } finally {
          ancestors.delete(val)
        }
      }
      assertPlainObjectForJson(val, table)
      ancestors.add(val)
      try {
        const parts: string[] = []
        for (const [key, propVal] of Object.entries(val)) {
          if (propVal === undefined) {
            if (omitUndefinedProperties) {
              continue
            }
            const msg =
              "invalid type: undefined, expected a JSON-serializable value"
            throw new SpecificationError(msg, table, msg)
          }
          parts.push(`${JSON.stringify(key)}:${serialize(propVal)}`)
        }
        return `{${parts.join(",")}}`
      } finally {
        ancestors.delete(val)
      }
    }
    const msg = `invalid type: ${typeof val}, expected a JSON-serializable value`
    throw new SpecificationError(msg, table, msg)
  }

  try {
    return serialize(value)
  } catch (err: unknown) {
    if (err instanceof F8Error) {
      throw err
    }
    throw wrapJsonError(err, table)
  }
}
