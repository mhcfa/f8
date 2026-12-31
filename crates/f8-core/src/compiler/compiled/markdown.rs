//! Pure in-memory whole-workbook GitHub-Flavored Markdown renderer.

use indexmap::{IndexMap, IndexSet};

use crate::compiler::compiled::CompiledModel;
use crate::compiler::compiled::diagnostics::{
    Diagnostic, DiagnosticCode, DiagnosticFilter, DiagnosticSeverity, collect_base_diagnostics,
    filter_diagnostics,
};
use crate::compiler::compiled::error::InspectionError;
use crate::compiler::compiled::layout_metrics::{
    PlacedTable, PrintFitMetrics, SheetGeometry, WIDTH_EPS, build_sheet_geometry, col_width_at,
    collect_wrap_counts, compute_sheet_print_metrics, format_code_span, normalize_inline_text,
    range_width, subtitle_required_width,
};
use crate::compiler::compiled::model::{ModelMarkdownDetail, ModelMarkdownOptions};
use crate::compiler::ir::id::CellId;
use crate::compiler::layout::{
    PrintArea, SheetLayout, SheetPrintLayout, TablePlacement, col_to_excel_col, coordinate_to_a1,
    grid_base_width, grid_table_descriptor_req_widths, round2,
};
use crate::model::format::SemanticStyle;
use crate::model::id::TableId;
use crate::model::manifest::{DEFAULT_VERTICAL_TABLE_GAP, FreezePanes, SheetLayoutSpec, SheetSpec};
use crate::model::table::{AxisRole, ColumnSpec, DataColumnSpec, RowSpec, TableSpec};
use crate::value::CellValue;

fn format_width(v: f64) -> String {
    let rounded = round2(v);
    let formatted = format!("{rounded:.2}");
    if formatted.contains('.') {
        formatted
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    } else {
        formatted
    }
}

fn format_a1(col: u32, row: u32) -> String {
    coordinate_to_a1(col, row)
        .unwrap_or_else(|_| format!("{}{}", col_to_excel_col(col), row.saturating_add(1)))
}

fn format_row_range(start_row: u32, end_row: u32) -> String {
    let r1 = start_row.saturating_add(1);
    let r2 = end_row.saturating_add(1);
    if start_row == end_row {
        format!("R{r1}")
    } else {
        format!("R{r1}:R{r2}")
    }
}

fn format_col_range(start_col: u32, end_col: u32) -> String {
    let c1 = col_to_excel_col(start_col);
    if start_col == end_col {
        c1
    } else {
        format!("{c1}..{}", col_to_excel_col(end_col))
    }
}

fn format_freeze_panes(fp: FreezePanes) -> String {
    let a1 = format_a1(fp.col, fp.row);
    let split_desc = match (fp.row > 0, fp.col > 0) {
        (true, true) => format!(
            "{}, {}",
            format_row_range(0, fp.row - 1),
            format_col_range(0, fp.col - 1)
        ),
        (true, false) => format_row_range(0, fp.row - 1),
        (false, true) => format_col_range(0, fp.col - 1),
        (false, false) => "no split".to_string(),
    };
    format!(" | Freeze: {a1} ({split_desc})")
}

#[derive(Debug, Clone, Copy)]
enum ColRun {
    DescSingle {
        start_col: u32,
        end_col: u32,
    },
    DescSpanned {
        start_col: u32,
        end_col: u32,
        req_w: f64,
    },
    Measure {
        start_col: u32,
        end_col: u32,
    },
    Gutter {
        start_col: u32,
        end_col: u32,
    },
}

fn format_table_structure(
    table: &TableSpec,
    placement: &TablePlacement,
    table_w: f64,
    char_width_multiplier: f64,
) -> String {
    let mut tokens: Vec<String> = Vec::with_capacity(5);

    if placement.title_row.is_none() {
        tokens.push("untitled".to_string());
    } else if let Some(title_end_col) = placement.title_end_col
        && title_end_col > placement.end_col
    {
        let extra = title_end_col - placement.end_col;
        tokens.push(format!(
            "title->{} (+{extra} empty)",
            col_to_excel_col(title_end_col)
        ));
    }

    if !table.subtitles.is_empty() {
        let count = table.subtitles.len();
        let (max_chars, sub_w) = subtitle_required_width(&table.subtitles, char_width_multiplier);
        if sub_w > table_w + WIDTH_EPS {
            tokens.push(format!("sub:{count}({max_chars}ch>w)"));
        } else {
            tokens.push(format!("sub:{count}"));
        }
    }

    let has_group = table.columns.iter().any(|c| c.group().is_some());
    match placement.header_row_range {
        Some((h_start, h_end)) => {
            let range = format_row_range(h_start, h_end);
            if has_group {
                tokens.push(format!("hdr:{range}(grouped)"));
            } else {
                tokens.push(format!("hdr:{range}"));
            }
        }
        None => {
            tokens.push("hdr:none".to_string());
        }
    }

    let (b_start, b_end) = placement.body_row_range;
    tokens.push(format!("body:{}", format_row_range(b_start, b_end)));

    if table.collapsible && placement.end_row > placement.start_row {
        tokens.push("collapsible".to_string());
    }

    tokens.join(" ")
}

