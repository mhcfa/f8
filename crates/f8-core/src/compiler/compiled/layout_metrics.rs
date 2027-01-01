//! Shared Pass 5 geometry, print, subtitle, header-group, and column-width/alignment metrics.
//!
//! Single source of truth consumed by both `diagnostics` and `markdown.rs` (`to_markdown("layout")`).

use std::borrow::Cow;
use std::collections::BTreeMap;

use indexmap::IndexMap;

use crate::compiler::compiled::CompiledModel;
use crate::compiler::ir::id::CellId;
use crate::compiler::layout::{
    GridCellDemand, HeaderCellContent, PrintArea, SheetLayout, SheetPrintLayout, TablePlacement,
    auto_col_width_from_chars, auto_header_chars, grid_base_width, measure_auto_cell_demand,
    measure_grid_cell_demand, required_header_width, resolve_header_tiers, round2,
};
use crate::model::id::{ColId, SheetId, TableId};
use crate::model::manifest::{SheetLayoutSpec, SheetSpec};
use crate::model::print::PrintFitMode;
use crate::model::table::{AxisRole, ColumnSpec, DataColumnSpec, RowSpec, TableSpec};
use crate::model::{contains_line_break, display_width, split_line_breaks};
use crate::value::CellValue;

pub(crate) const WIDTH_EPS: f64 = 1e-9;
pub(crate) const LOW_SCALE_THRESHOLD_PCT: u32 = 60;
pub(crate) const PAGE_OVERFLOW_THRESHOLD: f64 = 0.95;
pub(crate) const SINGLE_TABLE_ORPHAN_TAIL_MAX_PAGES: f64 = 1.25;

const POINTS_PER_INCH: f64 = 72.0;
const NORMAL_COL_CHAR_PT: f64 = 5.25;
const DEFAULT_ROW_HEIGHT_PT: f64 = 15.0;
const LINE_HEIGHT_RATIO: f64 = 1.35;
const WRAP_CHAR_WIDTH_RATIO: f64 = 0.50;
const WRAP_ROW_PADDING_PT: f64 = 2.0;

#[derive(Clone, Copy)]
pub(crate) struct PlacedTable<'a> {
    pub(crate) table: &'a TableSpec,
    pub(crate) placement: &'a TablePlacement,
}

pub(crate) struct RenderedLane<'a> {
    pub(crate) table_gap: Option<u32>,
    pub(crate) min_col: u32,
    pub(crate) max_col: u32,
    pub(crate) min_row: u32,
    pub(crate) max_row: u32,
    pub(crate) tables: Vec<PlacedTable<'a>>,
}

pub(crate) struct RenderedBand<'a> {
    pub(crate) min_row: u32,
    pub(crate) max_row: u32,
    pub(crate) min_col: u32,
    pub(crate) max_col: u32,
    pub(crate) page_break_before: bool,
    pub(crate) lanes: Vec<RenderedLane<'a>>,
}

pub(crate) struct SheetGeometry<'a> {
    pub(crate) sheet_spec: &'a SheetSpec,
    pub(crate) sheet_layout: Option<&'a SheetLayout>,
    pub(crate) bands: Vec<RenderedBand<'a>>,
    pub(crate) placed_tables: Vec<PlacedTable<'a>>,
    pub(crate) min_col: u32,
    pub(crate) max_col: u32,
    pub(crate) min_row: u32,
    pub(crate) max_row: u32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct PrintPageGroupMetrics {
    pub(crate) group_num: usize,
    pub(crate) group_rows: u32,
    pub(crate) band_count: usize,
    pub(crate) table_count: usize,
    pub(crate) est_pages: f64,
    pub(crate) group_wraps: usize,
}

impl PrintPageGroupMetrics {
    #[must_use]
    pub(crate) fn is_geometry_overflow(&self) -> bool {
        self.est_pages > PAGE_OVERFLOW_THRESHOLD
    }

