//! OpenXML workbook assembly and `.xlsx` binary emission engine (Pass 6b).
//!
//! Orchestrates the creation of native `.xlsx` workbooks via `rust_xlsxwriter`,
//! applying sheet settings, layout dimensions, deduplicated format caches,
//! structural headers, hierarchical row outlines, formula caching, and values-only freezing.

use std::borrow::Cow;

use rust_xlsxwriter::{
    ConditionalFormat2ColorScale, ConditionalFormat3ColorScale, ConditionalFormatCell,
    ConditionalFormatCellRule, ConditionalFormatType, DocProperties, ExcelDateTime, Format,
    Formula, Workbook, Worksheet,
};
use serde::{Deserialize, Serialize};

use super::error::EmissionError;
use super::format::{CellFormatKey, FormatCache, SpanEdge, parse_hex_color};
use crate::compiler::eval::EvaluatedModel;
use crate::compiler::ir::cell::{CellGrid, CellPayload};
use crate::compiler::ir::id::CellId;
use crate::compiler::ir::symbol::SymbolTable;
use crate::compiler::layout::{
    HeaderCellContent, HeaderTierPosition, LayoutMap, StyleRole, col_to_excel_col,
    resolve_header_tiers,
};
use crate::compiler::lowering::{FormulaLowerer, LoweredFormulaMap, has_xlfn_future_function};
use crate::expr::ast::format_number_literal;
use crate::model::conditional_format::{
    CellComparisonOp, ConditionalFormatRule, ConditionalFormatSpec, ScaleAnchor, ScaleAnchorSlot,
    ThresholdValue,
};
use crate::model::contains_line_break;
use crate::model::error::ModelError;
use crate::model::format::SemanticStyle;
use crate::model::id::SheetId;
use crate::model::manifest::{MAX_EXCEL_ROWS, ProjectManifest};
use crate::model::print::{
    HeaderFooterSection, PRINT_MARGIN_BOTTOM, PRINT_MARGIN_FOOTER, PRINT_MARGIN_HEADER,
    PRINT_MARGIN_LEFT, PRINT_MARGIN_RIGHT, PRINT_MARGIN_TOP, PageOrientation, PrintFitMode,
    compile_header_footer,
};
use crate::model::table::{AxisRole, ColumnSpec, RowSpec, TableSpec, ValueLiteral};
use crate::model::theme::Theme;
use crate::value::{CellValue, normalize_zero};

/// Configuration options for OpenXML workbook emission.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct EmissionOptions {
    /// When true, emits evaluated values instead of live formulas (frozen audit workbook).
    /// Note: `rust_xlsxwriter` has no static error-cell API, so frozen runtime Excel errors
    /// are emitted as literal text strings (e.g. `"#DIV/0!"`, `t="s"`), which Excel numeric
    /// conditional-formatting operators can match as strings.
    pub values_only: bool,
    /// When true, skips populating evaluated Pass 4 results into formula cells, emitting
    /// `rust_xlsxwriter`'s default `<v>0</v>` placeholder so Excel recalculates on open.
    /// When false (default), writes evaluated results into `<v>` tags (except ambiguous string
    /// formula results such as `""`, `"42"`, `"TRUE"`, or `"#N/A"`, which emit `t="str"` with an
    /// empty `<v></v>` cache to avoid `rust_xlsxwriter` type misclassification).
    pub omit_formula_cache: bool,
    /// Document title metadata in docProps/core.xml.
    pub title: Option<String>,
    /// Document author metadata in docProps/core.xml.
    pub author: Option<String>,
    /// When true, aborts workbook emission with `EmissionError::StrictCheckFailed` if `has_errors()` is true.
    pub strict: bool,
}

impl EmissionOptions {
    /// Creates default emission options.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Builder method enabling or disabling values-only freezing mode.
    #[must_use]
    pub const fn with_values_only(mut self, values_only: bool) -> Self {
        self.values_only = values_only;
        self
    }

    /// Builder method skipping cached Pass 4 formula results (emits default `<v>0</v>` placeholders).
    #[must_use]
    pub const fn with_omit_formula_cache(mut self, omit_formula_cache: bool) -> Self {
        self.omit_formula_cache = omit_formula_cache;
        self
    }

    /// Builder method setting document title metadata.
    #[must_use]
    pub fn with_title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Builder method setting document author metadata.
    #[must_use]
    pub fn with_author(mut self, author: impl Into<String>) -> Self {
        self.author = Some(author.into());
        self
    }

    /// Builder method enabling or disabling strict runtime-error emission gating.
    #[must_use]
    pub const fn with_strict(mut self, strict: bool) -> Self {
        self.strict = strict;
        self
    }
}

/// OpenXML workbook assembly engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct WorkbookEmitter;

impl WorkbookEmitter {
    /// Compiles a model into an in-memory `.xlsx` OpenXML byte buffer.
    ///
    /// # Errors
    /// Returns [`EmissionError`] if any worksheet, table, or cell coordinate is missing
    /// from the spatial layout, or if an OpenXML format or packaging error occurs.
    #[allow(clippy::too_many_arguments, reason = "explicit pass outputs")]
    pub(crate) fn emit_to_buffer(
        manifest: &ProjectManifest,
        tables: &[TableSpec],
        symbol_table: &SymbolTable,
        grid: &CellGrid,
        layout_map: &LayoutMap,
        lowered_formulas: &LoweredFormulaMap,
        theme: &Theme,
        evaluated: Option<&EvaluatedModel>,
        options: &EmissionOptions,
    ) -> Result<Vec<u8>, EmissionError> {
        let mut workbook = Self::assemble_workbook(
            manifest,
            tables,
            symbol_table,
            grid,
            layout_map,
            lowered_formulas,
            theme,
            evaluated,
            options,
        )?;
        let buffer = workbook.save_to_buffer()?;
        Ok(buffer)
    }

