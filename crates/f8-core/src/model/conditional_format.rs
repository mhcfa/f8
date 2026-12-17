use std::fmt;

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};

use super::error::ModelError;
use super::id::{ColId, RowId, TableId};
use super::table::{AxisRole, ColumnSpec, RowSpec, TableSpec};
use crate::value::normalize_zero;

/// Maximum UTF-16 code unit length allowed by Excel for a string literal inside a formula.
pub const MAX_EXCEL_FORMULA_STRING_UTF16: usize = 255;

/// Semantic visual tone mapped to centralized theme fill and text tokens.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SemanticTone {
    Positive,
    Negative,
    Warning,
    Neutral,
}

/// Channel selector controlling which `<dxf>` attributes a discrete conditional format emits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ToneStyleMode {
    #[default]
    FillAndText,
    FillOnly,
    TextOnly,
}

/// Theme-backed discrete conditional formatting style reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DiscreteFormatStyle {
    pub tone: SemanticTone,
    #[serde(default)]
    pub mode: ToneStyleMode,
}

/// Scalar comparison operator for `CellCompare` conditional formatting rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellComparisonOp {
    Equal,
    NotEqual,
    GreaterThan,
    GreaterThanOrEqual,
    LessThan,
    LessThanOrEqual,
}

impl CellComparisonOp {
    /// Returns true if this operator performs numeric ordering rather than equality.
    #[must_use]
    pub const fn is_ordering(self) -> bool {
        match self {
            Self::Equal | Self::NotEqual => false,
            Self::GreaterThan
            | Self::GreaterThanOrEqual
            | Self::LessThan
            | Self::LessThanOrEqual => true,
        }
    }

    /// Returns the canonical snake_case operator name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Equal => "equal",
            Self::NotEqual => "not_equal",
            Self::GreaterThan => "greater_than",
            Self::GreaterThanOrEqual => "greater_than_or_equal",
            Self::LessThan => "less_than",
            Self::LessThanOrEqual => "less_than_or_equal",
        }
    }
}

impl fmt::Display for CellComparisonOp {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Typed literal threshold for `CellCompare` conditional formatting rules.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ThresholdValue {
    Number { value: f64 },
    Text { value: String },
}

/// Slot position of an anchor within a two-color or three-color scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ScaleAnchorSlot {
    Min,
    Mid,
    Max,
}

impl ScaleAnchorSlot {
    /// Returns the canonical lowercase slot label.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Min => "min",
            Self::Mid => "mid",
            Self::Max => "max",
        }
    }
}

impl fmt::Display for ScaleAnchorSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Explicit anchor endpoint for color-scale conditional formatting rules.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ScaleAnchor {
    Lowest,
    Highest,
    Number { value: f64 },
    Percentile { value: f64 },
}

impl ScaleAnchor {
    /// Returns the canonical snake_case variant tag name.
    #[must_use]
    pub const fn kind_name(&self) -> &'static str {
        match self {
            Self::Lowest => "lowest",
            Self::Highest => "highest",
            Self::Number { .. } => "number",
            Self::Percentile { .. } => "percentile",
        }
    }
}

impl<'de> Deserialize<'de> for ScaleAnchor {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        // Serde ignores unknown fields on internally-tagged unit variants even with
        // `deny_unknown_fields`; deserialize via empty struct variants `Lowest {}`
        // and `Highest {}` so unknown keys fail strictly.
        #[derive(Deserialize)]
        #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
        enum ScaleAnchorDe {
            Lowest {},
            Highest {},
            Number { value: f64 },
            Percentile { value: f64 },
        }

        match ScaleAnchorDe::deserialize(deserializer)? {
            ScaleAnchorDe::Lowest {} => Ok(Self::Lowest),
            ScaleAnchorDe::Highest {} => Ok(Self::Highest),
            ScaleAnchorDe::Number { value } => Ok(Self::Number { value }),
            ScaleAnchorDe::Percentile { value } => Ok(Self::Percentile { value }),
        }
    }
}

/// Direction mapping numeric magnitude to theme color-scale endpoints.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ScaleDirection {
    #[default]
    HighIsGood,
    LowIsGood,
}

