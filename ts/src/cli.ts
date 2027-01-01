#!/usr/bin/env node

import {
  closeSync,
  constants,
  existsSync,
  lstatSync,
  mkdirSync,
  openSync,
  readdirSync,
  readFileSync,
  readlinkSync,
  realpathSync,
  rmdirSync,
  rmSync,
  type Stats,
  statSync,
  unlinkSync,
  writeFileSync,
} from "node:fs"
import {
  dirname,
  isAbsolute,
  join,
  parse,
  relative,
  resolve,
  sep,
} from "node:path"
import process from "node:process"
import { fileURLToPath } from "node:url"

import { defaultTheme, VERSION } from "./index.js"

export interface CliIo {
  readonly stdout?: (text: string) => void
  readonly stderr?: (text: string) => void
  readonly cwd?: string
  readonly skillResourceDir?: string
}

export const GUIDE_TOPICS: Readonly<
  Record<string, readonly [readonly string[], string]>
> = {
  syntax: [
    ["references/syntax-and-grid.md"],
    "2D coordinates, builders, vector expansion, 3-tier specificity lattice",
  ],
  layout: [
    ["references/layout-and-print.md", "references/styling-and-formatting.md"],
    "Bands/lanes, auto/grid modes, print setup, formats, themes, cf",
  ],
  functions: [
    ["references/functions.md"],
    "45 built-in Excel functions, type/empty rules, omission syntax, errors",
  ],
  audit: [
    [
      "references/inspection-and-recompute.md",
      "references/diagnostics-and-errors.md",
    ],
    "CompiledModel, CheckReport, diagnostics, emission, TableAuditor, F8Error",
  ],
  all: [[], "Complete concatenated guide"],
}

const TOP_HELP = `usage: f8 [-h] [-V] {guide,agent,theme} ...

F8 Financial Modeling SDK runner and agent onboarding helper.

positional arguments:
  {guide,agent,theme}
    guide              Stream financial modeling guide and reference documentation.
    agent              Agent skill management commands.
    theme              Workbook theme configuration commands.

options:
  -h, --help           show this help message and exit
  -V, --version        show program's version number and exit
`

const GUIDE_HELP = `usage: f8 guide [-h] [--all] [--list] [{syntax,layout,functions,audit,all}]

Stream financial modeling guide and reference documentation to stdout.

positional arguments:
  {syntax,layout,functions,audit,all}
                        Specific topic guide to display.

options:
  -h, --help            show this help message and exit
  --all                 Output complete concatenated documentation.
  --list                List available topics with summaries.
`

const AGENT_HELP = `usage: f8 agent [-h] {init} ...

Agent skill management commands.

positional arguments:
  {init}
    init      Initialize agent modeling skill in target workspace.

options:
  -h, --help  show this help message and exit
`

const AGENT_INIT_HELP = `usage: f8 agent init [-h] [--dest DEST] [-f]

Scaffold the .agents/skills/f8-modeling directory tree into the target workspace.

options:
  -h, --help   show this help message and exit
  --dest DEST  Target root directory (default: current working directory).
  -f, --force  Overwrite existing skill files if present.
`

const THEME_HELP = `usage: f8 theme [-h] {init} ...

Workbook theme configuration commands.

positional arguments:
  {init}
    init      Generate default theme.json in current directory.

options:
  -h, --help  show this help message and exit
`

const THEME_INIT_HELP = `usage: f8 theme init [-h] [-f]

Generate a corporate_navy theme.json file in the current directory.

options:
  -h, --help   show this help message and exit
  -f, --force  Overwrite existing theme.json if present.
`

export function getPackageRoot(): string {
  return fileURLToPath(new URL("..", import.meta.url))
}

export function getSkillResourceDir(): string {
  return fileURLToPath(new URL("../skills/f8-modeling", import.meta.url))
}

function formatTopicList(): string {
  const lines = ["Available topics:"]
  for (const [topic, [, desc]] of Object.entries(GUIDE_TOPICS)) {
    lines.push(`  ${topic.padEnd(11, " ")}${desc}`)
  }
  return `${lines.join("\n")}\n`
}

function formatFsError(err: unknown): string {
  if (err instanceof Error && err.message.length > 0) {
    return err.message
  }
  return String(err)
}

