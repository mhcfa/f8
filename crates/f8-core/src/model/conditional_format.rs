use std::cmp::Ordering;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StyleChannel {
    Fill,
    Text,
}

impl ToneStyleMode {
    const fn channels(self) -> &'static [StyleChannel] {
        match self {
            Self::FillAndText => &[StyleChannel::Fill, StyleChannel::Text],
            Self::FillOnly => &[StyleChannel::Fill],
            Self::TextOnly => &[StyleChannel::Text],
        }
    }
}

fn blocks_channel(mode: ToneStyleMode, stop_if_true: bool, channel: StyleChannel) -> bool {
    stop_if_true || mode.channels().contains(&channel)
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum LowerBound {
    NegInf,
    Open(f64),
    Closed(f64),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum UpperBound {
    PosInf,
    Open(f64),
    Closed(f64),
}

impl LowerBound {
    fn tightest(self, other: Self) -> Self {
        match (self, other) {
            (Self::NegInf, x) | (x, Self::NegInf) => x,
            (Self::Closed(a), Self::Closed(b)) => match a.total_cmp(&b) {
                Ordering::Less => Self::Closed(b),
                Ordering::Equal | Ordering::Greater => Self::Closed(a),
            },
            (Self::Open(a), Self::Open(b)) => match a.total_cmp(&b) {
                Ordering::Less => Self::Open(b),
                Ordering::Equal | Ordering::Greater => Self::Open(a),
            },
            (Self::Open(a), Self::Closed(b)) | (Self::Closed(b), Self::Open(a)) => {
                match a.total_cmp(&b) {
                    Ordering::Less => Self::Closed(b),
                    Ordering::Equal | Ordering::Greater => Self::Open(a),
                }
            }
        }
    }
}

impl UpperBound {
    fn tightest(self, other: Self) -> Self {
        match (self, other) {
            (Self::PosInf, x) | (x, Self::PosInf) => x,
            (Self::Closed(a), Self::Closed(b)) => match a.total_cmp(&b) {
                Ordering::Greater => Self::Closed(b),
                Ordering::Less | Ordering::Equal => Self::Closed(a),
            },
            (Self::Open(a), Self::Open(b)) => match a.total_cmp(&b) {
                Ordering::Greater => Self::Open(b),
                Ordering::Less | Ordering::Equal => Self::Open(a),
            },
            (Self::Open(a), Self::Closed(b)) | (Self::Closed(b), Self::Open(a)) => {
                match a.total_cmp(&b) {
                    Ordering::Greater => Self::Closed(b),
                    Ordering::Less | Ordering::Equal => Self::Open(a),
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct RealInterval {
    lower: LowerBound,
    upper: UpperBound,
}

impl RealInterval {
    fn is_non_empty(self) -> bool {
        match (self.lower, self.upper) {
            (LowerBound::NegInf, _) | (_, UpperBound::PosInf) => true,
            (LowerBound::Closed(a), UpperBound::Closed(b)) => a.total_cmp(&b) != Ordering::Greater,
            (LowerBound::Closed(a), UpperBound::Open(b))
            | (LowerBound::Open(a), UpperBound::Closed(b))
            | (LowerBound::Open(a), UpperBound::Open(b)) => a.total_cmp(&b) == Ordering::Less,
        }
    }

    fn intersect(self, other: Self) -> Option<Self> {
        let candidate = Self {
            lower: self.lower.tightest(other.lower),
            upper: self.upper.tightest(other.upper),
        };
        candidate.is_non_empty().then_some(candidate)
    }

    fn subtract(self, sub: Self, out: &mut Vec<Self>) {
        if self.intersect(sub).is_none() {
            out.push(self);
            return;
        }
        let left_comp = match sub.lower {
            LowerBound::NegInf => None,
            LowerBound::Open(a) => Some(Self {
                lower: LowerBound::NegInf,
                upper: UpperBound::Closed(a),
            }),
            LowerBound::Closed(a) => Some(Self {
                lower: LowerBound::NegInf,
                upper: UpperBound::Open(a),
            }),
        };
        if let Some(left) = left_comp
            && let Some(rem) = self.intersect(left)
        {
            out.push(rem);
        }
        let right_comp = match sub.upper {
            UpperBound::PosInf => None,
            UpperBound::Open(b) => Some(Self {
                lower: LowerBound::Closed(b),
                upper: UpperBound::PosInf,
            }),
            UpperBound::Closed(b) => Some(Self {
                lower: LowerBound::Open(b),
                upper: UpperBound::PosInf,
            }),
        };
        if let Some(right) = right_comp
            && let Some(rem) = self.intersect(right)
        {
            out.push(rem);
        }
    }
}

#[derive(Debug, Clone)]
struct NumericPredicate {
    intervals: Vec<RealInterval>,
}

impl NumericPredicate {
    fn from_op(op: CellComparisonOp, raw_value: f64) -> Self {
        let v = normalize_zero(raw_value);
        let intervals = match op {
            CellComparisonOp::Equal => vec![RealInterval {
                lower: LowerBound::Closed(v),
                upper: UpperBound::Closed(v),
            }],
            CellComparisonOp::NotEqual => vec![
                RealInterval {
                    lower: LowerBound::NegInf,
                    upper: UpperBound::Open(v),
                },
                RealInterval {
                    lower: LowerBound::Open(v),
                    upper: UpperBound::PosInf,
                },
            ],
            CellComparisonOp::GreaterThan => vec![RealInterval {
                lower: LowerBound::Open(v),
                upper: UpperBound::PosInf,
            }],
            CellComparisonOp::GreaterThanOrEqual => vec![RealInterval {
                lower: LowerBound::Closed(v),
                upper: UpperBound::PosInf,
            }],
            CellComparisonOp::LessThan => vec![RealInterval {
                lower: LowerBound::NegInf,
                upper: UpperBound::Open(v),
            }],
            CellComparisonOp::LessThanOrEqual => vec![RealInterval {
                lower: LowerBound::NegInf,
                upper: UpperBound::Closed(v),
            }],
        };
        Self { intervals }
    }

    fn intersects(&self, other: &Self) -> bool {
        self.intervals
            .iter()
            .any(|a| other.intervals.iter().any(|b| a.intersect(*b).is_some()))
    }

    fn is_covered_by(&self, covering: &[&Self]) -> bool {
        let mut remaining = self.intervals.clone();
        let mut next = Vec::with_capacity(remaining.len() + 2);
        for cov in covering {
            for &sub in &cov.intervals {
                next.clear();
                for &cur in &remaining {
                    cur.subtract(sub, &mut next);
                }
                std::mem::swap(&mut remaining, &mut next);
                if remaining.is_empty() {
                    return true;
                }
            }
        }
        remaining.is_empty()
    }
}

/// Performs simple 1:1 per-scalar Unicode uppercase folding matching Excel's case-insensitive
/// text comparison without multi-scalar expansions (`ß`, `ﬁ`) or Turkish `İ` decomposition.
fn fold_excel_text(value: &str) -> String {
    value
        .chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(single), None) => single,
                (Some(_), Some(_)) | (None, None) | (None, Some(_)) => c,
            }
        })
        .collect()
}

#[derive(Debug, Clone)]
enum TextPredicate {
    Equal(String),
    NotEqual(String),
}

impl TextPredicate {
    fn from_op(op: CellComparisonOp, value: &str) -> Option<Self> {
        match op {
            CellComparisonOp::Equal => Some(Self::Equal(fold_excel_text(value))),
            CellComparisonOp::NotEqual => Some(Self::NotEqual(fold_excel_text(value))),
            CellComparisonOp::GreaterThan
            | CellComparisonOp::GreaterThanOrEqual
            | CellComparisonOp::LessThan
            | CellComparisonOp::LessThanOrEqual => None,
        }
    }

    fn intersects(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Equal(a), Self::Equal(b)) => a == b,
            (Self::Equal(a), Self::NotEqual(b)) | (Self::NotEqual(b), Self::Equal(a)) => a != b,
            (Self::NotEqual(_), Self::NotEqual(_)) => true,
        }
    }

    fn is_covered_by(&self, covering: &[&Self]) -> bool {
        let mut eq_set: IndexSet<&str> = IndexSet::new();
        let mut neq_set: IndexSet<&str> = IndexSet::new();
        for cov in covering {
            match cov {
                Self::Equal(s) => {
                    eq_set.insert(s.as_str());
                }
                Self::NotEqual(s) => {
                    neq_set.insert(s.as_str());
                }
            }
        }
        match self {
            Self::Equal(a) => {
                eq_set.contains(a.as_str()) || neq_set.iter().any(|&b| b != a.as_str())
            }
            Self::NotEqual(a) => {
                neq_set.contains(a.as_str())
                    || neq_set.len() >= 2
                    || neq_set.iter().any(|&b| eq_set.contains(b))
            }
        }
    }
}

#[derive(Debug, Clone)]
enum CellComparePredicate {
    Numeric(NumericPredicate),
    Text(TextPredicate),
}

impl CellComparePredicate {
    fn same_domain(&self, other: &Self) -> bool {
        matches!(
            (self, other),
            (Self::Numeric(_), Self::Numeric(_)) | (Self::Text(_), Self::Text(_))
        )
    }

    fn intersects(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.intersects(b),
            (Self::Text(a), Self::Text(b)) => a.intersects(b),
            (Self::Numeric(_), Self::Text(_)) | (Self::Text(_), Self::Numeric(_)) => false,
        }
    }
}