/// Declarative value-based conditional formatting rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ConditionalFormatRule {
    CellCompare {
        op: CellComparisonOp,
        value: ThresholdValue,
        style: DiscreteFormatStyle,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        stop_if_true: bool,
    },
    TwoColorScale {
        #[serde(default)]
        direction: ScaleDirection,
        min: ScaleAnchor,
        max: ScaleAnchor,
    },
    ThreeColorScale {
        #[serde(default)]
        direction: ScaleDirection,
        min: ScaleAnchor,
        mid: ScaleAnchor,
        max: ScaleAnchor,
    },
}

/// Table-level conditional formatting rule paired with explicit target row and column IDs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConditionalFormatSpec {
    pub rows: Vec<RowId>,
    pub cols: Vec<ColId>,
    pub rule: ConditionalFormatRule,
}

fn validate_scale_anchor(
    table: &TableId,
    rule_index: usize,
    slot: ScaleAnchorSlot,
    anchor: &ScaleAnchor,
) -> Result<(), ModelError> {
    match anchor {
        ScaleAnchor::Lowest => {
            if slot != ScaleAnchorSlot::Min {
                return Err(ModelError::InvalidScaleAnchorSlot {
                    table: table.clone(),
                    rule_index,
                    slot,
                    anchor_kind: anchor.kind_name(),
                });
            }
        }
        ScaleAnchor::Highest => {
            if slot != ScaleAnchorSlot::Max {
                return Err(ModelError::InvalidScaleAnchorSlot {
                    table: table.clone(),
                    rule_index,
                    slot,
                    anchor_kind: anchor.kind_name(),
                });
            }
        }
        ScaleAnchor::Number { value } => {
            if !value.is_finite() {
                return Err(ModelError::NonFiniteConditionalFormatNumber {
                    table: table.clone(),
                    rule_index,
                    field: slot.as_str(),
                    value: *value,
                });
            }
        }
        ScaleAnchor::Percentile { value } => {
            if !value.is_finite() || !(0.0..=100.0).contains(value) {
                return Err(ModelError::InvalidScalePercentile {
                    table: table.clone(),
                    rule_index,
                    slot,
                    value: *value,
                });
            }
        }
    }
    Ok(())
}

fn validate_anchor_pair_order(
    table: &TableId,
    rule_index: usize,
    lower_slot: ScaleAnchorSlot,
    lower: &ScaleAnchor,
    upper_slot: ScaleAnchorSlot,
    upper: &ScaleAnchor,
) -> Result<(), ModelError> {
    match (lower, upper) {
        (ScaleAnchor::Number { value: lo }, ScaleAnchor::Number { value: hi })
        | (ScaleAnchor::Percentile { value: lo }, ScaleAnchor::Percentile { value: hi }) => {
            let lo_norm = normalize_zero(*lo);
            let hi_norm = normalize_zero(*hi);
            if lo_norm > hi_norm {
                return Err(ModelError::InvertedScaleBounds {
                    table: table.clone(),
                    rule_index,
                    lower_slot,
                    lower_value: lo_norm,
                    upper_slot,
                    upper_value: hi_norm,
                });
            }
        }
        (
            ScaleAnchor::Lowest
            | ScaleAnchor::Highest
            | ScaleAnchor::Number { .. }
            | ScaleAnchor::Percentile { .. },
            ScaleAnchor::Lowest
            | ScaleAnchor::Highest
            | ScaleAnchor::Number { .. }
            | ScaleAnchor::Percentile { .. },
        ) => {}
    }
    Ok(())
}

