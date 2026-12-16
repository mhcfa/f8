import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs"
import { dirname, join, resolve } from "node:path"
import { fileURLToPath } from "node:url"

const repoRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..")
const pkgPath = join(repoRoot, "package.json")
const wasmDir = join(repoRoot, "ts", "wasm")

const pkg = JSON.parse(readFileSync(pkgPath, "utf-8"))
if (typeof pkg.version !== "string" || pkg.version.length === 0) {
  throw new Error(`Invalid package.json version: ${String(pkg.version)}`)
}

mkdirSync(wasmDir, { recursive: true })

function writeIfChanged(filePath, content) {
  if (existsSync(filePath) && readFileSync(filePath, "utf-8") === content) {
    return
  }
  writeFileSync(filePath, content, "utf-8")
}

writeIfChanged(
  join(wasmDir, "version.js"),
  `export const VERSION = ${JSON.stringify(pkg.version)}\n`
)
writeIfChanged(
  join(wasmDir, "version.d.ts"),
  "export declare const VERSION: string\n"
)