struct PriorCellCompare<'a> {
    rule_index: usize,
    rows: IndexSet<&'a RowId>,
    cols: IndexSet<&'a ColId>,
    predicate: CellComparePredicate,
    mode: ToneStyleMode,
    stop_if_true: bool,
}

fn sets_intersect<T: Eq + std::hash::Hash>(a: &IndexSet<T>, b: &IndexSet<T>) -> bool {
    if a.len() <= b.len() {
        a.iter().any(|item| b.contains(item))
    } else {
        b.iter().any(|item| a.contains(item))
    }
}

fn intersect_sorted_indices(a: &[usize], b: &[usize], out: &mut Vec<usize>) {
    out.clear();
    let mut i = 0;
    let mut j = 0;
    while let (Some(&va), Some(&vb)) = (a.get(i), b.get(j)) {
        match va.cmp(&vb) {
            Ordering::Less => i += 1,
            Ordering::Greater => j += 1,
            Ordering::Equal => {
                out.push(va);
                i += 1;
                j += 1;
            }
        }
    }
}

fn find_shadowing_rules(
    prior: &[PriorCellCompare<'_>],
    rows: &IndexSet<&RowId>,
    cols: &IndexSet<&ColId>,
    predicate: &CellComparePredicate,
    mode: ToneStyleMode,
) -> Option<Vec<usize>> {
    let required_channels = mode.channels();
    let candidates: Vec<&PriorCellCompare<'_>> = prior
        .iter()
        .filter(|cand| {
            cand.predicate.same_domain(predicate)
                && sets_intersect(&cand.rows, rows)
                && sets_intersect(&cand.cols, cols)
                && required_channels
                    .iter()
                    .any(|&ch| blocks_channel(cand.mode, cand.stop_if_true, ch))
        })
        .collect();

    if candidates.is_empty() {
        return None;
    }

    let mut row_classes: IndexSet<Vec<usize>> = IndexSet::new();
    for &row_id in rows {
        let sig: Vec<usize> = candidates
            .iter()
            .enumerate()
            .filter_map(|(idx, cand)| cand.rows.contains(row_id).then_some(idx))
            .collect();
        row_classes.insert(sig);
    }

    let mut col_classes: IndexSet<Vec<usize>> = IndexSet::new();
    for &col_id in cols {
        let sig: Vec<usize> = candidates
            .iter()
            .enumerate()
            .filter_map(|(idx, cand)| cand.cols.contains(col_id).then_some(idx))
            .collect();
        col_classes.insert(sig);
    }

    let mut cell_cands: Vec<usize> = Vec::with_capacity(candidates.len());
    for row_sig in &row_classes {
        for col_sig in &col_classes {
            intersect_sorted_indices(row_sig, col_sig, &mut cell_cands);
            for &ch in required_channels {
                let covered = match predicate {
                    CellComparePredicate::Numeric(target_num) => {
                        let covering: Vec<&NumericPredicate> = cell_cands
                            .iter()
                            .filter_map(|&idx| candidates.get(idx).copied())
                            .filter(|cand| blocks_channel(cand.mode, cand.stop_if_true, ch))
                            .filter_map(|cand| match &cand.predicate {
                                CellComparePredicate::Numeric(p) => Some(p),
                                CellComparePredicate::Text(_) => None,
                            })
                            .collect();
                        target_num.is_covered_by(&covering)
                    }
                    CellComparePredicate::Text(target_text) => {
                        let covering: Vec<&TextPredicate> = cell_cands
                            .iter()
                            .filter_map(|&idx| candidates.get(idx).copied())
                            .filter(|cand| blocks_channel(cand.mode, cand.stop_if_true, ch))
                            .filter_map(|cand| match &cand.predicate {
                                CellComparePredicate::Text(p) => Some(p),
                                CellComparePredicate::Numeric(_) => None,
                            })
                            .collect();
                        target_text.is_covered_by(&covering)
                    }
                };
                if !covered {
                    return None;
                }
            }
        }
    }

    let shadowed_by: Vec<usize> = candidates
        .iter()
        .filter(|cand| cand.predicate.intersects(predicate))
        .map(|cand| cand.rule_index)
        .collect();
    Some(shadowed_by)
}

/// Validates all Pass 1 structural, axis-role, threshold, anchor, and shadowing invariants on a table's conditional formats.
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

    let mut prior_cell_compares: Vec<PriorCellCompare<'_>> = Vec::new();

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
                style,
                stop_if_true,
            } => {
                let predicate = match value {
                    ThresholdValue::Number { value } => {
                        if !value.is_finite() {
                            return Err(ModelError::NonFiniteConditionalFormatNumber {
                                table: table.id.clone(),
                                rule_index,
                                field: "value",
                                value: *value,
                            });
                        }
                        CellComparePredicate::Numeric(NumericPredicate::from_op(*op, *value))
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
                        let Some(text_pred) = TextPredicate::from_op(*op, value) else {
                            return Err(ModelError::InvalidTextComparisonOp {
                                table: table.id.clone(),
                                rule_index,
                                op: *op,
                            });
                        };
                        CellComparePredicate::Text(text_pred)
                    }
                };

                if let Some(shadowed_by) = find_shadowing_rules(
                    &prior_cell_compares,
                    &seen_rows,
                    &seen_cols,
                    &predicate,
                    style.mode,
                ) {
                    return Err(ModelError::ShadowedConditionalFormatRule {
                        table: table.id.clone(),
                        rule_index,
                        shadowed_by,
                    });
                }

                prior_cell_compares.push(PriorCellCompare {
                    rule_index,
                    rows: seen_rows,
                    cols: seen_cols,
                    predicate,
                    mode: style.mode,
                    stop_if_true: *stop_if_true,
                });
            }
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
