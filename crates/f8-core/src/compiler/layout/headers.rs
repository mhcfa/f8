//! Shared multi-tier column header resolution for layout consumers.
//!
//! Resolves physical tier rows, Tier-0 contiguous `group` banner anchor/continuation runs,
//! and bottom-aligned per-column stacked header labels from a [`TableSpec`] and its
//! [`TablePlacement`].

use crate::compiler::layout::TablePlacement;
use crate::model::table::{ColumnSpec, DataColumnSpec, TableSpec};

/// Position of a header tier row within a table's multi-tier header block.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeaderTierPosition {
    /// Non-bottom header tier (Tier-0 group banner or upper stacked header lines).
    Upper,
    /// Bottom-most header tier directly above the table body.
    Bottom,
}

/// Semantic content of a single table column on a resolved header tier row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum HeaderCellContent<'a> {
    /// Intra-table spacing gutter column.
    Gutter,
    /// Anchor column of a contiguous Tier-0 `group` banner run (emits `label` at `phys_start`).
    GroupBannerAnchor {
        col: &'a DataColumnSpec,
        label: &'a str,
    },
    /// Continuation column of a contiguous Tier-0 `group` banner run (emits blank across its span).
    GroupBannerContinuation { col: &'a DataColumnSpec },
    /// Bottom-aligned per-column stacked header slot (`label` is `None` when undeclared on this tier).
    ColumnHeader {
        col: &'a DataColumnSpec,
        label: Option<&'a str>,
    },
}

/// Resolved header span for one table column on a specific header tier row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ResolvedHeaderCell<'a> {
    /// Inclusive 0-indexed physical starting column on the worksheet.
    pub(crate) phys_start: u32,
    /// Inclusive 0-indexed physical ending column on the worksheet.
    pub(crate) phys_end: u32,
    /// Semantic header content for this column on this tier.
    pub(crate) content: HeaderCellContent<'a>,
}

/// One resolved horizontal tier row within a table's multi-tier header block.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ResolvedHeaderTier<'a> {
    /// 0-indexed physical worksheet row for this tier.
    pub(crate) physical_row: u32,
    /// Whether this is an upper tier or the bottom-most tier.
    pub(crate) position: HeaderTierPosition,
    /// Per-column resolved header spans in canonical `table.columns` order.
    pub(crate) cells: Vec<ResolvedHeaderCell<'a>>,
}