    #[must_use]
    pub(crate) fn is_diagnostic_overflow(&self) -> bool {
        self.is_geometry_overflow()
            && (self.band_count > 1
                || self.table_count > 1
                || self.est_pages <= SINGLE_TABLE_ORPHAN_TAIL_MAX_PAGES)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum PrintFitMetrics {
    FitWidth {
        est_pct: u32,
        groups: Vec<PrintPageGroupMetrics>,
    },
    FitPage {
        est_pct: u32,
        h_pct: u32,
        v_pct: u32,
        total_wraps: usize,
    },
}

impl PrintFitMetrics {
    #[must_use]
    pub(crate) const fn est_pct(&self) -> u32 {
        match self {
            Self::FitWidth { est_pct, .. } | Self::FitPage { est_pct, .. } => *est_pct,
        }
    }

    #[must_use]
    pub(crate) const fn is_low_scale(&self) -> bool {
        self.est_pct() < LOW_SCALE_THRESHOLD_PCT
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SubtitleOverflowMetric<'a> {
    pub(crate) table_id: &'a TableId,
    pub(crate) max_chars: usize,
    pub(crate) required_width: f64,
    pub(crate) available_runway_width: f64,
    pub(crate) runway_end_col: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct HeaderGroupClipMetric<'a> {
    pub(crate) table_id: &'a TableId,
    pub(crate) label: &'a str,
    pub(crate) phys_start: u32,
    pub(crate) phys_end: u32,
    pub(crate) required_width: f64,
    pub(crate) available_width: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GridMeasureTextInflationMetric {
    pub(crate) cell_id: CellId,
    pub(crate) required_width: f64,
    pub(crate) non_text_floor_width: f64,
    pub(crate) uniform_width: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct AutoMixedColumnRoleMetric<'a> {
    pub(crate) phys_col: u32,
    pub(crate) final_width: f64,
    pub(crate) measure_only_width: f64,
    pub(crate) descriptor_cols: Vec<(&'a TableId, &'a ColId)>,
    pub(crate) measure_cols: Vec<(&'a TableId, &'a ColId)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StackedColumnMisalignmentMetric<'a> {
    pub(crate) table_id: &'a TableId,
    pub(crate) reference_table_id: &'a TableId,
    pub(crate) mismatched_cols: Vec<(&'a ColId, u32, u32)>,
}

#[must_use]
pub(crate) fn normalize_inline_text(text: &str) -> String {
    text.replace("\r\n", " ").replace(['\r', '\n'], " ")
}

/// Formats `content` as a CommonMark 0.31.2 Section 6.1 inline code span.
///
/// Normalizes `\r\n`, `\r`, and `\n` to single ASCII spaces first, selects a backtick fence
/// strictly longer than the longest internal backtick run, and applies symmetric single-space
/// padding iff the normalized text starts/ends with `` ` `` or has paired leading and trailing
/// ASCII spaces around non-space content.
#[must_use]
pub(crate) fn format_code_span(content: &str) -> String {
    let normalized: Cow<'_, str> = if contains_line_break(content) {
        Cow::Owned(normalize_inline_text(content))
    } else {
        Cow::Borrowed(content)
    };

    let mut max_run = 0usize;
    let mut cur_run = 0usize;
    for byte in normalized.bytes() {
        if byte == b'`' {
            cur_run += 1;
            if cur_run > max_run {
                max_run = cur_run;
            }
        } else {
            cur_run = 0;
        }
    }

    let fence_len = max_run + 1;
    let needs_padding = normalized.starts_with('`')
        || normalized.ends_with('`')
        || (normalized.starts_with(' ')
            && normalized.ends_with(' ')
            && normalized.bytes().any(|b| b != b' '));

    let extra = usize::from(needs_padding) * 2;
    let mut out = String::with_capacity(fence_len * 2 + normalized.len() + extra);
    for _ in 0..fence_len {
        out.push('`');
    }
    if needs_padding {
        out.push(' ');
    }
    out.push_str(&normalized);
    if needs_padding {
        out.push(' ');
    }
    for _ in 0..fence_len {
        out.push('`');
    }
    out
}

#[must_use]
pub(crate) fn max_subtitle_chars(subtitles: &[String]) -> usize {
    subtitles
        .iter()
        .map(|s| display_width(&normalize_inline_text(s)))
        .max()
        .unwrap_or(0)
}

#[must_use]
pub(crate) fn subtitle_required_width(
    subtitles: &[String],
    char_width_multiplier: f64,
) -> (usize, f64) {
    let max_chars = max_subtitle_chars(subtitles);
    let sub_w = round2(max_chars as f64 * char_width_multiplier);
    (max_chars, sub_w)
}

#[must_use]
pub(crate) fn col_width_at(
    model: &CompiledModel,
    sheet_layout: Option<&SheetLayout>,
    col: u32,
) -> f64 {
    sheet_layout
        .and_then(|sl| sl.col_widths.get(&col).copied())
        .unwrap_or(model.theme.metrics.gutter_col_width)
}

#[must_use]
pub(crate) fn range_width(
    model: &CompiledModel,
    sheet_layout: Option<&SheetLayout>,
    start_col: u32,
    end_col: u32,
) -> f64 {
    let mut total = 0.0;
    for col in start_col..=end_col {
        total += col_width_at(model, sheet_layout, col);
    }
    round2(total)
}

#[must_use]
pub(crate) fn collect_wrap_counts(model: &CompiledModel) -> IndexMap<&TableId, usize> {
    let mut counts: IndexMap<&TableId, usize> = IndexMap::new();
    for (cell_id, coord) in &model.layout_map.cells {
        if coord.wrap_text {
            *counts.entry(&cell_id.table).or_insert(0) += 1;
        }
    }
    counts
}

#[must_use]
pub(crate) fn build_sheet_geometry<'a>(
    model: &'a CompiledModel,
    sheet_spec: &'a SheetSpec,
) -> SheetGeometry<'a> {
    let mut rendered_bands: Vec<RenderedBand<'a>> = Vec::new();
    let mut placed_tables: Vec<PlacedTable<'a>> = Vec::new();

    for band_spec in &sheet_spec.bands {
        let mut rendered_lanes: Vec<RenderedLane<'a>> = Vec::new();
        for lane_spec in &band_spec.lanes {
            let mut lane_tables: Vec<PlacedTable<'a>> = Vec::new();
            for tid in &lane_spec.tables {
                if let (Some(table), Some(placement)) =
                    (model.tables.get(tid), model.layout_map.get_table(tid))
                {
                    let pt = PlacedTable { table, placement };
                    lane_tables.push(pt);
                    placed_tables.push(pt);
                }
            }
            if lane_tables.is_empty() {
                continue;
            }
            let mut min_col = u32::MAX;
            let mut max_col = 0u32;
            let mut min_row = u32::MAX;
            let mut max_row = 0u32;
            for pt in &lane_tables {
                min_col = min_col.min(pt.placement.start_col);
                max_col = max_col.max(pt.placement.end_col);
                min_row = min_row.min(pt.placement.start_row);
                max_row = max_row.max(pt.placement.end_row);
            }
            rendered_lanes.push(RenderedLane {
                table_gap: lane_spec.table_gap,
                min_col,
                max_col,
                min_row,
                max_row,
                tables: lane_tables,
            });
        }
        if rendered_lanes.is_empty() {
            continue;
        }
        let mut min_row = u32::MAX;
        let mut max_row = 0u32;
        let mut min_col = u32::MAX;
        let mut max_col = 0u32;
        for lane in &rendered_lanes {
            min_row = min_row.min(lane.min_row);
            max_row = max_row.max(lane.max_row);
            min_col = min_col.min(lane.min_col);
            max_col = max_col.max(lane.max_col);
        }
        rendered_bands.push(RenderedBand {
            min_row,
            max_row,
            min_col,
            max_col,
            page_break_before: band_spec.page_break_before,
            lanes: rendered_lanes,
        });
    }

    let sheet_id = SheetId::from(sheet_spec.name.as_str());
    let sheet_layout = model.layout_map.get_sheet(&sheet_id);

    let (min_col, max_col, min_row, max_row) = if placed_tables.is_empty() {
        (0, 0, 0, 0)
    } else {
        let mut min_col = u32::MAX;
        let mut max_col = 0u32;
        let mut min_row = u32::MAX;
        let mut max_row = 0u32;
        for pt in &placed_tables {
            min_col = min_col.min(pt.placement.start_col);
            max_col = max_col.max(pt.placement.end_col);
            min_row = min_row.min(pt.placement.start_row);
            max_row = max_row.max(pt.placement.end_row);
        }
        (min_col, max_col, min_row, max_row)
    };

    SheetGeometry {
        sheet_spec,
        sheet_layout,
        bands: rendered_bands,
        placed_tables,
        min_col,
        max_col,
        min_row,
        max_row,
    }
}

fn estimate_single_line_row_height_pt(font_size: f64) -> f64 {
    (font_size * LINE_HEIGHT_RATIO).max(DEFAULT_ROW_HEIGHT_PT)
}

fn col_width_to_points(w: f64) -> f64 {
    if w <= 0.0 {
        0.0
    } else if w < 1.0 {
        w * 9.0
    } else {
        w * NORMAL_COL_CHAR_PT + 3.75
    }
}

fn estimate_multiline_row_height_pt(font_size: f64, lines: usize) -> f64 {
    let single_line_h = estimate_single_line_row_height_pt(font_size);
    if lines > 1 {
        ((lines as f64) * (font_size * LINE_HEIGHT_RATIO) + WRAP_ROW_PADDING_PT).max(single_line_h)
    } else {
        single_line_h
    }
}

fn estimate_wrapped_cell_lines(text: &str, col_width: f64, indent: u8, font_size: f64) -> usize {
    let inner_pt = col_width.max(0.0) * NORMAL_COL_CHAR_PT;
    let char_pt = (font_size * WRAP_CHAR_WIDTH_RATIO).max(1.0);
    let chars_per_line = (inner_pt / char_pt - f64::from(indent) * 2.0).max(1.0);

    let mut total_lines = 0usize;
    for segment in split_line_breaks(text) {
        let seg_chars = display_width(segment);
        let seg_lines = if seg_chars == 0 {
            1
        } else {
            ((seg_chars as f64) / chars_per_line).ceil() as usize
        };
        total_lines = total_lines.saturating_add(seg_lines.max(1));
    }
    total_lines.max(1)
}

fn estimate_table_row_height_pt(
    model: &CompiledModel,
    sheet_layout: Option<&SheetLayout>,
    pt: PlacedTable<'_>,
    row: u32,
    table_has_wraps: bool,
) -> f64 {
    let typo = &model.theme.typography;
    let p = pt.placement;
    if p.title_row == Some(row) {
        estimate_single_line_row_height_pt(typo.title_size)
    } else if p
        .subtitle_row_range
        .is_some_and(|(s, e)| row >= s && row <= e)
    {
        estimate_single_line_row_height_pt(typo.subtitle_size)
    } else if let Some((h_start, h_end)) = p.header_row_range
        && row >= h_start
        && row <= h_end
    {
        let has_group = pt.table.columns.iter().any(|c| c.group().is_some());
        let base_font = if row == h_start && has_group {
            typo.super_header_size
        } else {
            typo.col_header_size
        };
        let mut row_h = estimate_single_line_row_height_pt(base_font);

        if let Some(tiers) = resolve_header_tiers(pt.table, p)
            && let Some(tier) = tiers.iter().find(|t| t.physical_row == row)
        {
            let mut active_group: Option<(&str, u32, u32)> = None;
            let flush_group = |run: &mut Option<(&str, u32, u32)>, row_h: &mut f64| {
                if let Some((label, phys_start, phys_end)) = run.take()
                    && contains_line_break(label)
                {
                    let banner_w = range_width(model, sheet_layout, phys_start, phys_end);
                    let lines =
                        estimate_wrapped_cell_lines(label, banner_w, 0, typo.super_header_size);
                    *row_h = (*row_h).max(estimate_multiline_row_height_pt(
                        typo.super_header_size,
                        lines,
                    ));
                }
            };

            for cell in &tier.cells {
                match cell.content {
                    HeaderCellContent::GroupBannerAnchor { label, .. } => {
                        flush_group(&mut active_group, &mut row_h);
                        active_group = Some((label, cell.phys_start, cell.phys_end));
                    }
                    HeaderCellContent::GroupBannerContinuation { .. } => {
                        if let Some((_, _, end)) = &mut active_group {
                            *end = cell.phys_end;
                        }
                    }
                    HeaderCellContent::Gutter => {
                        flush_group(&mut active_group, &mut row_h);
                    }
                    HeaderCellContent::ColumnHeader { label, .. } => {
                        flush_group(&mut active_group, &mut row_h);
                        if let Some(text) = label
                            && contains_line_break(text)
                        {
                            let span_w =
                                range_width(model, sheet_layout, cell.phys_start, cell.phys_end);
                            let lines =
                                estimate_wrapped_cell_lines(text, span_w, 0, typo.col_header_size);
                            row_h = row_h.max(estimate_multiline_row_height_pt(
                                typo.col_header_size,
                                lines,
                            ));
                        }
                    }
                }
            }
            flush_group(&mut active_group, &mut row_h);
        }

        row_h
    } else if row >= p.body_row_range.0 && row <= p.body_row_range.1 {
        let local_idx = (row - p.body_row_range.0) as usize;
        match pt.table.rows.get(local_idx) {
            Some(RowSpec::SectionHeader(_)) => {
                estimate_single_line_row_height_pt(typo.section_header_size)
            }
            Some(RowSpec::Data(data_row)) => {
                let single_line_h = estimate_single_line_row_height_pt(typo.data_size);
                if !table_has_wraps {
                    return single_line_h;
                }
                let mut max_lines = 1usize;
                for col_spec in &pt.table.columns {
                    let ColumnSpec::Data(data_col) = col_spec else {
                        continue;
                    };
                    let cell_id = CellId::new(
                        pt.table.id.clone(),
                        data_row.id.clone(),
                        data_col.id.clone(),
                    );
                    let Some(coord) = model.layout_map.cells.get(&cell_id) else {
                        continue;
                    };
                    if !coord.wrap_text {
                        continue;
                    }
                    if let Some(CellValue::Text(text)) = model.evaluated.get_cell(&cell_id) {
                        let col_w = col_width_at(model, sheet_layout, coord.col);
                        let lines =
                            estimate_wrapped_cell_lines(text, col_w, coord.indent, typo.data_size);
                        max_lines = max_lines.max(lines);
                    }
                }
                estimate_multiline_row_height_pt(typo.data_size, max_lines)
            }
            Some(RowSpec::Gutter) | None => DEFAULT_ROW_HEIGHT_PT,
        }
    } else {
        DEFAULT_ROW_HEIGHT_PT
    }
}

fn estimate_rows_height_pt(
    model: &CompiledModel,
    sheet_layout: Option<&SheetLayout>,
    min_row: u32,
    max_row: u32,
    tables: &[PlacedTable<'_>],
    wrap_counts: &IndexMap<&TableId, usize>,
) -> f64 {
    let mut total = 0.0;
    for row in min_row..=max_row {
        let mut row_h: Option<f64> = None;
        for &pt in tables {
            if row >= pt.placement.start_row && row <= pt.placement.end_row {
                let has_wraps = wrap_counts.get(&pt.table.id).copied().unwrap_or(0) > 0;
                let h = estimate_table_row_height_pt(model, sheet_layout, pt, row, has_wraps);
                row_h = Some(row_h.map_or(h, |cur| cur.max(h)));
            }
        }
        total += row_h.unwrap_or(DEFAULT_ROW_HEIGHT_PT);
    }
    total
}

#[must_use]
pub(crate) fn compute_sheet_print_metrics(
    model: &CompiledModel,
    geom: &SheetGeometry<'_>,
    print_layout: &SheetPrintLayout,
    area: PrintArea,
    wrap_counts: &IndexMap<&TableId, usize>,
) -> PrintFitMetrics {
    let spec = &print_layout.spec;
    let (printable_w_in, printable_h_in) = spec.paper_size.printable_size_inches(spec.orientation);
    let printable_w_pt = printable_w_in * POINTS_PER_INCH;
    let printable_h_pt = printable_h_in * POINTS_PER_INCH;

    let content_w_pt: f64 = (area.first_col..=area.last_col)
        .map(|col| col_width_to_points(col_width_at(model, geom.sheet_layout, col)))
        .sum();
    let h_scale = if content_w_pt > 0.0 {
        (printable_w_pt / content_w_pt).min(1.0)
    } else {
        1.0
    };

    match spec.fit {
        PrintFitMode::FitWidth => {
            let est_scale = h_scale;
            let est_pct = (est_scale * 100.0).round() as u32;

            let mut groups: Vec<Vec<&RenderedBand<'_>>> = Vec::new();
            for (band_idx, band) in geom.bands.iter().enumerate() {
                if band_idx == 0 || band.page_break_before {
                    groups.push(vec![band]);
                } else if let Some(last_group) = groups.last_mut() {
                    last_group.push(band);
                }
            }

            let mut page_groups = Vec::with_capacity(groups.len());
            for (group_idx, group) in groups.iter().enumerate() {
                let group_num = group_idx + 1;
                let group_min_row = group
                    .iter()
                    .map(|b| b.min_row)
                    .min()
                    .unwrap_or(area.first_row);
                let group_max_row = group
                    .iter()
                    .map(|b| b.max_row)
                    .max()
                    .unwrap_or(area.last_row);
                let group_rows = group_max_row
                    .saturating_sub(group_min_row)
                    .saturating_add(1);
                let group_tables: Vec<PlacedTable<'_>> = group
                    .iter()
                    .flat_map(|b| b.lanes.iter())
                    .flat_map(|l| l.tables.iter().copied())
                    .collect();
                let group_h_pt = estimate_rows_height_pt(
                    model,
                    geom.sheet_layout,
                    group_min_row,
                    group_max_row,
                    &group_tables,
                    wrap_counts,
                );
                let est_pages = round2((group_h_pt * est_scale) / printable_h_pt);
                let group_wraps: usize = group_tables
                    .iter()
                    .map(|pt| wrap_counts.get(&pt.table.id).copied().unwrap_or(0))
                    .sum();
                page_groups.push(PrintPageGroupMetrics {
                    group_num,
                    group_rows,
                    band_count: group.len(),
                    table_count: group_tables.len(),
                    est_pages,
                    group_wraps,
                });
            }

            PrintFitMetrics::FitWidth {
                est_pct,
                groups: page_groups,
            }
        }
        PrintFitMode::FitPage => {
            let total_h_pt = estimate_rows_height_pt(
                model,
                geom.sheet_layout,
                area.first_row,
                area.last_row,
                &geom.placed_tables,
                wrap_counts,
            );
            let v_scale = if total_h_pt > 0.0 {
                (printable_h_pt / total_h_pt).min(1.0)
            } else {
                1.0
            };
            let est_scale = h_scale.min(v_scale);
            let est_pct = (est_scale * 100.0).round() as u32;
            let h_pct = (h_scale * 100.0).round() as u32;
            let v_pct = (v_scale * 100.0).round() as u32;
            let total_wraps: usize = geom
                .placed_tables
                .iter()
                .map(|pt| wrap_counts.get(&pt.table.id).copied().unwrap_or(0))
                .sum();

            PrintFitMetrics::FitPage {
                est_pct,
                h_pct,
                v_pct,
                total_wraps,
            }
        }
    }
}

#[must_use]
pub(crate) fn collect_subtitle_overflows<'a>(
    model: &'a CompiledModel,
    geom: &'a SheetGeometry<'a>,
) -> Vec<SubtitleOverflowMetric<'a>> {
    let mut overflows = Vec::new();
    let mult = model.theme.metrics.char_width_multiplier;

    for band in &geom.bands {
        for (lane_idx, lane) in band.lanes.iter().enumerate() {
            let runway_end_col = band
                .lanes
                .get(lane_idx + 1)
                .map_or(geom.max_col, |next_lane| {
                    next_lane.min_col.saturating_sub(1)
                });
            for pt in &lane.tables {
                if pt.table.subtitles.is_empty() {
                    continue;
                }
                let (max_chars, required_width) =
                    subtitle_required_width(&pt.table.subtitles, mult);
                let end_col = runway_end_col.max(pt.placement.start_col);
                let available_runway_width =
                    range_width(model, geom.sheet_layout, pt.placement.start_col, end_col);
                if required_width > available_runway_width + WIDTH_EPS {
                    overflows.push(SubtitleOverflowMetric {
                        table_id: &pt.table.id,
                        max_chars,
                        required_width,
                        available_runway_width,
                        runway_end_col: end_col,
                    });
                }
            }
        }
    }

    overflows
}

#[must_use]
pub(crate) fn collect_header_group_clips<'a>(
    model: &'a CompiledModel,
    geom: &'a SheetGeometry<'a>,
) -> Vec<HeaderGroupClipMetric<'a>> {
    let mut clips = Vec::new();

    for pt in &geom.placed_tables {
        let Some(tiers) = resolve_header_tiers(pt.table, pt.placement) else {
            continue;
        };
        let Some(tier0) = tiers.first() else {
            continue;
        };

        let mut active_run: Option<(&'a str, u32, u32)> = None;
        let flush_run = |run: &mut Option<(&'a str, u32, u32)>,
                         out: &mut Vec<HeaderGroupClipMetric<'a>>| {
            if let Some((label, phys_start, phys_end)) = run.take() {
                let required_width = required_header_width(label, &model.theme.metrics);
                let available_width = range_width(model, geom.sheet_layout, phys_start, phys_end);
                if required_width > available_width + WIDTH_EPS {
                    out.push(HeaderGroupClipMetric {
                        table_id: &pt.table.id,
                        label,
                        phys_start,
                        phys_end,
                        required_width,
                        available_width,
                    });
                }
            }
        };

        for cell in &tier0.cells {
            match cell.content {
                HeaderCellContent::GroupBannerAnchor { label, .. } => {
                    flush_run(&mut active_run, &mut clips);
                    active_run = Some((label, cell.phys_start, cell.phys_end));
                }
                HeaderCellContent::GroupBannerContinuation { .. } => {
                    if let Some((_, _, end)) = &mut active_run {
                        *end = cell.phys_end;
                    }
                }
                HeaderCellContent::Gutter | HeaderCellContent::ColumnHeader { .. } => {
                    flush_run(&mut active_run, &mut clips);
                }
            }
        }
        flush_run(&mut active_run, &mut clips);
    }

    clips
}

