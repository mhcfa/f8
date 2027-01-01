"""Command-line interface and module runner for the f8 Python SDK.

Provides entrypoints for streaming financial modeling documentation and
scaffolding agent skill directories into target workspaces.
"""

from __future__ import annotations

import argparse
import json
import os
import shutil
import stat
import sys
from collections.abc import Sequence
from importlib.resources import files
from importlib.resources.abc import Traversable
from pathlib import Path

from f8._core import __version__, default_theme

GUIDE_TOPICS: dict[str, tuple[tuple[str, ...], str]] = {
    "syntax": (
        ("references/syntax-and-grid.md",),
        "2D coordinates, builders, vector expansion, 3-tier specificity lattice",
    ),
    "layout": (
        ("references/layout-and-print.md", "references/styling-and-formatting.md"),
        "Bands/lanes, auto/grid modes, print setup, formats, themes, cf",
    ),
    "functions": (
        ("references/functions.md",),
        "45 built-in Excel functions, type/empty rules, omission syntax, errors",
    ),
    "audit": (
        ("references/inspection-and-recompute.md", "references/diagnostics-and-errors.md"),
        "CompiledModel, CheckReport, diagnostics, emission, TableAuditor, F8Error",
    ),
    "all": (
        (),
        "Complete concatenated guide",
    ),
}


def _get_skill_resource() -> Traversable:
    """Resolve the packaged f8-modeling skill resource root."""
    return files("f8").joinpath("skills", "f8-modeling")


def _format_topic_list() -> str:
    """Format available guide topics into an aligned summary."""
    lines = ["Available topics:"]
    for topic, (_, desc) in GUIDE_TOPICS.items():
        lines.append(f"  {topic:<11}{desc}")
    return "\n".join(lines) + "\n"


def _lstat_or_none(path: Path) -> os.stat_result | None:
    """Return lstat metadata for path, or None if the entry does not exist."""
    try:
        return path.lstat()
    except FileNotFoundError:
        return None


def _is_link_entry(path: Path, st: os.stat_result) -> bool:
    """Return True if path is a symbolic link or Windows junction."""
    return stat.S_ISLNK(st.st_mode) or path.is_junction()


def _write_bytes_nofollow(path: Path, data: bytes) -> None:
    """Write bytes to a regular file without following symlinks."""
    o_nofollow: int = getattr(os, "O_NOFOLLOW", 0)
    o_binary: int = getattr(os, "O_BINARY", 0)
    flags = os.O_WRONLY | os.O_CREAT | os.O_TRUNC | o_nofollow | o_binary
    fd = os.open(path, flags, 0o666)
    try:
        handle = os.fdopen(fd, "wb")
    except BaseException:
        os.close(fd)
        raise
    with handle:
        handle.write(data)


def _copy_traversable(src: Traversable, dst: Path) -> None:
    """Recursively copy a Traversable directory hierarchy to a destination path."""
    if src.is_dir():
        st = _lstat_or_none(dst)
        if st is None:
            dst.mkdir()
        elif _is_link_entry(dst, st) or not stat.S_ISDIR(st.st_mode):
            dst.unlink()
            dst.mkdir()
        for child in src.iterdir():
            _copy_traversable(child, dst / child.name)
    elif src.is_file():
        st = _lstat_or_none(dst)
        if st is not None:
            if _is_link_entry(dst, st):
                dst.unlink()
            elif stat.S_ISDIR(st.st_mode):
                shutil.rmtree(dst)
            elif not stat.S_ISREG(st.st_mode):
                dst.unlink()
        _write_bytes_nofollow(dst, src.read_bytes())


def _resolve_canonical(path: Path) -> Path:
    """Resolve symlinks left-to-right without failing open on loops or missing leaves."""
    return Path(os.path.realpath(path))


def _resolve_traversable(resource: Traversable) -> Path | None:
    """Resolve a filesystem-backed Traversable resource, returning None for virtual resources."""
    if isinstance(resource, Path):
        return _resolve_canonical(resource)
    if hasattr(resource, "resolve"):
        return _resolve_canonical(Path(str(resource)))
    return None


