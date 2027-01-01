import { execFileSync, spawnSync } from "node:child_process"
import {
  chmodSync,
  existsSync,
  lstatSync,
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
import process from "node:process"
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

function createCaptureIo(
  cwd?: string,
  skillResourceDir?: string
): {
  readonly out: () => string
  readonly err: () => string
  readonly io: {
    readonly stdout: (text: string) => void
    readonly stderr: (text: string) => void
    readonly cwd?: string
    readonly skillResourceDir?: string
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
      ...(skillResourceDir !== undefined ? { skillResourceDir } : {}),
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
      const relPaths = entry ? entry[0] : []
      const root = getSkillResourceDir()
      let expectedContent: string
      if (relPaths.length === 1 && relPaths[0] !== undefined) {
        expectedContent = readFileSync(
          join(root, ...relPaths[0].split("/")),
          "utf-8"
        )
      } else {
        const sections = relPaths.map((relPath) =>
          readFileSync(join(root, ...relPath.split("/")), "utf-8").trim()
        )
        expectedContent = `${sections.join("\n\n---\n\n")}\n`
      }
      expect(cap.out()).toBe(expectedContent)
      expect(cap.err()).toBe("")
      if (topic === "layout") {
        expect(cap.out()).toContain("# Layout and Print Reference")
        expect(cap.out()).toContain("# Styling and Formatting Reference")
      } else if (topic === "audit") {
        expect(cap.out()).toContain(
          "# Inspection, Recompute, and Emission Reference"
        )
        expect(cap.out()).toContain("# Diagnostics and Errors Reference")
      }
    }
  )

  it("Scenario 3: lists available guide topics with aligned summaries", () => {
    const cap = createCaptureIo()
    const exitCode = main(["guide", "--list"], cap.io)
    expect(exitCode).toBe(0)
    const expectedLines = [
      "Available topics:",
      "  syntax     2D coordinates, builders, vector expansion, 3-tier specificity lattice",
      "  layout     Bands/lanes, auto/grid modes, print setup, formats, themes, cf",
      "  functions  45 built-in Excel functions, type/empty rules, omission syntax, errors",
      "  audit      CompiledModel, CheckReport, diagnostics, emission, TableAuditor, F8Error",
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
          join(root, "references", "layout-and-print.md"),
          "utf-8"
        ).trim(),
        readFileSync(
          join(root, "references", "styling-and-formatting.md"),
          "utf-8"
        ).trim(),
        readFileSync(join(root, "references", "functions.md"), "utf-8").trim(),
        readFileSync(
          join(root, "references", "inspection-and-recompute.md"),
          "utf-8"
        ).trim(),
        readFileSync(
          join(root, "references", "diagnostics-and-errors.md"),
          "utf-8"
        ).trim(),
      ]
      const expected = `${sections.join("\n\n---\n\n")}\n`
      expect(cap.out()).toBe(expected)
      expect(cap.err()).toBe("")
    }
  )

  it.each([
    [
      "layout",
      "references/layout-and-print.md",
      "references/styling-and-formatting.md",
    ],
    [
      "layout",
      "references/styling-and-formatting.md",
      "references/layout-and-print.md",
    ],
    [
      "audit",
      "references/inspection-and-recompute.md",
      "references/diagnostics-and-errors.md",
    ],
    [
      "audit",
      "references/diagnostics-and-errors.md",
      "references/inspection-and-recompute.md",
    ],
  ] as const)(
    "reports missing resource cleanly for multi-file topic '%s' when %s is absent",
    (topic, presentRel, missingRel) => {
      const tmpDir = makeTempDir()
      const partialRoot = join(tmpDir, `partial_${topic}`)
      const presentPath = join(partialRoot, ...presentRel.split("/"))
      mkdirSync(join(partialRoot, "references"), { recursive: true })
      writeFileSync(presentPath, "# Present\n", "utf-8")

      const cap = createCaptureIo(undefined, partialRoot)
      const exitCode = main(["guide", topic], cap.io)
      expect(exitCode).toBe(1)
      expect(cap.out()).toBe("")
      const missingPath = join(partialRoot, ...missingRel.split("/"))
      expect(cap.err()).toBe(
        `Error: Guide resource '${missingPath}' not found.\n`
      )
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
      statSync(join(skillDir, "references", "layout-and-print.md")).isFile()
    ).toBe(true)
    expect(
      statSync(
        join(skillDir, "references", "styling-and-formatting.md")
      ).isFile()
    ).toBe(true)
    expect(
      statSync(join(skillDir, "references", "functions.md")).isFile()
    ).toBe(true)
    expect(
      statSync(
        join(skillDir, "references", "inspection-and-recompute.md")
      ).isFile()
    ).toBe(true)
    expect(
      statSync(
        join(skillDir, "references", "diagnostics-and-errors.md")
      ).isFile()
    ).toBe(true)
    expect(
      existsSync(join(skillDir, "references", "layout-and-styling.md"))
    ).toBe(false)
    expect(
      existsSync(join(skillDir, "references", "auditing-and-repair.md"))
    ).toBe(false)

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
    const srcCli = join(repoRoot, "ts", "src", "cli.ts")
    const distCli = join(repoRoot, "dist", "src", "cli.js")
    const distSkillRoot = join(repoRoot, "dist", "skills", "f8-modeling")
    const skillFiles = [
      ["SKILL.md"],
      ["references", "syntax-and-grid.md"],
      ["references", "layout-and-print.md"],
      ["references", "styling-and-formatting.md"],
      ["references", "functions.md"],
      ["references", "inspection-and-recompute.md"],
      ["references", "diagnostics-and-errors.md"],
    ]
    const needsRebuild =
      !existsSync(distCli) ||
      statSync(distCli).mtimeMs < statSync(srcCli).mtimeMs ||
      existsSync(join(distSkillRoot, "references", "layout-and-styling.md")) ||
      existsSync(join(distSkillRoot, "references", "auditing-and-repair.md")) ||
      skillFiles.some((parts) => {
        const srcPath = join(repoRoot, "ts", "skills", "f8-modeling", ...parts)
        const distPath = join(distSkillRoot, ...parts)
        return (
          !existsSync(distPath) ||
          statSync(distPath).mtimeMs < statSync(srcPath).mtimeMs
        )
      })
    if (needsRebuild) {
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
    expect(layoutResult.stdout).toBe(
      `${[
        readFileSync(
          join(distSkillRoot, "references", "layout-and-print.md"),
          "utf-8"
        ).trim(),
        readFileSync(
          join(distSkillRoot, "references", "styling-and-formatting.md"),
          "utf-8"
        ).trim(),
      ].join("\n\n---\n\n")}\n`
    )

    const auditResult = spawnSync(
      process.execPath,
      [distCli, "guide", "audit"],
      {
        cwd: repoRoot,
        encoding: "utf-8",
      }
    )
    expect(auditResult.status).toBe(0)
    expect(auditResult.stderr).toBe("")
    expect(auditResult.stdout).toBe(
      `${[
        readFileSync(
          join(distSkillRoot, "references", "inspection-and-recompute.md"),
          "utf-8"
        ).trim(),
        readFileSync(
          join(distSkillRoot, "references", "diagnostics-and-errors.md"),
          "utf-8"
        ).trim(),
      ].join("\n\n---\n\n")}\n`
    )

    const destFlagResult = spawnSync(
      process.execPath,
      [distCli, "agent", "init", "--dest", "--force"],
      {
        cwd: repoRoot,
        encoding: "utf-8",
      }
    )
    expect(destFlagResult.status).toBe(2)
    expect(destFlagResult.stdout).toBe("")
    expect(destFlagResult.stderr).toContain(
      "argument --dest: expected one argument"
    )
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

  function expectRegularNonExecutableFile(path: string): void {
    const stat = lstatSync(path)
    expect(stat.isSymbolicLink()).toBe(false)
    expect(stat.isFile()).toBe(true)
    if (process.platform !== "win32") {
      expect(stat.mode & 0o111).toBe(0)
    }
  }

  function expectRealDirectory(path: string): void {
    const stat = lstatSync(path)
    expect(stat.isSymbolicLink()).toBe(false)
    expect(stat.isDirectory()).toBe(true)
  }

  function expectScaffoldedSkillTree(skillDir: string): void {
    expectRealDirectory(skillDir)
    expectRealDirectory(join(skillDir, "references"))
    const expectedFiles = [
      ["SKILL.md"],
      ["references", "syntax-and-grid.md"],
      ["references", "layout-and-print.md"],
      ["references", "styling-and-formatting.md"],
      ["references", "functions.md"],
      ["references", "inspection-and-recompute.md"],
      ["references", "diagnostics-and-errors.md"],
    ]
    const pkgRoot = getSkillResourceDir()
    for (const parts of expectedFiles) {
      const target = join(skillDir, ...parts)
      expectRegularNonExecutableFile(target)
      expect(readFileSync(target)).toEqual(
        readFileSync(join(pkgRoot, ...parts))
      )
    }
    expect(
      existsSync(join(skillDir, "references", "layout-and-styling.md"))
    ).toBe(false)
    expect(
      existsSync(join(skillDir, "references", "auditing-and-repair.md"))
    ).toBe(false)
  }

  it("Hardening Scenario 1: theme init rejects dangling/loop symlinks without --force and replaces safely", () => {
    const tmpDir = makeTempDir()
    const outside = join(tmpDir, "outside")
    mkdirSync(outside)

    // Dangling symlink
    const wsDangling = join(tmpDir, "ws_dangling")
    mkdirSync(wsDangling)
    const missingTarget = join(outside, "missing.json")
    const themeDangling = join(wsDangling, "theme.json")
    symlinkSync(missingTarget, themeDangling)

    const cap1 = createCaptureIo(wsDangling)
    expect(main(["theme", "init"], cap1.io)).toBe(1)
    expect(cap1.err()).toContain("already exists")
    expect(cap1.err()).toContain("Use --force to overwrite")
    expect(existsSync(missingTarget)).toBe(false)
    expect(lstatSync(themeDangling).isSymbolicLink()).toBe(true)

    const cap2 = createCaptureIo(wsDangling)
    expect(main(["theme", "init", "--force"], cap2.io)).toBe(0)
    expectRegularNonExecutableFile(themeDangling)
    expect(JSON.parse(readFileSync(themeDangling, "utf-8"))).toEqual(
      defaultTheme()
    )
    expect(existsSync(missingTarget)).toBe(false)

    // Self-loop symlink
    const wsLoop = join(tmpDir, "ws_loop")
    mkdirSync(wsLoop)
    const themeLoop = join(wsLoop, "theme.json")
    symlinkSync(themeLoop, themeLoop)

    const cap3 = createCaptureIo(wsLoop)
    expect(main(["theme", "init"], cap3.io)).toBe(1)
    expect(cap3.err()).toContain("already exists")
    expect(cap3.err()).toContain("Use --force to overwrite")
    expect(lstatSync(themeLoop).isSymbolicLink()).toBe(true)

    const cap4 = createCaptureIo(wsLoop)
    expect(main(["theme", "init", "--force"], cap4.io)).toBe(0)
    expectRegularNonExecutableFile(themeLoop)
    expect(JSON.parse(readFileSync(themeLoop, "utf-8"))).toEqual(defaultTheme())
  })

  it("Hardening Scenario 1: theme init never follows live symlinks to external files or directories", () => {
    const tmpDir = makeTempDir()
    const outside = join(tmpDir, "outside")
    mkdirSync(outside)

    // Live symlink to external file
    const victim = join(outside, "victim.json")
    writeFileSync(victim, '{"victim": true}\n', "utf-8")
    const wsFile = join(tmpDir, "ws_file")
    mkdirSync(wsFile)
    const themeFile = join(wsFile, "theme.json")
    symlinkSync(victim, themeFile)

    const cap1 = createCaptureIo(wsFile)
    expect(main(["theme", "init"], cap1.io)).toBe(1)
    expect(cap1.err()).toContain("already exists")
    expect(cap1.err()).toContain("Use --force to overwrite")
    expect(readFileSync(victim, "utf-8")).toBe('{"victim": true}\n')

    const cap2 = createCaptureIo(wsFile)
    expect(main(["theme", "init", "--force"], cap2.io)).toBe(0)
    expectRegularNonExecutableFile(themeFile)
    expect(JSON.parse(readFileSync(themeFile, "utf-8"))).toEqual(defaultTheme())
    expect(readFileSync(victim, "utf-8")).toBe('{"victim": true}\n')

    // Live symlink to external directory
    const extDir = join(outside, "dir")
    mkdirSync(extDir)
    const sentinel = join(extDir, "keep.txt")
    writeFileSync(sentinel, "keep", "utf-8")
    const wsDir = join(tmpDir, "ws_dir")
    mkdirSync(wsDir)
    const themeDirLink = join(wsDir, "theme.json")
    symlinkSync(extDir, themeDirLink, "dir")

    const cap3 = createCaptureIo(wsDir)
    expect(main(["theme", "init"], cap3.io)).toBe(1)
    expect(cap3.err()).toContain("already exists")
    expect(cap3.err()).toContain("Use --force to overwrite")
    expect(readFileSync(sentinel, "utf-8")).toBe("keep")

    const cap4 = createCaptureIo(wsDir)
    expect(main(["theme", "init", "--force"], cap4.io)).toBe(0)
    expectRegularNonExecutableFile(themeDirLink)
    expect(JSON.parse(readFileSync(themeDirLink, "utf-8"))).toEqual(
      defaultTheme()
    )
    expect(statSync(extDir).isDirectory()).toBe(true)
    expect(readFileSync(sentinel, "utf-8")).toBe("keep")
  })

  it("Hardening Scenario 2: theme init refuses real directory at theme.json with and without --force", () => {
    const tmpDir = makeTempDir()
    const themeDir = join(tmpDir, "theme.json")
    mkdirSync(themeDir)
    const sentinel = join(themeDir, "keep.txt")
    writeFileSync(sentinel, "keep", "utf-8")

    for (const argv of [
      ["theme", "init"],
      ["theme", "init", "--force"],
    ]) {
      const cap = createCaptureIo(tmpDir)
      expect(main(argv, cap.io)).toBe(1)
      expect(cap.err()).toContain("is a directory")
      expectRealDirectory(themeDir)
      expect(readFileSync(sentinel, "utf-8")).toBe("keep")
    }
  })

  it("Hardening Scenario 3: empty real target dir succeeds; dangling child symlink counts as non-empty", () => {
    const tmpDir = makeTempDir()

    const wsEmpty = join(tmpDir, "ws_empty")
    const emptyTarget = join(wsEmpty, ".agents", "skills", "f8-modeling")
    mkdirSync(emptyTarget, { recursive: true })
    const cap1 = createCaptureIo()
    expect(main(["agent", "init", "--dest", wsEmpty], cap1.io)).toBe(0)
    expectScaffoldedSkillTree(emptyTarget)

    const outside = join(tmpDir, "outside")
    mkdirSync(outside)
    const missingMd = join(outside, "missing.md")
    const wsDanglingChild = join(tmpDir, "ws_dangling_child")
    const childTarget = join(
      wsDanglingChild,
      ".agents",
      "skills",
      "f8-modeling"
    )
    mkdirSync(childTarget, { recursive: true })
    symlinkSync(missingMd, join(childTarget, "SKILL.md"))

    const cap2 = createCaptureIo()
    expect(main(["agent", "init", "--dest", wsDanglingChild], cap2.io)).toBe(1)
    expect(cap2.err()).toContain("already exists and contains files")
    expect(cap2.err()).toContain("Use --force to overwrite")
    expect(existsSync(missingMd)).toBe(false)
    expect(lstatSync(join(childTarget, "SKILL.md")).isSymbolicLink()).toBe(true)
  })

  it.each(["dangling_symlink", "loop_symlink", "empty_ext_dir", "file"])(
    "Hardening Scenario 3: target-level collision (%s) fails without --force and replaces safely with --force",
    (kind) => {
      const tmpDir = makeTempDir()
      const outside = join(tmpDir, "outside")
      mkdirSync(outside)
      const workspace = join(tmpDir, `ws_${kind}`)
      const skillsParent = join(workspace, ".agents", "skills")
      mkdirSync(skillsParent, { recursive: true })
      const targetDir = join(skillsParent, "f8-modeling")

      const missingDir = join(outside, "missing_dir")
      const emptyExtDir = join(outside, "empty_ext_dir")
      if (kind === "dangling_symlink") {
        symlinkSync(missingDir, targetDir, "dir")
      } else if (kind === "loop_symlink") {
        symlinkSync(targetDir, targetDir)
      } else if (kind === "empty_ext_dir") {
        mkdirSync(emptyExtDir)
        symlinkSync(emptyExtDir, targetDir, "dir")
      } else {
        writeFileSync(targetDir, "sentinel file", "utf-8")
      }

      const cap1 = createCaptureIo()
      expect(main(["agent", "init", "--dest", workspace], cap1.io)).toBe(1)
      expect(cap1.err()).toContain("already exists")
      expect(cap1.err()).toContain("Use --force to overwrite")
      expect(existsSync(missingDir)).toBe(false)
      if (kind === "empty_ext_dir") {
        expect(readdirSync(emptyExtDir)).toEqual([])
      } else if (kind === "file") {
        expect(readFileSync(targetDir, "utf-8")).toBe("sentinel file")
      }

      const cap2 = createCaptureIo()
      expect(
        main(["agent", "init", "--dest", workspace, "--force"], cap2.io)
      ).toBe(0)
      expectScaffoldedSkillTree(targetDir)
      expect(existsSync(missingDir)).toBe(false)
      if (kind === "empty_ext_dir") {
        expect(readdirSync(emptyExtDir)).toEqual([])
      }
    }
  )

  it("Hardening Scenario 4: agent init --force replaces child symlinks without following targets", () => {
    const tmpDir = makeTempDir()
    const outside = join(tmpDir, "outside")
    mkdirSync(outside)
    const victimMd = join(outside, "victim.md")
    writeFileSync(victimMd, "victim content", "utf-8")
    const missingMd = join(outside, "missing.md")
    const extDir = join(outside, "ext_dir")
    mkdirSync(extDir)
    const extSentinel = join(extDir, "keep.txt")
    writeFileSync(extSentinel, "keep", "utf-8")
    const missingDir = join(outside, "missing_dir")

    const pkgSkillMd = join(getSkillResourceDir(), "SKILL.md")
    const pkgSkillBytes = readFileSync(pkgSkillMd)
    const pkgSkillMtime = statSync(pkgSkillMd).mtimeMs

    // Case A: external file symlink, dangling reference file symlink, plus unrelated user file
    const wsFiles = join(tmpDir, "ws_files")
    const targetA = join(wsFiles, ".agents", "skills", "f8-modeling")
    mkdirSync(join(targetA, "references"), { recursive: true })
    symlinkSync(victimMd, join(targetA, "SKILL.md"))
    symlinkSync(missingMd, join(targetA, "references", "functions.md"))
    writeFileSync(join(targetA, "user_notes.md"), "keep user note", "utf-8")

    const capA = createCaptureIo()
    expect(main(["agent", "init", "--dest", wsFiles, "--force"], capA.io)).toBe(
      0
    )
    expectScaffoldedSkillTree(targetA)
    expect(readFileSync(victimMd, "utf-8")).toBe("victim content")
    expect(existsSync(missingMd)).toBe(false)
    expect(readFileSync(join(targetA, "user_notes.md"), "utf-8")).toBe(
      "keep user note"
    )

    // Case B: child symlink into packaged skill source + symlinked references -> ext_dir
    const wsPkgLink = join(tmpDir, "ws_pkg_link")
    const targetB = join(wsPkgLink, ".agents", "skills", "f8-modeling")
    mkdirSync(targetB, { recursive: true })
    symlinkSync(pkgSkillMd, join(targetB, "SKILL.md"))
    symlinkSync(extDir, join(targetB, "references"), "dir")

    const capB = createCaptureIo()
    expect(
      main(["agent", "init", "--dest", wsPkgLink, "--force"], capB.io)
    ).toBe(0)
    expectScaffoldedSkillTree(targetB)
    expect(readFileSync(pkgSkillMd)).toEqual(pkgSkillBytes)
    expect(statSync(pkgSkillMd).mtimeMs).toBe(pkgSkillMtime)
    expect(readdirSync(extDir)).toEqual(["keep.txt"])
    expect(readFileSync(extSentinel, "utf-8")).toBe("keep")

    // Case C: dangling references directory symlink
    const wsDanglingDir = join(tmpDir, "ws_dangling_dir")
    const targetC = join(wsDanglingDir, ".agents", "skills", "f8-modeling")
    mkdirSync(targetC, { recursive: true })
    symlinkSync(missingDir, join(targetC, "references"), "dir")

    const capC = createCaptureIo()
    expect(
      main(["agent", "init", "--dest", wsDanglingDir, "--force"], capC.io)
    ).toBe(0)
    expectScaffoldedSkillTree(targetC)
    expect(existsSync(missingDir)).toBe(false)
  })

  it("Hardening Scenario 4: agent init --force replaces file/directory kind collisions safely", () => {
    const tmpDir = makeTempDir()
    const outside = join(tmpDir, "outside")
    mkdirSync(outside)
    const extDir = join(outside, "ext_dir")
    mkdirSync(extDir)
    const extSentinel = join(extDir, "keep.txt")
    writeFileSync(extSentinel, "keep", "utf-8")

    // SKILL.md is a real directory containing a symlink to extDir; references is a regular file
    const wsKind = join(tmpDir, "ws_kind")
    const targetKind = join(wsKind, ".agents", "skills", "f8-modeling")
    mkdirSync(join(targetKind, "SKILL.md"), { recursive: true })
    symlinkSync(extDir, join(targetKind, "SKILL.md", "nested_link"), "dir")
    writeFileSync(
      join(targetKind, "references"),
      "file instead of dir",
      "utf-8"
    )

    const cap1 = createCaptureIo()
    expect(main(["agent", "init", "--dest", wsKind, "--force"], cap1.io)).toBe(
      0
    )
    expectScaffoldedSkillTree(targetKind)
    expect(statSync(extDir).isDirectory()).toBe(true)
    expect(readFileSync(extSentinel, "utf-8")).toBe("keep")

    // SKILL.md is a symlink directly to extDir
    const wsLinkDir = join(tmpDir, "ws_link_dir")
    const targetLink = join(wsLinkDir, ".agents", "skills", "f8-modeling")
    mkdirSync(targetLink, { recursive: true })
    symlinkSync(extDir, join(targetLink, "SKILL.md"), "dir")

    const cap2 = createCaptureIo()
    expect(
      main(["agent", "init", "--dest", wsLinkDir, "--force"], cap2.io)
    ).toBe(0)
    expectScaffoldedSkillTree(targetLink)
    expect(statSync(extDir).isDirectory()).toBe(true)
    expect(readFileSync(extSentinel, "utf-8")).toBe("keep")
  })

  it("Hardening Scenario 5: empty --dest= and empty io.cwd catch self-copy and lexical '..' collapse", () => {
    const tmpDir = makeTempDir()
    const pkgRoot = getPackageRoot()
    const skillDir = getSkillResourceDir()

    const wsAgentsLink = join(tmpDir, "ws_agents_link")
    mkdirSync(wsAgentsLink)
    symlinkSync(pkgRoot, join(wsAgentsLink, ".agents"), "dir")

    for (const argv of [
      ["agent", "init", "--dest="],
      ["agent", "init", "--dest", ""],
    ]) {
      const cap = createCaptureIo(wsAgentsLink)
      expect(main(argv, cap.io)).toBe(1)
      expect(cap.err()).toContain(
        "Destination path resolves to package resource directory"
      )
    }

    const wsTargetLink = join(tmpDir, "ws_target_link")
    mkdirSync(join(wsTargetLink, ".agents", "skills"), { recursive: true })
    symlinkSync(
      skillDir,
      join(wsTargetLink, ".agents", "skills", "f8-modeling"),
      "dir"
    )

    for (const argv of [
      ["agent", "init", "--dest="],
      ["agent", "init", "--dest", ""],
    ]) {
      const cap = createCaptureIo(wsTargetLink)
      expect(main(argv, cap.io)).toBe(1)
      expect(cap.err()).toContain(
        "Destination path resolves to package resource directory"
      )
    }

    // Empty io.cwd === "" and omitted io.cwd against process.cwd()
    const origCwd = process.cwd()
    process.chdir(wsAgentsLink)
    try {
      for (const cwdOption of ["", undefined] as const) {
        for (const argv of [
          ["agent", "init"],
          ["agent", "init", "--dest="],
          ["agent", "init", "--dest", ""],
        ]) {
          const cap = createCaptureIo(cwdOption)
          expect(main(argv, cap.io)).toBe(1)
          expect(cap.err()).toContain(
            "Destination path resolves to package resource directory"
          )
        }
      }
    } finally {
      process.chdir(origCwd)
    }

    // Lexical '..' collapse inside fakePkg vs symlink leaving fakePkg without '..'
    const fakePkg = join(tmpDir, "fake_pkg")
    const fakeSkill = join(fakePkg, "skills", "f8-modeling")
    mkdirSync(fakeSkill, { recursive: true })
    const outsideSub = join(tmpDir, "outside", "sub")
    mkdirSync(outsideSub, { recursive: true })
    symlinkSync(outsideSub, join(fakePkg, "link_to_outside"), "dir")

    const collapsedDest = `${fakePkg}${sep}link_to_outside${sep}..`
    const collapsedTarget = `${collapsedDest}${sep}.agents${sep}skills${sep}f8-modeling`
    expect(isSelfCopy(collapsedDest, collapsedTarget, fakeSkill, fakePkg)).toBe(
      true
    )

    const outsideChildDest = `${fakePkg}${sep}link_to_outside${sep}child`
    const outsideChildTarget = `${outsideChildDest}${sep}.agents${sep}skills${sep}f8-modeling`
    expect(
      isSelfCopy(outsideChildDest, outsideChildTarget, fakeSkill, fakePkg)
    ).toBe(false)

    // Clean workspace with --dest= succeeds
    const cleanWs = join(tmpDir, "clean_ws")
    mkdirSync(cleanWs)
    const capClean = createCaptureIo(cleanWs)
    expect(main(["agent", "init", "--dest="], capClean.io)).toBe(0)
    expectScaffoldedSkillTree(join(cleanWs, ".agents", "skills", "f8-modeling"))

    const cleanWsEmptyCwd = join(tmpDir, "clean_ws_empty_cwd")
    mkdirSync(cleanWsEmptyCwd)
    process.chdir(cleanWsEmptyCwd)
    try {
      const capEmptyCwd = createCaptureIo("")
      expect(main(["agent", "init", "--dest="], capEmptyCwd.io)).toBe(0)
      expectScaffoldedSkillTree(
        join(cleanWsEmptyCwd, ".agents", "skills", "f8-modeling")
      )
    } finally {
      process.chdir(origCwd)
    }
  })

  it.each([
    [["unknown_cmd"], "invalid choice: 'unknown_cmd'"],
    [["--unknown"], "invalid choice: '--unknown'"],
    [["guide", "--unknown"], "unrecognized arguments: --unknown"],
    [["guide", "--list", "--unknown"], "unrecognized arguments: --unknown"],
    [["guide", "syntax", "extra"], "unrecognized arguments: extra"],
    [["agent", "bad"], "invalid choice: 'bad'"],
    [["agent", "--unknown"], "invalid choice: '--unknown'"],
    [["agent", "init", "--dest"], "argument --dest: expected one argument"],
    [
      ["agent", "init", "--dest", "--force"],
      "argument --dest: expected one argument",
    ],
    [
      ["agent", "init", "--dest", "-f"],
      "argument --dest: expected one argument",
    ],
    [
      ["agent", "init", "--dest", "--help"],
      "argument --dest: expected one argument",
    ],
    [["agent", "init", "--unknown"], "unrecognized arguments: --unknown"],
    [["agent", "init", "extra"], "unrecognized arguments: extra"],
    [["theme", "bad"], "invalid choice: 'bad'"],
    [["theme", "--unknown"], "invalid choice: '--unknown'"],
    [["theme", "init", "--unknown"], "unrecognized arguments: --unknown"],
    [["theme", "init", "extra"], "unrecognized arguments: extra"],
  ] as const)(
    "Hardening Scenario 6: rejects invalid CLI args %j with exit code 2",
    (argv, expectedError) => {
      const tmpDir = makeTempDir()
      const cap = createCaptureIo(tmpDir)
      expect(main(argv, cap.io)).toBe(2)
      expect(cap.out()).toBe("")
      expect(cap.err()).toContain(expectedError)
      expect(existsSync(join(tmpDir, "--force"))).toBe(false)
      expect(readdirSync(tmpDir)).toEqual([])
    }
  )

  it.each([
    [["-h"], "usage: f8 "],
    [["--help"], "usage: f8 "],
    [["guide", "-h"], "usage: f8 guide "],
    [["guide", "--help"], "usage: f8 guide "],
    [["agent", "-h"], "usage: f8 agent "],
    [["agent", "--help"], "usage: f8 agent "],
    [["agent", "init", "-h"], "usage: f8 agent init "],
    [["agent", "init", "--help"], "usage: f8 agent init "],
    [["theme", "-h"], "usage: f8 theme "],
    [["theme", "--help"], "usage: f8 theme "],
    [["theme", "init", "-h"], "usage: f8 theme init "],
    [["theme", "init", "--help"], "usage: f8 theme init "],
  ] as const)(
    "Hardening Scenario 6: prints matching help for %j with exit code 0",
    (argv, expectedUsage) => {
      const cap = createCaptureIo()
      expect(main(argv, cap.io)).toBe(0)
      expect(cap.out()).toContain(expectedUsage)
      expect(cap.err()).toBe("")
    }
  )

  it("Hardening Scenario 6: accepts --dest=<workspace>, --dest=--dashed, --dest=-f, and --dest ./--dashed", () => {
    const tmpDir = makeTempDir()
    const absWorkspace = join(tmpDir, "abs_ws")

    const capAbs = createCaptureIo()
    expect(main(["agent", "init", `--dest=${absWorkspace}`], capAbs.io)).toBe(0)
    expectScaffoldedSkillTree(
      join(absWorkspace, ".agents", "skills", "f8-modeling")
    )

    const wsEqDashed = join(tmpDir, "ws_eq_dashed")
    mkdirSync(wsEqDashed)
    const capEqDashed = createCaptureIo(wsEqDashed)
    expect(main(["agent", "init", "--dest=--dashed"], capEqDashed.io)).toBe(0)
    expectScaffoldedSkillTree(
      join(wsEqDashed, "--dashed", ".agents", "skills", "f8-modeling")
    )

    const wsEqShort = join(tmpDir, "ws_eq_short")
    mkdirSync(wsEqShort)
    const capEqShort = createCaptureIo(wsEqShort)
    expect(main(["agent", "init", "--dest=-f"], capEqShort.io)).toBe(0)
    expectScaffoldedSkillTree(
      join(wsEqShort, "-f", ".agents", "skills", "f8-modeling")
    )

    const wsRelDashed = join(tmpDir, "ws_rel_dashed")
    mkdirSync(wsRelDashed)
    const capRelDashed = createCaptureIo(wsRelDashed)
    expect(
      main(["agent", "init", "--dest", "./--dashed"], capRelDashed.io)
    ).toBe(0)
    expectScaffoldedSkillTree(
      join(wsRelDashed, "--dashed", ".agents", "skills", "f8-modeling")
    )
  })

  it.each([
    ["file", []],
    ["file", ["--force"]],
    ["dangling_symlink", []],
    ["dangling_symlink", ["--force"]],
    ["loop_symlink", []],
    ["loop_symlink", ["--force"]],
  ] as const)(
    "Hardening Scenario 7: blocked .agents ancestor (%s, flags=%j) fails cleanly with exit 1",
    (ancestorKind, forceFlags) => {
      const tmpDir = makeTempDir()
      const outside = join(tmpDir, "outside")
      mkdirSync(outside)
      const missingTarget = join(outside, "missing")

      const workspace = join(tmpDir, "workspace")
      mkdirSync(workspace)
      const agentsPath = join(workspace, ".agents")
      if (ancestorKind === "file") {
        writeFileSync(agentsPath, "blocker", "utf-8")
      } else if (ancestorKind === "dangling_symlink") {
        symlinkSync(missingTarget, agentsPath, "dir")
      } else {
        symlinkSync(agentsPath, agentsPath)
      }

      const cap = createCaptureIo()
      expect(
        main(["agent", "init", "--dest", workspace, ...forceFlags], cap.io)
      ).toBe(1)
      expect(cap.err().startsWith("Error:")).toBe(true)
      expect(existsSync(missingTarget)).toBe(false)
      expect(() => lstatSync(agentsPath)).not.toThrow()
    }
  )

  it("Hardening Scenario 7: theme init with missing/file cwd and unreadable target_dir report clean Error: exit 1", () => {
    const tmpDir = makeTempDir()

    const missingCwd = join(tmpDir, "does_not_exist")
    const capMissing = createCaptureIo(missingCwd)
    expect(main(["theme", "init"], capMissing.io)).toBe(1)
    expect(capMissing.err().startsWith("Error:")).toBe(true)

    const fileCwd = join(tmpDir, "file_cwd")
    writeFileSync(fileCwd, "not a directory", "utf-8")
    for (const argv of [
      ["theme", "init"],
      ["theme", "init", "--force"],
    ]) {
      const capFile = createCaptureIo(fileCwd)
      expect(main(argv, capFile.io)).toBe(1)
      expect(capFile.err().startsWith("Error:")).toBe(true)
    }

    if (
      process.platform !== "win32" &&
      typeof process.getuid === "function" &&
      process.getuid() !== 0
    ) {
      const wsPerm = join(tmpDir, "ws_perm")
      const unreadableTarget = join(wsPerm, ".agents", "skills", "f8-modeling")
      mkdirSync(unreadableTarget, { recursive: true })
      chmodSync(unreadableTarget, 0o000)
      try {
        const capPerm = createCaptureIo()
        expect(main(["agent", "init", "--dest", wsPerm], capPerm.io)).toBe(1)
        expect(capPerm.err().startsWith("Error:")).toBe(true)
        expect(capPerm.err()).not.toContain("Use --force to overwrite")
      } finally {
        chmodSync(unreadableTarget, 0o700)
      }
    }
  })
})