#[must_use]
pub(crate) fn collect_grid_measure_text_inflations(
    model: &CompiledModel,
    geom: &SheetGeometry<'_>,
) -> Vec<GridMeasureTextInflationMetric> {
    let col_width = match geom.sheet_spec.layout {
        SheetLayoutSpec::Auto => return Vec::new(),
        SheetLayoutSpec::Grid { col_width } => col_width,
    };

    if geom.placed_tables.is_empty() {
        return Vec::new();
    }

    let base_w = grid_base_width(col_width, &model.theme.metrics);
    let mut max_non_text_w: f64 = 0.0;
    let mut max_measure_text_w: f64 = 0.0;
    let mut candidates: Vec<(CellId, f64)> = Vec::new();

    for pt in &geom.placed_tables {
        for row_spec in &pt.table.rows {
            let RowSpec::Data(data_row) = row_spec else {
                continue;
            };
            for col_spec in &pt.table.columns {
                let ColumnSpec::Data(data_col) = col_spec else {
                    continue;
                };
                let cell_id = CellId::new(
                    pt.table.id.clone(),
                    data_row.id.clone(),
                    data_col.id.clone(),
                );
                let Some(cell_node) = model.grid.get(&cell_id) else {
                    continue;
                };
                match measure_grid_cell_demand(
                    &cell_id,
                    cell_node,
                    data_col.role,
                    Some(&model.evaluated),
                    &model.theme,
                ) {
                    GridCellDemand::MeasureText { req_w } => {
                        max_measure_text_w = max_measure_text_w.max(req_w);
                        candidates.push((cell_id, req_w));
                    }
                    GridCellDemand::NonText { req_w } => {
                        max_non_text_w = max_non_text_w.max(req_w);
                    }
                    GridCellDemand::DescriptorText { .. } | GridCellDemand::Empty => {}
                }
            }
        }
    }

    let non_text_floor_w = round2(base_w.max(max_non_text_w));
    let uniform_w = round2(non_text_floor_w.max(max_measure_text_w));
    if uniform_w <= non_text_floor_w + WIDTH_EPS {
        return Vec::new();
    }

    candidates
        .into_iter()
        .filter(|&(_, req_w)| req_w > non_text_floor_w + WIDTH_EPS)
        .map(|(cell_id, required_width)| GridMeasureTextInflationMetric {
            cell_id,
            required_width,
            non_text_floor_width: non_text_floor_w,
            uniform_width: uniform_w,
        })
        .collect()
}