    /// Assembles an OpenXML workbook with worksheets, formatting, outlines, and cells.
    #[allow(clippy::too_many_arguments, reason = "explicit pass outputs")]
    fn assemble_workbook(
        manifest: &ProjectManifest,
        tables: &[TableSpec],
        symbol_table: &SymbolTable,
        grid: &CellGrid,
        layout_map: &LayoutMap,
        lowered_formulas: &LoweredFormulaMap,
        theme: &Theme,
        evaluated: Option<&EvaluatedModel>,
        options: &EmissionOptions,
    ) -> Result<Workbook, EmissionError> {
        let mut workbook = Workbook::new();
        workbook.use_excel_2023_theme()?;

        // 1. Configure deterministic package properties
        let mut properties = DocProperties::new();
        let author = options.author.as_deref().unwrap_or("f8 Compiler");
        properties = properties.set_author(author);
        if let Some(title) = &options.title {
            properties = properties.set_title(title);
        }
        let fixed_datetime = ExcelDateTime::from_ymd(2026, 1, 1)?;
        properties = properties.set_creation_datetime(&fixed_datetime);
        workbook.set_properties(&properties);

        // 2. Initialize format deduplication cache
        let mut format_cache = FormatCache::new(theme)?;

        // 3. Process worksheets in declared order
        for sheet_spec in &manifest.sheets {
            let sheet_id = SheetId::from(sheet_spec.name.as_str());
            let sheet_layout =
                layout_map
                    .get_sheet(&sheet_id)
                    .ok_or_else(|| EmissionError::MissingSheet {
                        sheet: sheet_id.clone(),
                    })?;

            let worksheet = workbook.add_worksheet();
            worksheet.set_name(&sheet_spec.name)?;

            // Apply tab color if configured
            if let Some(color_hex) = &sheet_layout.tab_color {
                let color = parse_hex_color("tab_color", color_hex)?;
                worksheet.set_tab_color(color);
            }

            // Apply gridline visibility
            worksheet.set_screen_gridlines(sheet_layout.show_gridlines);

            // Apply freeze panes if configured
            if let Some(freeze) = sheet_layout.freeze_panes {
                worksheet.set_freeze_panes(freeze.row, excel_col_u16(freeze.col)?)?;
            }

            // Apply sheet-wide column widths
            for (&col, &width) in &sheet_layout.col_widths {
                worksheet.set_column_width(excel_col_u16(col)?, width)?;
            }

            // Apply opt-in worksheet print settings
            if let Some(print_layout) = &sheet_layout.print {
                let print_spec = &print_layout.spec;

                worksheet.set_view_normal();
                worksheet.set_paper_size(print_spec.paper_size.excel_code());
                match print_spec.orientation {
                    PageOrientation::Landscape => {
                        worksheet.set_landscape();
                    }
                    PageOrientation::Portrait => {
                        worksheet.set_portrait();
                    }
                }
                match print_spec.fit {
                    PrintFitMode::FitWidth => {
                        worksheet.set_print_fit_to_pages(1, 0);
                    }
                    PrintFitMode::FitPage => {
                        worksheet.set_print_fit_to_pages(1, 1);
                    }
                }
                worksheet.set_margins(
                    PRINT_MARGIN_LEFT,
                    PRINT_MARGIN_RIGHT,
                    PRINT_MARGIN_TOP,
                    PRINT_MARGIN_BOTTOM,
                    PRINT_MARGIN_HEADER,
                    PRINT_MARGIN_FOOTER,
                );
                worksheet.set_print_gridlines(false);
                if print_spec.center_horizontally {
                    worksheet.set_print_center_horizontally(true);
                }

                if let Some(area) = print_layout.print_area {
                    worksheet.set_print_area(
                        area.first_row,
                        excel_col_u16(area.first_col)?,
                        area.last_row,
                        excel_col_u16(area.last_col)?,
                    )?;
                }

                if !print_layout.row_breaks.is_empty() {
                    worksheet.set_page_breaks(&print_layout.row_breaks)?;
                }

                if print_spec.header.is_some() || print_spec.footer.is_some() {
                    worksheet.set_header_footer_scale_with_doc(false);
                    if let Some(header) = &print_spec.header {
                        let compiled_header = compile_header_footer(
                            &sheet_spec.name,
                            HeaderFooterSection::Header,
                            header,
                            &manifest.model_name,
                            theme,
                        )?;
                        worksheet.set_header(&compiled_header);
                    }
                    if let Some(footer) = &print_spec.footer {
                        let compiled_footer = compile_header_footer(
                            &sheet_spec.name,
                            HeaderFooterSection::Footer,
                            footer,
                            &manifest.model_name,
                            theme,
                        )?;
                        worksheet.set_footer(&compiled_footer);
                    }
                }
            }

            // Note: Row heights are left automatic so Excel dynamically sizes rows based on
            // font metrics, maintaining natural line height and standard unified row heights.

            // 4. Resolve tables belonging to this worksheet in canonical band -> lane -> table order
            for table_id in sheet_spec.table_ids() {
                let table = tables.iter().find(|t| t.id == *table_id).ok_or_else(|| {
                    EmissionError::MissingTable {
                        table: table_id.clone(),
                    }
                })?;

                let placement =
                    layout_map
                        .get_table(&table.id)
                        .ok_or_else(|| EmissionError::MissingTable {
                            table: table.id.clone(),
                        })?;

                if placement.col_spans.len() != table.columns.len() {
                    return Err(EmissionError::MissingTable {
                        table: table.id.clone(),
                    });
                }

                // Table Title Banner: Fill aligned banner width from start_col to title_end_col
                if let (Some(title_row), Some(title_end_col)) =
                    (placement.title_row, placement.title_end_col)
                    && !table.title.trim().is_empty()
                {
                    write_literal_string(
                        worksheet,
                        title_row,
                        excel_col_u16(placement.start_col)?,
                        &table.title,
                        &format_cache.title_format(),
                    )?;
                    for col in (placement.start_col + 1)..=title_end_col {
                        worksheet.write_blank(
                            title_row,
                            excel_col_u16(col)?,
                            &format_cache.title_format(),
                        )?;
                    }
                }

                // Table Subtitle Banners
                if let Some((subtitle_start_row, _)) = placement.subtitle_row_range {
                    for (idx, subtitle) in table.subtitles.iter().enumerate() {
                        let subtitle_row = subtitle_start_row + idx as u32;
                        write_literal_string(
                            worksheet,
                            subtitle_row,
                            excel_col_u16(placement.start_col)?,
                            subtitle,
                            &format_cache.subtitle_format(),
                        )?;
                    }
                }

                // Multi-Tier Column Headers
                let header_tiers = resolve_header_tiers(table, placement).ok_or_else(|| {
                    EmissionError::MissingTable {
                        table: table.id.clone(),
                    }
                })?;
                for tier in &header_tiers {
                    let tier_row = tier.physical_row;
                    let emit_empty_cells = tier.position == HeaderTierPosition::Bottom
                        || format_cache.has_col_header_fill();
                    for cell in &tier.cells {
                        match cell.content {
                            HeaderCellContent::Gutter => {
                                // Gutter column: continue header bottom border and fill across gutter
                                if emit_empty_cells {
                                    let fmt = format_cache.col_header_format_for(
                                        tier.position,
                                        AxisRole::Measure,
                                        false,
                                    );
                                    for phys_col in cell.phys_start..=cell.phys_end {
                                        worksheet.write_blank(
                                            tier_row,
                                            excel_col_u16(phys_col)?,
                                            &fmt,
                                        )?;
                                    }
                                }
                            }
                            HeaderCellContent::GroupBannerAnchor { col: _, label } => {
                                let super_fmt = format_cache
                                    .super_header_format_for(contains_line_break(label));
                                write_literal_string(
                                    worksheet,
                                    tier_row,
                                    excel_col_u16(cell.phys_start)?,
                                    label,
                                    &super_fmt,
                                )?;
                                for phys_col in (cell.phys_start + 1)..=cell.phys_end {
                                    worksheet.write_blank(
                                        tier_row,
                                        excel_col_u16(phys_col)?,
                                        &super_fmt,
                                    )?;
                                }
                            }
                            HeaderCellContent::GroupBannerContinuation { col } => {
                                let super_fmt = format_cache.super_header_format_for(
                                    col.group.as_deref().is_some_and(contains_line_break),
                                );
                                for phys_col in cell.phys_start..=cell.phys_end {
                                    worksheet.write_blank(
                                        tier_row,
                                        excel_col_u16(phys_col)?,
                                        &super_fmt,
                                    )?;
                                }
                            }
                            HeaderCellContent::ColumnHeader { col, label } => {
                                let fmt = format_cache.col_header_format_for(
                                    tier.position,
                                    col.role,
                                    label.is_some_and(contains_line_break),
                                );

                                if let Some(text) = label {
                                    write_literal_string(
                                        worksheet,
                                        tier_row,
                                        excel_col_u16(cell.phys_start)?,
                                        text,
                                        &fmt,
                                    )?;
                                } else if emit_empty_cells {
                                    worksheet.write_blank(
                                        tier_row,
                                        excel_col_u16(cell.phys_start)?,
                                        &fmt,
                                    )?;
                                }

                                if emit_empty_cells {
                                    for phys_col in (cell.phys_start + 1)..=cell.phys_end {
                                        worksheet.write_blank(
                                            tier_row,
                                            excel_col_u16(phys_col)?,
                                            &fmt,
                                        )?;
                                    }
                                }
                            }
                        }
                    }
                }

                // Opt-In Table-Level Collapsing
                if table.collapsible && placement.end_row > placement.start_row {
                    worksheet.group_symbols_above(true);
                    worksheet.group_rows(placement.start_row + 1, placement.end_row)?;
                }

                // Stream Table Body Rows
                for (r_idx, row_spec) in table.rows.iter().enumerate() {
                    let current_phys_row = placement.body_row_range.0 + r_idx as u32;

                    match row_spec {
                        RowSpec::Gutter => {
                            // Gutter row: cells remain blank without borders
                        }
                        RowSpec::SectionHeader(sh) => {
                            let start_col_u16 = excel_col_u16(placement.start_col)?;
                            write_literal_string(
                                worksheet,
                                current_phys_row,
                                start_col_u16,
                                &sh.title,
                                &format_cache.section_header_format(sh.indent),
                            )?;

                            if let Some(ref note) = sh.note {
                                worksheet.insert_note(
                                    current_phys_row,
                                    start_col_u16,
                                    &rust_xlsxwriter::Note::new(note),
                                )?;
                            }

                            if format_cache.has_section_header_fill() {
                                let band_fmt = format_cache.section_header_format(None);
                                for col in (placement.start_col + 1)..=placement.end_col {
                                    worksheet.write_blank(
                                        current_phys_row,
                                        excel_col_u16(col)?,
                                        &band_fmt,
                                    )?;
                                }
                            }
                        }
                        RowSpec::Data(row_data) => {
                            for (c_idx, col_spec) in table.columns.iter().enumerate() {
                                let &(phys_start, phys_end) = placement
                                    .col_spans
                                    .get(c_idx)
                                    .ok_or_else(|| EmissionError::MissingTable {
                                        table: table.id.clone(),
                                    })?;
                                let col_data = match col_spec {
                                    ColumnSpec::Data(d) => d,
                                    ColumnSpec::Gutter => {
                                        // Gutter column: continue row visual bands (summary borders, shade, highlight);
                                        // bold-only typography has no visible effect on blank gutter cells
                                        let gutter_horizontal = row_data
                                            .style
                                            .map_or(SemanticStyle::Data, normalize_blank_style);
                                        let role = StyleRole {
                                            horizontal: gutter_horizontal,
                                            vertical: SemanticStyle::Data,
                                            is_highlight: row_data.highlight.unwrap_or(false),
                                            shade: row_data.shade.filter(|s| !s.is_none()),
                                        };

                                        if role != StyleRole::data() {
                                            let format_key = CellFormatKey::new(
                                                role, None, None, None, false, false, 0,
                                            );
                                            let cell_format =
                                                format_cache.get_cell_format(&format_key)?;
                                            for phys_col in phys_start..=phys_end {
                                                worksheet.write_blank(
                                                    current_phys_row,
                                                    excel_col_u16(phys_col)?,
                                                    &cell_format,
                                                )?;
                                            }
                                        }
                                        continue;
                                    }
                                };

                                let cell_id = CellId::new(
                                    table.id.clone(),
                                    row_data.id.clone(),
                                    col_data.id.clone(),
                                );
                                let coord = layout_map.get_cell(&cell_id).ok_or_else(|| {
                                    EmissionError::MissingCell {
                                        cell: cell_id.clone(),
                                    }
                                })?;

                                let node = grid.get(&cell_id).ok_or_else(|| {
                                    EmissionError::MissingCell {
                                        cell: cell_id.clone(),
                                    }
                                })?;
                                let is_input = node.payload.is_literal();
                                let is_descriptor = col_data.role.is_descriptor();
                                let anchor_span_edge = if phys_end > phys_start {
                                    SpanEdge::Start
                                } else {
                                    SpanEdge::Single
                                };

                                let format_key = CellFormatKey::new(
                                    coord.style_role,
                                    node.format,
                                    node.decimals,
                                    node.currency,
                                    is_input,
                                    is_descriptor,
                                    coord.indent,
                                )
                                .with_wrap_text(coord.wrap_text)
                                .with_span_edge(anchor_span_edge);
                                let cell_format = format_cache.get_cell_format(&format_key)?;
                                let coord_col = excel_col_u16(coord.col)?;

                                if options.values_only {
                                    // Values-only freezing: write evaluated result as literal
                                    match &node.payload {
                                        CellPayload::Literal(lit) => {
                                            if let Some(val) =
                                                evaluated.and_then(|e| e.get_cell(&cell_id))
                                            {
                                                emit_cell_value(
                                                    worksheet,
                                                    coord.row,
                                                    coord_col,
                                                    val,
                                                    &cell_format,
                                                )?;
                                            } else {
                                                emit_value_literal(
                                                    worksheet,
                                                    coord.row,
                                                    coord_col,
                                                    lit,
                                                    &cell_format,
                                                )?;
                                            }
                                        }
                                        CellPayload::Formula(_) => {
                                            let val = evaluated
                                                .and_then(|e| e.get_cell(&cell_id))
                                                .ok_or_else(|| {
                                                    EmissionError::MissingEvaluatedCell {
                                                        cell: cell_id.clone(),
                                                    }
                                                })?;
                                            emit_cell_value(
                                                worksheet,
                                                coord.row,
                                                coord_col,
                                                val,
                                                &cell_format,
                                            )?;
                                        }
                                    }
                                } else {
                                    // Live formulas mode
                                    match &node.payload {
                                        CellPayload::Literal(lit) => {
                                            emit_value_literal(
                                                worksheet,
                                                coord.row,
                                                coord_col,
                                                lit,
                                                &cell_format,
                                            )?;
                                        }
                                        CellPayload::Formula(expr) => {
                                            let formula_str = lowered_formulas
                                                .get(&cell_id)
                                                .ok_or_else(|| EmissionError::MissingFormula {
                                                    cell: cell_id.clone(),
                                                })?;
                                            let openxml_formula = if has_xlfn_future_function(expr)
                                            {
                                                Cow::Owned(FormulaLowerer::lower_cell_openxml(
                                                    &cell_id,
                                                    expr,
                                                    symbol_table,
                                                    layout_map,
                                                )?)
                                            } else {
                                                Cow::Borrowed(formula_str)
                                            };
                                            let mut formula =
                                                Formula::new(openxml_formula.as_ref());
                                            let mut force_empty_str_cache = false;
                                            if let Some(eval_model) = evaluated {
                                                let val =
                                                    eval_model.get_cell(&cell_id).ok_or_else(
                                                        || EmissionError::MissingEvaluatedCell {
                                                            cell: cell_id.clone(),
                                                        },
                                                    )?;
                                                match val {
                                                    CellValue::Number(n) => {
                                                        let finite = finite_excel_number(*n)?;
                                                        if !options.omit_formula_cache {
                                                            formula = formula.set_result(
                                                                crate::expr::ast::format_number_literal(
                                                                    finite,
                                                                ),
                                                            );
                                                        }
                                                    }
                                                    CellValue::Boolean(b) => {
                                                        if !options.omit_formula_cache {
                                                            formula = formula.set_result(if *b {
                                                                "TRUE"
                                                            } else {
                                                                "FALSE"
                                                            });
                                                        }
                                                    }
                                                    CellValue::Error(e) => {
                                                        if !options.omit_formula_cache {
                                                            formula =
                                                                formula.set_result(e.as_str());
                                                        }
                                                    }
                                                    CellValue::Text(s) => {
                                                        if !options.omit_formula_cache {
                                                            if is_ambiguous_xlsx_formula_text(s) {
                                                                force_empty_str_cache = true;
                                                            } else {
                                                                formula = formula.set_result(s);
                                                            }
                                                        }
                                                    }
                                                    CellValue::Empty => {}
                                                }
                                            }
                                            worksheet.write_formula_with_format(
                                                coord.row,
                                                coord_col,
                                                formula,
                                                &cell_format,
                                            )?;
                                            if force_empty_str_cache {
                                                worksheet
                                                    .set_formula_result(coord.row, coord_col, "");
                                            }
                                        }
                                    }
                                }

                                // Attach audit note if present
                                if let Some(note) = node.note.as_deref() {
                                    worksheet.insert_note(
                                        coord.row,
                                        coord_col,
                                        &rust_xlsxwriter::Note::new(note),
                                    )?;
                                }

                                // Emit styled blank cells across descriptor overflow runway
                                if phys_end > phys_start {
                                    let runway_role = StyleRole {
                                        horizontal: normalize_blank_style(
                                            coord.style_role.horizontal,
                                        ),
                                        vertical: normalize_blank_style(coord.style_role.vertical),
                                        is_highlight: coord.style_role.is_highlight,
                                        shade: coord.style_role.shade.filter(|s| !s.is_none()),
                                    };
                                    for phys_col in (phys_start + 1)..=phys_end {
                                        let span_edge = if phys_col == phys_end {
                                            SpanEdge::End
                                        } else {
                                            SpanEdge::Middle
                                        };
                                        if format_cache
                                            .has_visible_runway_style(runway_role, span_edge)
                                        {
                                            let runway_key = CellFormatKey::new(
                                                runway_role,
                                                None,
                                                None,
                                                None,
                                                false,
                                                is_descriptor,
                                                0,
                                            )
                                            .with_span_edge(span_edge);
                                            let runway_format =
                                                format_cache.get_cell_format(&runway_key)?;
                                            worksheet.write_blank(
                                                coord.row,
                                                excel_col_u16(phys_col)?,
                                                &runway_format,
                                            )?;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                // Emit table-level value-based conditional formatting rules in declaration order
                emit_table_conditional_formats(worksheet, table, layout_map, &format_cache)?;
            }
        }

        Ok(workbook)
    }
}

/// Normalizes `Bold` to `Data` for blank gutter and overflow runway cells,
/// preserving border/fill-bearing summary styles (`Subtotal` and `Total`).
const fn normalize_blank_style(style: SemanticStyle) -> SemanticStyle {
    match style {
        SemanticStyle::Data | SemanticStyle::Bold => SemanticStyle::Data,
        SemanticStyle::Subtotal => SemanticStyle::Subtotal,
        SemanticStyle::Total => SemanticStyle::Total,
    }
}

/// Emits an evaluated `CellValue` with format.
fn emit_cell_value(
    worksheet: &mut Worksheet,
    row: u32,
    col: u16,
    value: &CellValue,
    format: &Format,
) -> Result<(), EmissionError> {
    match value {
        CellValue::Number(n) => {
            worksheet.write_number_with_format(row, col, finite_excel_number(*n)?, format)?;
        }
        CellValue::Text(s) => {
            write_literal_string(worksheet, row, col, s, format)?;
        }
        CellValue::Boolean(b) => {
            worksheet.write_boolean_with_format(row, col, *b, format)?;
        }
        CellValue::Empty => {
            worksheet.write_blank(row, col, format)?;
        }
        CellValue::Error(e) => {
            worksheet.write_string_with_format(row, col, e.as_str(), format)?;
        }
    }
    Ok(())
}

/// Emits a fallback `ValueLiteral` with format.
fn emit_value_literal(
    worksheet: &mut Worksheet,
    row: u32,
    col: u16,
    lit: &ValueLiteral,
    format: &Format,
) -> Result<(), EmissionError> {
    match lit {
        ValueLiteral::Number(n) => {
            worksheet.write_number_with_format(row, col, finite_excel_number(*n)?, format)?;
        }
        ValueLiteral::String(s) => {
            write_literal_string(worksheet, row, col, s, format)?;
        }
        ValueLiteral::Boolean(b) => {
            worksheet.write_boolean_with_format(row, col, *b, format)?;
        }
        ValueLiteral::Null => {
            worksheet.write_blank(row, col, format)?;
        }
    }
    Ok(())
}

/// Returns `true` when a literal text string begins with an Excel formula or
/// text-prefix trigger character, requiring OpenXML `quotePrefix="1"` on the
/// cell `<xf>` so Excel and Excel Online preserve it as literal text on open
/// and edit.
fn needs_excel_quote_prefix(s: &str) -> bool {
    s.starts_with('\'')
        || s.trim_start_matches([' ', '\t', '\r', '\n'])
            .starts_with(['=', '+', '-', '@'])
}

/// Writes a literal string cell, setting OpenXML `quotePrefix="1"` when the
/// string starts with a formula or quote-prefix trigger character.
fn write_literal_string(
    worksheet: &mut Worksheet,
    row: u32,
    col: u16,
    text: &str,
    format: &Format,
) -> Result<(), EmissionError> {
    if needs_excel_quote_prefix(text) {
        let quoted = format.clone().set_quote_prefix();
        worksheet.write_string_with_format(row, col, text, &quoted)?;
    } else {
        worksheet.write_string_with_format(row, col, text, format)?;
    }
    Ok(())
}

fn finite_excel_number(n: f64) -> Result<f64, EmissionError> {
    if !n.is_finite() {
        return Err(rust_xlsxwriter::XlsxError::ParameterError(format!(
            "Cannot emit non-finite numeric value ({n}) into Excel cell"
        ))
        .into());
    }
    Ok(normalize_zero(n))
}

fn excel_col_u16(col: u32) -> Result<u16, EmissionError> {
    if col >= crate::model::MAX_EXCEL_COLUMNS {
        return Err(rust_xlsxwriter::XlsxError::RowColumnLimitError.into());
    }
    let Ok(col_u16) = u16::try_from(col) else {
        return Err(rust_xlsxwriter::XlsxError::RowColumnLimitError.into());
    };
    Ok(col_u16)
}

fn excel_row_u32(row: u32) -> Result<u32, EmissionError> {
    if row >= MAX_EXCEL_ROWS {
        return Err(rust_xlsxwriter::XlsxError::RowColumnLimitError.into());
    }
    Ok(row)
}

/// Partitions a sorted, deduplicated slice of indices into maximal contiguous inclusive runs.
fn partition_contiguous_runs(sorted_unique: &[u32]) -> Vec<(u32, u32)> {
    let mut runs = Vec::new();
    let mut iter = sorted_unique.iter().copied();
    let Some(mut start) = iter.next() else {
        return runs;
    };
    let mut end = start;
    for idx in iter {
        if idx == end + 1 {
            end = idx;
        } else {
            runs.push((start, end));
            start = idx;
            end = idx;
        }
    }
    runs.push((start, end));
    runs
}

/// Formats a 0-indexed physical rectangle as a canonical OpenXML A1 range (`C3` or `C3:D4`).
fn format_a1_rect(first_row: u32, first_col: u16, last_row: u32, last_col: u16) -> String {
    let start_col = col_to_excel_col(u32::from(first_col));
    let start_row = first_row + 1;
    if first_row == last_row && first_col == last_col {
        format!("{start_col}{start_row}")
    } else {
        let end_col = col_to_excel_col(u32::from(last_col));
        let end_row = last_row + 1;
        format!("{start_col}{start_row}:{end_col}{end_row}")
    }
}

/// Projects a conditional format rule's `rows x cols` target onto minimal sorted row-major
/// physical Cartesian rectangles (`row_runs x col_runs`), excluding intervening gutters,
/// section headers, unselected axes, and `grid`-mode spanned descriptor runways.
fn resolve_conditional_format_rects(
    table: &TableSpec,
    rule_index: usize,
    cf: &ConditionalFormatSpec,
    layout_map: &LayoutMap,
) -> Result<Vec<(u32, u16, u32, u16)>, EmissionError> {
    if cf.rows.is_empty() {
        return Err(ModelError::EmptyConditionalFormatRows {
            table: table.id.clone(),
            rule_index,
        }
        .into());
    }
    if cf.cols.is_empty() {
        return Err(ModelError::EmptyConditionalFormatCols {
            table: table.id.clone(),
            rule_index,
        }
        .into());
    }

    let mut phys_rows: Vec<u32> = Vec::with_capacity(cf.rows.len());
    let mut phys_cols: Vec<u32> = Vec::with_capacity(cf.cols.len());

    for (r_idx, row_id) in cf.rows.iter().enumerate() {
        for (c_idx, col_id) in cf.cols.iter().enumerate() {
            let cell_id = CellId::new(table.id.clone(), row_id.clone(), col_id.clone());
            let coord =
                layout_map
                    .get_cell(&cell_id)
                    .ok_or_else(|| EmissionError::MissingCell {
                        cell: cell_id.clone(),
                    })?;
            let validated_row = excel_row_u32(coord.row)?;
            let _validated_col = excel_col_u16(coord.col)?;
            if c_idx == 0 {
                phys_rows.push(validated_row);
            }
            if r_idx == 0 {
                phys_cols.push(coord.col);
            }
        }
    }

    phys_rows.sort_unstable();
    phys_rows.dedup();
    phys_cols.sort_unstable();
    phys_cols.dedup();

    let row_runs = partition_contiguous_runs(&phys_rows);
    let col_runs = partition_contiguous_runs(&phys_cols);

    let mut rects = Vec::with_capacity(row_runs.len() * col_runs.len());
    for &(r0, r1) in &row_runs {
        for &(c0, c1) in &col_runs {
            rects.push((r0, excel_col_u16(c0)?, r1, excel_col_u16(c1)?));
        }
    }
    Ok(rects)
}

fn format_excel_text_formula(s: &str) -> Formula {
    Formula::new(format!("\"{}\"", s.replace('"', "\"\"")))
}

fn format_excel_number_formula(value: f64) -> Result<Formula, EmissionError> {
    let finite = finite_excel_number(value)?;
    Ok(Formula::new(format_number_literal(finite)))
}

fn format_scale_percentile_formula(
    table: &TableSpec,
    rule_index: usize,
    slot: ScaleAnchorSlot,
    value: f64,
) -> Result<Formula, EmissionError> {
    if !value.is_finite() || !(0.0..=100.0).contains(&value) {
        return Err(ModelError::InvalidScalePercentile {
            table: table.id.clone(),
            rule_index,
            slot,
            value,
        }
        .into());
    }
    Ok(Formula::new(format_number_literal(normalize_zero(value))))
}

fn resolve_scale_anchor(
    table: &TableSpec,
    rule_index: usize,
    slot: ScaleAnchorSlot,
    anchor: &ScaleAnchor,
) -> Result<Option<(ConditionalFormatType, Formula)>, EmissionError> {
    match (slot, anchor) {
        (ScaleAnchorSlot::Min, ScaleAnchor::Lowest)
        | (ScaleAnchorSlot::Max, ScaleAnchor::Highest) => Ok(None),
        (
            ScaleAnchorSlot::Min | ScaleAnchorSlot::Mid | ScaleAnchorSlot::Max,
            ScaleAnchor::Number { value },
        ) => Ok(Some((
            ConditionalFormatType::Number,
            format_excel_number_formula(*value)?,
        ))),
        (
            ScaleAnchorSlot::Min | ScaleAnchorSlot::Mid | ScaleAnchorSlot::Max,
            ScaleAnchor::Percentile { value },
        ) => Ok(Some((
            ConditionalFormatType::Percentile,
            format_scale_percentile_formula(table, rule_index, slot, *value)?,
        ))),
        (ScaleAnchorSlot::Min, ScaleAnchor::Highest)
        | (ScaleAnchorSlot::Max, ScaleAnchor::Lowest)
        | (ScaleAnchorSlot::Mid, ScaleAnchor::Lowest | ScaleAnchor::Highest) => {
            Err(ModelError::InvalidScaleAnchorSlot {
                table: table.id.clone(),
                rule_index,
                slot,
                anchor_kind: anchor.kind_name(),
            }
            .into())
        }
    }
}

/// Emits all value-based conditional formatting rules for `table` onto `worksheet`
/// in declaration priority order.
fn emit_table_conditional_formats(
    worksheet: &mut Worksheet,
    table: &TableSpec,
    layout_map: &LayoutMap,
    format_cache: &FormatCache,
) -> Result<(), EmissionError> {
    for (rule_index, cf) in table.conditional_formats.iter().enumerate() {
        let rects = resolve_conditional_format_rects(table, rule_index, cf, layout_map)?;
        let Some(&(first_r0, first_c0, first_r1, first_c1)) = rects.first() else {
            return Err(ModelError::EmptyConditionalFormatRows {
                table: table.id.clone(),
                rule_index,
            }
            .into());
        };
        let multi_range = if rects.len() > 1 {
            Some(
                rects
                    .iter()
                    .map(|&(r0, c0, r1, c1)| format_a1_rect(r0, c0, r1, c1))
                    .collect::<Vec<_>>()
                    .join(" "),
            )
        } else {
            None
        };

        match &cf.rule {
            ConditionalFormatRule::CellCompare {
                op,
                value,
                style,
                stop_if_true,
            } => {
                let threshold_formula = match value {
                    ThresholdValue::Number { value } => format_excel_number_formula(*value)?,
                    ThresholdValue::Text { value } => format_excel_text_formula(value),
                };
                let cell_rule = match op {
                    CellComparisonOp::Equal => {
                        ConditionalFormatCellRule::EqualTo(threshold_formula)
                    }
                    CellComparisonOp::NotEqual => {
                        ConditionalFormatCellRule::NotEqualTo(threshold_formula)
                    }
                    CellComparisonOp::GreaterThan => {
                        ConditionalFormatCellRule::GreaterThan(threshold_formula)
                    }
                    CellComparisonOp::GreaterThanOrEqual => {
                        ConditionalFormatCellRule::GreaterThanOrEqualTo(threshold_formula)
                    }
                    CellComparisonOp::LessThan => {
                        ConditionalFormatCellRule::LessThan(threshold_formula)
                    }
                    CellComparisonOp::LessThanOrEqual => {
                        ConditionalFormatCellRule::LessThanOrEqualTo(threshold_formula)
                    }
                };
                let mut cf_cell = ConditionalFormatCell::new()
                    .set_rule(cell_rule)
                    .set_format(format_cache.conditional_format_dxf(*style));
                if *stop_if_true {
                    cf_cell = cf_cell.set_stop_if_true(true);
                }
                if let Some(sqref) = multi_range {
                    cf_cell = cf_cell.set_multi_range(sqref);
                }
                worksheet
                    .add_conditional_format(first_r0, first_c0, first_r1, first_c1, &cf_cell)?;
            }
            ConditionalFormatRule::TwoColorScale {
                direction,
                min,
                max,
            } => {
                let (min_color, max_color) = format_cache.two_color_scale_colors(*direction);
                let mut scale = ConditionalFormat2ColorScale::new()
                    .set_minimum_color(min_color)
                    .set_maximum_color(max_color);

                if let Some((ty, formula)) =
                    resolve_scale_anchor(table, rule_index, ScaleAnchorSlot::Min, min)?
                {
                    scale = scale.set_minimum(ty, formula);
                }
                if let Some((ty, formula)) =
                    resolve_scale_anchor(table, rule_index, ScaleAnchorSlot::Max, max)?
                {
                    scale = scale.set_maximum(ty, formula);
                }
                if let Some(sqref) = multi_range {
                    scale = scale.set_multi_range(sqref);
                }
                worksheet.add_conditional_format(first_r0, first_c0, first_r1, first_c1, &scale)?;
            }
            ConditionalFormatRule::ThreeColorScale {
                direction,
                min,
                mid,
                max,
            } => {
                let (min_color, mid_color, max_color) =
                    format_cache.three_color_scale_colors(*direction);
                let mut scale = ConditionalFormat3ColorScale::new()
                    .set_minimum_color(min_color)
                    .set_midpoint_color(mid_color)
                    .set_maximum_color(max_color);

                if let Some((ty, formula)) =
                    resolve_scale_anchor(table, rule_index, ScaleAnchorSlot::Min, min)?
                {
                    scale = scale.set_minimum(ty, formula);
                }
                if let Some((ty, formula)) =
                    resolve_scale_anchor(table, rule_index, ScaleAnchorSlot::Mid, mid)?
                {
                    scale = scale.set_midpoint(ty, formula);
                }
                if let Some((ty, formula)) =
                    resolve_scale_anchor(table, rule_index, ScaleAnchorSlot::Max, max)?
                {
                    scale = scale.set_maximum(ty, formula);
                }
                if let Some(sqref) = multi_range {
                    scale = scale.set_multi_range(sqref);
                }
                worksheet.add_conditional_format(first_r0, first_c0, first_r1, first_c1, &scale)?;
            }
        }
    }

    Ok(())
}

/// Returns `true` when `s` would be misclassified by `rust_xlsxwriter::Formula::set_result`
/// as an unset default (`""`), numeric (`f64::from_str`, including `"NaN"`/`"inf"`), boolean, or error tag.
fn is_ambiguous_xlsx_formula_text(s: &str) -> bool {
    s.is_empty()
        || s.parse::<f64>().is_ok()
        || matches!(
            s,
            "TRUE"
                | "FALSE"
                | "#DIV/0!"
                | "#N/A"
                | "#NAME?"
                | "#NULL!"
                | "#NUM!"
                | "#REF!"
                | "#VALUE!"
                | "#GETTING_DATA"
        )
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
mod tests {
    use std::io::Read;

    use super::*;
    use crate::compiler::ir::expand_workbook;
    use crate::compiler::layout::LayoutPlanner;
    use crate::compiler::{Compiler, ir};
    use crate::model::id::TableId;
    use crate::model::manifest::SheetSpec;
    use crate::model::table::CellInput;

    fn read_zip_entry(buffer: &[u8], name: &str) -> String {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(buffer)).unwrap();
        let mut file = archive
            .by_name(name)
            .unwrap_or_else(|_| panic!("Failed to find zip entry: {name}"));
        let mut content = String::new();
        file.read_to_string(&mut content).unwrap();
        content
    }

    fn populate_table_cells(table: &mut TableSpec) {
        for row in &mut table.rows {
            if let RowSpec::Data(d) = row {
                for col in &table.columns {
                    if let ColumnSpec::Data(c) = col
                        && !d.cells.contains_key(&c.id)
                    {
                        if c.role.is_descriptor() {
                            d.cells
                                .insert(c.id.clone(), CellInput::string(d.id.as_str()));
                        } else {
                            d.cells.insert(c.id.clone(), CellInput::number(100.0));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn test_missing_coordinate_or_entity_diagnostics() {
        let mut table = TableSpec::new("DiagTable", "Diagnostics");
        table.columns.push(ColumnSpec::new("c1"));
        table.rows.push(RowSpec::new("r1"));
        populate_table_cells(&mut table);

        let manifest = ProjectManifest {
            model_name: "DiagModel".to_string(),
            theme: Default::default(),
            sheets: vec![SheetSpec {
                name: "ModelSheet".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: Default::default(),
                print: None,
                bands: SheetSpec::stacked_bands([TableId::from("DiagTable")]),
            }],
        };

        let theme = Theme::corporate_navy();
        let (sym, grid) = expand_workbook(&manifest, std::slice::from_ref(&table)).unwrap();
        let mut layout_map =
            LayoutPlanner::plan(&manifest, std::slice::from_ref(&table), &grid, &theme, None)
                .unwrap();
        let lowered_formulas = FormulaLowerer::lower_grid(&grid, &sym, &layout_map).unwrap();

        // 1. Missing cell coordinate returns MissingCell
        let removed_cell_id = CellId::new("DiagTable", "r1", "c1");
        layout_map.cells.shift_remove(&removed_cell_id);

        let emit_res = WorkbookEmitter::emit_to_buffer(
            &manifest,
            std::slice::from_ref(&table),
            &sym,
            &grid,
            &layout_map,
            &lowered_formulas,
            &theme,
            None,
            &EmissionOptions::default(),
        );
        assert!(matches!(
            emit_res,
            Err(EmissionError::MissingCell { cell }) if cell == removed_cell_id
        ));

        // 2. Missing table placement returns MissingTable
        let mut layout_map2 =
            LayoutPlanner::plan(&manifest, std::slice::from_ref(&table), &grid, &theme, None)
                .unwrap();
        layout_map2.tables.shift_remove(&TableId::from("DiagTable"));

        let emit_res2 = WorkbookEmitter::emit_to_buffer(
            &manifest,
            std::slice::from_ref(&table),
            &sym,
            &grid,
            &layout_map2,
            &lowered_formulas,
            &theme,
            None,
            &EmissionOptions::default(),
        );
        assert!(matches!(
            emit_res2,
            Err(EmissionError::MissingTable { table }) if table == TableId::from("DiagTable")
        ));

        // 3. Missing sheet layout returns MissingSheet
        let mut layout_map3 =
            LayoutPlanner::plan(&manifest, std::slice::from_ref(&table), &grid, &theme, None)
                .unwrap();
        layout_map3
            .sheets
            .shift_remove(&SheetId::from("ModelSheet"));

        let emit_res3 = WorkbookEmitter::emit_to_buffer(
            &manifest,
            std::slice::from_ref(&table),
            &sym,
            &grid,
            &layout_map3,
            &lowered_formulas,
            &theme,
            None,
            &EmissionOptions::default(),
        );
        assert!(matches!(
            emit_res3,
            Err(EmissionError::MissingSheet { sheet }) if sheet == SheetId::from("ModelSheet")
        ));

        // 4. Missing grid cell returns MissingCell
        let full_layout =
            LayoutPlanner::plan(&manifest, std::slice::from_ref(&table), &grid, &theme, None)
                .unwrap();
        let empty_grid = CellGrid::new();
        let emit_res4 = WorkbookEmitter::emit_to_buffer(
            &manifest,
            std::slice::from_ref(&table),
            &sym,
            &empty_grid,
            &full_layout,
            &lowered_formulas,
            &theme,
            None,
            &EmissionOptions::default(),
        );
        assert!(matches!(
            emit_res4,
            Err(EmissionError::MissingCell { cell }) if cell == removed_cell_id
        ));

        // 5. Missing lowered formula or evaluated entry for a formula cell returns EmissionError
        let mut formula_table = TableSpec::new("DiagTable", "Diagnostics");
        formula_table.columns.push(ColumnSpec::new("c1"));
        formula_table
            .rows
            .push(RowSpec::new("r1").with_cell("c1", CellInput::formula("1 + 1")));
        let (formula_sym, formula_grid) =
            ir::expand_workbook(&manifest, std::slice::from_ref(&formula_table)).unwrap();
        let formula_layout = LayoutPlanner::plan(
            &manifest,
            std::slice::from_ref(&formula_table),
            &formula_grid,
            &theme,
            None,
        )
        .unwrap();
        let formula_lowered =
            FormulaLowerer::lower_grid(&formula_grid, &formula_sym, &formula_layout).unwrap();
        let empty_lowered = LoweredFormulaMap::new();
        let empty_eval = EvaluatedModel::new(
            indexmap::IndexMap::new(),
            indexmap::IndexMap::new(),
            formula_sym.clone(),
        );

        // Missing lowered formula in live mode
        let emit_res5 = WorkbookEmitter::emit_to_buffer(
            &manifest,
            std::slice::from_ref(&formula_table),
            &formula_sym,
            &formula_grid,
            &formula_layout,
            &empty_lowered,
            &theme,
            None,
            &EmissionOptions::default(),
        );
        assert!(matches!(
            emit_res5,
            Err(EmissionError::MissingFormula { cell }) if cell == removed_cell_id
        ));

        // Missing evaluated cell in live cached mode when evaluated model is supplied
        let emit_res6 = WorkbookEmitter::emit_to_buffer(
            &manifest,
            std::slice::from_ref(&formula_table),
            &formula_sym,
            &formula_grid,
            &formula_layout,
            &formula_lowered,
            &theme,
            Some(&empty_eval),
            &EmissionOptions::default(),
        );
        assert!(matches!(
            emit_res6,
            Err(EmissionError::MissingEvaluatedCell { cell }) if cell == removed_cell_id
        ));

        // Missing evaluated cell in values_only mode
        let emit_res7 = WorkbookEmitter::emit_to_buffer(
            &manifest,
            std::slice::from_ref(&formula_table),
            &formula_sym,
            &formula_grid,
            &formula_layout,
            &formula_lowered,
            &theme,
            Some(&empty_eval),
            &EmissionOptions::default().with_values_only(true),
        );
        assert!(matches!(
            emit_res7,
            Err(EmissionError::MissingEvaluatedCell { cell }) if cell == removed_cell_id
        ));

        // 6. Cleared or truncated placement.col_spans fails fast with MissingTable
        let mut cleared_spans_layout =
            LayoutPlanner::plan(&manifest, std::slice::from_ref(&table), &grid, &theme, None)
                .unwrap();
        cleared_spans_layout
            .tables
            .get_mut(&TableId::from("DiagTable"))
            .unwrap()
            .col_spans
            .clear();
        let emit_res8 = WorkbookEmitter::emit_to_buffer(
            &manifest,
            std::slice::from_ref(&table),
            &sym,
            &grid,
            &cleared_spans_layout,
            &lowered_formulas,
            &theme,
            None,
            &EmissionOptions::default(),
        );
        assert!(matches!(
            emit_res8,
            Err(EmissionError::MissingTable { table }) if table == TableId::from("DiagTable")
        ));

        let mut two_col_table = TableSpec::new("DiagTable", "Diagnostics");
        two_col_table
            .columns
            .push(ColumnSpec::descriptor("item", "Item").with_group("Group"));
        two_col_table
            .columns
            .push(ColumnSpec::new("c1").with_group("Group").with_header("C1"));
        two_col_table.rows.push(
            RowSpec::new("r1")
                .with_cell("item", "Row")
                .with_cell("c1", 1.0),
        );
        let (two_sym, two_grid) =
            ir::expand_workbook(&manifest, std::slice::from_ref(&two_col_table)).unwrap();
        let mut truncated_spans_layout = LayoutPlanner::plan(
            &manifest,
            std::slice::from_ref(&two_col_table),
            &two_grid,
            &theme,
            None,
        )
        .unwrap();
        let two_lowered =
            FormulaLowerer::lower_grid(&two_grid, &two_sym, &truncated_spans_layout).unwrap();
        truncated_spans_layout
            .tables
            .get_mut(&TableId::from("DiagTable"))
            .unwrap()
            .col_spans
            .truncate(1);
        let emit_res9 = WorkbookEmitter::emit_to_buffer(
            &manifest,
            std::slice::from_ref(&two_col_table),
            &two_sym,
            &two_grid,
            &truncated_spans_layout,
            &two_lowered,
            &theme,
            None,
            &EmissionOptions::default(),
        );
        assert!(matches!(
            emit_res9,
            Err(EmissionError::MissingTable { table }) if table == TableId::from("DiagTable")
        ));
    }

    #[test]
    fn test_synthetic_negative_zero_evaluated_values_only_normalization() {
        let mut table = TableSpec::new("NegZeroTable", "Negative Zero Normalization");
        table
            .columns
            .push(ColumnSpec::new("val").with_header("Value"));
        table
            .rows
            .push(RowSpec::new("lit_neg_zero").with_cell("val", CellInput::number(-0.0)));
        table.rows.push(RowSpec::new("expr_neg_zero").with_cell(
            "val",
            CellInput::formula("-1 * NegZeroTable[\"lit_neg_zero\", @col]"),
        ));

        let manifest = ProjectManifest {
            model_name: "NegZeroModel".to_string(),
            theme: Default::default(),
            sheets: vec![SheetSpec {
                name: "Sheet1".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: Default::default(),
                print: None,
                bands: SheetSpec::stacked_bands([TableId::from("NegZeroTable")]),
            }],
        };

        let compiled = Compiler::compile(&manifest, std::slice::from_ref(&table)).unwrap();
        let mut raw_values = indexmap::IndexMap::new();
        raw_values.insert(
            CellId::new("NegZeroTable", "lit_neg_zero", "val"),
            CellValue::Number(-0.0),
        );
        raw_values.insert(
            CellId::new("NegZeroTable", "expr_neg_zero", "val"),
            CellValue::Number(-0.0),
        );
        let raw_eval = EvaluatedModel::new(
            raw_values,
            compiled.evaluated.cell_types().clone(),
            compiled.symbol_table.clone(),
        );
        let values_buf = WorkbookEmitter::emit_to_buffer(
            &manifest,
            &[table],
            &compiled.symbol_table,
            &compiled.grid,
            &compiled.layout_map,
            &compiled.lowered_map,
            &compiled.theme,
            Some(&raw_eval),
            &EmissionOptions::default().with_values_only(true),
        )
        .unwrap();
        let values_xml = read_zip_entry(&values_buf, "xl/worksheets/sheet1.xml");
        assert!(
            !values_xml.contains("<v>-0</v>") && !values_xml.contains("<v>-0.0</v>"),
            "values_only worksheet XML must normalize -0.0 to positive zero: {values_xml}"
        );
        assert!(values_xml.contains("<v>0.0</v>"));
    }

    #[test]
    fn test_synthetic_non_finite_evaluated_and_literal_fallback_guards() {
        let mut num_table = TableSpec::new("NanTable", "NaN");
        num_table.columns.push(ColumnSpec::new("val"));
        num_table.rows.push(RowSpec::new("r1").with_expr("1 + 1"));
        let nan_manifest = ProjectManifest {
            model_name: "NanModel".to_string(),
            theme: Default::default(),
            sheets: vec![SheetSpec {
                name: "Sheet1".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: true,
                layout: Default::default(),
                print: None,
                bands: SheetSpec::stacked_bands([TableId::from("NanTable")]),
            }],
        };
        let nan_compiled =
            Compiler::compile(&nan_manifest, std::slice::from_ref(&num_table)).unwrap();
        let mut bad_values = indexmap::IndexMap::new();
        bad_values.insert(
            CellId::new("NanTable", "r1", "val"),
            CellValue::Number(f64::NAN),
        );
        let bad_eval = EvaluatedModel::new(
            bad_values,
            nan_compiled.evaluated.cell_types().clone(),
            nan_compiled.symbol_table.clone(),
        );
        for opts in [
            EmissionOptions::default(),
            EmissionOptions::default().with_values_only(true),
            EmissionOptions::default().with_omit_formula_cache(true),
        ] {
            assert!(
                WorkbookEmitter::emit_to_buffer(
                    &nan_manifest,
                    std::slice::from_ref(&num_table),
                    &nan_compiled.symbol_table,
                    &nan_compiled.grid,
                    &nan_compiled.layout_map,
                    &nan_compiled.lowered_map,
                    &nan_compiled.theme,
                    Some(&bad_eval),
                    &opts,
                )
                .is_err()
            );
        }

        // Unevaluated literal fallback with non-finite ValueLiteral::Number also fails
        let mut nan_lit_grid = nan_compiled.grid.clone();
        nan_lit_grid
            .get_mut(&CellId::new("NanTable", "r1", "val"))
            .unwrap()
            .payload = CellPayload::Literal(ValueLiteral::Number(f64::NAN));
        assert!(
            WorkbookEmitter::emit_to_buffer(
                &nan_manifest,
                &[num_table],
                &nan_compiled.symbol_table,
                &nan_lit_grid,
                &nan_compiled.layout_map,
                &nan_compiled.lowered_map,
                &nan_compiled.theme,
                None,
                &EmissionOptions::default(),
            )
            .is_err()
        );
    }
}