fn escape_markdown_cell(text: &str) -> String {
    let normalized = normalize_inline_text(text);
    if !normalized.contains('|') {
        return normalized;
    }
    let mut out = String::with_capacity(normalized.len() + 4);
    let mut backslash_run = 0usize;
    for ch in normalized.chars() {
        match ch {
            '\\' => {
                backslash_run += 1;
            }
            '|' => {
                for _ in 0..(backslash_run * 2 + 1) {
                    out.push('\\');
                }
                out.push('|');
                backslash_run = 0;
            }
            other => {
                for _ in 0..backslash_run {
                    out.push('\\');
                }
                backslash_run = 0;
                out.push(other);
            }
        }
    }
    for _ in 0..backslash_run {
        out.push('\\');
    }
    out
}

fn format_compact_gfm_row(cells: &[String]) -> String {
    let mut line = String::from("|");
    for cell in cells {
        if cell.is_empty() {
            line.push_str(" |");
        } else {
            line.push(' ');
            line.push_str(cell);
            line.push_str(" |");
        }
    }
    line
}

fn flattened_column_header(col: &DataColumnSpec) -> String {
    let stacked = col
        .headers
        .iter()
        .filter(|h| !h.is_empty())
        .map(|h| normalize_inline_text(h))
        .collect::<Vec<_>>()
        .join(" ");
    let group = col.group.as_deref().map(normalize_inline_text);
    match (
        group.as_deref().filter(|g| !g.is_empty()),
        !stacked.is_empty(),
    ) {
        (Some(g), true) => format!("{g}: {stacked}"),
        (Some(g), false) => g.to_string(),
        (None, true) => stacked,
        (None, false) => normalize_inline_text(col.id.as_str()),
    }
}

const fn is_bold_row_style(style: Option<SemanticStyle>) -> bool {
    match style {
        Some(s) => s.uses_bold_font(),
        None => false,
    }
}

const fn is_summary_style(style: Option<SemanticStyle>) -> bool {
    match style {
        Some(SemanticStyle::Subtotal | SemanticStyle::Total) => true,
        Some(SemanticStyle::Data | SemanticStyle::Bold) | None => false,
    }
}

const fn semantic_style_tag(style: Option<SemanticStyle>) -> Option<&'static str> {
    match style {
        Some(SemanticStyle::Subtotal) => Some("subtotal"),
        Some(SemanticStyle::Total) => Some("total"),
        Some(SemanticStyle::Data | SemanticStyle::Bold) | None => None,
    }
}

fn render_runtime_error_line(model: &CompiledModel, diag: &Diagnostic) -> String {
    let coord_span = format_code_span(
        &diag
            .coordinate
            .as_ref()
            .map(ToString::to_string)
            .unwrap_or_default(),
    );
    let addr_span = format_code_span(diag.physical_address.as_deref().unwrap_or_default());
    let code_span = format_code_span(
        diag.excel_error
            .map_or("#ERROR!", crate::value::ExcelError::as_str),
    );
    let excel_formula = diag
        .coordinate
        .as_ref()
        .and_then(|c| model.lowered_map.get(c));
    match excel_formula {
        Some(formula) => {
            let formula_span = format_code_span(formula);
            format!("- {coord_span} ({addr_span}): {code_span} ({formula_span})")
        }
        None => format!("- {coord_span} ({addr_span}): {code_span}"),
    }
}

fn render_diagnostic_line(diag: &Diagnostic) -> String {
    let severity = diag.severity.as_str();
    let code_span = format_code_span(diag.code.as_str());
    let msg = normalize_inline_text(&diag.message);
    if let Some(coord) = &diag.coordinate {
        let coord_span = format_code_span(&coord.to_string());
        let addr_raw = diag.physical_address.as_deref().unwrap_or_default();
        if addr_raw.is_empty() {
            format!("- [{severity}] {code_span} {coord_span}: {msg}")
        } else {
            let addr_span = format_code_span(addr_raw);
            format!("- [{severity}] {code_span} {coord_span} ({addr_span}): {msg}")
        }
    } else if let Some(table) = &diag.table {
        let table_span = format_code_span(table.as_str());
        match &diag.sheet {
            Some(sheet) => {
                let sheet_span = format_code_span(sheet.as_str());
                format!("- [{severity}] {code_span} {table_span} (sheet {sheet_span}): {msg}")
            }
            None => format!("- [{severity}] {code_span} {table_span}: {msg}"),
        }
    } else if let Some(sheet) = &diag.sheet {
        let sheet_span = format_code_span(sheet.as_str());
        format!("- [{severity}] {code_span} sheet {sheet_span}: {msg}")
    } else {
        format!("- [{severity}] {code_span}: {msg}")
    }
}

fn render_table_heading(table: &TableSpec) -> String {
    let norm_title = normalize_inline_text(&table.title);
    let trimmed_title = norm_title.trim();
    let table_id = table.id.as_str();
    let id_span = format_code_span(table_id);
    if !trimmed_title.is_empty() && trimmed_title.to_lowercase() != table_id.to_lowercase() {
        format!("### {id_span} — {trimmed_title}")
    } else {
        format!("### {id_span}")
    }
}

enum RenderCol<'a> {
    SyntheticRow,
    Data {
        spec: &'a DataColumnSpec,
        is_first_descriptor: bool,
    },
}

