"""Table auditing, coordinate inspection, and tabular data export protocols."""

from __future__ import annotations

import copy
import re
from collections.abc import Callable, Mapping, Sequence
from typing import Literal, Never, cast, final, overload

from f8._core import format_cell_value as _format_cell_value
from f8.types import (
    CellScalarValue,
    CheckItem,
    CheckReportDict,
    CheckStatus,
    ColumnInspection,
    FormatDefaults,
    RowInspection,
    SplitDict,
    TableCellInfo,
    TableInspection,
    TableOrient,
    TableViewMode,
)

_EXCEL_ERROR_MAP: dict[str, str] = {
    "Div0": "#DIV/0!",
    "Value": "#VALUE!",
    "Ref": "#REF!",
    "Num": "#NUM!",
    "Na": "#N/A",
    "Name": "#NAME?",
}


def unbox_cell_value(val: object) -> CellScalarValue:
    """Unboxes a Serde-tagged or raw cell value into an idiomatic Python scalar.

    Matches exact `"Empty"` (Rust Serde `CellValue::Empty`) and tagged mappings; returns
    `None` for unrecognized values or invalid numeric payloads (including `bool`).
    """
    if val is None:
        return None
    if isinstance(val, str):
        if val == "Empty":
            return None
        return val
    if isinstance(val, Mapping):
        mapping = cast(Mapping[str, object], val)
        if "Number" in mapping:
            num: object = mapping["Number"]
            if isinstance(num, (int, float)) and not isinstance(num, bool):
                return float(num)
            return None
        if "Text" in mapping:
            text: object = mapping["Text"]
            return str(text) if text is not None else ""
        if "Boolean" in mapping:
            b: object = mapping["Boolean"]
            return bool(b)
        if "Empty" in mapping:
            return None
        if "Error" in mapping:
            err: object = mapping["Error"]
            if isinstance(err, str):
                return _EXCEL_ERROR_MAP.get(err, f"#{err}!")
            return "#ERROR!"
        return None
    if isinstance(val, bool):
        return val
    if isinstance(val, (int, float)):
        return float(val)
    return None


_GFM_PIPE_RE = re.compile(r"(\\*)(\|)")


def _normalize_inline_text(text: str) -> str:
    """Normalizes CR/LF line breaks to single spaces for inline Markdown rendering."""
    return text.replace("\r\n", " ").replace("\r", " ").replace("\n", " ")


def _escape_markdown_cell(text: str) -> str:
    """Normalizes line breaks and escapes pipes (and preceding backslashes) for GFM cells."""
    normalized = _normalize_inline_text(text)
    if "|" not in normalized:
        return normalized
    return _GFM_PIPE_RE.sub(lambda m: "\\" * (2 * len(m.group(1)) + 1) + "|", normalized)


def _format_compact_markdown_row(cells: Sequence[str]) -> str:
    """Formats a compact unpadded GitHub-Flavored Markdown table row."""
    return "|" + "|".join(f" {cell} " if cell else " " for cell in cells) + "|"


def _format_section_header_row(section_title: str, col_count: int) -> str:
    """Formats a GFM section-header divider row, omitting bold markers when empty."""
    trimmed = _normalize_inline_text(section_title).strip()
    first_cell = f"**{_escape_markdown_cell(trimmed)}**" if trimmed else ""
    cells = [first_cell, *("" for _ in range(max(col_count - 1, 0)))]
    return _format_compact_markdown_row(cells)


def _validate_optional_str_sequence(value: object, param_name: str) -> list[str] | None:
    """Validates an optional sequence of string identifiers, rejecting bare strings and bytes."""
    if value is None:
        return None
    type_name = type(value).__name__
    if isinstance(value, (str, bytes, bytearray, memoryview)) or not isinstance(value, Sequence):
        msg = f"{param_name} must be a sequence of strings (not {type_name})"
        raise TypeError(msg)
    items: list[str] = []
    for item in cast(Sequence[object], value):
        if not isinstance(item, str):
            msg = f"{param_name} elements must be str, got {type(item).__name__}"
            raise TypeError(msg)
        items.append(item)
    return items


