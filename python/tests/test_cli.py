"""Unit tests for the f8 CLI and module runner entrypoints."""

from __future__ import annotations

import json
import os
import subprocess
import sys
import zipfile
from importlib.resources import files
from pathlib import Path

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
    """Scenario 2: Output specific topic guide to stdout."""
    exit_code = main(["guide", topic])
    assert exit_code == 0
    captured = capsys.readouterr()
    rel_path, _ = GUIDE_TOPICS[topic]
    target_res = files("f8").joinpath("skills", "f8-modeling", *rel_path.split("/"))
    expected_content = target_res.read_text(encoding="utf-8")
    assert captured.out == expected_content
    assert captured.err == ""


def test_guide_list_topics(capsys: pytest.CaptureFixture[str]) -> None:
    """Scenario 3: List available guide topics with aligned summaries."""
    exit_code = main(["guide", "--list"])
    assert exit_code == 0
    captured = capsys.readouterr()
    expected_lines = [
        "Available topics:",
        "  syntax     2D coordinates, builders, vector expansion, 3-tier specificity lattice",
        "  layout     Bands/lanes, auto/grid modes, print setup, formats, styles, themes",
        "  functions  45 built-in Excel functions, type/empty rules, omission syntax, errors",
        "  audit      CompiledModel, RecomputedModel, TableAuditor, Markdown/dict, F8Error",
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
        root.joinpath("references", "layout-and-styling.md").read_text(encoding="utf-8").strip(),
        root.joinpath("references", "functions.md").read_text(encoding="utf-8").strip(),
        root.joinpath("references", "auditing-and-repair.md").read_text(encoding="utf-8").strip(),
    ]
    expected = "\n\n---\n\n".join(sections) + "\n"
    assert captured.out == expected
    assert captured.err == ""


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
    assert (skill_dir / "references" / "layout-and-styling.md").is_file()
    assert (skill_dir / "references" / "functions.md").is_file()
    assert (skill_dir / "references" / "auditing-and-repair.md").is_file()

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
    with pytest.raises(SystemExit) as exc_info:
        main([flag])
    assert exc_info.value.code == 0
    captured = capsys.readouterr()
    assert captured.out.strip() == f"f8 {f8.__version__}"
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
