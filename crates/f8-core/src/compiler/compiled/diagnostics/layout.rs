//! Layout and print diagnostics backed by Pass 5 geometry metrics.

use crate::compiler::compiled::CompiledModel;
use crate::compiler::compiled::layout_metrics::{
    PrintFitMetrics, build_sheet_geometry, collect_auto_mixed_column_roles,
    collect_grid_measure_text_inflations, collect_header_group_clips,
    collect_stacked_column_misalignments, collect_subtitle_overflows, collect_wrap_counts,
    compute_sheet_print_metrics,
};
use crate::compiler::layout::col_to_excel_col;
use crate::compiler::lowering::address::format_sheet_address;
use crate::model::id::SheetId;

use super::{Diagnostic, DiagnosticCode, DiagnosticSeverity};

fn format_col_span(start_col: u32, end_col: u32) -> String {
    let c1 = col_to_excel_col(start_col);
    if start_col == end_col {
        c1
    } else {
        format!("{c1}..{}", col_to_excel_col(end_col))
    }
}

pub(super) fn collect_layout_diagnostics(model: &CompiledModel, out: &mut Vec<Diagnostic>) {
    let wrap_counts = collect_wrap_counts(model);

    for sheet_spec in &model.manifest.sheets {
        let sheet_id = SheetId::from(sheet_spec.name.as_str());
        let geom = build_sheet_geometry(model, sheet_spec);
        if geom.placed_tables.is_empty() {
            continue;
        }

        // 1. Print scale & page overflow diagnostics
        if let Some(print_layout) = geom.sheet_layout.and_then(|sl| sl.print.as_ref())
            && let Some(area) = print_layout.print_area
        {
            let print_metrics =
                compute_sheet_print_metrics(model, &geom, print_layout, area, &wrap_counts);
            if print_metrics.is_low_scale() {
                let est_pct = print_metrics.est_pct();
                out.push(Diagnostic {
                    code: DiagnosticCode::PrintLowScale,
                    severity: DiagnosticSeverity::Warning,
                    origin: None,
                    excel_error: None,
                    is_explicit_na: None,
                    sheet: Some(sheet_id.clone()),
                    table: None,
                    coordinate: None,
                    physical_address: None,
                    root_causes: Vec::new(),
                    message: format!(
                        "Estimated print scale ~{est_pct}% is below 60% on sheet '{sheet_id}'"
                    ),
                });
            }
            if let PrintFitMetrics::FitWidth { groups, .. } = print_metrics {
                for g in groups {
                    if g.is_diagnostic_overflow() {
                        out.push(Diagnostic {
                            code: DiagnosticCode::PrintPageOverflow,
                            severity: DiagnosticSeverity::Warning,
                            origin: None,
                            excel_error: None,
                            is_explicit_na: None,
                            sheet: Some(sheet_id.clone()),
                            table: None,
                            coordinate: None,
                            physical_address: None,
                            root_causes: Vec::new(),
                            message: format!(
                                "Page group P{} spans {} rows (~{:.2} pages) on sheet '{sheet_id}'",
                                g.group_num, g.group_rows, g.est_pages
                            ),
                        });
                    }
                }
            }
        }

        // 2. Subtitle overflow diagnostics
        for sub in collect_subtitle_overflows(model, &geom) {
            out.push(Diagnostic {
                code: DiagnosticCode::SubtitleOverflow,
                severity: DiagnosticSeverity::Warning,
                origin: None,
                excel_error: None,
                is_explicit_na: None,
                sheet: Some(sheet_id.clone()),
                table: Some(sub.table_id.clone()),
                coordinate: None,
                physical_address: None,
                root_causes: Vec::new(),
                message: format!(
                    "Subtitle width {:.2} ({}ch) exceeds available runway {:.2} through column {} for table '{}'",
                    sub.required_width,
                    sub.max_chars,
                    sub.available_runway_width,
                    col_to_excel_col(sub.runway_end_col),
                    sub.table_id
                ),
            });
        }

        // 3. Header group banner clip diagnostics
        for clip in collect_header_group_clips(model, &geom) {
            let span = format_col_span(clip.phys_start, clip.phys_end);
            out.push(Diagnostic {
                code: DiagnosticCode::HeaderClip,
                severity: DiagnosticSeverity::Warning,
                origin: None,
                excel_error: None,
                is_explicit_na: None,
                sheet: Some(sheet_id.clone()),
                table: Some(clip.table_id.clone()),
                coordinate: None,
                physical_address: None,
                root_causes: Vec::new(),
                message: format!(
                    "Group banner '{}' requires width {:.2} but columns {span} provide {:.2} in table '{}'",
                    clip.label, clip.required_width, clip.available_width, clip.table_id
                ),
            });
        }

        // 4. Grid measure text inflation diagnostics
        for inf in collect_grid_measure_text_inflations(model, &geom) {
            let physical_address = model
                .layout_map
                .get_cell(&inf.cell_id)
                .map(|coord| format_sheet_address(&coord.sheet, &coord.a1))
                .unwrap_or_default();
            out.push(Diagnostic {
                code: DiagnosticCode::GridMeasureTextInflation,
                severity: DiagnosticSeverity::Warning,
                origin: None,
                excel_error: None,
                is_explicit_na: None,
                sheet: Some(sheet_id.clone()),
                table: Some(inf.cell_id.table.clone()),
                coordinate: Some(inf.cell_id),
                physical_address: Some(physical_address),
                root_causes: Vec::new(),
                message: format!(
                    "Measure text requires width {:.2}, inflating uniform grid width to {:.2} above non-text floor {:.2}",
                    inf.required_width, inf.uniform_width, inf.non_text_floor_width
                ),
            });
        }

        // 5. Auto-sheet mixed descriptor/measure column role inflation diagnostics
        for mixed in collect_auto_mixed_column_roles(model, &geom) {
            let col_letter = col_to_excel_col(mixed.phys_col);
            let desc_pairs = mixed
                .descriptor_cols
                .iter()
                .map(|(t, c)| format!("{t}.{c}"))
                .collect::<Vec<_>>()
                .join(", ");
            let measure_pairs = mixed
                .measure_cols
                .iter()
                .map(|(t, c)| format!("{t}.{c}"))
                .collect::<Vec<_>>()
                .join(", ");
            out.push(Diagnostic {
                code: DiagnosticCode::AutoMixedColumnRoles,
                severity: DiagnosticSeverity::Warning,
                origin: None,
                excel_error: None,
                is_explicit_na: None,
                sheet: Some(sheet_id.clone()),
                table: None,
                coordinate: None,
                physical_address: None,
                root_causes: Vec::new(),
                message: format!(
                    "Column {col_letter} mixes descriptor ({desc_pairs}) and measure ({measure_pairs}) roles, inflating width to {:.2} (measure-only {:.2})",
                    mixed.final_width, mixed.measure_only_width
                ),
            });
        }

        // 6. Stacked table shared measure column misalignment diagnostics
        for mis in collect_stacked_column_misalignments(&geom) {
            let pairs = mis
                .mismatched_cols
                .iter()
                .map(|(col_id, col_j, col_i)| {
                    format!(
                        "{col_id} ({} != {})",
                        col_to_excel_col(*col_j),
                        col_to_excel_col(*col_i)
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            out.push(Diagnostic {
                code: DiagnosticCode::StackedColumnMisalignment,
                severity: DiagnosticSeverity::Warning,
                origin: None,
                excel_error: None,
                is_explicit_na: None,
                sheet: Some(sheet_id.clone()),
                table: Some(mis.table_id.clone()),
                coordinate: None,
                physical_address: None,
                root_causes: Vec::new(),
                message: format!(
                    "Shared measure columns misaligned with stacked table '{}': {pairs}",
                    mis.reference_table_id
                ),
            });
        }
    }
}