function lstatOrNull(path: string): Stats | null {
  try {
    return lstatSync(path)
  } catch (err: unknown) {
    if (getErrnoCode(err) === "ENOENT") {
      return null
    }
    throw err
  }
}

function unlinkSymlinkOrFile(path: string): void {
  try {
    unlinkSync(path)
  } catch (err: unknown) {
    if (process.platform === "win32" && getErrnoCode(err) === "EPERM") {
      rmdirSync(path)
      return
    }
    throw err
  }
}

function writeFileNoFollow(path: string, data: Buffer | string): void {
  const flags =
    constants.O_WRONLY |
    constants.O_CREAT |
    constants.O_TRUNC |
    constants.O_NOFOLLOW
  const fd = openSync(path, flags, 0o666)
  try {
    writeFileSync(fd, data)
  } finally {
    closeSync(fd)
  }
}

function appendRawSegment(base: string, segment: string): string {
  if (base === "") {
    return segment
  }
  if (base.endsWith("/") || (sep === "\\" && base.endsWith("\\"))) {
    return `${base}${segment}`
  }
  return `${base}${sep}${segment}`
}

function copyDirectoryRecursive(src: string, dst: string): void {
  const srcStat = statSync(src)
  if (srcStat.isDirectory()) {
    const dstStat = lstatOrNull(dst)
    if (dstStat === null) {
      mkdirSync(dst)
    } else if (dstStat.isSymbolicLink() || !dstStat.isDirectory()) {
      unlinkSymlinkOrFile(dst)
      mkdirSync(dst)
    }
    for (const entry of readdirSync(src)) {
      copyDirectoryRecursive(join(src, entry), join(dst, entry))
    }
  } else if (srcStat.isFile()) {
    const dstStat = lstatOrNull(dst)
    if (dstStat !== null) {
      if (dstStat.isSymbolicLink()) {
        unlinkSymlinkOrFile(dst)
      } else if (dstStat.isDirectory()) {
        rmSync(dst, { recursive: true, force: false })
      } else if (!dstStat.isFile()) {
        unlinkSymlinkOrFile(dst)
      }
    }
    writeFileNoFollow(dst, readFileSync(src))
  }
}

function splitPathSegments(raw: string): readonly string[] {
  return sep === "\\" ? raw.split(/[\\/]+/) : raw.split("/")
}

function getErrnoCode(err: unknown): string | undefined {
  if (
    typeof err === "object" &&
    err !== null &&
    "code" in err &&
    typeof err.code === "string"
  ) {
    return err.code
  }
  return undefined
}

function appendLexicalSegments(
  base: string,
  segments: readonly string[],
  startIndex: number
): string {
  let current = base
  for (let i = startIndex; i < segments.length; i++) {
    const part = segments[i]
    if (part === undefined || part === "" || part === ".") {
      continue
    }
    if (part === "..") {
      current = dirname(current)
    } else {
      current = join(current, part)
    }
  }
  return current
}

function joinRealpath(
  base: string,
  segments: readonly string[],
  seen: Map<string, string | null>
): { readonly path: string; readonly ok: boolean } {
  let resolved = base
  for (let i = 0; i < segments.length; i++) {
    const part = segments[i]
    if (part === undefined || part === "" || part === ".") {
      continue
    }
    if (part === "..") {
      resolved = dirname(resolved)
      continue
    }

    const nextPath = join(resolved, part)
    if (seen.has(nextPath)) {
      const cached = seen.get(nextPath)
      if (cached !== null && cached !== undefined) {
        resolved = cached
        continue
      }
      return {
        path: appendLexicalSegments(nextPath, segments, i + 1),
        ok: false,
      }
    }

    let stat: ReturnType<typeof lstatSync>
    try {
      stat = lstatSync(nextPath)
    } catch (err: unknown) {
      const code = getErrnoCode(err)
      if (code === "ENOENT" || code === "ENOTDIR") {
        resolved = nextPath
        continue
      }
      if (code === "ELOOP") {
        return {
          path: appendLexicalSegments(nextPath, segments, i + 1),
          ok: false,
        }
      }
      throw err
    }

    if (!stat.isSymbolicLink()) {
      resolved = nextPath
      continue
    }

    seen.set(nextPath, null)
    const linkTarget = readlinkSync(nextPath)
    let targetRes: { readonly path: string; readonly ok: boolean }
    if (isAbsolute(linkTarget)) {
      const targetRoot = parse(linkTarget).root
      targetRes = joinRealpath(
        targetRoot,
        splitPathSegments(linkTarget.slice(targetRoot.length)),
        seen
      )
    } else {
      targetRes = joinRealpath(resolved, splitPathSegments(linkTarget), seen)
    }

    if (!targetRes.ok) {
      return {
        path: appendLexicalSegments(targetRes.path, segments, i + 1),
        ok: false,
      }
    }
    seen.set(nextPath, targetRes.path)
    resolved = targetRes.path
  }

  return { path: resolved, ok: true }
}