class MarkdownTable(str):
    """GitHub-Flavored Markdown table string with IPython and Quarto display integration."""

    def _repr_markdown_(self) -> str:
        """Returns the raw GFM string for IPython/Jupyter/Quarto rich display."""
        return str(self)


def create_check_report(raw: CheckReportDict, markdown: str) -> CheckReport:
    """Constructs an immutable `CheckReport` from pre-rendered Rust `check()` outputs."""
    raw_copy: CheckReportDict = copy.deepcopy(raw)
    report = object.__new__(CheckReport)
    object.__setattr__(report, "_raw", raw_copy)
    object.__setattr__(report, "_status", raw_copy["status"])
    object.__setattr__(report, "_error_count", raw_copy["error_count"])
    object.__setattr__(report, "_root_error_count", raw_copy["root_error_count"])
    object.__setattr__(report, "_warning_count", raw_copy["warning_count"])
    object.__setattr__(report, "_items", raw_copy["items"])
    object.__setattr__(report, "_markdown", markdown)
    return report


@final
class CheckReport:
    """Immutable, value-equality health check summary with Markdown triage rendering."""

    __slots__ = (
        "_raw",
        "_status",
        "_error_count",
        "_root_error_count",
        "_warning_count",
        "_items",
        "_markdown",
    )

    _raw: CheckReportDict
    _status: CheckStatus
    _error_count: int
    _root_error_count: int
    _warning_count: int
    _items: list[CheckItem]
    _markdown: str

    def __new__(cls, *args: Never, **kwargs: Never) -> Never:
        raise TypeError(
            "CheckReport cannot be instantiated directly; "
            "obtain one via compiled.check() or recomputed.check()"
        )

    def __setattr__(self, name: str, value: object) -> None:
        raise AttributeError("CheckReport is immutable")

    def __delattr__(self, name: str) -> None:
        raise AttributeError("CheckReport is immutable")

    def __copy__(self) -> CheckReport:
        return create_check_report(self._raw, self._markdown)

    def __deepcopy__(self, memo: dict[int, object]) -> CheckReport:
        copied = create_check_report(self._raw, self._markdown)
        memo[id(self)] = copied
        return copied

    def __reduce__(
        self,
    ) -> tuple[Callable[[CheckReportDict, str], CheckReport], tuple[CheckReportDict, str]]:
        return (create_check_report, (self.to_dict(), self._markdown))

    @property
    def status(self) -> CheckStatus:
        """Overall health status (`"clean"`, `"warnings"`, or `"errors"`)."""
        return self._status

    @property
    def error_count(self) -> int:
        """Total count of error-severity diagnostics."""
        return self._error_count

    @property
    def root_error_count(self) -> int:
        """Count of distinct root causes among error-severity runtime errors."""
        return self._root_error_count

    @property
    def warning_count(self) -> int:
        """Total count of warning-severity diagnostics."""
        return self._warning_count

    @property
    def items(self) -> list[CheckItem]:
        """Grouped bounded triage items ordered by severity and diagnostic code."""
        return copy.deepcopy(self._items)

    def to_dict(self) -> CheckReportDict:
        """Returns a defensive copy of the canonical serialized report dictionary."""
        return copy.deepcopy(self._raw)

    def to_markdown(self) -> str:
        """Renders a concise Markdown triage summary with Python drill-down snippets.

        Layout (`to_markdown("layout")`) and `unreferenced_inputs` snippets target the base
        `CompiledModel`, even when the report was produced by `RecomputedModel.check()`.
        """
        return self._markdown

    def _repr_markdown_(self) -> str:
        """IPython / Quarto rich Markdown representation hook."""
        return self.to_markdown()

    def __eq__(self, other: object) -> bool:
        if not isinstance(other, CheckReport):
            return NotImplemented
        return self._raw == other._raw and self._markdown == other._markdown

    def __repr__(self) -> str:
        return (
            f"CheckReport(status={self._status!r}, error_count={self._error_count}, "
            f"root_error_count={self._root_error_count}, warning_count={self._warning_count}, "
            f"items={self._items!r})"
        )


