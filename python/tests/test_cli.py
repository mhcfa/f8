"""Unit tests for the f8 CLI and module runner entrypoints."""

from __future__ import annotations

import json
import os
import stat
import subprocess
import sys
import tomllib
import zipfile
from importlib.resources import files
from pathlib import Path
from typing import cast

import f8
import f8.cli as cli_module
import pytest
from f8._core import default_theme
from f8.cli import GUIDE_TOPICS, main


def test_empty_invocation_prints_usage(capsys: pytest.CaptureFixture[str]) -> None:
    """Verify that calling f8 with no arguments writes usage to stdout and exits with 0."""
    exit_code = main([])
    assert exit_code == 0
    captured = capsys.readouterr()
    assert "usage: f8" in captured.out
    assert "guide" in captured.out
    assert "agent" in captured.out
    assert "theme" in captured.out
    assert captured.err == ""


def test_agent_subcommand_without_args_prints_help(capsys: pytest.CaptureFixture[str]) -> None:
    """Verify calling f8 agent without sub-subcommand writes help to stdout and exits with 0."""
    exit_code = main(["agent"])
    assert exit_code == 0
    captured = capsys.readouterr()
    assert "usage: f8 agent" in captured.out
    assert "init" in captured.out


def test_theme_subcommand_without_args_prints_help(capsys: pytest.CaptureFixture[str]) -> None:
    """Verify calling f8 theme without sub-subcommand writes help to stdout and exits with 0."""
    exit_code = main(["theme"])
    assert exit_code == 0
    captured = capsys.readouterr()
    assert "usage: f8 theme" in captured.out
    assert "init" in captured.out


def test_guide_default_prints_skill_overview(capsys: pytest.CaptureFixture[str]) -> None:
    """Scenario 1: Output modeling guide overview (SKILL.md) to stdout."""
    exit_code = main(["guide"])
    assert exit_code == 0
    captured = capsys.readouterr()
    assert "name: f8-modeling" in captured.out
    assert "# f8 Financial Modeling Guide" in captured.out
    assert "Mental Model" in captured.out
    assert captured.err == ""


@pytest.mark.parametrize("topic", ["syntax", "layout", "functions", "audit"])
def test_guide_specific_topic(topic: str, capsys: pytest.CaptureFixture[str]) -> None:
    """Scenario 2: Output specific topic guide (single or multi-file) to stdout."""
    exit_code = main(["guide", topic])
    assert exit_code == 0
    captured = capsys.readouterr()
    rel_paths, _ = GUIDE_TOPICS[topic]
    root = files("f8").joinpath("skills", "f8-modeling")
    if len(rel_paths) == 1:
        expected_content = root.joinpath(*rel_paths[0].split("/")).read_text(encoding="utf-8")
    else:
        sections = [
            root.joinpath(*rel_path.split("/")).read_text(encoding="utf-8").strip()
            for rel_path in rel_paths
        ]
        expected_content = "\n\n---\n\n".join(sections) + "\n"
    assert captured.out == expected_content
    assert captured.err == ""
    if topic == "layout":
        assert "# Layout and Print Reference" in captured.out
        assert "# Styling and Formatting Reference" in captured.out
    elif topic == "audit":
        assert "# Inspection, Recompute, and Emission Reference" in captured.out
        assert "# Diagnostics and Errors Reference" in captured.out


def test_guide_list_topics(capsys: pytest.CaptureFixture[str]) -> None:
    """Scenario 3: List available guide topics with aligned summaries."""
    exit_code = main(["guide", "--list"])
    assert exit_code == 0
    captured = capsys.readouterr()
    expected_lines = [
        "Available topics:",
        "  syntax     2D coordinates, builders, vector expansion, 3-tier specificity lattice",
        "  layout     Bands/lanes, auto/grid modes, print setup, formats, themes, cf",
        "  functions  45 built-in Excel functions, type/empty rules, omission syntax, errors",
        "  audit      CompiledModel, CheckReport, diagnostics, emission, TableAuditor, F8Error",
        "  all        Complete concatenated guide",
    ]
    assert captured.out.strip() == "\n".join(expected_lines)
    assert captured.err == ""


@pytest.mark.parametrize("args", [["guide", "--all"], ["guide", "all"]])
def test_guide_all_concatenated(args: list[str], capsys: pytest.CaptureFixture[str]) -> None:
    """Scenario 4: Output complete concatenated guide separated by delimiters."""
    exit_code = main(args)
    assert exit_code == 0
    captured = capsys.readouterr()

    root = files("f8").joinpath("skills", "f8-modeling")
    sections = [
        root.joinpath("SKILL.md").read_text(encoding="utf-8").strip(),
        root.joinpath("references", "syntax-and-grid.md").read_text(encoding="utf-8").strip(),
        root.joinpath("references", "layout-and-print.md").read_text(encoding="utf-8").strip(),
        root.joinpath("references", "styling-and-formatting.md")
        .read_text(encoding="utf-8")
        .strip(),
        root.joinpath("references", "functions.md").read_text(encoding="utf-8").strip(),
        root.joinpath("references", "inspection-and-recompute.md")
        .read_text(encoding="utf-8")
        .strip(),
        root.joinpath("references", "diagnostics-and-errors.md")
        .read_text(encoding="utf-8")
        .strip(),
    ]
    expected = "\n\n---\n\n".join(sections) + "\n"
    assert captured.out == expected
    assert captured.err == ""