/// Resolves all multi-tier header rows for `table` against its planned `placement`.
///
/// Returns `Some(Vec::new())` when `placement.header_row_range` is `None`.
/// Returns `None` if `placement.header_row_range` is inverted (`end < start`) or if
/// `placement.col_spans.len() != table.columns.len()`.
pub(crate) fn resolve_header_tiers<'a>(
    table: &'a TableSpec,
    placement: &TablePlacement,
) -> Option<Vec<ResolvedHeaderTier<'a>>> {
    if placement.col_spans.len() != table.columns.len() {
        return None;
    }
    let Some((header_start, header_end)) = placement.header_row_range else {
        return Some(Vec::new());
    };
    let tier_span = header_end.checked_sub(header_start)?;

    let total_tiers = usize::try_from(tier_span).ok()?.checked_add(1)?;
    let mut tiers = Vec::with_capacity(total_tiers);

    for t in 0..total_tiers {
        let physical_row = header_start.checked_add(u32::try_from(t).ok()?)?;
        let position = if t == total_tiers - 1 {
            HeaderTierPosition::Bottom
        } else {
            HeaderTierPosition::Upper
        };

        let mut cells = Vec::with_capacity(table.columns.len());
        let mut active_group: Option<&'a str> = None;

        for (col_spec, &(phys_start, phys_end)) in table.columns.iter().zip(&placement.col_spans) {
            let content = match col_spec {
                ColumnSpec::Gutter => {
                    active_group = None;
                    HeaderCellContent::Gutter
                }
                ColumnSpec::Data(d) => {
                    if t == 0
                        && let Some(group_label) = d.group.as_deref()
                    {
                        if active_group == Some(group_label) {
                            HeaderCellContent::GroupBannerContinuation { col: d }
                        } else {
                            active_group = Some(group_label);
                            HeaderCellContent::GroupBannerAnchor {
                                col: d,
                                label: group_label,
                            }
                        }
                    } else {
                        active_group = None;
                        let first_hdr_tier = total_tiers.saturating_sub(d.headers.len());
                        let label = t
                            .checked_sub(first_hdr_tier)
                            .and_then(|k| d.headers.get(k))
                            .map(String::as_str);
                        HeaderCellContent::ColumnHeader { col: d, label }
                    }
                }
            };

            cells.push(ResolvedHeaderCell {
                phys_start,
                phys_end,
                content,
            });
        }

        tiers.push(ResolvedHeaderTier {
            physical_row,
            position,
            cells,
        });
    }

    Some(tiers)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "unit test assertions")]

    use super::*;
    use crate::model::id::SheetId;

    fn sample_placement(
        header_row_range: Option<(u32, u32)>,
        col_spans: Vec<(u32, u32)>,
    ) -> TablePlacement {
        let start_col = col_spans.first().map_or(1, |&(s, _)| s);
        let end_col = col_spans.last().map_or(start_col, |&(_, e)| e);
        TablePlacement {
            sheet: SheetId::from("S"),
            start_col,
            start_row: 1,
            end_col,
            end_row: 5,
            title_row: Some(1),
            title_end_col: Some(end_col),
            subtitle_row_range: None,
            title_gutter_row: Some(2),
            header_row_range,
            body_row_range: (5, 5),
            col_spans,
        }
    }

    #[test]
    fn none_header_range_returns_empty_tiers() {
        let mut table = TableSpec::new("T", "T");
        table.columns.push(ColumnSpec::new("c1"));
        let placement = sample_placement(None, vec![(1, 1)]);
        let tiers = resolve_header_tiers(&table, &placement).unwrap();
        assert!(tiers.is_empty());
    }

    #[test]
    fn inverted_range_or_mismatched_col_spans_returns_none() {
        let mut table = TableSpec::new("T", "T");
        table.columns.push(ColumnSpec::new("c1").with_header("C1"));
        table.columns.push(ColumnSpec::new("c2").with_header("C2"));

        let inverted = sample_placement(Some((5, 4)), vec![(1, 1), (2, 2)]);
        assert!(resolve_header_tiers(&table, &inverted).is_none());

        let mismatched = sample_placement(Some((3, 3)), vec![(1, 1)]);
        assert!(resolve_header_tiers(&table, &mismatched).is_none());
    }

    #[test]
    fn intervening_ungrouped_data_column_resets_group_run() {
        let mut table = TableSpec::new("T", "T");
        table.columns.push(
            ColumnSpec::new("c1")
                .with_group("Forecast")
                .with_header("2024E"),
        );
        table
            .columns
            .push(ColumnSpec::new("bridge").with_header("Bridge"));
        table.columns.push(
            ColumnSpec::new("c2")
                .with_group("Forecast")
                .with_header("2025E"),
        );

        let placement = sample_placement(Some((3, 4)), vec![(1, 1), (2, 2), (3, 3)]);
        let tiers = resolve_header_tiers(&table, &placement).unwrap();
        assert_eq!(tiers.len(), 2);

        let tier0 = &tiers[0];
        assert_eq!(tier0.position, HeaderTierPosition::Upper);
        assert!(matches!(
            tier0.cells[0].content,
            HeaderCellContent::GroupBannerAnchor {
                label: "Forecast",
                ..
            }
        ));
        assert!(matches!(
            tier0.cells[1].content,
            HeaderCellContent::ColumnHeader { label: None, .. }
        ));
        assert!(matches!(
            tier0.cells[2].content,
            HeaderCellContent::GroupBannerAnchor {
                label: "Forecast",
                ..
            }
        ));
    }
}