class _RenderColumn:
    """Internal helper representing a column prepared for 2D visual rendering."""

    def __init__(
        self,
        col_id: str | None,
        header: str,
        is_descriptor: bool,
        is_first_descriptor: bool,
    ) -> None:
        self.id = col_id
        self.header = header
        self.is_descriptor = is_descriptor
        self.is_first_descriptor = is_first_descriptor


class TableAuditor:
    """High-level inspection, cell lookup, and zero-dependency tabular export wrapper."""

    def __init__(self, raw: TableInspection) -> None:
        self._raw = raw
        self._format_defaults: FormatDefaults | None = raw.get("format_defaults")
        self._id: str = raw["table_id"]
        self._title: str = raw["title"]
        self._subtitles: list[str] = list(raw.get("subtitles", []))
        self._sheet: str = raw["sheet"]

        self._columns: list[str] = [
            cid
            for c in raw.get("columns", [])
            if not c.get("is_gutter", False) and (cid := c.get("id")) is not None
        ]
        self._measure_columns: list[str] = [
            cid
            for c in raw.get("columns", [])
            if not c.get("is_gutter", False)
            and not c.get("is_descriptor", False)
            and (cid := c.get("id")) is not None
        ]
        self._rows: list[str] = [
            rid
            for r in raw.get("rows", [])
            if not r.get("is_gutter", False)
            and not r.get("is_section_header", False)
            and (rid := r.get("id")) is not None
        ]
        self._row_set: set[str] = set(self._rows)

        self._cell_map: dict[tuple[str, str], TableCellInfo] = {
            (cell_info["row"], cell_info["col"]): cell_info
            for cell_info in raw.get("cells", {}).values()
        }

    @property
    def id(self) -> str:
        """Unique table identifier."""
        return self._id

    @property
    def title(self) -> str:
        """Table display title."""
        return self._title

    @property
    def subtitles(self) -> list[str]:
        """Table subtitle lines."""
        return list(self._subtitles)

    @property
    def sheet(self) -> str:
        """Parent worksheet identifier."""
        return self._sheet

    @property
    def columns(self) -> list[str]:
        """Ordered list of non-gutter column IDs."""
        return list(self._columns)

    @property
    def measure_columns(self) -> list[str]:
        """Ordered list of non-gutter, non-descriptor measure column IDs."""
        return list(self._measure_columns)

    @property
    def rows(self) -> list[str]:
        """Ordered list of non-gutter, non-section data row IDs."""
        return list(self._rows)

    @property
    def shape(self) -> tuple[int, int]:
        """Dimensions of the calculable data matrix as (row_count, col_count)."""
        return (len(self._rows), len(self._columns))

    def __len__(self) -> int:
        """Number of calculable data rows in the table."""
        return len(self._rows)

    def cell(self, row: str, col: str) -> TableCellInfo:
        """Looks up the raw TableCellInfo metadata for a given coordinate.

        Raises:
            KeyError: If coordinate does not exist in the table.
        """
        coord = (row, col)
        if coord in self._cell_map:
            return self._cell_map[coord]
        raise KeyError(f"Coordinate ('{row}', '{col}') not found in table '{self._id}'")

    def value(self, row: str, col: str) -> CellScalarValue:
        """Returns the unboxed scalar value for the coordinate."""
        return unbox_cell_value(self.cell(row, col).get("value"))

    def num(self, row: str, col: str) -> float:
        """Returns the evaluated numeric cell value as a float.

        Raises:
            KeyError: If coordinate does not exist in the table.
            TypeError: If the cell value is not a number (e.g. text, boolean, None, or error).
        """
        val = self.value(row, col)
        if isinstance(val, bool) or not isinstance(val, (int, float)):
            raise TypeError(
                f"Cell ('{row}', '{col}') in table '{self._id}' did not evaluate to a float "
                f"(got {val!r})"
            )
        return float(val)

    def formatted(self, row: str, col: str, *, unit: str = "") -> str:
        """Returns the pre-formatted display string with an optional unit suffix."""
        cell_info = self.cell(row, col)
        val_str = cell_info.get("formatted_value")
        if not unit and val_str is not None:
            return val_str
        return _format_cell_value(
            cell_info.get("value"),
            cell_info.get("format"),
            cell_info.get("decimals"),
            cell_info.get("currency"),
            unit,
            self._format_defaults,
        )

    def row_values(
        self,
        row: str,
        cols: Sequence[str] | None = None,
    ) -> list[CellScalarValue]:
        """Returns 1D list of unboxed scalar values across measure columns (or specified cols)."""
        validated_cols = _validate_optional_str_sequence(cols, "cols")
        if row not in self._row_set:
            raise KeyError(f"Row '{row}' not found in table '{self._id}'")
        target_cols = self._measure_columns if validated_cols is None else validated_cols
        return [self.value(row, col) for col in target_cols]

    def row_nums(
        self,
        row: str,
        cols: Sequence[str] | None = None,
    ) -> list[float]:
        """Returns 1D list of numeric float values across measure columns (or specified cols)."""
        validated_cols = _validate_optional_str_sequence(cols, "cols")
        if row not in self._row_set:
            raise KeyError(f"Row '{row}' not found in table '{self._id}'")
        target_cols = self._measure_columns if validated_cols is None else validated_cols
        return [self.num(row, col) for col in target_cols]

    def formula(self, row: str, col: str) -> str | None:
        """Returns the lowered Excel formula string, or None if driver/input."""
        return self.cell(row, col).get("excel_formula")

    def expr(self, row: str, col: str) -> str | None:
        """Returns the high-level f8 expression string, or None if driver/input."""
        return self.cell(row, col).get("formula_expr")

    def address(self, row: str, col: str) -> str:
        """Returns the physical Excel sheet address (e.g. 'C18')."""
        return self.cell(row, col).get("physical_a1", "")

    def __getitem__(self, key: tuple[str, str]) -> CellScalarValue:
        """Coordinate indexing via table[row, col] returning unboxed scalar value."""
        key_obj: object = key
        if type(key_obj) is not tuple or len(key) != 2:
            raise TypeError(
                "TableAuditor coordinate indexing requires a (row, col) tuple, "
                "e.g. table['revenue', '2024E']"
            )
        row_obj: object = key[0]
        col_obj: object = key[1]
        if type(row_obj) is not str or type(col_obj) is not str:
            raise TypeError(
                "TableAuditor coordinate indexing requires a (row, col) tuple, "
                "e.g. table['revenue', '2024E']"
            )
        return self.value(key[0], key[1])

    @overload
    def to_dict(
        self, orient: Literal["records"] = "records"
    ) -> list[dict[str, CellScalarValue]]: ...
    @overload
    def to_dict(self, orient: Literal["dict"]) -> dict[str, list[CellScalarValue]]: ...
    @overload
    def to_dict(self, orient: Literal["index"]) -> dict[str, dict[str, CellScalarValue]]: ...
    @overload
    def to_dict(self, orient: Literal["split"]) -> SplitDict: ...
    def to_dict(
        self,
        orient: TableOrient = "records",
    ) -> (
        list[dict[str, CellScalarValue]]
        | dict[str, list[CellScalarValue]]
        | dict[str, dict[str, CellScalarValue]]
        | SplitDict
    ):
        """Exports evaluated tabular data to standard dictionary layouts.

        Guarantees uniform rectangular output across all orientations, mapping empty
        cells to None.
        """
        if orient == "records":
            records: list[dict[str, CellScalarValue]] = []
            for r in self._rows:
                row_dict: dict[str, CellScalarValue] = {}
                for c in self._columns:
                    cell_info = self._cell_map.get((r, c))
                    row_dict[c] = (
                        unbox_cell_value(cell_info.get("value")) if cell_info is not None else None
                    )
                records.append(row_dict)
            return records

        if orient == "dict":
            col_dict: dict[str, list[CellScalarValue]] = {c: [] for c in self._columns}
            for r in self._rows:
                for c in self._columns:
                    cell_info = self._cell_map.get((r, c))
                    val = (
                        unbox_cell_value(cell_info.get("value")) if cell_info is not None else None
                    )
                    col_dict[c].append(val)
            return col_dict

        if orient == "index":
            index_dict: dict[str, dict[str, CellScalarValue]] = {}
            for r in self._rows:
                row_dict: dict[str, CellScalarValue] = {}
                for c in self._columns:
                    cell_info = self._cell_map.get((r, c))
                    row_dict[c] = (
                        unbox_cell_value(cell_info.get("value")) if cell_info is not None else None
                    )
                index_dict[r] = row_dict
            return index_dict

        if orient == "split":
            data: list[list[CellScalarValue]] = []
            for r in self._rows:
                row_data: list[CellScalarValue] = []
                for c in self._columns:
                    cell_info = self._cell_map.get((r, c))
                    row_data.append(
                        unbox_cell_value(cell_info.get("value")) if cell_info is not None else None
                    )
                data.append(row_data)
            return SplitDict(
                columns=list(self._columns),
                index=list(self._rows),
                data=data,
            )

        raise ValueError(
            f"Invalid orient '{orient}'. Expected one of 'records', 'dict', 'index', 'split'."
        )

    def to_markdown(
        self,
        view: TableViewMode = "values",
        *,
        rows: Sequence[str] | None = None,
        cols: Sequence[str] | None = None,
        include_section_headers: bool | None = None,
        show_ids: bool = False,
        compact: bool = False,
    ) -> MarkdownTable:
        """Renders a GitHub-Flavored Markdown table representation.

        Args:
            view: One of 'values' (pre-formatted accounting typography), 'formulas'
                (lowered Excel formulas), 'expr' (f8 DSL expressions), or 'addresses'
                (physical sheet A1 coordinates).
            rows: Optional subset of row IDs to include. When specified, section headers
                are omitted by default unless include_section_headers=True.
            cols: Optional subset of column IDs to include. Descriptor columns are
                automatically retained.
            include_section_headers: Whether to render section header divider rows.
                Defaults to True when rows is None, and False when rows is specified.
            show_ids: When True, appends [col_id] and [row_id] suffixes when display labels
                differ from coordinate IDs. Defaults to False.
            compact: When True, emits unpadded `| a | b |` rows and `| :--- | ---: |`
                alignment dividers without column-width padding. Defaults to False.
        """
        valid_views = ("values", "formulas", "expr", "addresses")
        if view not in valid_views:
            raise ValueError(
                f"Invalid view mode '{view}'. "
                "Expected one of 'values', 'formulas', 'expr', 'addresses'."
            )

        validated_rows = _validate_optional_str_sequence(rows, "rows")
        validated_cols = _validate_optional_str_sequence(cols, "cols")

        non_gutter_cols: list[ColumnInspection] = [
            c for c in self._raw.get("columns", []) if not c.get("is_gutter", False)
        ]
        if not non_gutter_cols:
            return MarkdownTable("")

        col_spec_by_id: dict[str, ColumnInspection] = {
            cid: c for c in non_gutter_cols if (cid := c.get("id")) is not None
        }

        if validated_cols is None:
            selected_cols = non_gutter_cols
        else:
            for cid in validated_cols:
                if cid not in col_spec_by_id:
                    raise KeyError(f"Column '{cid}' not found in table '{self._id}'")
            requested_col_set = set(validated_cols)
            selected_cols = [
                c
                for c in non_gutter_cols
                if c.get("is_descriptor", False) and c.get("id") not in requested_col_set
            ] + [col_spec_by_id[cid] for cid in validated_cols]

        if not selected_cols:
            return MarkdownTable("")

        raw_rows: list[RowInspection] = [
            r for r in self._raw.get("rows", []) if not r.get("is_gutter", False)
        ]
        row_spec_by_id: dict[str, RowInspection] = {
            rid: r
            for r in raw_rows
            if not r.get("is_section_header", False) and (rid := r.get("id")) is not None
        }

        selected_rows: list[RowInspection]
        if validated_rows is None:
            show_sections = True if include_section_headers is None else include_section_headers
            selected_rows = [
                r for r in raw_rows if show_sections or not r.get("is_section_header", False)
            ]
        else:
            for rid in validated_rows:
                if rid not in row_spec_by_id:
                    raise KeyError(f"Row '{rid}' not found in table '{self._id}'")
            show_sections = False if include_section_headers is None else include_section_headers
            if not show_sections:
                selected_rows = [row_spec_by_id[rid] for rid in validated_rows]
            else:
                row_owner_section: dict[str, tuple[int, RowInspection]] = {}
                active_section: tuple[int, RowInspection] | None = None
                for raw_idx, r in enumerate(raw_rows):
                    if r.get("is_section_header", False):
                        active_section = (raw_idx, r)
                    elif (rid := r.get("id")) is not None and active_section is not None:
                        row_owner_section[rid] = active_section

                selected_rows = []
                current_section_idx: int | None = None
                for rid in validated_rows:
                    owner = row_owner_section.get(rid)
                    owner_idx = owner[0] if owner is not None else None
                    if owner is not None and owner_idx != current_section_idx:
                        selected_rows.append(owner[1])
                    current_section_idx = owner_idx
                    selected_rows.append(row_spec_by_id[rid])

        render_cols: list[_RenderColumn] = []
        seen_descriptor = False
        for c in selected_cols:
            col_id = c.get("id")
            is_descriptor = c.get("is_descriptor", False)
            if is_descriptor:
                is_first_descriptor = not seen_descriptor
                seen_descriptor = True
            else:
                is_first_descriptor = False
            stacked_header = " ".join(_normalize_inline_text(h) for h in c.get("headers", []) if h)
            raw_group = c.get("group")
            group = _normalize_inline_text(raw_group) if raw_group else ""
            norm_col_id = _normalize_inline_text(col_id) if col_id is not None else ""
            if group and stacked_header:
                display_header = f"{group}: {stacked_header}"
            elif group:
                display_header = group
            elif stacked_header:
                display_header = stacked_header
            else:
                display_header = norm_col_id

            if show_ids and norm_col_id and display_header.lower() != norm_col_id.lower():
                header_label = f"{display_header} [{norm_col_id}]"
            else:
                header_label = display_header

            render_cols.append(
                _RenderColumn(
                    col_id,
                    _escape_markdown_cell(header_label),
                    is_descriptor,
                    is_first_descriptor,
                )
            )

        row_indent_map: dict[str, int] = {
            rid: r.get("indent", 0) for rid, r in row_spec_by_id.items()
        }
        row_bold_map: dict[str, bool] = {
            rid: r.get("style") in ("bold", "subtotal", "total")
            for rid, r in row_spec_by_id.items()
        }

        def get_cell_text(row_id: str, col: _RenderColumn) -> str:
            if col.id is None:
                return ""
            coord = (row_id, col.id)
            cell_info = self._cell_map.get(coord)
            is_bold = row_bold_map.get(row_id, False)

            val_str = (cell_info.get("formatted_value") or "") if cell_info is not None else ""
            if not val_str and cell_info is not None:
                raw_val = unbox_cell_value(cell_info.get("value"))
                val_str = str(raw_val) if raw_val is not None else ""

            if col.is_descriptor:
                norm_row_id = _normalize_inline_text(row_id)
                trimmed_val = _normalize_inline_text(val_str).strip()
                if col.is_first_descriptor:
                    indent = row_indent_map.get(row_id, 0)
                    if not trimmed_val:
                        label = norm_row_id
                    elif show_ids and trimmed_val.lower() != norm_row_id.lower():
                        label = f"{trimmed_val} [{norm_row_id}]"
                    else:
                        label = trimmed_val
                else:
                    indent = 0
                    label = trimmed_val
                escaped_label = _escape_markdown_cell(label)
                if not escaped_label:
                    return ""
                pad = "  " * indent
                if is_bold:
                    return f"{pad}**{escaped_label}**"
                return f"{pad}{escaped_label}"

            if view == "values":
                raw_text = val_str if val_str else "—"
            elif view == "formulas":
                if cell_info is not None and cell_info.get("is_formula"):
                    raw_text = cell_info.get("excel_formula") or ""
                else:
                    raw_text = val_str
            elif view == "expr":
                if cell_info is not None and cell_info.get("is_formula"):
                    raw_text = cell_info.get("formula_expr") or ""
                else:
                    raw_text = val_str
            else:
                raw_text = cell_info.get("physical_a1", "") if cell_info is not None else ""

            escaped_text = _escape_markdown_cell(raw_text)
            if is_bold and escaped_text:
                return f"**{escaped_text}**"
            return escaped_text

        out_lines: list[str] = []

        if compact:
            out_lines.append(_format_compact_markdown_row([col.header for col in render_cols]))
            out_lines.append(
                _format_compact_markdown_row(
                    [":---" if col.is_descriptor else "---:" for col in render_cols]
                )
            )
            for r in selected_rows:
                if r.get("is_section_header"):
                    out_lines.append(
                        _format_section_header_row(r.get("section_title") or "", len(render_cols))
                    )
                    continue
                row_id = r.get("id")
                if not row_id:
                    continue
                out_lines.append(
                    _format_compact_markdown_row(
                        [get_cell_text(row_id, col) for col in render_cols]
                    )
                )
            return MarkdownTable("\n".join(out_lines) + "\n")

        col_widths: list[int] = [max(len(col.header), 4) for col in render_cols]

        for r in selected_rows:
            if r.get("is_section_header"):
                continue
            row_id = r.get("id")
            if not row_id:
                continue
            for col_idx, col in enumerate(render_cols):
                text = get_cell_text(row_id, col)
                if len(text) > col_widths[col_idx]:
                    col_widths[col_idx] = len(text)

        # Single flattened GFM header row
        header_cells: list[str] = []
        for col_idx, col in enumerate(render_cols):
            h = col.header
            w = col_widths[col_idx]
            header_cells.append(f" {h:<{w}} " if col.is_descriptor else f" {h:>{w}} ")
        out_lines.append(f"|{'|'.join(header_cells)}|")

        # Alignment row
        align_cells: list[str] = []
        for col_idx, col in enumerate(render_cols):
            w = col_widths[col_idx]
            align_cells.append(
                f" :{'-' * (w - 1)} " if col.is_descriptor else f" {'-' * (w - 1)}: "
            )
        out_lines.append(f"|{'|'.join(align_cells)}|")

        # Data & section header rows
        for r in selected_rows:
            if r.get("is_section_header"):
                out_lines.append(
                    _format_section_header_row(r.get("section_title") or "", len(render_cols))
                )
                continue
            row_id = r.get("id")
            if not row_id:
                continue
            row_cells: list[str] = []
            for col_idx, col in enumerate(render_cols):
                text = get_cell_text(row_id, col)
                w = col_widths[col_idx]
                row_cells.append(f" {text:<{w}} " if col.is_descriptor else f" {text:>{w}} ")
            out_lines.append(f"|{'|'.join(row_cells)}|")

        return MarkdownTable("\n".join(out_lines) + "\n")

    def _repr_markdown_(self) -> str:
        """IPython / Quarto rich Markdown representation hook."""
        return str(self.to_markdown())