def _is_self_copy(dest: Path, target_dir: Path, src: Traversable) -> bool:
    """Check if destination or target directory resolves into the package source tree."""
    resolved_dest = _resolve_canonical(dest)
    resolved_target = _resolve_canonical(target_dir)

    resolved_src = _resolve_traversable(src)
    if resolved_src is not None and (
        resolved_dest.is_relative_to(resolved_src) or resolved_target.is_relative_to(resolved_src)
    ):
        return True

    resolved_pkg_root = _resolve_traversable(files("f8"))
    return resolved_pkg_root is not None and (
        resolved_dest.is_relative_to(resolved_pkg_root)
        or resolved_target.is_relative_to(resolved_pkg_root)
    )


def _target_collision_error(target_dir: Path) -> str | None:
    """Return a collision error if target_dir already exists with content or wrong kind."""
    st = _lstat_or_none(target_dir)
    if st is None:
        return None
    if _is_link_entry(target_dir, st) or not stat.S_ISDIR(st.st_mode):
        return f"Error: Target path '{target_dir}' already exists. Use --force to overwrite.\n"
    if any(target_dir.iterdir()):
        return (
            f"Error: Target directory '{target_dir}' already exists and contains files. "
            "Use --force to overwrite.\n"
        )
    return None


def _run_guide(args: argparse.Namespace) -> int:
    """Handle the 'guide' subcommand."""
    if args.list:
        sys.stdout.write(_format_topic_list())
        return 0

    try:
        resource_root = _get_skill_resource()
        has_root = resource_root.is_dir()
    except OSError as err:
        sys.stderr.write(f"Error: {err}\n")
        return 1

    if not has_root:
        sys.stderr.write("Error: Packaged f8-modeling skill resources not found.\n")
        return 1

    if args.all or args.topic == "all":
        try:
            sections = [resource_root.joinpath("SKILL.md").read_text(encoding="utf-8").strip()]
            for rel_paths, _ in GUIDE_TOPICS.values():
                for rel_path in rel_paths:
                    sections.append(
                        resource_root.joinpath(*rel_path.split("/"))
                        .read_text(encoding="utf-8")
                        .strip()
                    )
        except OSError as err:
            sys.stderr.write(f"Error: {err}\n")
            return 1
        sys.stdout.write("\n\n---\n\n".join(sections) + "\n")
        return 0

    rel_paths: tuple[str, ...] = (
        ("SKILL.md",) if args.topic is None else GUIDE_TOPICS[args.topic][0]
    )
    targets = [resource_root.joinpath(*rel_path.split("/")) for rel_path in rel_paths]

    contents: list[str] = []
    try:
        for target in targets:
            if not target.is_file():
                sys.stderr.write(f"Error: Guide resource '{target.name}' not found.\n")
                return 1
            contents.append(target.read_text(encoding="utf-8"))
    except OSError as err:
        sys.stderr.write(f"Error: {err}\n")
        return 1

    if len(contents) == 1:
        content = contents[0]
        sys.stdout.write(content)
        if not content.endswith("\n"):
            sys.stdout.write("\n")
    else:
        sys.stdout.write("\n\n---\n\n".join(part.strip() for part in contents) + "\n")
    return 0


def _run_agent_init(args: argparse.Namespace) -> int:
    """Handle the 'agent init' subcommand."""
    dest = Path(args.dest)
    target_dir = dest / ".agents" / "skills" / "f8-modeling"

    try:
        skill_resource = _get_skill_resource()
        if not skill_resource.is_dir():
            error_msg: str | None = "Error: Packaged f8-modeling skill resources not found.\n"
        elif _is_self_copy(dest, target_dir, skill_resource):
            error_msg = "Error: Destination path resolves to package resource directory.\n"
        elif not args.force and (collision_err := _target_collision_error(target_dir)) is not None:
            error_msg = collision_err
        else:
            target_dir.parent.mkdir(parents=True, exist_ok=True)
            _copy_traversable(skill_resource, target_dir)
            error_msg = None
    except OSError as err:
        sys.stderr.write(f"Error: {err}\n")
        return 1

    if error_msg is not None:
        sys.stderr.write(error_msg)
        return 1

    sys.stdout.write(f"Initialized f8-modeling skill in {target_dir}\n")
    return 0