function resolveCanonical(p: string): string {
  if (isAbsolute(p)) {
    const root = parse(p).root
    return joinRealpath(
      root,
      splitPathSegments(p.slice(root.length)),
      new Map()
    ).path
  }
  const baseCwd = process.cwd()
  const cwdRoot = parse(baseCwd).root
  const allSegments = [
    ...splitPathSegments(baseCwd.slice(cwdRoot.length)),
    ...splitPathSegments(p),
  ]
  return joinRealpath(cwdRoot, allSegments, new Map()).path
}

function isEqualOrSubpath(child: string, parent: string): boolean {
  const rel = relative(parent, child)
  return rel === "" || (!rel.startsWith("..") && !isAbsolute(rel))
}

export function isSelfCopy(
  dest: string,
  targetDir: string,
  skillDir: string,
  pkgRoot: string
): boolean {
  const resolvedSkill = resolveCanonical(skillDir)
  const resolvedPkg = resolveCanonical(pkgRoot)
  const candidates = [
    resolveCanonical(dest),
    resolveCanonical(resolve(dest)),
    resolveCanonical(targetDir),
    resolveCanonical(resolve(targetDir)),
  ]

  return candidates.some(
    (candidate) =>
      isEqualOrSubpath(candidate, resolvedSkill) ||
      isEqualOrSubpath(candidate, resolvedPkg)
  )
}

function targetCollisionError(targetDir: string): string | null {
  const stat = lstatOrNull(targetDir)
  if (stat === null) {
    return null
  }
  if (stat.isSymbolicLink() || !stat.isDirectory()) {
    return `Error: Target path '${targetDir}' already exists. Use --force to overwrite.\n`
  }
  if (readdirSync(targetDir).length > 0) {
    return `Error: Target directory '${targetDir}' already exists and contains files. Use --force to overwrite.\n`
  }
  return null
}