/// Validates all Pass 1 structural, axis-role, threshold, and anchor invariants on a table's conditional formats.
pub(crate) fn validate_table_conditional_formats(table: &TableSpec) -> Result<(), ModelError> {
    if table.conditional_formats.is_empty() {
        return Ok(());
    }

    let valid_rows: IndexSet<&RowId> = table
        .rows
        .iter()
        .filter_map(|r| match r {
            RowSpec::Data(d) => Some(&d.id),
            RowSpec::SectionHeader(_) | RowSpec::Gutter => None,
        })
        .collect();

    let col_roles: IndexMap<&ColId, AxisRole> = table
        .columns
        .iter()
        .filter_map(|c| match c {
            ColumnSpec::Data(d) => Some((&d.id, d.role)),
            ColumnSpec::Gutter => None,
        })
        .collect();

    for (rule_index, cf) in table.conditional_formats.iter().enumerate() {
        if cf.rows.is_empty() {
            return Err(ModelError::EmptyConditionalFormatRows {
                table: table.id.clone(),
                rule_index,
            });
        }
        if cf.cols.is_empty() {
            return Err(ModelError::EmptyConditionalFormatCols {
                table: table.id.clone(),
                rule_index,
            });
        }

        let mut seen_rows: IndexSet<&RowId> = IndexSet::with_capacity(cf.rows.len());
        for row_id in &cf.rows {
            if !valid_rows.contains(row_id) {
                return Err(ModelError::UnknownConditionalFormatRow {
                    table: table.id.clone(),
                    rule_index,
                    row: row_id.clone(),
                });
            }
            if !seen_rows.insert(row_id) {
                return Err(ModelError::DuplicateConditionalFormatRow {
                    table: table.id.clone(),
                    rule_index,
                    row: row_id.clone(),
                });
            }
        }

        let mut seen_cols: IndexSet<&ColId> = IndexSet::with_capacity(cf.cols.len());
        for col_id in &cf.cols {
            let Some(&role) = col_roles.get(col_id) else {
                return Err(ModelError::UnknownConditionalFormatCol {
                    table: table.id.clone(),
                    rule_index,
                    column: col_id.clone(),
                });
            };
            if !seen_cols.insert(col_id) {
                return Err(ModelError::DuplicateConditionalFormatCol {
                    table: table.id.clone(),
                    rule_index,
                    column: col_id.clone(),
                });
            }
            if role.is_descriptor() {
                return Err(ModelError::ConditionalFormatDescriptorColumn {
                    table: table.id.clone(),
                    rule_index,
                    column: col_id.clone(),
                });
            }
        }

        match &cf.rule {
            ConditionalFormatRule::CellCompare {
                op,
                value,
                style: _,
                stop_if_true: _,
            } => match value {
                ThresholdValue::Number { value } => {
                    if !value.is_finite() {
                        return Err(ModelError::NonFiniteConditionalFormatNumber {
                            table: table.id.clone(),
                            rule_index,
                            field: "value",
                            value: *value,
                        });
                    }
                }
                ThresholdValue::Text { value } => {
                    if op.is_ordering() {
                        return Err(ModelError::InvalidTextComparisonOp {
                            table: table.id.clone(),
                            rule_index,
                            op: *op,
                        });
                    }
                    let utf16_len = value.encode_utf16().count();
                    if utf16_len > MAX_EXCEL_FORMULA_STRING_UTF16 {
                        return Err(ModelError::ConditionalFormatTextTooLong {
                            table: table.id.clone(),
                            rule_index,
                            utf16_len,
                            max: MAX_EXCEL_FORMULA_STRING_UTF16,
                        });
                    }
                }
            },
            ConditionalFormatRule::TwoColorScale {
                direction: _,
                min,
                max,
            } => {
                validate_scale_anchor(&table.id, rule_index, ScaleAnchorSlot::Min, min)?;
                validate_scale_anchor(&table.id, rule_index, ScaleAnchorSlot::Max, max)?;
                validate_anchor_pair_order(
                    &table.id,
                    rule_index,
                    ScaleAnchorSlot::Min,
                    min,
                    ScaleAnchorSlot::Max,
                    max,
                )?;
            }
            ConditionalFormatRule::ThreeColorScale {
                direction: _,
                min,
                mid,
                max,
            } => {
                validate_scale_anchor(&table.id, rule_index, ScaleAnchorSlot::Min, min)?;
                validate_scale_anchor(&table.id, rule_index, ScaleAnchorSlot::Mid, mid)?;
                validate_scale_anchor(&table.id, rule_index, ScaleAnchorSlot::Max, max)?;
                validate_anchor_pair_order(
                    &table.id,
                    rule_index,
                    ScaleAnchorSlot::Min,
                    min,
                    ScaleAnchorSlot::Mid,
                    mid,
                )?;
                validate_anchor_pair_order(
                    &table.id,
                    rule_index,
                    ScaleAnchorSlot::Mid,
                    mid,
                    ScaleAnchorSlot::Max,
                    max,
                )?;
                validate_anchor_pair_order(
                    &table.id,
                    rule_index,
                    ScaleAnchorSlot::Min,
                    min,
                    ScaleAnchorSlot::Max,
                    max,
                )?;
            }
        }
    }

    Ok(())
}