impl CompiledModel {
    /// Renders a compact, deterministic GitHub-Flavored Markdown summary of the compiled workbook.
    ///
    /// # Errors
    /// Returns [`InspectionError::SheetNotFound`] if any sheet in `options.sheets` does not exist,
    /// or [`InspectionError::TableNotFound`] if any table in `options.tables` does not exist.
    pub fn to_markdown(&self, options: &ModelMarkdownOptions) -> Result<String, InspectionError> {
        let mut sheet_filter: IndexSet<&str> = IndexSet::new();
        if let Some(req_sheets) = &options.sheets {
            let known_sheets: IndexSet<&str> = self
                .manifest
                .sheets
                .iter()
                .map(|s| s.name.as_str())
                .collect();
            for sheet in req_sheets {
                if !known_sheets.contains(sheet.as_str()) {
                    return Err(InspectionError::SheetNotFound(sheet.clone()));
                }
                sheet_filter.insert(sheet.as_str());
            }
        }

        let mut table_filter: IndexSet<&TableId> = IndexSet::new();
        if let Some(req_tables) = &options.tables {
            for table in req_tables {
                if !self.tables.contains_key(table) {
                    return Err(InspectionError::TableNotFound(table.clone()));
                }
                table_filter.insert(table);
            }
        }

        let unfiltered = options.sheets.is_none() && options.tables.is_none();
        let mut selected_sheets: Vec<(&SheetSpec, Vec<&TableSpec>)> = Vec::new();
        let mut selected_table_ids: IndexSet<&TableId> = IndexSet::new();

        for sheet_spec in &self.manifest.sheets {
            let include_entire_sheet =
                unfiltered || sheet_filter.contains(sheet_spec.name.as_str());
            let selected_tables: Vec<&TableSpec> = sheet_spec
                .table_ids()
                .filter(|tid| include_entire_sheet || table_filter.contains(*tid))
                .filter_map(|tid| self.tables.get(tid))
                .collect();

            if include_entire_sheet || !selected_tables.is_empty() {
                for table_spec in &selected_tables {
                    selected_table_ids.insert(&table_spec.id);
                }
                selected_sheets.push((sheet_spec, selected_tables));
            }
        }

        let base_diagnostics = collect_base_diagnostics(self);
        let summary = self.summary_with_diagnostics(&base_diagnostics);

        let wrap_counts = match options.detail {
            ModelMarkdownDetail::Layout => collect_wrap_counts(self),
            ModelMarkdownDetail::Values | ModelMarkdownDetail::Index => IndexMap::new(),
        };

        let mut lines: Vec<String> = Vec::new();

        // Line 1: Model title
        let normalized_name = normalize_inline_text(&self.manifest.model_name);
        let trimmed_name = normalized_name.trim();
        let heading_name = if trimmed_name.is_empty() {
            "Model"
        } else {
            trimmed_name
        };
        lines.push(format!("# {heading_name}"));

        // Line 2: Full-model summary counts
        lines.push(format!(
            "Sheets: {} | Tables: {} | Cells: {} ({} inputs, {} formulas, {} descriptors, {} empty) | Errors: {} | Warnings: {}",
            summary.total_sheets,
            summary.total_tables,
            summary.total_cells,
            summary.total_measure_inputs,
            summary.total_formula_cells,
            summary.total_descriptor_cells,
            summary.total_empty_cells,
            summary.error_count,
            summary.warning_count
        ));

        // Optional scoped diagnostics / runtime errors section (filtered from the single pass)
        match options.detail {
            ModelMarkdownDetail::Layout => {
                let scoped_diags: Vec<_> = filter_diagnostics(
                    self,
                    base_diagnostics,
                    &DiagnosticFilter {
                        sheets: options.sheets.clone(),
                        tables: options.tables.clone(),
                        ..Default::default()
                    },
                )?
                .into_iter()
                .filter(|d| d.code.is_layout() || d.severity == DiagnosticSeverity::Error)
                .collect();
                if !scoped_diags.is_empty() {
                    lines.push(String::new());
                    lines.push("## Diagnostics".to_string());
                    lines.push(String::new());
                    for diag in &scoped_diags {
                        lines.push(render_diagnostic_line(diag));
                    }
                }
            }
            ModelMarkdownDetail::Values | ModelMarkdownDetail::Index => {
                let scoped_runtime_errors = filter_diagnostics(
                    self,
                    base_diagnostics,
                    &DiagnosticFilter {
                        codes: Some(vec![DiagnosticCode::RuntimeError]),
                        severity: Some(DiagnosticSeverity::Error),
                        sheets: options.sheets.clone(),
                        tables: options.tables.clone(),
                        roots_only: false,
                        input_tables: None,
                    },
                )?;
                if !scoped_runtime_errors.is_empty() {
                    lines.push(String::new());
                    lines.push("## Runtime Errors".to_string());
                    lines.push(String::new());
                    for diag in &scoped_runtime_errors {
                        lines.push(render_runtime_error_line(self, diag));
                    }
                }
            }
        }

        // Selected sheets and tables
        for (sheet_spec, sheet_tables) in selected_sheets {
            lines.push(String::new());
            lines.push(format!(
                "## Sheet: {}",
                normalize_inline_text(&sheet_spec.name)
            ));

            match options.detail {
                ModelMarkdownDetail::Values => {
                    self.push_sheet_tables(&sheet_tables, &mut lines, |table_spec, out| {
                        self.push_values_table(table_spec, options.show_ids, out);
                    });
                }
                ModelMarkdownDetail::Index => {
                    self.push_sheet_tables(&sheet_tables, &mut lines, |table_spec, out| {
                        self.push_index_table(table_spec, out);
                    });
                }
                ModelMarkdownDetail::Layout => {
                    self.push_layout_sheet(
                        sheet_spec,
                        &selected_table_ids,
                        &wrap_counts,
                        &mut lines,
                    );
                }
            }
        }

        let mut output = lines.join("\n");
        output.push('\n');
        Ok(output)
    }