function runGuide(
  args: readonly string[],
  skillResourceDir: string | undefined,
  writeOut: (text: string) => void,
  writeErr: (text: string) => void
): number {
  let showAll = false
  let showList = false
  let topic: string | undefined

  for (const arg of args) {
    if (arg === "-h" || arg === "--help") {
      writeOut(GUIDE_HELP)
      return 0
    }
    if (arg === "--all") {
      showAll = true
    } else if (arg === "--list") {
      showList = true
    } else if (arg.startsWith("-")) {
      writeErr(`f8 guide: error: unrecognized arguments: ${arg}\n`)
      return 2
    } else if (topic === undefined) {
      if (!Object.prototype.hasOwnProperty.call(GUIDE_TOPICS, arg)) {
        const valid = Object.keys(GUIDE_TOPICS)
          .map((k) => `'${k}'`)
          .join(", ")
        writeErr(
          `f8 guide: error: argument topic: invalid choice: '${arg}' (choose from ${valid})\n`
        )
        return 2
      }
      topic = arg
    } else {
      writeErr(`f8 guide: error: unrecognized arguments: ${arg}\n`)
      return 2
    }
  }

  if (showList) {
    writeOut(formatTopicList())
    return 0
  }

  let output: string | null = null
  let errorMsg: string | null = null
  try {
    const resourceRoot = skillResourceDir ?? getSkillResourceDir()
    if (!existsSync(resourceRoot) || !statSync(resourceRoot).isDirectory()) {
      errorMsg = "Error: Packaged f8-modeling skill resources not found.\n"
    } else if (showAll || topic === "all") {
      const skillMdPath = join(resourceRoot, "SKILL.md")
      const sections = [readFileSync(skillMdPath, "utf-8").trim()]
      for (const [relPaths] of Object.values(GUIDE_TOPICS)) {
        for (const relPath of relPaths) {
          const targetPath = join(resourceRoot, ...relPath.split("/"))
          sections.push(readFileSync(targetPath, "utf-8").trim())
        }
      }
      output = `${sections.join("\n\n---\n\n")}\n`
    } else {
      const relPaths: readonly string[] =
        topic === undefined ? ["SKILL.md"] : (GUIDE_TOPICS[topic]?.[0] ?? [])
      const targetPaths = relPaths.map((relPath) =>
        join(resourceRoot, ...relPath.split("/"))
      )
      const missingPath = targetPaths.find(
        (targetPath) =>
          !existsSync(targetPath) || !statSync(targetPath).isFile()
      )
      if (missingPath !== undefined) {
        errorMsg = `Error: Guide resource '${missingPath}' not found.\n`
      } else if (targetPaths.length === 1 && targetPaths[0] !== undefined) {
        const content = readFileSync(targetPaths[0], "utf-8")
        output = content.endsWith("\n") ? content : `${content}\n`
      } else {
        const sections = targetPaths.map((targetPath) =>
          readFileSync(targetPath, "utf-8").trim()
        )
        output = `${sections.join("\n\n---\n\n")}\n`
      }
    }
  } catch (err: unknown) {
    writeErr(`Error: ${formatFsError(err)}\n`)
    return 1
  }

  if (errorMsg !== null) {
    writeErr(errorMsg)
    return 1
  }

  if (output !== null) {
    writeOut(output)
  }
  return 0
}

function runAgentInit(
  args: readonly string[],
  cwd: string | undefined,
  skillResourceDir: string | undefined,
  writeOut: (text: string) => void,
  writeErr: (text: string) => void
): number {
  let destArg = "."
  let force = false

  for (let i = 0; i < args.length; i++) {
    const arg = args[i]
    if (arg === undefined) {
      continue
    }
    if (arg === "-h" || arg === "--help") {
      writeOut(AGENT_INIT_HELP)
      return 0
    }
    if (arg === "-f" || arg === "--force") {
      force = true
    } else if (arg === "--dest") {
      const next = args[i + 1]
      if (next === undefined || next.startsWith("-")) {
        writeErr(
          "f8 agent init: error: argument --dest: expected one argument\n"
        )
        return 2
      }
      destArg = next
      i += 1
    } else if (arg.startsWith("--dest=")) {
      destArg = arg.slice("--dest=".length)
    } else {
      writeErr(`f8 agent init: error: unrecognized arguments: ${arg}\n`)
      return 2
    }
  }

  let targetDir: string
  let errorMsg: string | null = null
  try {
    const baseCwd = cwd !== undefined ? resolve(cwd || ".") : process.cwd()
    const effectiveDestArg = destArg === "" ? "." : destArg
    const destRaw = isAbsolute(effectiveDestArg)
      ? effectiveDestArg
      : appendRawSegment(baseCwd, effectiveDestArg)
    const targetRaw = appendRawSegment(
      destRaw,
      `.agents${sep}skills${sep}f8-modeling`
    )
    const dest =
      cwd !== undefined ? resolve(baseCwd, effectiveDestArg) : effectiveDestArg
    targetDir = join(dest, ".agents", "skills", "f8-modeling")
    const skillResource = skillResourceDir ?? getSkillResourceDir()
    const pkgRoot = getPackageRoot()

    if (!existsSync(skillResource) || !statSync(skillResource).isDirectory()) {
      errorMsg = "Error: Packaged f8-modeling skill resources not found.\n"
    } else if (isSelfCopy(destRaw, targetRaw, skillResource, pkgRoot)) {
      errorMsg =
        "Error: Destination path resolves to package resource directory.\n"
    } else if (!force) {
      errorMsg = targetCollisionError(targetDir)
    }

    if (errorMsg === null) {
      mkdirSync(dirname(targetDir), { recursive: true })
      copyDirectoryRecursive(skillResource, targetDir)
    }
  } catch (err: unknown) {
    writeErr(`Error: ${formatFsError(err)}\n`)
    return 1
  }

  if (errorMsg !== null) {
    writeErr(errorMsg)
    return 1
  }

  writeOut(`Initialized f8-modeling skill in ${targetDir}\n`)
  return 0
}

