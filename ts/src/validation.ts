import { SpecificationError } from "./errors.js"

const ALLOWED_FORMATTED_OPTION_KEYS: ReadonlySet<string> = new Set(["unit"])

export function defineDataProperty<T>(
  obj: Record<string, T>,
  key: string,
  value: T
): void {
  Object.defineProperty(obj, key, {
    value,
    writable: true,
    enumerable: true,
    configurable: true,
  })
}

export function isPlainObject(
  value: unknown
): value is Readonly<Record<string, unknown>> {
  if (typeof value !== "object" || value === null || Array.isArray(value)) {
    return false
  }
  const proto: unknown = Object.getPrototypeOf(value)
  return proto === Object.prototype || proto === null
}

export function describeValueKind(value: unknown): string {
  if (value === null) {
    return "null"
  }
  if (Array.isArray(value)) {
    return "array"
  }
  if (typeof value === "object") {
    const ctor: unknown = (value as { readonly constructor?: unknown })
      .constructor
    if (typeof ctor === "function" && ctor.name.length > 0) {
      return ctor.name
    }
  }
  return typeof value
}

export function findUnknownObjectKey(
  obj: Readonly<Record<string, unknown>>,
  allowedKeys: ReadonlySet<string>
): string | null {
  for (const key of Object.keys(obj)) {
    if (!allowedKeys.has(key)) {
      return key
    }
  }
  const enumerableSymbols = Object.getOwnPropertySymbols(obj).filter((sym) =>
    Object.prototype.propertyIsEnumerable.call(obj, sym)
  )
  const firstSymbol = enumerableSymbols[0]
  if (firstSymbol !== undefined) {
    return String(firstSymbol)
  }
  return null
}

export function validateOptionObject(
  value: unknown,
  label: string,
  allowedKeys: ReadonlySet<string>
): Readonly<Record<string, unknown>> | undefined {
  if (value === undefined) {
    return undefined
  }
  if (!isPlainObject(value)) {
    const msg = `Invalid ${label} of type '${describeValueKind(value)}': expected a plain object`
    throw new SpecificationError(msg, null, msg)
  }
  const unknownKey = findUnknownObjectKey(value, allowedKeys)
  if (unknownKey !== null) {
    const msg = `Unknown ${label} key '${unknownKey}'`
    throw new SpecificationError(msg, null, msg)
  }
  return value
}

export function parseFormattedOptions(options: unknown): string {
  const validated = validateOptionObject(
    options,
    "formatted options",
    ALLOWED_FORMATTED_OPTION_KEYS
  )
  if (validated === undefined) {
    return ""
  }
  const unit = validated.unit
  if (unit !== undefined && typeof unit !== "string") {
    const msg = `Invalid formatted option 'unit' of type '${describeValueKind(unit)}': expected a string`
    throw new SpecificationError(msg, null, msg)
  }
  return unit ?? ""
}