    fn formatted_cell_text(&self, cell_id: &CellId) -> String {
        let value = self
            .evaluated
            .get_cell(cell_id)
            .unwrap_or(&CellValue::Empty);
        match self.grid.get(cell_id) {
            Some(node) => self.format_value(value, node.format, node.decimals, node.currency),
            None => value.to_string(),
        }
    }

    fn push_values_table(&self, table: &TableSpec, show_ids: bool, lines: &mut Vec<String>) {
        let data_cols: Vec<&DataColumnSpec> = table
            .columns
            .iter()
            .filter_map(|col| match col {
                ColumnSpec::Data(d) => Some(d),
                ColumnSpec::Gutter => None,
            })
            .collect();

        if data_cols.is_empty() {
            return;
        }

        let has_descriptor = data_cols.iter().any(|col| match col.role {
            AxisRole::Descriptor => true,
            AxisRole::Measure => false,
        });

        let mut render_cols: Vec<RenderCol<'_>> = Vec::with_capacity(data_cols.len() + 1);
        if !has_descriptor && show_ids {
            render_cols.push(RenderCol::SyntheticRow);
        }

        let mut seen_descriptor = false;
        for spec in data_cols {
            let is_first_descriptor = match spec.role {
                AxisRole::Descriptor => {
                    let first = !seen_descriptor;
                    seen_descriptor = true;
                    first
                }
                AxisRole::Measure => false,
            };
            render_cols.push(RenderCol::Data {
                spec,
                is_first_descriptor,
            });
        }

        lines.push(String::new());

        // Compact GFM header row
        let header_cells: Vec<String> = render_cols
            .iter()
            .map(|col| match col {
                RenderCol::SyntheticRow => "Row".to_string(),
                RenderCol::Data { spec, .. } => {
                    let display_header = flattened_column_header(spec);
                    let norm_id = normalize_inline_text(spec.id.as_str());
                    let label =
                        if show_ids && display_header.to_lowercase() != norm_id.to_lowercase() {
                            format!("{display_header} [{norm_id}]")
                        } else {
                            display_header
                        };
                    escape_markdown_cell(&label)
                }
            })
            .collect();
        lines.push(format_compact_gfm_row(&header_cells));

        // Compact GFM alignment row
        let align_cells: Vec<String> = render_cols
            .iter()
            .map(|col| match col {
                RenderCol::SyntheticRow => ":---".to_string(),
                RenderCol::Data { spec, .. } => match spec.role {
                    AxisRole::Descriptor => ":---".to_string(),
                    AxisRole::Measure => "---:".to_string(),
                },
            })
            .collect();
        lines.push(format_compact_gfm_row(&align_cells));

        // Data & section header rows
        for row in &table.rows {
            match row {
                RowSpec::Gutter => continue,
                RowSpec::SectionHeader(section) => {
                    let norm_title = normalize_inline_text(&section.title);
                    let trimmed = norm_title.trim();
                    let first_cell = if trimmed.is_empty() {
                        String::new()
                    } else {
                        format!("**{}**", escape_markdown_cell(trimmed))
                    };
                    let mut cells = Vec::with_capacity(render_cols.len());
                    cells.push(first_cell);
                    cells.resize(render_cols.len(), String::new());
                    lines.push(format_compact_gfm_row(&cells));
                }
                RowSpec::Data(row_spec) => {
                    let is_bold_row = is_bold_row_style(row_spec.style);
                    let indent = self.row_max_indent(table, &row_spec.id);
                    let indent_pad = "  ".repeat(usize::from(indent));
                    let norm_row_id = normalize_inline_text(row_spec.id.as_str());

                    let row_cells: Vec<String> = render_cols
                        .iter()
                        .map(|col| match col {
                            RenderCol::SyntheticRow => {
                                let escaped = escape_markdown_cell(&norm_row_id);
                                if is_bold_row && !escaped.is_empty() {
                                    format!("**{escaped}**")
                                } else {
                                    escaped
                                }
                            }
                            RenderCol::Data {
                                spec,
                                is_first_descriptor,
                            } => {
                                let cell_id = CellId::new(
                                    table.id.clone(),
                                    row_spec.id.clone(),
                                    spec.id.clone(),
                                );
                                let val_str = self.formatted_cell_text(&cell_id);

                                match spec.role {
                                    AxisRole::Descriptor => {
                                        let norm_val = normalize_inline_text(&val_str);
                                        let trimmed_val = norm_val.trim();
                                        let label = if *is_first_descriptor {
                                            if trimmed_val.is_empty() {
                                                norm_row_id.clone()
                                            } else if show_ids
                                                && trimmed_val.to_lowercase()
                                                    != norm_row_id.to_lowercase()
                                            {
                                                format!("{trimmed_val} [{norm_row_id}]")
                                            } else {
                                                trimmed_val.to_string()
                                            }
                                        } else {
                                            trimmed_val.to_string()
                                        };
                                        let escaped = escape_markdown_cell(&label);
                                        let pad = if *is_first_descriptor {
                                            indent_pad.as_str()
                                        } else {
                                            ""
                                        };
                                        if escaped.is_empty() {
                                            String::new()
                                        } else if is_bold_row {
                                            format!("{pad}**{escaped}**")
                                        } else {
                                            format!("{pad}{escaped}")
                                        }
                                    }
                                    AxisRole::Measure => {
                                        let raw_text = if val_str.is_empty() {
                                            "—"
                                        } else {
                                            val_str.as_str()
                                        };
                                        let escaped = escape_markdown_cell(raw_text);
                                        if is_bold_row && !escaped.is_empty() {
                                            format!("**{escaped}**")
                                        } else {
                                            escaped
                                        }
                                    }
                                }
                            }
                        })
                        .collect();

                    lines.push(format_compact_gfm_row(&row_cells));
                }
            }
        }
    }

