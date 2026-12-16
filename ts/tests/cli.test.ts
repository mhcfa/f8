import { execFileSync, spawnSync } from "node:child_process"
import {
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  statSync,
  symlinkSync,
  writeFileSync,
} from "node:fs"
import { tmpdir } from "node:os"
import { join, resolve, sep } from "node:path"
import { fileURLToPath, pathToFileURL } from "node:url"

import { afterEach, describe, expect, it } from "vitest"

import {
  getPackageRoot,
  getSkillResourceDir,
  GUIDE_TOPICS,
  isSelfCopy,
  main,
} from "../src/cli.js"
import { defaultTheme, ensureInitSync, Model, VERSION } from "../src/index.js"

function createCaptureIo(cwd?: string): {
  readonly out: () => string
  readonly err: () => string
  readonly io: {
    readonly stdout: (text: string) => void
    readonly stderr: (text: string) => void
    readonly cwd?: string
  }
} {
  let outBuf = ""
  let errBuf = ""
  return {
    out: () => outBuf,
    err: () => errBuf,
    io: {
      stdout: (text: string): void => {
        outBuf += text
      },
      stderr: (text: string): void => {
        errBuf += text
      },
      ...(cwd !== undefined ? { cwd } : {}),
    },
  }
}

function collectFilesRecursive(dir: string): string[] {
  const results: string[] = []
  for (const entry of readdirSync(dir)) {
    const full = join(dir, entry)
    const stat = statSync(full)
    if (stat.isDirectory()) {
      results.push(...collectFilesRecursive(full))
    } else {
      results.push(full)
    }
  }
  return results
}