function runThemeInit(
  args: readonly string[],
  cwd: string | undefined,
  writeOut: (text: string) => void,
  writeErr: (text: string) => void
): number {
  let force = false

  for (const arg of args) {
    if (arg === "-h" || arg === "--help") {
      writeOut(THEME_INIT_HELP)
      return 0
    }
    if (arg === "-f" || arg === "--force") {
      force = true
    } else {
      writeErr(`f8 theme init: error: unrecognized arguments: ${arg}\n`)
      return 2
    }
  }

  let targetFile: string
  let targetStat: Stats | null
  try {
    const baseCwd = cwd !== undefined ? resolve(cwd || ".") : process.cwd()
    targetFile = join(baseCwd, "theme.json")
    targetStat = lstatOrNull(targetFile)
  } catch (err: unknown) {
    writeErr(`Error: ${formatFsError(err)}\n`)
    return 1
  }

  const isLink = targetStat !== null && targetStat.isSymbolicLink()
  if (targetStat !== null && !isLink && targetStat.isDirectory()) {
    writeErr("Error: Target path 'theme.json' is a directory.\n")
    return 1
  }

  if (targetStat !== null && !force) {
    writeErr(
      "Error: Target file 'theme.json' already exists. Use --force to overwrite.\n"
    )
    return 1
  }

  const themeData = defaultTheme()
  const payload = `${JSON.stringify(themeData, null, 2)}\n`

  try {
    if (targetStat !== null && (isLink || !targetStat.isFile())) {
      unlinkSymlinkOrFile(targetFile)
    }
    writeFileNoFollow(targetFile, payload)
  } catch (err: unknown) {
    writeErr(`Error: ${formatFsError(err)}\n`)
    return 1
  }

  writeOut("Initialized theme specification in theme.json\n")
  return 0
}

export function main(argv?: readonly string[], io?: CliIo): number {
  const args = argv ?? process.argv.slice(2)
  const writeOut =
    io?.stdout ?? ((text: string): void => void process.stdout.write(text))
  const writeErr =
    io?.stderr ?? ((text: string): void => void process.stderr.write(text))

  if (args.length === 0) {
    writeOut(TOP_HELP)
    return 0
  }

  const first = args[0]
  if (first === "-h" || first === "--help") {
    writeOut(TOP_HELP)
    return 0
  }

  if (first === "-V" || first === "--version") {
    writeOut(`f8 ${VERSION}\n`)
    return 0
  }

  if (first === "guide") {
    return runGuide(args.slice(1), io?.skillResourceDir, writeOut, writeErr)
  }

  if (first === "agent") {
    const sub = args[1]
    if (sub === undefined || sub === "-h" || sub === "--help") {
      writeOut(AGENT_HELP)
      return 0
    }
    if (sub === "init") {
      return runAgentInit(
        args.slice(2),
        io?.cwd,
        io?.skillResourceDir,
        writeOut,
        writeErr
      )
    }
    writeErr(
      `f8 agent: error: argument agent_command: invalid choice: '${sub}' (choose from 'init')\n`
    )
    return 2
  }

  if (first === "theme") {
    const sub = args[1]
    if (sub === undefined || sub === "-h" || sub === "--help") {
      writeOut(THEME_HELP)
      return 0
    }
    if (sub === "init") {
      return runThemeInit(args.slice(2), io?.cwd, writeOut, writeErr)
    }
    writeErr(
      `f8 theme: error: argument theme_command: invalid choice: '${sub}' (choose from 'init')\n`
    )
    return 2
  }

  writeErr(
    `f8: error: argument command: invalid choice: '${first ?? ""}' (choose from 'guide', 'agent', 'theme')\n`
  )
  return 2
}

function isMainModule(): boolean {
  const entry = process.argv[1]
  if (!entry) {
    return false
  }
  try {
    const currentFile = realpathSync(fileURLToPath(import.meta.url))
    const entryFile = realpathSync(resolve(entry))
    return currentFile === entryFile
  } catch {
    return false
  }
}

if (isMainModule()) {
  process.exitCode = main()
}