    fn push_index_table(&self, table: &TableSpec, lines: &mut Vec<String>) {
        let data_cols: Vec<&DataColumnSpec> = table
            .columns
            .iter()
            .filter_map(|col| match col {
                ColumnSpec::Data(d) => Some(d),
                ColumnSpec::Gutter => None,
            })
            .collect();

        let descriptor_cols: Vec<&DataColumnSpec> = data_cols
            .iter()
            .copied()
            .filter(|col| match col.role {
                AxisRole::Descriptor => true,
                AxisRole::Measure => false,
            })
            .collect();

        lines.push(String::new());

        let col_entries: Vec<String> = data_cols
            .iter()
            .map(|col| {
                let norm_id = normalize_inline_text(col.id.as_str());
                let id_span = format_code_span(col.id.as_str());
                let header = flattened_column_header(col);
                let distinct_header = (!header.is_empty()
                    && header.to_lowercase() != norm_id.to_lowercase())
                .then_some(header);
                let is_descriptor = match col.role {
                    AxisRole::Descriptor => true,
                    AxisRole::Measure => false,
                };
                match (distinct_header, is_descriptor) {
                    (Some(h), true) => format!("{id_span} ({h}, descriptor)"),
                    (Some(h), false) => format!("{id_span} ({h})"),
                    (None, true) => format!("{id_span} (descriptor)"),
                    (None, false) => id_span,
                }
            })
            .collect();
        lines.push(format!("Columns: {}", col_entries.join(", ")));

        lines.push("Rows:".to_string());
        let mut in_section = false;
        for row in &table.rows {
            match row {
                RowSpec::Gutter => continue,
                RowSpec::SectionHeader(section) => {
                    let norm_title = normalize_inline_text(&section.title);
                    let trimmed = norm_title.trim();
                    if trimmed.is_empty() {
                        in_section = false;
                    } else {
                        in_section = true;
                        lines.push(format!("- **{trimmed}**"));
                    }
                }
                RowSpec::Data(row_spec) => {
                    let prefix = if in_section { "  - " } else { "- " };
                    let norm_row_id = normalize_inline_text(row_spec.id.as_str());
                    let row_id_span = format_code_span(row_spec.id.as_str());
                    let is_summary = is_summary_style(row_spec.style);
                    let id_token = if is_summary {
                        format!("**{row_id_span}**")
                    } else {
                        row_id_span
                    };

                    let desc_labels: Vec<String> = descriptor_cols
                        .iter()
                        .filter_map(|col| {
                            let cell_id =
                                CellId::new(table.id.clone(), row_spec.id.clone(), col.id.clone());
                            let val = normalize_inline_text(&self.formatted_cell_text(&cell_id));
                            let trimmed = val.trim();
                            (!trimmed.is_empty()).then(|| trimmed.to_string())
                        })
                        .collect();
                    let joined_desc = desc_labels.join(" | ");
                    let desc_suffix = if !joined_desc.is_empty()
                        && joined_desc.to_lowercase() != norm_row_id.to_lowercase()
                    {
                        format!(": {joined_desc}")
                    } else {
                        String::new()
                    };
                    let style_suffix = match semantic_style_tag(row_spec.style) {
                        Some(tag) => format!(" ({tag})"),
                        None => String::new(),
                    };
                    lines.push(format!("{prefix}{id_token}{desc_suffix}{style_suffix}"));
                }
            }
        }
    }

    fn push_sheet_tables<F>(
        &self,
        sheet_tables: &[&TableSpec],
        lines: &mut Vec<String>,
        render_table: F,
    ) where
        F: Fn(&TableSpec, &mut Vec<String>),
    {
        if sheet_tables.is_empty() {
            lines.push(String::new());
            lines.push("_(no tables)_".to_string());
            return;
        }

        for table_spec in sheet_tables {
            lines.push(String::new());
            lines.push(render_table_heading(table_spec));
            for subtitle in &table_spec.subtitles {
                let norm_sub = normalize_inline_text(subtitle);
                lines.push(format!("_{}_", norm_sub.trim()));
            }
            render_table(table_spec, lines);
        }
    }