describe("TypeScript CLI and module runner entrypoints", () => {
  const tempDirs: string[] = []

  function makeTempDir(): string {
    const dir = mkdtempSync(join(tmpdir(), "f8-cli-test-"))
    tempDirs.push(dir)
    return dir
  }

  afterEach(() => {
    while (tempDirs.length > 0) {
      const dir = tempDirs.pop()
      if (dir !== undefined) {
        rmSync(dir, { recursive: true, force: true })
      }
    }
  })

  it("prints usage when invoked with no arguments", () => {
    const cap = createCaptureIo()
    const exitCode = main([], cap.io)
    expect(exitCode).toBe(0)
    expect(cap.out()).toContain("usage: f8")
    expect(cap.out()).toContain("guide")
    expect(cap.out()).toContain("agent")
    expect(cap.out()).toContain("theme")
    expect(cap.err()).toBe("")
  })

  it("prints help when agent subcommand is invoked without args", () => {
    const cap = createCaptureIo()
    const exitCode = main(["agent"], cap.io)
    expect(exitCode).toBe(0)
    expect(cap.out()).toContain("usage: f8 agent")
    expect(cap.out()).toContain("init")
  })

  it("prints help when theme subcommand is invoked without args", () => {
    const cap = createCaptureIo()
    const exitCode = main(["theme"], cap.io)
    expect(exitCode).toBe(0)
    expect(cap.out()).toContain("usage: f8 theme")
    expect(cap.out()).toContain("init")
  })

  it("Scenario 1: outputs modeling guide overview (SKILL.md) to stdout", () => {
    const cap = createCaptureIo()
    const exitCode = main(["guide"], cap.io)
    expect(exitCode).toBe(0)
    expect(cap.out()).toContain("name: f8-modeling")
    expect(cap.out()).toContain("# f8 Financial Modeling Guide")
    expect(cap.out()).toContain("Mental Model")
    expect(cap.err()).toBe("")
  })

  it.each(["syntax", "layout", "functions", "audit"])(
    "Scenario 2: outputs specific topic guide '%s' to stdout",
    (topic) => {
      const cap = createCaptureIo()
      const exitCode = main(["guide", topic], cap.io)
      expect(exitCode).toBe(0)
      const entry = GUIDE_TOPICS[topic]
      const relPath = entry ? entry[0] : ""
      const targetPath = join(getSkillResourceDir(), ...relPath.split("/"))
      const expectedContent = readFileSync(targetPath, "utf-8")
      expect(cap.out()).toBe(expectedContent)
      expect(cap.err()).toBe("")
    }
  )

  it("Scenario 3: lists available guide topics with aligned summaries", () => {
    const cap = createCaptureIo()
    const exitCode = main(["guide", "--list"], cap.io)
    expect(exitCode).toBe(0)
    const expectedLines = [
      "Available topics:",
      "  syntax     2D coordinates, builders, vector expansion, 3-tier specificity lattice",
      "  layout     Bands/lanes, auto/grid modes, print setup, formats, styles, themes",
      "  functions  45 built-in Excel functions, type/empty rules, omission syntax, errors",
      "  audit      CompiledModel, RecomputedModel, TableAuditor, Markdown/dict, F8Error",
      "  all        Complete concatenated guide",
    ]
    expect(cap.out().trim()).toBe(expectedLines.join("\n"))
    expect(cap.err()).toBe("")
  })

  it.each([[["guide", "--all"]], [["guide", "all"]]])(
    "Scenario 4: outputs complete concatenated guide separated by delimiters (%j)",
    (args) => {
      const cap = createCaptureIo()
      const exitCode = main(args, cap.io)
      expect(exitCode).toBe(0)

      const root = getSkillResourceDir()
      const sections = [
        readFileSync(join(root, "SKILL.md"), "utf-8").trim(),
        readFileSync(
          join(root, "references", "syntax-and-grid.md"),
          "utf-8"
        ).trim(),
        readFileSync(
          join(root, "references", "layout-and-styling.md"),
          "utf-8"
        ).trim(),
        readFileSync(join(root, "references", "functions.md"), "utf-8").trim(),
        readFileSync(
          join(root, "references", "auditing-and-repair.md"),
          "utf-8"
        ).trim(),
      ]
      const expected = `${sections.join("\n\n---\n\n")}\n`
      expect(cap.out()).toBe(expected)
      expect(cap.err()).toBe("")
    }
  )

  it("outputs guide help listing all topics in canonical order and exits with 0", () => {
    const cap = createCaptureIo()
    const exitCode = main(["guide", "--help"], cap.io)
    expect(exitCode).toBe(0)
    expect(cap.out()).toContain(
      "usage: f8 guide [-h] [--all] [--list] [{syntax,layout,functions,audit,all}]"
    )
    expect(cap.out()).toContain("{syntax,layout,functions,audit,all}")
    expect(cap.err()).toBe("")
  })

  it("Scenario 5: rejects invalid guide topic and exits with code 2", () => {
    const cap = createCaptureIo()
    const exitCode = main(["guide", "unknown_topic"], cap.io)
    expect(exitCode).toBe(2)
    expect(cap.err()).toContain("invalid choice: 'unknown_topic'")
  })

  it("Scenario 6: initializes agent skill directory tree in empty workspace", () => {
    const tmpDir = makeTempDir()
    const workspace = join(tmpDir, "my_project")
    const cap = createCaptureIo()
    const exitCode = main(["agent", "init", "--dest", workspace], cap.io)
    expect(exitCode).toBe(0)
    expect(cap.out()).toContain("Initialized f8-modeling skill in")

    const skillDir = join(workspace, ".agents", "skills", "f8-modeling")
    expect(statSync(skillDir).isDirectory()).toBe(true)
    expect(statSync(join(skillDir, "SKILL.md")).isFile()).toBe(true)
    expect(
      statSync(join(skillDir, "references", "syntax-and-grid.md")).isFile()
    ).toBe(true)
    expect(
      statSync(join(skillDir, "references", "layout-and-styling.md")).isFile()
    ).toBe(true)
    expect(
      statSync(join(skillDir, "references", "functions.md")).isFile()
    ).toBe(true)
    expect(
      statSync(join(skillDir, "references", "auditing-and-repair.md")).isFile()
    ).toBe(true)

    const allFiles = collectFilesRecursive(skillDir)
    const codeFiles = allFiles.filter(
      (f) => f.endsWith(".py") || f.endsWith(".ts") || f.endsWith(".js")
    )
    expect(codeFiles).toHaveLength(0)
  })

  it("Scenario 7: rejects overwrite on collision without force flag", () => {
    const tmpDir = makeTempDir()
    const workspace = join(tmpDir, "colliding_project")
    const cap1 = createCaptureIo()
    expect(main(["agent", "init", "--dest", workspace], cap1.io)).toBe(0)

    const skillFile = join(
      workspace,
      ".agents",
      "skills",
      "f8-modeling",
      "SKILL.md"
    )
    const originalMtime = statSync(skillFile).mtimeMs

    const cap2 = createCaptureIo()
    const collisionCode = main(["agent", "init", "--dest", workspace], cap2.io)
    expect(collisionCode).toBe(1)
    expect(cap2.err()).toContain("already exists and contains files")
    expect(cap2.err()).toContain("Use --force to overwrite")
    expect(statSync(skillFile).mtimeMs).toBe(originalMtime)
  })

  it.each(["--force", "-f"])(
    "Scenario 8: overwrites existing skill directory with %s flag",
    (flag) => {
      const tmpDir = makeTempDir()
      const workspace = join(tmpDir, "force_project")
      const cap1 = createCaptureIo()
      expect(main(["agent", "init", "--dest", workspace], cap1.io)).toBe(0)

      const skillFile = join(
        workspace,
        ".agents",
        "skills",
        "f8-modeling",
        "SKILL.md"
      )
      writeFileSync(skillFile, "Modified content", "utf-8")
      expect(readFileSync(skillFile, "utf-8")).toBe("Modified content")

      const cap2 = createCaptureIo()
      const forceCode = main(
        ["agent", "init", "--dest", workspace, flag],
        cap2.io
      )
      expect(forceCode).toBe(0)
      expect(cap2.out()).toContain("Initialized f8-modeling skill in")

      const expectedSkill = readFileSync(
        join(getSkillResourceDir(), "SKILL.md"),
        "utf-8"
      )
      expect(readFileSync(skillFile, "utf-8")).toBe(expectedSkill)
    }
  )

  it("Scenario 9: prevents self-copy into source asset tree", () => {
    const pkgDir = getPackageRoot()
    const cap1 = createCaptureIo()
    const exitCode1 = main(["agent", "init", "--dest", pkgDir], cap1.io)
    expect(exitCode1).toBe(1)
    expect(cap1.err()).toContain(
      "Destination path resolves to package resource directory"
    )

    const skillSrcDir = getSkillResourceDir()
    const cap2 = createCaptureIo()
    const exitCode2 = main(["agent", "init", "--dest", skillSrcDir], cap2.io)
    expect(exitCode2).toBe(1)
    expect(cap2.err()).toContain(
      "Destination path resolves to package resource directory"
    )
  })

  it("self-copy guard resolves symlinked ancestors and symlink loops without failing open", () => {
    const tmpDir = makeTempDir()
    const fakePkg = join(tmpDir, "fake_f8")
    const fakeSkill = join(fakePkg, "skills", "f8-modeling")
    mkdirSync(fakeSkill, { recursive: true })
    writeFileSync(join(fakeSkill, "SKILL.md"), "# skill\n", "utf-8")

    const checkSelfCopy = (
      dest: string,
      skillDir: string = fakeSkill,
      pkgRoot: string = fakePkg
    ): boolean =>
      isSelfCopy(
        dest,
        `${dest}${sep}.agents${sep}skills${sep}f8-modeling`,
        skillDir,
        pkgRoot
      )

    // 1. Symlink loop inside pkgRoot passed directly as --dest
    const destLoop = join(fakePkg, "loop")
    symlinkSync(destLoop, destLoop)
    expect(checkSelfCopy(destLoop)).toBe(true)

    // 2. Symlink loop at pkgRoot/.agents (targetDir hits loop, dest is pkgRoot)
    const agentsLoop = join(fakePkg, ".agents")
    symlinkSync(agentsLoop, agentsLoop)
    expect(checkSelfCopy(fakePkg)).toBe(true)

    // 3. Symlinked alias to pkgRoot combined with symlink loop child or non-existent leaf
    const pkgAlias = join(tmpDir, "pkg_alias")
    symlinkSync(fakePkg, pkgAlias)
    expect(checkSelfCopy(join(pkgAlias, "loop"))).toBe(true)
    expect(checkSelfCopy(join(pkgAlias, "nonexistent_leaf"))).toBe(true)

    // 3b. Symlink traversal via '..' into a symlink loop inside pkgRoot
    const pkgSub = join(fakePkg, "sub")
    mkdirSync(pkgSub)
    const elsewhere = join(tmpDir, "elsewhere")
    mkdirSync(elsewhere)
    const linkToSub = join(elsewhere, "link_to_sub")
    symlinkSync(pkgSub, linkToSub)
    expect(checkSelfCopy(`${linkToSub}${sep}..${sep}loop`)).toBe(true)

    // 3c. External symlink pointing directly to a symlink loop inside pkgRoot
    const linkToLoop = join(elsewhere, "link_to_loop")
    symlinkSync(destLoop, linkToLoop)
    expect(checkSelfCopy(linkToLoop)).toBe(true)

    // 3d. External workspace whose .agents symlink points to a symlink loop inside pkgRoot
    const wsLoopAgents = join(tmpDir, "ws_loop_agents")
    mkdirSync(wsLoopAgents)
    symlinkSync(destLoop, join(wsLoopAgents, ".agents"))
    expect(checkSelfCopy(wsLoopAgents)).toBe(true)

    // 4. Target directory resolves via symlinked ancestor to a subdirectory inside skillDir
    const standaloneSrc = join(tmpDir, "standalone_skill")
    const nestedSrcDir = join(standaloneSrc, "nested")
    mkdirSync(nestedSrcDir, { recursive: true })
    writeFileSync(join(standaloneSrc, "SKILL.md"), "# standalone\n", "utf-8")

    const workspace = join(tmpDir, "workspace")
    mkdirSync(workspace)
    symlinkSync(nestedSrcDir, join(workspace, ".agents"))
    expect(checkSelfCopy(workspace, standaloneSrc, fakePkg)).toBe(true)

    // 5. Clean workspace outside pkgRoot and skillDir is not a self-copy
    const cleanWorkspace = join(tmpDir, "clean_workspace")
    expect(checkSelfCopy(cleanWorkspace)).toBe(false)

    // 6. End-to-end main() rejects symlinked ancestor pointing into real package root
    const realPkgAlias = join(tmpDir, "real_pkg_alias")
    symlinkSync(getPackageRoot(), realPkgAlias)
    const capAlias = createCaptureIo()
    expect(
      main(
        ["agent", "init", "--dest", join(realPkgAlias, "nonexistent_sub")],
        capAlias.io
      )
    ).toBe(1)
    expect(capAlias.err()).toContain(
      "Destination path resolves to package resource directory"
    )
  })

  it("executes built dist/src/cli.js via node subprocess", () => {
    const repoRoot = resolve(fileURLToPath(new URL("../..", import.meta.url)))
    const distCli = join(repoRoot, "dist", "src", "cli.js")
    const distSkill = join(
      repoRoot,
      "dist",
      "skills",
      "f8-modeling",
      "SKILL.md"
    )
    const distLayout = join(
      repoRoot,
      "dist",
      "skills",
      "f8-modeling",
      "references",
      "layout-and-styling.md"
    )
    if (
      !existsSync(distCli) ||
      !existsSync(distSkill) ||
      !existsSync(distLayout)
    ) {
      execFileSync("pnpm", ["build:ts"], { cwd: repoRoot, stdio: "pipe" })
    }

    const result = spawnSync(process.execPath, [distCli, "guide", "--list"], {
      cwd: repoRoot,
      encoding: "utf-8",
    })
    expect(result.status).toBe(0)
    expect(result.stdout).toContain("Available topics:")
    expect(result.stdout).toContain("syntax")
    expect(result.stdout).toContain("layout")
    expect(result.stdout).toContain("functions")
    expect(result.stdout).toContain("audit")
    expect(result.stdout).toContain("all")

    const layoutResult = spawnSync(
      process.execPath,
      [distCli, "guide", "layout"],
      {
        cwd: repoRoot,
        encoding: "utf-8",
      }
    )
    expect(layoutResult.status).toBe(0)
    expect(layoutResult.stderr).toBe("")
    expect(layoutResult.stdout).toBe(readFileSync(distLayout, "utf-8"))
  })

  it.each(["--version", "-V"])(
    "outputs package version for %s and exits with 0",
    (flag) => {
      ensureInitSync()
      const cap = createCaptureIo()
      const exitCode = main([flag], cap.io)
      expect(exitCode).toBe(0)
      expect(cap.out().trim()).toBe(`f8 ${VERSION}`)
      expect(VERSION.split(".").length).toBeGreaterThanOrEqual(3)
    }
  )

  it("generates theme.json via f8 theme init and compiles model", () => {
    const tmpDir = makeTempDir()
    const cap = createCaptureIo(tmpDir)
    const exitCode = main(["theme", "init"], cap.io)
    expect(exitCode).toBe(0)
    expect(cap.out()).toContain("Initialized theme specification in theme.json")
    expect(cap.err()).toBe("")

    const themeFile = join(tmpDir, "theme.json")
    expect(statSync(themeFile).isFile()).toBe(true)

    const parsed: unknown = JSON.parse(readFileSync(themeFile, "utf-8"))
    expect(parsed).toEqual(defaultTheme())

    const model = new Model({
      name: "ThemeInitModel",
      theme: pathToFileURL(themeFile),
    })
    const sheet = model.addSheet("Summary")
    const table = sheet.addTable("T1", "Test")
    table.addColumn("c1", { header: "Col 1", format: "currency" })
    table.addRow("r1", { cells: { c1: 42.0 } })
    const compiled = model.compile()
    expect(compiled.summary().themeName).toBe("corporate_navy")
  })

  it("refuses to overwrite existing theme.json without --force", () => {
    const tmpDir = makeTempDir()
    const themeFile = join(tmpDir, "theme.json")
    writeFileSync(themeFile, '{"custom": true}\n', "utf-8")

    const cap = createCaptureIo(tmpDir)
    const exitCode = main(["theme", "init"], cap.io)
    expect(exitCode).toBe(1)
    expect(cap.err()).toContain("already exists")
    expect(cap.err()).toContain("Use --force to overwrite")
    expect(readFileSync(themeFile, "utf-8")).toBe('{"custom": true}\n')
  })

  it.each(["--force", "-f"])(
    "overwrites existing theme.json when %s is passed",
    (flag) => {
      const tmpDir = makeTempDir()
      const themeFile = join(tmpDir, "theme.json")
      writeFileSync(themeFile, '{"custom": true}\n', "utf-8")

      const cap = createCaptureIo(tmpDir)
      const exitCode = main(["theme", "init", flag], cap.io)
      expect(exitCode).toBe(0)
      expect(cap.out()).toContain(
        "Initialized theme specification in theme.json"
      )
      const parsed: unknown = JSON.parse(readFileSync(themeFile, "utf-8"))
      expect(parsed).toEqual(defaultTheme())
    }
  )
})