def _run_theme_init(args: argparse.Namespace) -> int:
    """Handle the 'theme init' subcommand."""
    target_file = Path("theme.json")

    try:
        st = _lstat_or_none(target_file)
        is_link = st is not None and _is_link_entry(target_file, st)
    except OSError as err:
        sys.stderr.write(f"Error: {err}\n")
        return 1

    if st is not None and not is_link and stat.S_ISDIR(st.st_mode):
        sys.stderr.write(f"Error: Target path '{target_file}' is a directory.\n")
        return 1

    if st is not None and not args.force:
        sys.stderr.write(
            f"Error: Target file '{target_file}' already exists. Use --force to overwrite.\n"
        )
        return 1

    theme_data = default_theme()
    payload = (json.dumps(theme_data, indent=2) + "\n").encode("utf-8")

    try:
        if st is not None and (is_link or not stat.S_ISREG(st.st_mode)):
            target_file.unlink()
        _write_bytes_nofollow(target_file, payload)
    except OSError as err:
        sys.stderr.write(f"Error: {err}\n")
        return 1

    sys.stdout.write(f"Initialized theme specification in {target_file}\n")
    return 0


def _build_parser() -> tuple[
    argparse.ArgumentParser,
    argparse.ArgumentParser,
    argparse.ArgumentParser,
]:
    """Construct top-level and subcommand argument parsers."""
    parser = argparse.ArgumentParser(
        prog="f8",
        description="F8 Financial Modeling SDK runner and agent onboarding helper.",
    )
    parser.add_argument(
        "-V",
        "--version",
        action="version",
        version=f"%(prog)s {__version__}",
    )
    subparsers = parser.add_subparsers(dest="command")

    # guide subcommand
    guide_parser = subparsers.add_parser(
        "guide",
        help="Stream financial modeling guide and reference documentation.",
        description="Stream financial modeling guide and reference documentation to stdout.",
    )
    guide_parser.add_argument(
        "topic",
        nargs="?",
        choices=list(GUIDE_TOPICS.keys()),
        default=None,
        help="Specific topic guide to display.",
    )
    guide_parser.add_argument(
        "--all",
        action="store_true",
        help="Output complete concatenated documentation.",
    )
    guide_parser.add_argument(
        "--list",
        action="store_true",
        help="List available topics with summaries.",
    )

    # agent subcommand
    agent_parser = subparsers.add_parser(
        "agent",
        help="Agent skill management commands.",
        description="Agent skill management commands.",
    )
    agent_subparsers = agent_parser.add_subparsers(dest="agent_command")

    init_parser = agent_subparsers.add_parser(
        "init",
        help="Initialize agent modeling skill in target workspace.",
        description=(
            "Scaffold the .agents/skills/f8-modeling directory tree into the target workspace."
        ),
    )
    init_parser.add_argument(
        "--dest",
        default=".",
        help="Target root directory (default: current working directory).",
    )
    init_parser.add_argument(
        "-f",
        "--force",
        action="store_true",
        help="Overwrite existing skill files if present.",
    )

    # theme subcommand
    theme_parser = subparsers.add_parser(
        "theme",
        help="Workbook theme configuration commands.",
        description="Workbook theme configuration commands.",
    )
    theme_subparsers = theme_parser.add_subparsers(dest="theme_command")

    theme_init_parser = theme_subparsers.add_parser(
        "init",
        help="Generate default theme.json in current directory.",
        description="Generate a corporate_navy theme.json file in the current directory.",
    )
    theme_init_parser.add_argument(
        "-f",
        "--force",
        action="store_true",
        help="Overwrite existing theme.json if present.",
    )

    return parser, agent_parser, theme_parser


def main(argv: Sequence[str] | None = None) -> int:
    """Main CLI entrypoint for the module runner."""
    if argv is None:
        argv = sys.argv[1:]

    parser, agent_parser, theme_parser = _build_parser()

    if not argv:
        parser.print_help(sys.stdout)
        return 0

    args = parser.parse_args(argv)

    if args.command == "guide":
        return _run_guide(args)
    if args.command == "agent":
        if getattr(args, "agent_command", None) == "init":
            return _run_agent_init(args)
        agent_parser.print_help(sys.stdout)
        return 0
    if args.command == "theme":
        if getattr(args, "theme_command", None) == "init":
            return _run_theme_init(args)
        theme_parser.print_help(sys.stdout)
        return 0

    parser.print_help(sys.stdout)
    return 0