@pytest.mark.parametrize(
    ("topic", "present_rel", "missing_rel"),
    [
        ("layout", "references/layout-and-print.md", "references/styling-and-formatting.md"),
        ("layout", "references/styling-and-formatting.md", "references/layout-and-print.md"),
        ("audit", "references/inspection-and-recompute.md", "references/diagnostics-and-errors.md"),
        ("audit", "references/diagnostics-and-errors.md", "references/inspection-and-recompute.md"),
    ],
)
def test_guide_multifile_topic_missing_resource_reports_error(
    topic: str,
    present_rel: str,
    missing_rel: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    """Multi-file topics fail cleanly without partial stdout when any constituent file is absent."""
    partial_root = tmp_path / f"partial_{topic}"
    present_path = partial_root.joinpath(*present_rel.split("/"))
    present_path.parent.mkdir(parents=True, exist_ok=True)
    present_path.write_text("# Present\n", encoding="utf-8")

    monkeypatch.setattr(cli_module, "_get_skill_resource", lambda: partial_root)
    exit_code = main(["guide", topic])
    assert exit_code == 1
    captured = capsys.readouterr()
    assert captured.out == ""
    missing_name = Path(missing_rel).name
    assert captured.err == f"Error: Guide resource '{missing_name}' not found.\n"


def test_guide_help_lists_topics(capsys: pytest.CaptureFixture[str]) -> None:
    """Verify f8 guide --help lists all guide topics in canonical order and exits with 0."""
    with pytest.raises(SystemExit) as exc_info:
        main(["guide", "--help"])
    assert exc_info.value.code == 0
    captured = capsys.readouterr()
    assert "{syntax,layout,functions,audit,all}" in captured.out
    assert captured.err == ""


def test_guide_invalid_topic_exits_with_code_2(capsys: pytest.CaptureFixture[str]) -> None:
    """Scenario 5: Reject invalid guide topic and exit with code 2."""
    with pytest.raises(SystemExit) as exc_info:
        main(["guide", "unknown_topic"])
    assert exc_info.value.code == 2
    captured = capsys.readouterr()
    assert "invalid choice: 'unknown_topic'" in captured.err


def test_agent_init_empty_workspace(tmp_path: Path, capsys: pytest.CaptureFixture[str]) -> None:
    """Scenario 6: Initialize agent skill directory tree in empty workspace."""
    workspace = tmp_path / "my_project"
    exit_code = main(["agent", "init", "--dest", str(workspace)])
    assert exit_code == 0
    captured = capsys.readouterr()
    assert "Initialized f8-modeling skill in" in captured.out

    skill_dir = workspace / ".agents" / "skills" / "f8-modeling"
    assert skill_dir.is_dir()
    assert (skill_dir / "SKILL.md").is_file()
    assert (skill_dir / "references" / "syntax-and-grid.md").is_file()
    assert (skill_dir / "references" / "layout-and-print.md").is_file()
    assert (skill_dir / "references" / "styling-and-formatting.md").is_file()
    assert (skill_dir / "references" / "functions.md").is_file()
    assert (skill_dir / "references" / "inspection-and-recompute.md").is_file()
    assert (skill_dir / "references" / "diagnostics-and-errors.md").is_file()
    assert not (skill_dir / "references" / "layout-and-styling.md").exists()
    assert not (skill_dir / "references" / "auditing-and-repair.md").exists()

    # Invariant: zero code files in skill scaffolding
    code_files = [
        p for p in skill_dir.rglob("*") if p.is_file() and p.suffix in {".py", ".ts", ".js"}
    ]
    assert len(code_files) == 0


def test_agent_init_collision_without_force(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    """Scenario 7: Reject overwrite on collision without force flag."""
    workspace = tmp_path / "colliding_project"
    exit_code = main(["agent", "init", "--dest", str(workspace)])
    assert exit_code == 0

    skill_file = workspace / ".agents" / "skills" / "f8-modeling" / "SKILL.md"
    original_mtime = skill_file.stat().st_mtime_ns

    # Re-run without force
    collision_code = main(["agent", "init", "--dest", str(workspace)])
    assert collision_code == 1
    captured = capsys.readouterr()
    assert "already exists and contains files" in captured.err
    assert "Use --force to overwrite" in captured.err

    # Verify file was not modified
    assert skill_file.stat().st_mtime_ns == original_mtime


def test_agent_init_overwrite_with_force(
    tmp_path: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    """Scenario 8: Overwrite existing skill directory with force flag."""
    workspace = tmp_path / "force_project"
    exit_code = main(["agent", "init", "--dest", str(workspace)])
    assert exit_code == 0

    skill_file = workspace / ".agents" / "skills" / "f8-modeling" / "SKILL.md"
    skill_file.write_text("Modified content", encoding="utf-8")
    assert skill_file.read_text(encoding="utf-8") == "Modified content"

    # Re-run with force
    force_code = main(["agent", "init", "--dest", str(workspace), "--force"])
    assert force_code == 0
    captured = capsys.readouterr()
    assert "Initialized f8-modeling skill in" in captured.out

    # Content restored to packaged asset
    expected_skill = (
        files("f8").joinpath("skills", "f8-modeling", "SKILL.md").read_text(encoding="utf-8")
    )
    assert skill_file.read_text(encoding="utf-8") == expected_skill


def test_agent_init_prevents_self_copy(capsys: pytest.CaptureFixture[str]) -> None:
    """Scenario 9: Prevent self-copy into source asset tree."""
    pkg_dir = Path(str(files("f8"))).resolve()
    exit_code = main(["agent", "init", "--dest", str(pkg_dir)])
    assert exit_code == 1
    captured = capsys.readouterr()
    assert "Destination path resolves to package resource directory" in captured.err

    # Test pointing directly to skill source directory
    skill_src_dir = pkg_dir / "skills" / "f8-modeling"
    exit_code_src = main(["agent", "init", "--dest", str(skill_src_dir)])
    assert exit_code_src == 1
    captured_src = capsys.readouterr()
    assert "Destination path resolves to package resource directory" in captured_src.err


def test_agent_init_self_copy_rejects_symlink_loops_and_src_subdirectories(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    """Self-copy detection must not fail open on symlink loops or miss target subdirs of src."""
    fake_pkg = tmp_path / "fake_f8"
    fake_skill = fake_pkg / "skills" / "f8-modeling"
    fake_skill.mkdir(parents=True)
    (fake_skill / "SKILL.md").write_text("# skill\n", encoding="utf-8")

    def _fake_files(_pkg: str) -> Path:
        return fake_pkg

    monkeypatch.setattr(cli_module, "files", _fake_files)

    # 1. Symlink loop inside pkg_root passed directly as --dest
    dest_loop = fake_pkg / "loop"
    dest_loop.symlink_to(dest_loop)
    assert main(["agent", "init", "--dest", str(dest_loop)]) == 1
    assert "Destination path resolves to package resource directory" in capsys.readouterr().err

    # 2. Symlink loop at pkg_root / ".agents" (target_dir fails resolve, dest is pkg_root)
    agents_loop = fake_pkg / ".agents"
    agents_loop.symlink_to(agents_loop)
    assert main(["agent", "init", "--dest", str(fake_pkg)]) == 1
    assert "Destination path resolves to package resource directory" in capsys.readouterr().err

    # 3. Symlinked alias to pkg_root combined with symlink loop child
    pkg_alias = tmp_path / "pkg_alias"
    pkg_alias.symlink_to(fake_pkg)
    assert main(["agent", "init", "--dest", str(pkg_alias / "loop")]) == 1
    assert "Destination path resolves to package resource directory" in capsys.readouterr().err

    # 3b. Symlink traversal via '..'
    pkg_sub = fake_pkg / "sub"
    pkg_sub.mkdir()
    elsewhere = tmp_path / "elsewhere"
    elsewhere.mkdir()
    link_to_sub = elsewhere / "link_to_sub"
    link_to_sub.symlink_to(pkg_sub)
    # Traversal staying inside the symlink target resolves into pkg_root on all OSes
    assert main(["agent", "init", "--dest", str(link_to_sub / "nested" / "..")]) == 1
    assert "Destination path resolves to package resource directory" in capsys.readouterr().err
    if os.name == "nt":
        # Win32 collapses '..' lexically before following symlinks, so link_to_sub\..\outside
        # resolves to elsewhere\outside (outside fake_pkg) rather than fake_pkg\outside.
        assert main(["agent", "init", "--dest", str(link_to_sub / ".." / "outside_win")]) == 0
        assert (
            elsewhere / "outside_win" / ".agents" / "skills" / "f8-modeling" / "SKILL.md"
        ).is_file()
        assert not (fake_pkg / "outside_win").exists()
        capsys.readouterr()
    else:
        # POSIX resolves link_to_sub before '..', traversing into fake_pkg/loop.
        assert main(["agent", "init", "--dest", str(link_to_sub / ".." / "loop")]) == 1
        assert "Destination path resolves to package resource directory" in capsys.readouterr().err

    # 3c. External symlink pointing directly to a symlink loop inside pkg_root
    link_to_loop = elsewhere / "link_to_loop"
    link_to_loop.symlink_to(dest_loop)
    assert main(["agent", "init", "--dest", str(link_to_loop)]) == 1
    assert "Destination path resolves to package resource directory" in capsys.readouterr().err

    # 3d. External workspace whose .agents symlink points to a symlink loop inside pkg_root
    ws_loop_agents = tmp_path / "ws_loop_agents"
    ws_loop_agents.mkdir()
    (ws_loop_agents / ".agents").symlink_to(dest_loop)
    assert main(["agent", "init", "--dest", str(ws_loop_agents)]) == 1
    assert "Destination path resolves to package resource directory" in capsys.readouterr().err

    # 4. Target directory resolves to a subdirectory inside src (outside pkg_root)
    standalone_src = tmp_path / "standalone_skill"
    nested_src_dir = standalone_src / "nested"
    nested_src_dir.mkdir(parents=True)
    (standalone_src / "SKILL.md").write_text("# standalone\n", encoding="utf-8")

    workspace = tmp_path / "workspace"
    workspace.mkdir()
    (workspace / ".agents").symlink_to(nested_src_dir)

    def _standalone_skill() -> Path:
        return standalone_src

    with monkeypatch.context() as mp:
        mp.setattr(cli_module, "_get_skill_resource", _standalone_skill)
        assert main(["agent", "init", "--dest", str(workspace)]) == 1
        assert "Destination path resolves to package resource directory" in capsys.readouterr().err

    # 5. Non-filesystem Traversable (zipimport) without .resolve scaffolds cleanly
    archive_path = tmp_path / "pkg.zip"
    with zipfile.ZipFile(archive_path, "w") as zf:
        zf.writestr("f8/skills/f8-modeling/SKILL.md", "# zipped\n")
    with zipfile.ZipFile(archive_path, "r") as zf:
        zip_pkg = zipfile.Path(zf, "f8/")

        def _zip_files(_pkg: str) -> zipfile.Path:
            return zip_pkg

        with monkeypatch.context() as mp:
            mp.setattr(cli_module, "files", _zip_files)
            outside = tmp_path / "clean_workspace"
            assert main(["agent", "init", "--dest", str(outside)]) == 0
            skill_md = outside / ".agents" / "skills" / "f8-modeling" / "SKILL.md"
            assert skill_md.read_text(encoding="utf-8") == "# zipped\n"


def test_module_runner_subprocess_execution() -> None:
    """Verify python -m f8 invocation via subprocess."""
    result = subprocess.run(
        [sys.executable, "-m", "f8", "guide", "--list"],
        capture_output=True,
        text=True,
        check=False,
    )
    assert result.returncode == 0
    assert "Available topics:" in result.stdout
    assert "syntax" in result.stdout
    assert "layout" in result.stdout
    assert "functions" in result.stdout
    assert "audit" in result.stdout
    assert "all" in result.stdout


@pytest.mark.parametrize("flag", ["--version", "-V"])
def test_version_flag_outputs_package_version(
    flag: str, capsys: pytest.CaptureFixture[str]
) -> None:
    """Verify --version and -V print the Cargo workspace version and exit with 0."""
    repo_root = Path(__file__).resolve().parents[2]
    cargo_toml = cast(
        dict[str, dict[str, dict[str, str]]],
        tomllib.loads((repo_root / "Cargo.toml").read_text(encoding="utf-8")),
    )
    workspace_version = cargo_toml["workspace"]["package"]["version"]
    package_json = cast(
        dict[str, object],
        json.loads((repo_root / "package.json").read_text(encoding="utf-8")),
    )

    with pytest.raises(SystemExit) as exc_info:
        main([flag])
    assert exc_info.value.code == 0
    captured = capsys.readouterr()
    assert f8.__version__ == workspace_version
    assert f8.__version__ == package_json["version"]
    assert captured.out.strip() == f"f8 {workspace_version}"
    assert len(f8.__version__.split(".")) >= 3


def test_theme_init_creates_theme_json_and_compiles(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    """Verify f8 theme init generates theme.json in the current directory and compiles."""
    monkeypatch.chdir(tmp_path)
    exit_code = main(["theme", "init"])
    assert exit_code == 0
    captured = capsys.readouterr()
    assert "Initialized theme specification in theme.json" in captured.out
    assert captured.err == ""

    theme_file = tmp_path / "theme.json"
    assert theme_file.is_file()

    parsed = json.loads(theme_file.read_text(encoding="utf-8"))
    assert parsed == default_theme()
    assert parsed["name"] == "corporate_navy"

    model = f8.Model(name="ThemeInitModel", theme=Path("theme.json"))
    sheet = model.add_sheet("Summary")
    table = sheet.add_table("T1", title="Test")
    table.add_column("c1", header="Col 1", format="currency")
    table.add_row("r1", cells={"c1": 42.0})
    compiled = model.compile()
    assert compiled.summary()["theme_name"] == "corporate_navy"


def test_theme_init_collision_without_force(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    """Verify f8 theme init refuses to overwrite existing theme.json without --force."""
    monkeypatch.chdir(tmp_path)
    theme_file = tmp_path / "theme.json"
    theme_file.write_text('{"custom": true}\n', encoding="utf-8")

    exit_code = main(["theme", "init"])
    assert exit_code == 1
    captured = capsys.readouterr()
    assert "already exists" in captured.err
    assert "Use --force to overwrite" in captured.err
    assert theme_file.read_text(encoding="utf-8") == '{"custom": true}\n'


@pytest.mark.parametrize("flag", ["--force", "-f"])
def test_theme_init_overwrite_with_force(
    flag: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    """Verify f8 theme init overwrites existing theme.json when --force or -f is passed."""
    monkeypatch.chdir(tmp_path)
    theme_file = tmp_path / "theme.json"
    theme_file.write_text('{"custom": true}\n', encoding="utf-8")

    exit_code = main(["theme", "init", flag])
    assert exit_code == 0
    captured = capsys.readouterr()
    assert "Initialized theme specification in theme.json" in captured.out
    assert json.loads(theme_file.read_text(encoding="utf-8")) == default_theme()


def _assert_regular_non_executable_file(path: Path) -> None:
    """Assert path is a regular file (not a symlink) and non-executable on POSIX."""
    st = path.lstat()
    assert not stat.S_ISLNK(st.st_mode)
    assert stat.S_ISREG(st.st_mode)
    if os.name != "nt":
        assert stat.S_IMODE(st.st_mode) & 0o111 == 0


def _assert_real_directory(path: Path) -> None:
    """Assert path is a real directory (not a symlink)."""
    st = path.lstat()
    assert not stat.S_ISLNK(st.st_mode)
    assert stat.S_ISDIR(st.st_mode)


def _assert_scaffolded_skill_tree(skill_dir: Path) -> None:
    """Assert skill_dir contains the packaged skill tree as real dirs and non-executable files."""
    _assert_real_directory(skill_dir)
    _assert_real_directory(skill_dir / "references")
    expected_files = [
        "SKILL.md",
        "references/syntax-and-grid.md",
        "references/layout-and-print.md",
        "references/styling-and-formatting.md",
        "references/functions.md",
        "references/inspection-and-recompute.md",
        "references/diagnostics-and-errors.md",
    ]
    pkg_root = files("f8").joinpath("skills", "f8-modeling")
    for rel in expected_files:
        parts = rel.split("/")
        target = skill_dir.joinpath(*parts)
        _assert_regular_non_executable_file(target)
        assert target.read_bytes() == pkg_root.joinpath(*parts).read_bytes()
    assert not (skill_dir / "references" / "layout-and-styling.md").exists()
    assert not (skill_dir / "references" / "auditing-and-repair.md").exists()


def test_theme_init_dangling_and_loop_symlinks(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    """Scenario 1: theme init rejects dangling/loop symlinks without --force and replaces safely."""
    outside = tmp_path / "outside"
    outside.mkdir()

    # Dangling symlink
    ws_dangling = tmp_path / "ws_dangling"
    ws_dangling.mkdir()
    missing_target = outside / "missing.json"
    theme_dangling = ws_dangling / "theme.json"
    theme_dangling.symlink_to(missing_target)
    monkeypatch.chdir(ws_dangling)

    assert main(["theme", "init"]) == 1
    err = capsys.readouterr().err
    assert "already exists" in err
    assert "Use --force to overwrite" in err
    assert not missing_target.exists()
    assert theme_dangling.is_symlink()

    assert main(["theme", "init", "--force"]) == 0
    capsys.readouterr()
    _assert_regular_non_executable_file(theme_dangling)
    assert json.loads(theme_dangling.read_text(encoding="utf-8")) == default_theme()
    assert not missing_target.exists()

    # Self-loop symlink
    ws_loop = tmp_path / "ws_loop"
    ws_loop.mkdir()
    theme_loop = ws_loop / "theme.json"
    theme_loop.symlink_to(theme_loop)
    monkeypatch.chdir(ws_loop)

    assert main(["theme", "init"]) == 1
    err_loop = capsys.readouterr().err
    assert "already exists" in err_loop
    assert "Use --force to overwrite" in err_loop
    assert theme_loop.is_symlink()

    assert main(["theme", "init", "--force"]) == 0
    capsys.readouterr()
    _assert_regular_non_executable_file(theme_loop)
    assert json.loads(theme_loop.read_text(encoding="utf-8")) == default_theme()


def test_theme_init_live_symlinks_to_file_and_dir(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    """Scenario 1: theme init never follows live symlinks to external files or directories."""
    outside = tmp_path / "outside"
    outside.mkdir()

    # Live symlink to external file
    victim = outside / "victim.json"
    victim.write_text('{"victim": true}\n', encoding="utf-8")
    ws_file = tmp_path / "ws_file"
    ws_file.mkdir()
    theme_file = ws_file / "theme.json"
    theme_file.symlink_to(victim)
    monkeypatch.chdir(ws_file)

    assert main(["theme", "init"]) == 1
    err_file = capsys.readouterr().err
    assert "already exists" in err_file
    assert "Use --force to overwrite" in err_file
    assert victim.read_text(encoding="utf-8") == '{"victim": true}\n'

    assert main(["theme", "init", "--force"]) == 0
    capsys.readouterr()
    _assert_regular_non_executable_file(theme_file)
    assert json.loads(theme_file.read_text(encoding="utf-8")) == default_theme()
    assert victim.read_text(encoding="utf-8") == '{"victim": true}\n'

    # Live symlink to external directory
    ext_dir = outside / "dir"
    ext_dir.mkdir()
    sentinel = ext_dir / "keep.txt"
    sentinel.write_text("keep", encoding="utf-8")
    ws_dir = tmp_path / "ws_dir"
    ws_dir.mkdir()
    theme_dir_link = ws_dir / "theme.json"
    theme_dir_link.symlink_to(ext_dir, target_is_directory=True)
    monkeypatch.chdir(ws_dir)

    assert main(["theme", "init"]) == 1
    err_dir = capsys.readouterr().err
    assert "already exists" in err_dir
    assert "Use --force to overwrite" in err_dir
    assert sentinel.read_text(encoding="utf-8") == "keep"

    assert main(["theme", "init", "--force"]) == 0
    capsys.readouterr()
    _assert_regular_non_executable_file(theme_dir_link)
    assert json.loads(theme_dir_link.read_text(encoding="utf-8")) == default_theme()
    assert ext_dir.is_dir()
    assert sentinel.read_text(encoding="utf-8") == "keep"


def test_theme_init_real_directory_collision(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    """Scenario 2: theme init refuses real directory at theme.json with and without --force."""
    monkeypatch.chdir(tmp_path)
    theme_dir = tmp_path / "theme.json"
    theme_dir.mkdir()
    sentinel = theme_dir / "keep.txt"
    sentinel.write_text("keep", encoding="utf-8")

    for argv in (["theme", "init"], ["theme", "init", "--force"]):
        assert main(argv) == 1
        err = capsys.readouterr().err
        assert "is a directory" in err
        _assert_real_directory(theme_dir)
        assert sentinel.read_text(encoding="utf-8") == "keep"


def test_agent_init_empty_real_dir_and_dangling_child_symlink(
    tmp_path: Path,
    capsys: pytest.CaptureFixture[str],
) -> None:
    """Scenario 3: empty real target dir succeeds; dangling child symlink counts as non-empty."""
    # Empty real directory succeeds without --force
    ws_empty = tmp_path / "ws_empty"
    empty_target = ws_empty / ".agents" / "skills" / "f8-modeling"
    empty_target.mkdir(parents=True)
    assert main(["agent", "init", "--dest", str(ws_empty)]) == 0
    capsys.readouterr()
    _assert_scaffolded_skill_tree(empty_target)

    # Real directory with dangling child symlink fails without --force
    outside = tmp_path / "outside"
    outside.mkdir()
    missing_md = outside / "missing.md"
    ws_dangling_child = tmp_path / "ws_dangling_child"
    child_target = ws_dangling_child / ".agents" / "skills" / "f8-modeling"
    child_target.mkdir(parents=True)
    (child_target / "SKILL.md").symlink_to(missing_md)

    assert main(["agent", "init", "--dest", str(ws_dangling_child)]) == 1
    err = capsys.readouterr().err
    assert "already exists and contains files" in err
    assert "Use --force to overwrite" in err
    assert not missing_md.exists()
    assert (child_target / "SKILL.md").is_symlink()


@pytest.mark.parametrize("kind", ["dangling_symlink", "loop_symlink", "empty_ext_dir", "file"])
def test_agent_init_target_level_collisions(
    kind: str,
    tmp_path: Path,
    capsys: pytest.CaptureFixture[str],
) -> None:
    """Scenario 3: target-level symlinks and files fail cleanly and replace under --force."""
    outside = tmp_path / "outside"
    outside.mkdir()
    workspace = tmp_path / f"ws_{kind}"
    skills_parent = workspace / ".agents" / "skills"
    skills_parent.mkdir(parents=True)
    target_dir = skills_parent / "f8-modeling"

    missing_dir = outside / "missing_dir"
    empty_ext_dir = outside / "empty_ext_dir"
    if kind == "dangling_symlink":
        target_dir.symlink_to(missing_dir, target_is_directory=True)
    elif kind == "loop_symlink":
        target_dir.symlink_to(target_dir)
    elif kind == "empty_ext_dir":
        empty_ext_dir.mkdir()
        target_dir.symlink_to(empty_ext_dir, target_is_directory=True)
    elif kind == "file":
        target_dir.write_text("sentinel file", encoding="utf-8")

    # Without --force: fails cleanly with exit 1
    assert main(["agent", "init", "--dest", str(workspace)]) == 1
    err = capsys.readouterr().err
    assert "already exists" in err
    assert "Use --force to overwrite" in err
    assert not missing_dir.exists()
    if kind == "empty_ext_dir":
        assert list(empty_ext_dir.iterdir()) == []
    elif kind == "file":
        assert target_dir.read_text(encoding="utf-8") == "sentinel file"

    # With --force: replaces safely with real directory and regular skill files
    assert main(["agent", "init", "--dest", str(workspace), "--force"]) == 0
    capsys.readouterr()
    _assert_scaffolded_skill_tree(target_dir)
    assert not missing_dir.exists()
    if kind == "empty_ext_dir":
        assert list(empty_ext_dir.iterdir()) == []


def test_agent_init_force_replaces_child_symlinks_without_following(
    tmp_path: Path,
    capsys: pytest.CaptureFixture[str],
) -> None:
    """Scenario 4: agent init --force replaces child file/dir symlinks without touching targets."""
    outside = tmp_path / "outside"
    outside.mkdir()
    victim_md = outside / "victim.md"
    victim_md.write_text("victim content", encoding="utf-8")
    missing_md = outside / "missing.md"
    ext_dir = outside / "ext_dir"
    ext_dir.mkdir()
    ext_sentinel = ext_dir / "keep.txt"
    ext_sentinel.write_text("keep", encoding="utf-8")
    missing_dir = outside / "missing_dir"

    pkg_skill_md = Path(str(files("f8").joinpath("skills", "f8-modeling", "SKILL.md"))).resolve()
    pkg_skill_bytes = pkg_skill_md.read_bytes()
    pkg_skill_stat = pkg_skill_md.stat()

    # Case A: external file symlink, dangling reference file symlink, plus unrelated user file
    ws_files = tmp_path / "ws_files"
    target_a = ws_files / ".agents" / "skills" / "f8-modeling"
    (target_a / "references").mkdir(parents=True)
    (target_a / "SKILL.md").symlink_to(victim_md)
    (target_a / "references" / "functions.md").symlink_to(missing_md)
    (target_a / "user_notes.md").write_text("keep user note", encoding="utf-8")

    assert main(["agent", "init", "--dest", str(ws_files), "--force"]) == 0
    capsys.readouterr()
    _assert_scaffolded_skill_tree(target_a)
    assert victim_md.read_text(encoding="utf-8") == "victim content"
    assert not missing_md.exists()
    assert (target_a / "user_notes.md").read_text(encoding="utf-8") == "keep user note"

    # Case B: child symlink pointing into packaged skill source + symlinked references -> ext_dir
    ws_pkg_link = tmp_path / "ws_pkg_link"
    target_b = ws_pkg_link / ".agents" / "skills" / "f8-modeling"
    target_b.mkdir(parents=True)
    (target_b / "SKILL.md").symlink_to(pkg_skill_md)
    (target_b / "references").symlink_to(ext_dir, target_is_directory=True)

    assert main(["agent", "init", "--dest", str(ws_pkg_link), "--force"]) == 0
    capsys.readouterr()
    _assert_scaffolded_skill_tree(target_b)
    assert pkg_skill_md.read_bytes() == pkg_skill_bytes
    assert pkg_skill_md.stat().st_mtime_ns == pkg_skill_stat.st_mtime_ns
    assert sorted(p.name for p in ext_dir.iterdir()) == ["keep.txt"]
    assert ext_sentinel.read_text(encoding="utf-8") == "keep"

    # Case C: dangling references directory symlink
    ws_dangling_dir = tmp_path / "ws_dangling_dir"
    target_c = ws_dangling_dir / ".agents" / "skills" / "f8-modeling"
    target_c.mkdir(parents=True)
    (target_c / "references").symlink_to(missing_dir, target_is_directory=True)

    assert main(["agent", "init", "--dest", str(ws_dangling_dir), "--force"]) == 0
    capsys.readouterr()
    _assert_scaffolded_skill_tree(target_c)
    assert not missing_dir.exists()


def test_agent_init_force_replaces_kind_collisions(
    tmp_path: Path,
    capsys: pytest.CaptureFixture[str],
) -> None:
    """Scenario 4: agent init --force handles dir-at-file (with nested symlink) and file-at-dir."""
    outside = tmp_path / "outside"
    outside.mkdir()
    ext_dir = outside / "ext_dir"
    ext_dir.mkdir()
    ext_sentinel = ext_dir / "keep.txt"
    ext_sentinel.write_text("keep", encoding="utf-8")

    # SKILL.md is a real directory containing a symlink to ext_dir; references is a regular file
    ws_kind = tmp_path / "ws_kind"
    target_kind = ws_kind / ".agents" / "skills" / "f8-modeling"
    (target_kind / "SKILL.md").mkdir(parents=True)
    (target_kind / "SKILL.md" / "nested_link").symlink_to(ext_dir, target_is_directory=True)
    (target_kind / "references").write_text("file instead of dir", encoding="utf-8")

    assert main(["agent", "init", "--dest", str(ws_kind), "--force"]) == 0
    capsys.readouterr()
    _assert_scaffolded_skill_tree(target_kind)
    assert ext_dir.is_dir()
    assert ext_sentinel.read_text(encoding="utf-8") == "keep"

    # SKILL.md is a symlink directly to ext_dir
    ws_link_dir = tmp_path / "ws_link_dir"
    target_link = ws_link_dir / ".agents" / "skills" / "f8-modeling"
    target_link.mkdir(parents=True)
    (target_link / "SKILL.md").symlink_to(ext_dir, target_is_directory=True)

    assert main(["agent", "init", "--dest", str(ws_link_dir), "--force"]) == 0
    capsys.readouterr()
    _assert_scaffolded_skill_tree(target_link)
    assert ext_dir.is_dir()
    assert ext_sentinel.read_text(encoding="utf-8") == "keep"


def test_agent_init_empty_dest_self_copy_and_clean_workspace(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    """Scenario 5: --dest= and --dest '' catch self-copy via cwd symlinks and work in clean cwd."""
    pkg_dir = Path(str(files("f8"))).resolve()
    skill_dir = pkg_dir / "skills" / "f8-modeling"

    ws_agents_link = tmp_path / "ws_agents_link"
    ws_agents_link.mkdir()
    (ws_agents_link / ".agents").symlink_to(pkg_dir, target_is_directory=True)
    monkeypatch.chdir(ws_agents_link)
    for argv in (["agent", "init", "--dest="], ["agent", "init", "--dest", ""]):
        assert main(argv) == 1
        assert "Destination path resolves to package resource directory" in capsys.readouterr().err

    ws_target_link = tmp_path / "ws_target_link"
    (ws_target_link / ".agents" / "skills").mkdir(parents=True)
    (ws_target_link / ".agents" / "skills" / "f8-modeling").symlink_to(
        skill_dir, target_is_directory=True
    )
    monkeypatch.chdir(ws_target_link)
    for argv in (["agent", "init", "--dest="], ["agent", "init", "--dest", ""]):
        assert main(argv) == 1
        assert "Destination path resolves to package resource directory" in capsys.readouterr().err

    clean_ws = tmp_path / "clean_ws"
    clean_ws.mkdir()
    monkeypatch.chdir(clean_ws)
    assert main(["agent", "init", "--dest="]) == 0
    capsys.readouterr()
    _assert_scaffolded_skill_tree(clean_ws / ".agents" / "skills" / "f8-modeling")


@pytest.mark.parametrize("ancestor_kind", ["file", "dangling_symlink", "loop_symlink"])
@pytest.mark.parametrize("force_flags", [[], ["--force"]])
def test_agent_init_ancestor_collision_reports_clean_fs_error(
    ancestor_kind: str,
    force_flags: list[str],
    tmp_path: Path,
    capsys: pytest.CaptureFixture[str],
) -> None:
    """Scenario 7: blocked .agents ancestor fails cleanly with exit 1 and Error: diagnostic."""
    outside = tmp_path / "outside"
    outside.mkdir()
    missing_target = outside / "missing"

    workspace = tmp_path / f"ws_{ancestor_kind}_{len(force_flags)}"
    workspace.mkdir()
    agents_path = workspace / ".agents"
    if ancestor_kind == "file":
        agents_path.write_text("blocker", encoding="utf-8")
    elif ancestor_kind == "dangling_symlink":
        agents_path.symlink_to(missing_target, target_is_directory=True)
    elif ancestor_kind == "loop_symlink":
        agents_path.symlink_to(agents_path)

    exit_code = main(["agent", "init", "--dest", str(workspace), *force_flags])
    assert exit_code == 1
    captured = capsys.readouterr()
    assert captured.err.startswith("Error:")
    assert not missing_target.exists()
    assert agents_path.lstat() is not None


def test_theme_init_and_guide_clean_oserror_reporting(
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    capsys: pytest.CaptureFixture[str],
) -> None:
    """Scenario 7: theme init, guide, and unreadable target_dir report clean Error: diagnostics."""
    monkeypatch.chdir(tmp_path)

    def _raise_oserror(_path: Path, _data: bytes) -> None:
        raise OSError("simulated write failure")

    with monkeypatch.context() as mp:
        mp.setattr(cli_module, "_write_bytes_nofollow", _raise_oserror)
        assert main(["theme", "init"]) == 1
        err = capsys.readouterr().err
        assert err.startswith("Error:")
        assert "simulated write failure" in err

    # guide --all on skill directory missing SKILL.md reports clean Error: exit 1
    empty_skill_root = tmp_path / "broken_skill"
    empty_skill_root.mkdir()
    with monkeypatch.context() as mp:
        mp.setattr(cli_module, "_get_skill_resource", lambda: empty_skill_root)
        assert main(["guide", "--all"]) == 1
        assert capsys.readouterr().err.startswith("Error:")

    # Unreadable real target_dir propagates EACCES rather than falsely advising --force
    if os.name != "nt" and os.geteuid() != 0:
        ws_perm = tmp_path / "ws_perm"
        unreadable_target = ws_perm / ".agents" / "skills" / "f8-modeling"
        unreadable_target.mkdir(parents=True)
        unreadable_target.chmod(0o000)
        try:
            assert main(["agent", "init", "--dest", str(ws_perm)]) == 1
            perm_err = capsys.readouterr().err
            assert perm_err.startswith("Error:")
            assert "Use --force to overwrite" not in perm_err
        finally:
            unreadable_target.chmod(0o700)