fn auto_column_max_chars(
    model: &CompiledModel,
    table: &TableSpec,
    data_col: &DataColumnSpec,
) -> usize {
    let mut max_chars = auto_header_chars(data_col);
    for row_spec in &table.rows {
        let RowSpec::Data(data_row) = row_spec else {
            continue;
        };
        let cell_id = CellId::new(table.id.clone(), data_row.id.clone(), data_col.id.clone());
        let Some(cell_node) = model.grid.get(&cell_id) else {
            continue;
        };
        let (char_len, _) = measure_auto_cell_demand(
            &cell_id,
            cell_node,
            data_col.role,
            Some(&model.evaluated),
            &model.theme,
        );
        max_chars = max_chars.max(char_len);
    }
    max_chars
}

#[must_use]
pub(crate) fn collect_auto_mixed_column_roles<'a>(
    model: &'a CompiledModel,
    geom: &'a SheetGeometry<'a>,
) -> Vec<AutoMixedColumnRoleMetric<'a>> {
    match geom.sheet_spec.layout {
        SheetLayoutSpec::Auto => {}
        SheetLayoutSpec::Grid { .. } => return Vec::new(),
    }

    if geom.placed_tables.is_empty() {
        return Vec::new();
    }

    struct PhysColRoles<'a> {
        descriptors: Vec<(&'a TableSpec, &'a DataColumnSpec)>,
        measures: Vec<(&'a TableSpec, &'a DataColumnSpec)>,
    }

    let mut cols_by_phys: BTreeMap<u32, PhysColRoles<'a>> = BTreeMap::new();
    for pt in &geom.placed_tables {
        for (col_spec, &(phys_start, _)) in pt.table.columns.iter().zip(&pt.placement.col_spans) {
            let ColumnSpec::Data(data_col) = col_spec else {
                continue;
            };
            let bucket = cols_by_phys
                .entry(phys_start)
                .or_insert_with(|| PhysColRoles {
                    descriptors: Vec::new(),
                    measures: Vec::new(),
                });
            match data_col.role {
                AxisRole::Descriptor => bucket.descriptors.push((pt.table, data_col)),
                AxisRole::Measure => bucket.measures.push((pt.table, data_col)),
            }
        }
    }

    let mut metrics = Vec::new();
    for (phys_col, bucket) in cols_by_phys {
        if bucket.descriptors.is_empty() || bucket.measures.is_empty() {
            continue;
        }
        let max_desc_chars = bucket
            .descriptors
            .iter()
            .map(|&(table, col)| auto_column_max_chars(model, table, col))
            .max()
            .unwrap_or(0);
        let max_measure_chars = bucket
            .measures
            .iter()
            .map(|&(table, col)| auto_column_max_chars(model, table, col))
            .max()
            .unwrap_or(0);

        let measure_only_width = auto_col_width_from_chars(max_measure_chars, &model.theme.metrics);
        let final_width =
            auto_col_width_from_chars(max_desc_chars.max(max_measure_chars), &model.theme.metrics);
        if final_width > measure_only_width + WIDTH_EPS {
            metrics.push(AutoMixedColumnRoleMetric {
                phys_col,
                final_width,
                measure_only_width,
                descriptor_cols: bucket
                    .descriptors
                    .into_iter()
                    .map(|(t, c)| (&t.id, &c.id))
                    .collect(),
                measure_cols: bucket
                    .measures
                    .into_iter()
                    .map(|(t, c)| (&t.id, &c.id))
                    .collect(),
            });
        }
    }

    metrics
}