    fn format_sheet_mode(
        &self,
        sheet_spec: &SheetSpec,
        sheet_layout: Option<&SheetLayout>,
        placed_tables: &[PlacedTable<'_>],
    ) -> String {
        match sheet_spec.layout {
            SheetLayoutSpec::Auto => "auto".to_string(),
            SheetLayoutSpec::Grid { col_width } => {
                let base_w = grid_base_width(col_width, &self.theme.metrics);
                let first_data_col = placed_tables.iter().find_map(|pt| {
                    pt.table
                        .columns
                        .iter()
                        .zip(&pt.placement.col_spans)
                        .find_map(|(col_spec, &(phys_start, _))| match col_spec {
                            ColumnSpec::Data(_) => Some(phys_start),
                            ColumnSpec::Gutter => None,
                        })
                });
                let actual_w = first_data_col
                    .and_then(|c| sheet_layout.and_then(|sl| sl.col_widths.get(&c).copied()))
                    .map_or(base_w, round2);
                if (actual_w - base_w).abs() > WIDTH_EPS {
                    format!(
                        "grid (W={}, base={})",
                        format_width(actual_w),
                        format_width(base_w)
                    )
                } else {
                    format!("grid (W={})", format_width(actual_w))
                }
            }
        }
    }

    fn format_rle_columns(&self, sheet_layout: Option<&SheetLayout>, max_col: u32) -> String {
        let mut runs: Vec<(u32, u32, f64)> = Vec::new();
        for col in 0..=max_col {
            let w = round2(col_width_at(self, sheet_layout, col));
            match runs.last_mut() {
                Some((_, run_end, run_w)) if (w - *run_w).abs() <= WIDTH_EPS => {
                    *run_end = col;
                }
                Some(_) | None => {
                    runs.push((col, col, w));
                }
            }
        }
        runs.into_iter()
            .map(|(start_col, end_col, w)| {
                format!(
                    "{}:{}",
                    format_col_range(start_col, end_col),
                    format_width(w)
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn format_col_runs(
        &self,
        sheet_layout: Option<&SheetLayout>,
        layout: SheetLayoutSpec,
        table: &TableSpec,
        placement: &TablePlacement,
    ) -> String {
        let desc_req_widths = match layout {
            SheetLayoutSpec::Auto => None,
            SheetLayoutSpec::Grid { .. } => {
                let has_spanned_desc = table.columns.iter().zip(&placement.col_spans).any(
                    |(col_spec, &(phys_start, phys_end))| {
                        phys_end > phys_start
                            && matches!(col_spec, ColumnSpec::Data(d) if d.role.is_descriptor())
                    },
                );
                has_spanned_desc.then(|| {
                    grid_table_descriptor_req_widths(
                        table,
                        &self.grid,
                        &self.evaluated,
                        &self.theme,
                    )
                })
            }
        };

        let mut runs: Vec<ColRun> = Vec::new();
        for (c_idx, (col_spec, &(phys_start, phys_end))) in
            table.columns.iter().zip(&placement.col_spans).enumerate()
        {
            match col_spec {
                ColumnSpec::Data(d) => match d.role {
                    AxisRole::Descriptor => {
                        let spanned_req_w = match layout {
                            SheetLayoutSpec::Auto => None,
                            SheetLayoutSpec::Grid { .. } if phys_end > phys_start => Some(
                                desc_req_widths
                                    .as_deref()
                                    .and_then(|widths| widths.get(c_idx).copied())
                                    .unwrap_or(0.0),
                            ),
                            SheetLayoutSpec::Grid { .. } => None,
                        };
                        if let Some(req_w) = spanned_req_w {
                            runs.push(ColRun::DescSpanned {
                                start_col: phys_start,
                                end_col: phys_end,
                                req_w,
                            });
                        } else if let Some(ColRun::DescSingle { end_col, .. }) = runs.last_mut() {
                            *end_col = phys_end;
                        } else {
                            runs.push(ColRun::DescSingle {
                                start_col: phys_start,
                                end_col: phys_end,
                            });
                        }
                    }
                    AxisRole::Measure => {
                        if let Some(ColRun::Measure { end_col, .. }) = runs.last_mut() {
                            *end_col = phys_end;
                        } else {
                            runs.push(ColRun::Measure {
                                start_col: phys_start,
                                end_col: phys_end,
                            });
                        }
                    }
                },
                ColumnSpec::Gutter => {
                    if let Some(ColRun::Gutter { end_col, .. }) = runs.last_mut() {
                        *end_col = phys_end;
                    } else {
                        runs.push(ColRun::Gutter {
                            start_col: phys_start,
                            end_col: phys_end,
                        });
                    }
                }
            }
        }

        let default_gutter = self.theme.metrics.gutter_col_width;
        runs.into_iter()
            .map(|run| match run {
                ColRun::DescSingle { start_col, end_col } => {
                    let col_range = format_col_range(start_col, end_col);
                    let phys_count = end_col.saturating_sub(start_col).saturating_add(1);
                    format!("desc {col_range}({phys_count}c)")
                }
                ColRun::DescSpanned {
                    start_col,
                    end_col,
                    req_w,
                } => {
                    let col_range = format_col_range(start_col, end_col);
                    let phys_count = end_col.saturating_sub(start_col).saturating_add(1);
                    format!(
                        "desc {col_range}({phys_count}c, req:{})",
                        format_width(req_w)
                    )
                }
                ColRun::Measure { start_col, end_col } => {
                    let col_range = format_col_range(start_col, end_col);
                    let phys_count = end_col.saturating_sub(start_col).saturating_add(1);
                    format!("measure {col_range}({phys_count}c)")
                }
                ColRun::Gutter { start_col, end_col } => {
                    let col_range = format_col_range(start_col, end_col);
                    let phys_count = end_col.saturating_sub(start_col).saturating_add(1);
                    let widened = (start_col..=end_col).any(|c| {
                        (col_width_at(self, sheet_layout, c) - default_gutter).abs() > WIDTH_EPS
                    });
                    if widened {
                        let gutter_w =
                            format_width(range_width(self, sheet_layout, start_col, end_col));
                        format!("gutter {col_range}({phys_count}c, w:{gutter_w})")
                    } else {
                        format!("gutter {col_range}({phys_count}c)")
                    }
                }
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    fn format_layout_table_item(
        &self,
        sheet_layout: Option<&SheetLayout>,
        layout: SheetLayoutSpec,
        pt: PlacedTable<'_>,
        selected_table_ids: &IndexSet<&TableId>,
        wrap_counts: &IndexMap<&TableId, usize>,
    ) -> String {
        let table = pt.table;
        let p = pt.placement;
        let context = if selected_table_ids.contains(&table.id) {
            ""
        } else {
            " (context)"
        };
        let start_a1 = format_a1(p.start_col, p.start_row);
        let end_a1 = format_a1(p.end_col, p.end_row);
        let rows = p.end_row.saturating_sub(p.start_row).saturating_add(1);
        let cols = p.end_col.saturating_sub(p.start_col).saturating_add(1);
        let table_w_num = range_width(self, sheet_layout, p.start_col, p.end_col);
        let table_w = format_width(table_w_num);
        let structure_str = format_table_structure(
            table,
            p,
            table_w_num,
            self.theme.metrics.char_width_multiplier,
        );
        let col_runs = self.format_col_runs(sheet_layout, layout, table, p);

        let table_id_span = format_code_span(table.id.as_str());
        let mut line = format!(
            "{table_id_span}{context} [{start_a1}:{end_a1}] {rows}r x {cols}c (w:{table_w}) | {structure_str} | cols: {col_runs}"
        );
        if let Some(&wrap_count) = wrap_counts.get(&table.id)
            && wrap_count > 0
        {
            line.push_str(&format!(" | wrap:{wrap_count}"));
        }
        line
    }

    fn push_layout_sheet(
        &self,
        sheet_spec: &SheetSpec,
        selected_table_ids: &IndexSet<&TableId>,
        wrap_counts: &IndexMap<&TableId, usize>,
        lines: &mut Vec<String>,
    ) {
        let geom = build_sheet_geometry(self, sheet_spec);
        if geom.placed_tables.is_empty() {
            lines.push(String::new());
            lines.push("_(no tables)_".to_string());
            return;
        }

        let sheet_layout = geom.sheet_layout;
        let sheet_min_col = geom.min_col;
        let sheet_max_col = geom.max_col;
        let sheet_min_row = geom.min_row;
        let sheet_max_row = geom.max_row;

        let mode = self.format_sheet_mode(sheet_spec, sheet_layout, &geom.placed_tables);
        let min_a1 = format_a1(sheet_min_col, sheet_min_row);
        let max_a1 = format_a1(sheet_max_col, sheet_max_row);
        let total_rows = sheet_max_row
            .saturating_sub(sheet_min_row)
            .saturating_add(1);
        let total_cols = sheet_max_col
            .saturating_sub(sheet_min_col)
            .saturating_add(1);
        let canvas_w = format_width(range_width(
            self,
            sheet_layout,
            sheet_min_col,
            sheet_max_col,
        ));

        let freeze_panes = sheet_layout.map_or(sheet_spec.freeze_panes, |sl| sl.freeze_panes);
        let show_gridlines = sheet_layout.map_or(sheet_spec.show_gridlines, |sl| sl.show_gridlines);
        let tab_color = sheet_layout.map_or(sheet_spec.tab_color.as_deref(), |sl| {
            sl.tab_color.as_deref()
        });

        let mut meta_line = format!(
            "Layout: {mode} | Bounds: {min_a1}:{max_a1} ({total_rows}r x {total_cols}c, w:{canvas_w})"
        );
        if let Some(fp) = freeze_panes {
            meta_line.push_str(&format_freeze_panes(fp));
        }
        if show_gridlines {
            meta_line.push_str(" | Gridlines: on");
        }
        if let Some(hex) = tab_color {
            meta_line.push_str(" | Tab: ");
            meta_line.push_str(hex);
        }
        lines.push(meta_line);

        lines.push(format!(
            "Columns: {}",
            self.format_rle_columns(sheet_layout, sheet_max_col)
        ));
        if let Some(print_layout) = sheet_layout.and_then(|sl| sl.print.as_ref())
            && let Some(area) = print_layout.print_area
        {
            lines.push(self.format_print_line(&geom, print_layout, area, wrap_counts));
        }
        lines.push(String::new());

        let mut prev_band_max_row: Option<u32> = None;

        for (band_idx, band) in geom.bands.into_iter().enumerate() {
            let band_num = band_idx + 1;
            let band_row_range = format_row_range(band.min_row, band.max_row);
            let band_rows = band.max_row.saturating_sub(band.min_row).saturating_add(1);
            let band_col_range = format_col_range(band.min_col, band.max_col);
            let band_w = format_width(range_width(self, sheet_layout, band.min_col, band.max_col));

            let mut band_line = format!(
                "- Band {band_num} ({band_row_range}, {band_rows}r x cols {band_col_range}, w:{band_w}"
            );
            if let Some(prev_max) = prev_band_max_row {
                let gap = band.min_row.saturating_sub(prev_max.saturating_add(1));
                band_line.push_str(&format!(", gap:{gap}r"));
            }
            if band.max_col < sheet_max_col {
                let empty_start = band.max_col + 1;
                let n = sheet_max_col - band.max_col;
                let range = format_col_range(empty_start, sheet_max_col);
                let empty_w =
                    format_width(range_width(self, sheet_layout, empty_start, sheet_max_col));
                band_line.push_str(&format!(", right_empty:{range} ({n}c, w:{empty_w})"));
            }
            if band.lanes.len() == 1
                && let Some(only_lane) = band.lanes.first()
                && only_lane.tables.len() > 1
            {
                let effective_gap = only_lane.table_gap.unwrap_or(DEFAULT_VERTICAL_TABLE_GAP);
                if effective_gap != DEFAULT_VERTICAL_TABLE_GAP {
                    band_line.push_str(&format!(", table_gap:{effective_gap}r"));
                }
            }
            if band.page_break_before {
                band_line.push_str(", page_break");
            }
            band_line.push_str("):");
            lines.push(band_line);

            prev_band_max_row = Some(band.max_row);

            let band_max_row = band.max_row;

            if band.lanes.len() == 1 {
                if let Some(lane) = band.lanes.into_iter().next() {
                    for pt in lane.tables {
                        lines.push(format!(
                            "  - {}",
                            self.format_layout_table_item(
                                sheet_layout,
                                sheet_spec.layout,
                                pt,
                                selected_table_ids,
                                wrap_counts,
                            )
                        ));
                    }
                }
            } else {
                let mut prev_lane_max_col: Option<u32> = None;
                for lane in band.lanes {
                    let lane_col_range = format_col_range(lane.min_col, lane.max_col);
                    let lane_cols = lane.max_col.saturating_sub(lane.min_col).saturating_add(1);
                    let lane_w =
                        format_width(range_width(self, sheet_layout, lane.min_col, lane.max_col));
                    let used_row_range = format_row_range(lane.min_row, lane.max_row);
                    let used_rows = lane.max_row.saturating_sub(lane.min_row).saturating_add(1);

                    let mut lane_line =
                        format!("  - Lane {lane_col_range} ({lane_cols}c, w:{lane_w}");
                    if let Some(prev_max_col) = prev_lane_max_col {
                        let gap_cols = lane.min_col.saturating_sub(prev_max_col.saturating_add(1));
                        if gap_cols > 0 {
                            let gap_start = prev_max_col + 1;
                            let gap_end = lane.min_col - 1;
                            let gap_range = format_col_range(gap_start, gap_end);
                            let gap_w =
                                format_width(range_width(self, sheet_layout, gap_start, gap_end));
                            lane_line
                                .push_str(&format!(", gap:{gap_cols}c ({gap_range}, w:{gap_w})"));
                        } else {
                            lane_line.push_str(", gap:0c");
                        }
                    }
                    lane_line.push_str(&format!(", {used_row_range} = {used_rows}r"));
                    if lane.max_row < band_max_row {
                        let n = band_max_row - lane.max_row;
                        let range = format_row_range(lane.max_row + 1, band_max_row);
                        lane_line.push_str(&format!(", empty_below:{range} ({n}r)"));
                    }
                    if lane.tables.len() > 1 {
                        let effective_gap = lane.table_gap.unwrap_or(DEFAULT_VERTICAL_TABLE_GAP);
                        if effective_gap != DEFAULT_VERTICAL_TABLE_GAP {
                            lane_line.push_str(&format!(", table_gap:{effective_gap}r"));
                        }
                    }
                    lane_line.push_str("):");
                    lines.push(lane_line);

                    prev_lane_max_col = Some(lane.max_col);

                    for pt in lane.tables {
                        lines.push(format!(
                            "    - {}",
                            self.format_layout_table_item(
                                sheet_layout,
                                sheet_spec.layout,
                                pt,
                                selected_table_ids,
                                wrap_counts,
                            )
                        ));
                    }
                }
            }
        }
    }

    fn format_print_line(
        &self,
        geom: &SheetGeometry<'_>,
        print_layout: &SheetPrintLayout,
        area: PrintArea,
        wrap_counts: &IndexMap<&TableId, usize>,
    ) -> String {
        let spec = &print_layout.spec;
        let area_str = format!(
            "{}:{}",
            format_a1(area.first_col, area.first_row),
            format_a1(area.last_col, area.last_row)
        );
        let metrics = compute_sheet_print_metrics(self, geom, print_layout, area, wrap_counts);
        let low_scale_suffix = if metrics.is_low_scale() {
            " [low scale <60%]"
        } else {
            ""
        };

        match metrics {
            PrintFitMetrics::FitWidth { est_pct, groups } => {
                let page_parts: Vec<String> = groups
                    .iter()
                    .map(|g| {
                        let overflow_marker = if g.is_geometry_overflow() { "!" } else { "" };
                        let wrap_suffix = if g.group_wraps > 0 {
                            format!(", wrap:{}", g.group_wraps)
                        } else {
                            String::new()
                        };
                        format!(
                            "P{} {}r (~{:.2}pg{overflow_marker}{wrap_suffix})",
                            g.group_num, g.group_rows, g.est_pages
                        )
                    })
                    .collect();

                format!(
                    "Print: {} {} | Fit: fit_width (1 x auto) | Area: {area_str} | Est. scale: ~{est_pct}% | Pages: {}{low_scale_suffix}",
                    spec.paper_size,
                    spec.orientation,
                    page_parts.join(", "),
                )
            }
            PrintFitMetrics::FitPage {
                est_pct,
                h_pct,
                v_pct,
                total_wraps,
            } => {
                let wrap_segment = if total_wraps > 0 {
                    format!(" | wrap:{total_wraps}")
                } else {
                    String::new()
                };
                format!(
                    "Print: {} {} | Fit: fit_page (1 x 1) | Area: {area_str} | Est. scale: ~{est_pct}% (h:~{h_pct}%, v:~{v_pct}%){wrap_segment}{low_scale_suffix}",
                    spec.paper_size, spec.orientation,
                )
            }
        }
    }
}