#[must_use]
pub(crate) fn collect_stacked_column_misalignments<'a>(
    geom: &'a SheetGeometry<'a>,
) -> Vec<StackedColumnMisalignmentMetric<'a>> {
    if geom.placed_tables.len() < 2 {
        return Vec::new();
    }

    struct TableMeasurePositions<'a> {
        table_id: &'a TableId,
        measure_cols: IndexMap<&'a ColId, u32>,
    }

    struct BestMatch<'a> {
        table_id: &'a TableId,
        shared_count: usize,
        union_len: usize,
        mismatched_cols: Vec<(&'a ColId, u32, u32)>,
    }

    let mut groups_by_start_col: IndexMap<u32, Vec<TableMeasurePositions<'a>>> = IndexMap::new();
    let mut metrics = Vec::new();

    for pt in &geom.placed_tables {
        let mut measure_cols: IndexMap<&'a ColId, u32> = IndexMap::new();
        for (col_spec, &(phys_start, _)) in pt.table.columns.iter().zip(&pt.placement.col_spans) {
            match col_spec {
                ColumnSpec::Data(data_col) => match data_col.role {
                    AxisRole::Measure => {
                        measure_cols.insert(&data_col.id, phys_start);
                    }
                    AxisRole::Descriptor => {}
                },
                ColumnSpec::Gutter => {}
            }
        }

        let earlier_tables = groups_by_start_col
            .entry(pt.placement.start_col)
            .or_default();

        if measure_cols.len() >= 2 {
            let mut best: Option<BestMatch<'a>> = None;

            for prev in earlier_tables.iter() {
                let mut shared_count = 0usize;
                let mut mismatched_cols: Vec<(&'a ColId, u32, u32)> = Vec::new();

                for (&col_id, &col_j) in &measure_cols {
                    if let Some(&col_i) = prev.measure_cols.get(col_id) {
                        shared_count += 1;
                        if col_j != col_i {
                            mismatched_cols.push((col_id, col_j, col_i));
                        }
                    }
                }

                let union_len = prev.measure_cols.len() + measure_cols.len() - shared_count;

                // Require at least 2 shared measure IDs with >= 50% Jaccard overlap
                // (`shared / union >= 0.5`), and compare against the highest-overlap earlier
                // anchor (breaking ties by higher shared count, then earliest declaration order).
                if shared_count >= 2 && shared_count * 2 >= union_len {
                    let is_better = match &best {
                        None => true,
                        Some(cur) => {
                            let lhs = (shared_count as u128) * (cur.union_len as u128);
                            let rhs = (cur.shared_count as u128) * (union_len as u128);
                            lhs > rhs || (lhs == rhs && shared_count > cur.shared_count)
                        }
                    };
                    if is_better {
                        best = Some(BestMatch {
                            table_id: prev.table_id,
                            shared_count,
                            union_len,
                            mismatched_cols,
                        });
                    }
                }
            }

            if let Some(matched) = best
                && !matched.mismatched_cols.is_empty()
            {
                metrics.push(StackedColumnMisalignmentMetric {
                    table_id: &pt.table.id,
                    reference_table_id: matched.table_id,
                    mismatched_cols: matched.mismatched_cols,
                });
            } else {
                // Only aligned (unflagged) tables act as reference anchors so an already-misaligned
                // sibling cannot override the canonical anchor above it for later tables.
                earlier_tables.push(TableMeasurePositions {
                    table_id: &pt.table.id,
                    measure_cols,
                });
            }
        }
    }

    metrics
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
mod tests {
    use super::*;
    use crate::compiler::Compiler;
    use crate::model::manifest::ProjectManifest;
    use crate::model::table::TableSpec;

    #[test]
    fn test_print_page_group_overflow_distinguishes_geometry_vs_diagnostic() {
        let single_table_multi_page = PrintPageGroupMetrics {
            group_num: 1,
            group_rows: 55,
            band_count: 1,
            table_count: 1,
            est_pages: 1.50,
            group_wraps: 0,
        };
        assert!(single_table_multi_page.is_geometry_overflow());
        assert!(!single_table_multi_page.is_diagnostic_overflow());

        let single_table_orphan_tail = PrintPageGroupMetrics {
            group_num: 1,
            group_rows: 38,
            band_count: 1,
            table_count: 1,
            est_pages: 1.12,
            group_wraps: 0,
        };
        assert!(single_table_orphan_tail.is_geometry_overflow());
        assert!(single_table_orphan_tail.is_diagnostic_overflow());

        let multi_band_overflow = PrintPageGroupMetrics {
            group_num: 1,
            group_rows: 55,
            band_count: 2,
            table_count: 2,
            est_pages: 1.50,
            group_wraps: 0,
        };
        assert!(multi_band_overflow.is_geometry_overflow());
        assert!(multi_band_overflow.is_diagnostic_overflow());
    }

    #[test]
    fn test_grid_measure_text_inflation_respects_non_text_floor() {
        let manifest: ProjectManifest = serde_json::from_value(serde_json::json!({
            "model_name": "GridTest",
            "sheets": [{
                "name": "Grid",
                "layout": { "kind": "grid", "col_width": 8.0 },
                "bands": [{ "lanes": [{ "tables": ["T1"] }] }]
            }]
        }))
        .unwrap();
        let table: TableSpec = serde_json::from_value(serde_json::json!({
            "id": "T1",
            "title": "Grid Table",
            "columns": [
                { "kind": "data", "id": "item", "role": "descriptor", "headers": ["Item"] },
                { "kind": "data", "id": "m1", "role": "measure", "headers": ["M1"] }
            ],
            "rows": [
                {
                    "kind": "data",
                    "id": "big_num",
                    "format": "currency",
                    "decimals": 2,
                    "cells": { "item": "Big Number", "m1": 123456789.0 }
                },
                {
                    "kind": "data",
                    "id": "short_txt",
                    "cells": { "item": "Short Text", "m1": "MediumText" }
                },
                {
                    "kind": "data",
                    "id": "long_txt",
                    "cells": { "item": "Long Text", "m1": "Very Long Measure Text Inflating Grid Width" }
                }
            ]
        }))
        .unwrap();

        let compiled = Compiler::compile(&manifest, &[table]).unwrap();
        let geom = build_sheet_geometry(&compiled, &compiled.manifest.sheets[0]);
        let inflations = collect_grid_measure_text_inflations(&compiled, &geom);
        assert_eq!(inflations.len(), 1);
        assert_eq!(inflations[0].cell_id, CellId::new("T1", "long_txt", "m1"));
        assert!(inflations[0].non_text_floor_width > 8.0);
        assert!(inflations[0].required_width > inflations[0].non_text_floor_width);
    }

    #[test]
    fn test_format_code_span_commonmark_rules() {
        assert_eq!(format_code_span(""), "``");
        assert_eq!(format_code_span(" "), "` `");
        assert_eq!(format_code_span("  "), "`  `");
        assert_eq!(format_code_span("a"), "`a`");
        assert_eq!(format_code_span(" a"), "` a`");
        assert_eq!(format_code_span("a "), "`a `");
        assert_eq!(format_code_span(" a "), "`  a  `");
        assert_eq!(format_code_span("`"), "`` ` ``");
        assert_eq!(format_code_span("``"), "``` `` ```");
        assert_eq!(format_code_span("`a`"), "`` `a` ``");
        assert_eq!(format_code_span("a`b"), "``a`b``");
        assert_eq!(format_code_span("a``b"), "```a``b```");
        assert_eq!(format_code_span(" `a` "), "``  `a`  ``");
        assert_eq!(format_code_span("a\r\nb"), "`a b`");
        assert_eq!(format_code_span("\na\n"), "`  a  `");
        assert_eq!(format_code_span("a\n\nb"), "`a  b`");
    }
}
