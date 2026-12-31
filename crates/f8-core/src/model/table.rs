use std::fmt;
use std::marker::PhantomData;

use indexmap::{IndexMap, IndexSet};
use serde::{Deserialize, Serialize};

use super::conditional_format::{ConditionalFormatSpec, validate_table_conditional_formats};
use super::error::ModelError;
use super::format::{CurrencyCode, FormatPreset, MAX_DECIMAL_PRECISION, SemanticStyle, Shade};
use super::id::{ColId, RowId, TableId};
use crate::expr::parser::is_unsigned_sci_word;

/// Maximum UTF-16 code unit length allowed by Excel for emitted cell strings, titles, headers, and section headers.
pub const MAX_EXCEL_CELL_STRING_UTF16: usize = 32_767;

/// Maximum UTF-16 code unit length allowed for worksheet cell and section-header audit notes
/// (`32,767 - 54`, reserving `rust_xlsxwriter`'s author-prefix overhead).
pub const MAX_EXCEL_NOTE_UTF16: usize = MAX_EXCEL_CELL_STRING_UTF16 - 54;

fn validate_utf16_len(
    table: &TableId,
    value: &str,
    max: usize,
    context: impl FnOnce() -> String,
) -> Result<(), ModelError> {
    if value.len() > max {
        let utf16_len = value.encode_utf16().count();
        if utf16_len > max {
            return Err(ModelError::StringTooLong {
                table: table.clone(),
                context: context(),
                utf16_len,
                max,
            });
        }
    }
    Ok(())
}

pub(crate) fn is_valid_table_id(s: &str) -> bool {
    if s.is_empty() || matches!(s, "TRUE" | "FALSE" | "_") {
        return false;
    }
    if !s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return false;
    }
    if !s.bytes().any(|b| b.is_ascii_alphabetic() || b == b'_') {
        return false;
    }
    if s.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        let int_digits = s.bytes().take_while(u8::is_ascii_digit).count();
        if is_unsigned_sci_word(s, int_digits) {
            return false;
        }
    }
    true
}

/// Calculation axis role: measures broadcast formulas; descriptors isolate labels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum AxisRole {
    #[default]
    Measure,
    Descriptor,
}

impl AxisRole {
    /// Returns true if this axis is a measure.
    pub fn is_measure(&self) -> bool {
        matches!(self, Self::Measure)
    }

    /// Returns true if this axis is a descriptor.
    pub fn is_descriptor(&self) -> bool {
        matches!(self, Self::Descriptor)
    }
}

/// Column definition within a table specification: either a calculable data column or a blank spacing gutter.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ColumnSpec {
    Data(DataColumnSpec),
    Gutter,
}

impl<'de> Deserialize<'de> for ColumnSpec {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
        enum ColumnSpecDe {
            Data(DataColumnSpec),
            Gutter {},
        }

        match ColumnSpecDe::deserialize(deserializer)? {
            ColumnSpecDe::Data(d) => Ok(Self::Data(d)),
            ColumnSpecDe::Gutter {} => Ok(Self::Gutter),
        }
    }
}

impl ColumnSpec {
    /// Creates a measure column specification with default attributes.
    pub fn new(id: impl Into<ColId>) -> Self {
        Self::Data(DataColumnSpec::new(id))
    }

    /// Creates a descriptor column specification with an explicit display label.
    pub fn descriptor(id: impl Into<ColId>, label: impl Into<String>) -> Self {
        Self::Data(DataColumnSpec::descriptor(id, label))
    }

    /// Creates a spacing gutter column specification.
    pub fn gutter() -> Self {
        Self::Gutter
    }

    /// Returns the column identifier if this is a data column.
    pub fn id(&self) -> Option<&ColId> {
        match self {
            Self::Data(d) => Some(&d.id),
            Self::Gutter => None,
        }
    }

    /// Returns the axis role if this is a data column.
    pub fn role(&self) -> Option<AxisRole> {
        match self {
            Self::Data(d) => Some(d.role),
            Self::Gutter => None,
        }
    }

    /// Returns the spanning group banner label if declared on a data column.
    pub fn group(&self) -> Option<&str> {
        match self {
            Self::Data(d) => d.group(),
            Self::Gutter => None,
        }
    }

    /// Returns the declared header hierarchy if this is a data column.
    pub fn headers(&self) -> Option<&[String]> {
        match self {
            Self::Data(d) => Some(&d.headers),
            Self::Gutter => None,
        }
    }

    /// Returns the total vertical header tier count (stacked headers plus optional group banner).
    pub fn header_depth(&self) -> usize {
        match self {
            Self::Data(d) => d.header_depth(),
            Self::Gutter => 0,
        }
    }

    /// Returns the maximum single-line display width (in Excel character units) across per-column stacked headers (excluding group banner).
    pub fn max_header_chars(&self) -> usize {
        match self {
            Self::Data(d) => d.max_header_chars(),
            Self::Gutter => 0,
        }
    }

    /// Builder method attaching a horizontal spanning group banner label.
    pub fn with_group(mut self, group: impl Into<String>) -> Self {
        if let Self::Data(d) = &mut self {
            d.group = Some(group.into());
        }
        self
    }

    /// Builder method attaching a single header label.
    pub fn with_header(mut self, header: impl Into<String>) -> Self {
        if let Self::Data(d) = &mut self {
            d.headers.push(header.into());
        }
        self
    }

    /// Builder method attaching multi-tier header labels.
    pub fn with_headers(mut self, headers: impl IntoIterator<Item = impl Into<String>>) -> Self {
        if let Self::Data(d) = &mut self {
            d.headers = headers.into_iter().map(Into::into).collect();
        }
        self
    }

    /// Builder method attaching a formatting preset.
    pub fn with_format(mut self, format: Option<FormatPreset>) -> Self {
        if let Self::Data(d) = &mut self {
            d.format = format;
        }
        self
    }

    /// Builder method attaching a structural style.
    pub fn with_style(mut self, style: Option<SemanticStyle>) -> Self {
        if let Self::Data(d) = &mut self {
            d.style = style;
        }
        self
    }

    /// Builder method attaching visual highlight emphasis.
    pub fn with_highlight(mut self, highlight: Option<bool>) -> Self {
        if let Self::Data(d) = &mut self {
            d.highlight = highlight;
        }
        self
    }

    /// Builder method attaching a semantic background shade.
    pub fn with_shade(mut self, shade: Option<Shade>) -> Self {
        if let Self::Data(d) = &mut self {
            d.shade = shade;
        }
        self
    }

    /// Builder method attaching display precision.
    pub fn with_decimals(mut self, decimals: Option<u32>) -> Self {
        if let Self::Data(d) = &mut self {
            d.decimals = decimals;
        }
        self
    }

    /// Builder method attaching a currency denomination.
    pub fn with_currency(mut self, currency: Option<CurrencyCode>) -> Self {
        if let Self::Data(d) = &mut self {
            d.currency = currency;
        }
        self
    }

    /// Builder method attaching a formula expression.
    pub fn with_expr(mut self, expr: impl Into<String>) -> Self {
        if let Self::Data(d) = &mut self {
            d.expr = Some(expr.into());
        }
        self
    }
}

impl From<DataColumnSpec> for ColumnSpec {
    fn from(d: DataColumnSpec) -> Self {
        Self::Data(d)
    }
}

/// Calculable data column definition within a table specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataColumnSpec {
    pub id: ColId,
    #[serde(default)]
    pub role: AxisRole,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub headers: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<SemanticStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shade: Option<Shade>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<FormatPreset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<CurrencyCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expr: Option<String>,
}

impl DataColumnSpec {
    /// Creates a measure column specification with default attributes and empty headers.
    pub fn new(id: impl Into<ColId>) -> Self {
        Self {
            id: id.into(),
            role: AxisRole::Measure,
            group: None,
            headers: Vec::new(),
            style: None,
            highlight: None,
            shade: None,
            format: None,
            decimals: None,
            currency: None,
            expr: None,
        }
    }

    /// Creates a descriptor column specification with an explicit display label.
    pub fn descriptor(id: impl Into<ColId>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            role: AxisRole::Descriptor,
            group: None,
            headers: vec![label.into()],
            style: None,
            highlight: None,
            shade: None,
            format: None,
            decimals: None,
            currency: None,
            expr: None,
        }
    }

    /// Returns the spanning group banner label if declared.
    pub fn group(&self) -> Option<&str> {
        self.group.as_deref()
    }

    /// Returns the total vertical header tier count (Tier 0 `group` banner plus at least one column header tier when grouped, or `headers.len()` when ungrouped).
    pub fn header_depth(&self) -> usize {
        if self.group.is_some() {
            self.headers.len().max(1) + 1
        } else {
            self.headers.len()
        }
    }

    /// Returns the maximum single-line display width (in Excel character units) across per-column stacked headers (excluding `group`).
    pub fn max_header_chars(&self) -> usize {
        self.headers
            .iter()
            .map(|s| super::max_line_display_width(s))
            .max()
            .unwrap_or(0)
    }

    /// Builder method attaching a horizontal spanning group banner label.
    pub fn with_group(mut self, group: impl Into<String>) -> Self {
        self.group = Some(group.into());
        self
    }

    /// Builder method attaching a single header label.
    pub fn with_header(mut self, header: impl Into<String>) -> Self {
        self.headers.push(header.into());
        self
    }

    /// Builder method attaching multi-tier header labels.
    pub fn with_headers(mut self, headers: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.headers = headers.into_iter().map(Into::into).collect();
        self
    }

    /// Builder method setting the axis role.
    pub fn with_role(mut self, role: AxisRole) -> Self {
        self.role = role;
        self
    }

    /// Builder method attaching a formatting preset.
    pub fn with_format(mut self, format: Option<FormatPreset>) -> Self {
        self.format = format;
        self
    }

    /// Builder method attaching a structural style.
    pub fn with_style(mut self, style: Option<SemanticStyle>) -> Self {
        self.style = style;
        self
    }

    /// Builder method attaching visual highlight emphasis.
    pub fn with_highlight(mut self, highlight: Option<bool>) -> Self {
        self.highlight = highlight;
        self
    }

    /// Builder method attaching a semantic background shade.
    pub fn with_shade(mut self, shade: Option<Shade>) -> Self {
        self.shade = shade;
        self
    }

    /// Builder method attaching display precision.
    pub fn with_decimals(mut self, decimals: Option<u32>) -> Self {
        self.decimals = decimals;
        self
    }

    /// Builder method attaching a currency denomination.
    pub fn with_currency(mut self, currency: Option<CurrencyCode>) -> Self {
        self.currency = currency;
        self
    }

    /// Builder method attaching a formula expression.
    pub fn with_expr(mut self, expr: impl Into<String>) -> Self {
        self.expr = Some(expr.into());
        self
    }
}

/// Explicit literal cell value: number, string, boolean, or null.
#[derive(Debug, Clone, PartialEq)]
pub enum ValueLiteral {
    Number(f64),
    String(String),
    Boolean(bool),
    Null,
}

impl fmt::Display for ValueLiteral {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Number(n) => write!(f, "{}", crate::value::normalize_zero(*n)),
            Self::String(s) => write!(f, "{s}"),
            Self::Boolean(b) => write!(f, "{b}"),
            Self::Null => write!(f, "null"),
        }
    }
}

impl<'de> Deserialize<'de> for ValueLiteral {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct ValueVisitor;

        impl<'de> serde::de::Visitor<'de> for ValueVisitor {
            type Value = ValueLiteral;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a number, string, boolean, or null")
            }

            fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<Self::Value, E> {
                Ok(ValueLiteral::Boolean(v))
            }

            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(ValueLiteral::Number(v as f64))
            }

            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(ValueLiteral::Number(v as f64))
            }

            fn visit_i128<E: serde::de::Error>(self, v: i128) -> Result<Self::Value, E> {
                Ok(ValueLiteral::Number(v as f64))
            }

            fn visit_u128<E: serde::de::Error>(self, v: u128) -> Result<Self::Value, E> {
                Ok(ValueLiteral::Number(v as f64))
            }

            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Ok(ValueLiteral::Number(v))
            }

            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(ValueLiteral::String(v.to_string()))
            }

            fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(ValueLiteral::String(v))
            }

            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(ValueLiteral::Null)
            }

            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(ValueLiteral::Null)
            }
        }

        deserializer.deserialize_any(ValueVisitor)
    }
}

impl Serialize for ValueLiteral {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        match self {
            Self::Number(n) => serializer.serialize_f64(*n),
            Self::String(s) => serializer.serialize_str(s),
            Self::Boolean(b) => serializer.serialize_bool(*b),
            Self::Null => serializer.serialize_unit(),
        }
    }
}

fn deserialize_optional_value_literal<'de, D>(
    deserializer: D,
) -> Result<Option<ValueLiteral>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    ValueLiteral::deserialize(deserializer).map(Some)
}

/// Detailed cell override containing optional value, formula expression, formatting, note, or provenance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct DetailedCellInput {
    #[serde(
        default,
        deserialize_with = "deserialize_optional_value_literal",
        skip_serializing_if = "Option::is_none"
    )]
    pub value: Option<ValueLiteral>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expr: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<SemanticStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shade: Option<Shade>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<FormatPreset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<CurrencyCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indent: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Cell input definition: raw literal, formula expression, or detailed override.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum CellInput {
    Literal(ValueLiteral),
    Detailed(DetailedCellInput),
}

impl<'de> Deserialize<'de> for CellInput {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        struct CellInputVisitor;

        impl<'de> serde::de::Visitor<'de> for CellInputVisitor {
            type Value = CellInput;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(
                    "a literal value (number, string, boolean, or null) or a detailed cell map",
                )
            }

            fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<Self::Value, E> {
                Ok(CellInput::Literal(ValueLiteral::Boolean(v)))
            }

            fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(CellInput::Literal(ValueLiteral::Number(v as f64)))
            }

            fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                Ok(CellInput::Literal(ValueLiteral::Number(v as f64)))
            }

            fn visit_i128<E: serde::de::Error>(self, v: i128) -> Result<Self::Value, E> {
                Ok(CellInput::Literal(ValueLiteral::Number(v as f64)))
            }

            fn visit_u128<E: serde::de::Error>(self, v: u128) -> Result<Self::Value, E> {
                Ok(CellInput::Literal(ValueLiteral::Number(v as f64)))
            }

            fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
                Ok(CellInput::Literal(ValueLiteral::Number(v)))
            }

            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(CellInput::Literal(ValueLiteral::String(v.to_string())))
            }

            fn visit_string<E: serde::de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(CellInput::Literal(ValueLiteral::String(v)))
            }

            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(CellInput::Literal(ValueLiteral::Null))
            }

            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(CellInput::Literal(ValueLiteral::Null))
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                map: A,
            ) -> Result<Self::Value, A::Error> {
                let detailed = DetailedCellInput::deserialize(
                    serde::de::value::MapAccessDeserializer::new(map),
                )?;
                Ok(CellInput::Detailed(detailed))
            }
        }

        deserializer.deserialize_any(CellInputVisitor)
    }
}

impl CellInput {
    /// Constructs a literal number cell input.
    pub fn number(n: impl Into<f64>) -> Self {
        Self::Literal(ValueLiteral::Number(n.into()))
    }

    /// Constructs a literal string cell input.
    pub fn string(s: impl Into<String>) -> Self {
        Self::Literal(ValueLiteral::String(s.into()))
    }

    /// Constructs a literal boolean cell input.
    pub fn boolean(b: bool) -> Self {
        Self::Literal(ValueLiteral::Boolean(b))
    }

    /// Constructs an explicit null cell input.
    pub fn null() -> Self {
        Self::Literal(ValueLiteral::Null)
    }

    /// Constructs a formula expression cell override.
    pub fn formula(expr: impl Into<String>) -> Self {
        Self::Detailed(DetailedCellInput {
            expr: Some(expr.into()),
            ..Default::default()
        })
    }

    /// Returns the literal value reference if present.
    pub fn as_value(&self) -> Option<&ValueLiteral> {
        match self {
            Self::Literal(lit) => Some(lit),
            Self::Detailed(d) => d.value.as_ref(),
        }
    }

    /// Returns the formula expression string if present.
    pub fn as_expr(&self) -> Option<&str> {
        match self {
            Self::Literal(_) => None,
            Self::Detailed(d) => d.expr.as_deref(),
        }
    }

    /// Returns the structural style override if present.
    pub fn style(&self) -> Option<SemanticStyle> {
        match self {
            Self::Literal(_) => None,
            Self::Detailed(d) => d.style,
        }
    }

    /// Returns the visual emphasis override if present.
    pub fn highlight(&self) -> Option<bool> {
        match self {
            Self::Literal(_) => None,
            Self::Detailed(d) => d.highlight,
        }
    }

    /// Returns the semantic background shade override if present.
    pub fn shade(&self) -> Option<Shade> {
        match self {
            Self::Literal(_) => None,
            Self::Detailed(d) => d.shade,
        }
    }

    /// Returns the format preset override if present.
    pub fn format(&self) -> Option<FormatPreset> {
        match self {
            Self::Literal(_) => None,
            Self::Detailed(d) => d.format,
        }
    }

    /// Returns the display precision override if present.
    pub fn decimals(&self) -> Option<u32> {
        match self {
            Self::Literal(_) => None,
            Self::Detailed(d) => d.decimals,
        }
    }

    /// Returns the currency override if present.
    pub fn currency(&self) -> Option<CurrencyCode> {
        match self {
            Self::Literal(_) => None,
            Self::Detailed(d) => d.currency,
        }
    }

    /// Returns the audit note if present.
    pub fn note(&self) -> Option<&str> {
        match self {
            Self::Literal(_) => None,
            Self::Detailed(d) => d.note.as_deref(),
        }
    }

    /// Returns the typographic cell indentation if present.
    pub fn indent(&self) -> Option<u8> {
        match self {
            Self::Literal(_) => None,
            Self::Detailed(d) => d.indent,
        }
    }
}

impl From<DetailedCellInput> for CellInput {
    fn from(d: DetailedCellInput) -> Self {
        Self::Detailed(d)
    }
}

impl From<f64> for CellInput {
    fn from(n: f64) -> Self {
        Self::number(n)
    }
}

impl From<i64> for CellInput {
    fn from(n: i64) -> Self {
        Self::number(n as f64)
    }
}

impl From<i32> for CellInput {
    fn from(n: i32) -> Self {
        Self::number(n as f64)
    }
}

impl From<&str> for CellInput {
    fn from(s: &str) -> Self {
        Self::string(s)
    }
}

impl From<String> for CellInput {
    fn from(s: String) -> Self {
        Self::string(s)
    }
}

impl From<bool> for CellInput {
    fn from(b: bool) -> Self {
        Self::boolean(b)
    }
}

/// Row definition within a table specification: calculable data row, visual section header, or blank spacing gutter.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RowSpec {
    Data(DataRowSpec),
    SectionHeader(SectionHeaderRowSpec),
    Gutter,
}

impl<'de> Deserialize<'de> for RowSpec {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        enum RowKind {
            Data,
            SectionHeader,
            Gutter,
        }

        // Strict lossless buffer for row entries, preserving i128/u128 while enforcing
        // uniform key-order symmetry and strict string map keys across all row variants
        // (Serde's internal ContentVisitor used by `#[serde(tag = "kind")]` rejects 128-bit ints).
        enum BufferedValue {
            Bool(bool),
            I64(i64),
            U64(u64),
            I128(i128),
            U128(u128),
            F64(f64),
            String(String),
            Unit,
            Seq(Vec<BufferedValue>),
            Map(Vec<(String, BufferedValue)>),
        }

        impl<'de> Deserialize<'de> for BufferedValue {
            fn deserialize<D2>(deserializer: D2) -> Result<Self, D2::Error>
            where
                D2: serde::Deserializer<'de>,
            {
                struct BufferedVisitor;

                impl<'de> serde::de::Visitor<'de> for BufferedVisitor {
                    type Value = BufferedValue;

                    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                        formatter.write_str("any row field value")
                    }

                    fn visit_bool<E: serde::de::Error>(self, v: bool) -> Result<Self::Value, E> {
                        Ok(BufferedValue::Bool(v))
                    }

                    fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<Self::Value, E> {
                        Ok(BufferedValue::I64(v))
                    }

                    fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<Self::Value, E> {
                        Ok(BufferedValue::U64(v))
                    }

                    fn visit_i128<E: serde::de::Error>(self, v: i128) -> Result<Self::Value, E> {
                        Ok(BufferedValue::I128(v))
                    }

                    fn visit_u128<E: serde::de::Error>(self, v: u128) -> Result<Self::Value, E> {
                        Ok(BufferedValue::U128(v))
                    }

                    fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<Self::Value, E> {
                        Ok(BufferedValue::F64(v))
                    }

                    fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Self::Value, E> {
                        Ok(BufferedValue::String(v.to_string()))
                    }

                    fn visit_string<E: serde::de::Error>(
                        self,
                        v: String,
                    ) -> Result<Self::Value, E> {
                        Ok(BufferedValue::String(v))
                    }

                    fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                        Ok(BufferedValue::Unit)
                    }

                    fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                        Ok(BufferedValue::Unit)
                    }

                    fn visit_some<D3>(self, deserializer: D3) -> Result<Self::Value, D3::Error>
                    where
                        D3: serde::Deserializer<'de>,
                    {
                        BufferedValue::deserialize(deserializer)
                    }

                    fn visit_seq<A: serde::de::SeqAccess<'de>>(
                        self,
                        mut seq: A,
                    ) -> Result<Self::Value, A::Error> {
                        let mut items = Vec::with_capacity(seq.size_hint().unwrap_or(0));
                        while let Some(elem) = seq.next_element()? {
                            items.push(elem);
                        }
                        Ok(BufferedValue::Seq(items))
                    }

                    fn visit_map<A: serde::de::MapAccess<'de>>(
                        self,
                        mut map: A,
                    ) -> Result<Self::Value, A::Error> {
                        let mut entries = Vec::with_capacity(map.size_hint().unwrap_or(0));
                        while let Some((key, value)) = map.next_entry::<String, BufferedValue>()? {
                            entries.push((key, value));
                        }
                        Ok(BufferedValue::Map(entries))
                    }
                }

                deserializer.deserialize_any(BufferedVisitor)
            }
        }

        struct BufferedDeserializer<E> {
            value: BufferedValue,
            _error: PhantomData<E>,
        }

        impl<E> BufferedDeserializer<E> {
            fn new(value: BufferedValue) -> Self {
                Self {
                    value,
                    _error: PhantomData,
                }
            }
        }

        impl<'de, E: serde::de::Error> serde::de::IntoDeserializer<'de, E> for BufferedDeserializer<E> {
            type Deserializer = Self;

            fn into_deserializer(self) -> Self::Deserializer {
                self
            }
        }

        impl<'de, E: serde::de::Error> serde::Deserializer<'de> for BufferedDeserializer<E> {
            type Error = E;

            fn deserialize_any<V: serde::de::Visitor<'de>>(
                self,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                match self.value {
                    BufferedValue::Bool(v) => visitor.visit_bool(v),
                    BufferedValue::I64(v) => visitor.visit_i64(v),
                    BufferedValue::U64(v) => visitor.visit_u64(v),
                    BufferedValue::I128(v) => visitor.visit_i128(v),
                    BufferedValue::U128(v) => visitor.visit_u128(v),
                    BufferedValue::F64(v) => visitor.visit_f64(v),
                    BufferedValue::String(v) => visitor.visit_string(v),
                    BufferedValue::Unit => visitor.visit_unit(),
                    BufferedValue::Seq(items) => {
                        let iter = items.into_iter().map(Self::new);
                        serde::de::value::SeqDeserializer::new(iter).deserialize_any(visitor)
                    }
                    BufferedValue::Map(entries) => {
                        let iter = entries.into_iter().map(|(k, v)| (k, Self::new(v)));
                        serde::de::value::MapDeserializer::new(iter).deserialize_any(visitor)
                    }
                }
            }

            fn deserialize_option<V: serde::de::Visitor<'de>>(
                self,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                match self.value {
                    BufferedValue::Unit => visitor.visit_none(),
                    other @ (BufferedValue::Bool(_)
                    | BufferedValue::I64(_)
                    | BufferedValue::U64(_)
                    | BufferedValue::I128(_)
                    | BufferedValue::U128(_)
                    | BufferedValue::F64(_)
                    | BufferedValue::String(_)
                    | BufferedValue::Seq(_)
                    | BufferedValue::Map(_)) => visitor.visit_some(Self::new(other)),
                }
            }

            fn deserialize_newtype_struct<V: serde::de::Visitor<'de>>(
                self,
                _name: &'static str,
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                visitor.visit_newtype_struct(self)
            }

            fn deserialize_enum<V: serde::de::Visitor<'de>>(
                self,
                _name: &'static str,
                _variants: &'static [&'static str],
                visitor: V,
            ) -> Result<V::Value, Self::Error> {
                match self.value {
                    BufferedValue::String(variant) => {
                        visitor.visit_enum(serde::de::IntoDeserializer::into_deserializer(variant))
                    }
                    BufferedValue::Map(entries) => {
                        let mut iter = entries.into_iter();
                        let Some((variant, value)) = iter.next() else {
                            return Err(serde::de::Error::invalid_value(
                                serde::de::Unexpected::Map,
                                &"map with a single key",
                            ));
                        };
                        if iter.next().is_some() {
                            return Err(serde::de::Error::invalid_value(
                                serde::de::Unexpected::Map,
                                &"map with a single key",
                            ));
                        }
                        visitor.visit_enum(serde::de::value::MapAccessDeserializer::new(
                            serde::de::value::MapDeserializer::new(std::iter::once((
                                variant,
                                Self::new(value),
                            ))),
                        ))
                    }
                    other @ (BufferedValue::Bool(_)
                    | BufferedValue::I64(_)
                    | BufferedValue::U64(_)
                    | BufferedValue::I128(_)
                    | BufferedValue::U128(_)
                    | BufferedValue::F64(_)
                    | BufferedValue::Unit
                    | BufferedValue::Seq(_)) => Self::new(other).deserialize_any(visitor),
                }
            }

            serde::forward_to_deserialize_any! {
                bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string
                bytes byte_buf unit unit_struct seq tuple tuple_struct map struct
                identifier ignored_any
            }
        }

        struct RowSpecVisitor;

        impl<'de> serde::de::Visitor<'de> for RowSpecVisitor {
            type Value = RowSpec;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a row specification map with a 'kind' tag")
            }

            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut entries: Vec<(String, BufferedValue)> =
                    Vec::with_capacity(map.size_hint().unwrap_or(0));
                let mut kind: Option<RowKind> = None;

                while let Some(key) = map.next_key::<String>()? {
                    if key == "kind" {
                        if kind.is_some() {
                            return Err(serde::de::Error::duplicate_field("kind"));
                        }
                        let raw_kind = map.next_value::<String>()?;
                        kind = Some(match raw_kind.as_str() {
                            "data" => RowKind::Data,
                            "section_header" => RowKind::SectionHeader,
                            "gutter" => RowKind::Gutter,
                            other => {
                                return Err(serde::de::Error::unknown_variant(
                                    other,
                                    &["data", "section_header", "gutter"],
                                ));
                            }
                        });
                        continue;
                    }
                    let value = map.next_value::<BufferedValue>()?;
                    entries.push((key, value));
                }

                let Some(kind) = kind else {
                    return Err(serde::de::Error::missing_field("kind"));
                };

                match kind {
                    RowKind::Data => {
                        let iter = entries
                            .into_iter()
                            .map(|(k, v)| (k, BufferedDeserializer::<A::Error>::new(v)));
                        DataRowSpec::deserialize(serde::de::value::MapDeserializer::new(iter))
                            .map(RowSpec::Data)
                    }
                    RowKind::SectionHeader => {
                        let iter = entries
                            .into_iter()
                            .map(|(k, v)| (k, BufferedDeserializer::<A::Error>::new(v)));
                        SectionHeaderRowSpec::deserialize(serde::de::value::MapDeserializer::new(
                            iter,
                        ))
                        .map(RowSpec::SectionHeader)
                    }
                    RowKind::Gutter => {
                        if let Some((extra_key, _)) = entries.into_iter().next() {
                            return Err(serde::de::Error::unknown_field(&extra_key, &["kind"]));
                        }
                        Ok(RowSpec::Gutter)
                    }
                }
            }
        }

        deserializer.deserialize_map(RowSpecVisitor)
    }
}

impl RowSpec {
    /// Constructs a calculable data row specification.
    pub fn new(id: impl Into<RowId>) -> Self {
        Self::Data(DataRowSpec::new(id))
    }

    /// Constructs a visual section header row specification.
    pub fn section_header(title: impl Into<String>) -> Self {
        Self::SectionHeader(SectionHeaderRowSpec::new(title))
    }

    /// Constructs a spacing gutter row specification.
    pub fn gutter() -> Self {
        Self::Gutter
    }

    /// Returns the row identifier if this is a data row.
    pub fn id(&self) -> Option<&RowId> {
        match self {
            Self::Data(d) => Some(&d.id),
            Self::SectionHeader(_) | Self::Gutter => None,
        }
    }

    /// Builder method attaching a formatting preset.
    pub fn with_format(mut self, format: Option<FormatPreset>) -> Self {
        if let Self::Data(d) = &mut self {
            d.format = format;
        }
        self
    }

    /// Builder method attaching a structural style.
    pub fn with_style(mut self, style: Option<SemanticStyle>) -> Self {
        if let Self::Data(d) = &mut self {
            d.style = style;
        }
        self
    }

    /// Builder method attaching visual highlight emphasis.
    pub fn with_highlight(mut self, highlight: Option<bool>) -> Self {
        if let Self::Data(d) = &mut self {
            d.highlight = highlight;
        }
        self
    }

    /// Builder method attaching a semantic background shade.
    pub fn with_shade(mut self, shade: Option<Shade>) -> Self {
        if let Self::Data(d) = &mut self {
            d.shade = shade;
        }
        self
    }

    /// Builder method attaching display precision.
    pub fn with_decimals(mut self, decimals: Option<u32>) -> Self {
        if let Self::Data(d) = &mut self {
            d.decimals = decimals;
        }
        self
    }

    /// Builder method attaching a currency denomination.
    pub fn with_currency(mut self, currency: Option<CurrencyCode>) -> Self {
        if let Self::Data(d) = &mut self {
            d.currency = currency;
        }
        self
    }

    /// Builder method attaching a formula expression.
    pub fn with_expr(mut self, expr: impl Into<String>) -> Self {
        if let Self::Data(d) = &mut self {
            d.expr = Some(expr.into());
        }
        self
    }

    /// Builder method attaching cell inputs.
    pub fn with_cells(mut self, cells: IndexMap<ColId, CellInput>) -> Self {
        if let Self::Data(d) = &mut self {
            d.cells = cells;
        }
        self
    }

    /// Builder method attaching a single cell input.
    pub fn with_cell(mut self, col: impl Into<ColId>, cell: impl Into<CellInput>) -> Self {
        if let Self::Data(d) = &mut self {
            d.cells.insert(col.into(), cell.into());
        }
        self
    }
}

impl From<DataRowSpec> for RowSpec {
    fn from(d: DataRowSpec) -> Self {
        Self::Data(d)
    }
}

impl From<SectionHeaderRowSpec> for RowSpec {
    fn from(h: SectionHeaderRowSpec) -> Self {
        Self::SectionHeader(h)
    }
}

/// Calculable data row definition within a table specification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DataRowSpec {
    pub id: RowId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<SemanticStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlight: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shade: Option<Shade>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<FormatPreset>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<CurrencyCode>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expr: Option<String>,
    #[serde(default, skip_serializing_if = "IndexMap::is_empty")]
    pub cells: IndexMap<ColId, CellInput>,
}

impl DataRowSpec {
    /// Creates a data row specification with default attributes.
    pub fn new(id: impl Into<RowId>) -> Self {
        Self {
            id: id.into(),
            style: None,
            highlight: None,
            shade: None,
            format: None,
            decimals: None,
            currency: None,
            expr: None,
            cells: IndexMap::new(),
        }
    }

    /// Builder method attaching a formatting preset.
    pub fn with_format(mut self, format: Option<FormatPreset>) -> Self {
        self.format = format;
        self
    }

    /// Builder method attaching a structural style.
    pub fn with_style(mut self, style: Option<SemanticStyle>) -> Self {
        self.style = style;
        self
    }

    /// Builder method attaching visual highlight emphasis.
    pub fn with_highlight(mut self, highlight: Option<bool>) -> Self {
        self.highlight = highlight;
        self
    }

    /// Builder method attaching a semantic background shade.
    pub fn with_shade(mut self, shade: Option<Shade>) -> Self {
        self.shade = shade;
        self
    }

    /// Builder method attaching display precision.
    pub fn with_decimals(mut self, decimals: Option<u32>) -> Self {
        self.decimals = decimals;
        self
    }

    /// Builder method attaching a currency denomination.
    pub fn with_currency(mut self, currency: Option<CurrencyCode>) -> Self {
        self.currency = currency;
        self
    }

    /// Builder method attaching a formula expression.
    pub fn with_expr(mut self, expr: impl Into<String>) -> Self {
        self.expr = Some(expr.into());
        self
    }

    /// Builder method attaching cell inputs.
    pub fn with_cells(mut self, cells: IndexMap<ColId, CellInput>) -> Self {
        self.cells = cells;
        self
    }

    /// Builder method attaching a single cell input.
    pub fn with_cell(mut self, col: impl Into<ColId>, cell: impl Into<CellInput>) -> Self {
        self.cells.insert(col.into(), cell.into());
        self
    }
}

/// Visual section header row specification without calculable cells.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SectionHeaderRowSpec {
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub indent: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

impl SectionHeaderRowSpec {
    /// Creates a new section header row specification.
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            indent: None,
            note: None,
        }
    }

    /// Builder method attaching typographic indentation.
    pub fn with_indent(mut self, indent: Option<u8>) -> Self {
        self.indent = indent;
        self
    }

    /// Builder method attaching an audit note.
    pub fn with_note(mut self, note: impl Into<String>) -> Self {
        self.note = Some(note.into());
        self
    }
}

impl Default for TableSpec {
    fn default() -> Self {
        Self::new("", "")
    }
}

/// Table specification schema for standalone 2D calculation tables.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TableSpec {
    pub id: TableId,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subtitles: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub currency: Option<CurrencyCode>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub collapsible: bool,
    pub columns: Vec<ColumnSpec>,
    pub rows: Vec<RowSpec>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub conditional_formats: Vec<ConditionalFormatSpec>,
}

impl TableSpec {
    /// Creates a table specification with empty columns and rows.
    pub fn new(id: impl Into<TableId>, title: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            subtitles: Vec::new(),
            currency: None,
            collapsible: false,
            columns: Vec::new(),
            rows: Vec::new(),
            conditional_formats: Vec::new(),
        }
    }

    /// Builder method attaching a subtitle banner.
    pub fn with_subtitle(mut self, subtitle: impl Into<String>) -> Self {
        self.subtitles.push(subtitle.into());
        self
    }

    /// Builder method attaching multi-row subtitle banners.
    pub fn with_subtitles(
        mut self,
        subtitles: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.subtitles = subtitles.into_iter().map(Into::into).collect();
        self
    }

    /// Builder method setting whether the table is collapsible into its title banner.
    pub fn with_collapsible(mut self, collapsible: bool) -> Self {
        self.collapsible = collapsible;
        self
    }

    /// Builder method attaching default table currency.
    pub fn with_currency(mut self, currency: Option<CurrencyCode>) -> Self {
        self.currency = currency;
        self
    }

    /// Builder method appending a value-based conditional formatting rule.
    pub fn with_conditional_format(mut self, rule: ConditionalFormatSpec) -> Self {
        self.conditional_formats.push(rule);
        self
    }

    /// Builder method attaching a sequence of value-based conditional formatting rules.
    pub fn with_conditional_formats(
        mut self,
        rules: impl IntoIterator<Item = ConditionalFormatSpec>,
    ) -> Self {
        self.conditional_formats = rules.into_iter().collect();
        self
    }

    /// Returns an iterator over all declared data column IDs.
    pub fn col_ids(&self) -> impl Iterator<Item = &ColId> {
        self.columns.iter().filter_map(|c| c.id())
    }

    /// Returns an iterator over all declared data row IDs.
    pub fn row_ids(&self) -> impl Iterator<Item = &RowId> {
        self.rows.iter().filter_map(|r| r.id())
    }

    /// Returns true if the table contains a data column with the given identifier.
    pub fn contains_col(&self, id: &ColId) -> bool {
        self.columns.iter().any(|c| c.id() == Some(id))
    }

    /// Returns true if the table contains a data row with the given identifier.
    pub fn contains_row(&self, id: &RowId) -> bool {
        self.rows.iter().any(|r| r.id() == Some(id))
    }

    /// Returns the column specification for a column ID if found.
    pub fn get_column(&self, id: &ColId) -> Option<&DataColumnSpec> {
        self.columns.iter().find_map(|c| match c {
            ColumnSpec::Data(d) => (&d.id == id).then_some(d),
            ColumnSpec::Gutter => None,
        })
    }

    /// Returns the row specification for a row ID if found.
    pub fn get_row(&self, id: &RowId) -> Option<&DataRowSpec> {
        self.rows.iter().find_map(|r| match r {
            RowSpec::Data(d) => (&d.id == id).then_some(d),
            RowSpec::SectionHeader(_) | RowSpec::Gutter => None,
        })
    }

    /// Validates all table-level domain invariants.
    pub fn validate(&self) -> Result<(), ModelError> {
        if !is_valid_table_id(self.id.as_str()) {
            return Err(ModelError::InvalidTableId {
                table: self.id.clone(),
            });
        }
        validate_utf16_len(&self.id, &self.title, MAX_EXCEL_CELL_STRING_UTF16, || {
            "title".to_string()
        })?;
        for (idx, subtitle) in self.subtitles.iter().enumerate() {
            if subtitle.trim().is_empty() {
                return Err(ModelError::EmptyTableSubtitle {
                    table: self.id.clone(),
                });
            }
            validate_utf16_len(&self.id, subtitle, MAX_EXCEL_CELL_STRING_UTF16, || {
                format!("subtitle #{idx}")
            })?;
        }

        self.validate_columns()?;
        self.validate_rows()?;
        self.validate_cells()?;
        validate_table_conditional_formats(self)?;
        Ok(())
    }

    fn validate_columns(&self) -> Result<(), ModelError> {
        if !self
            .columns
            .iter()
            .any(|col| matches!(col, ColumnSpec::Data(_)))
        {
            return Err(ModelError::EmptyColumns {
                table: self.id.clone(),
            });
        }

        let mut seen_cols = IndexSet::new();

        for col in &self.columns {
            let data_col = match col {
                ColumnSpec::Data(d) => d,
                ColumnSpec::Gutter => continue,
            };

            if data_col.id.trim().is_empty() {
                return Err(ModelError::EmptyColumnId {
                    table: self.id.clone(),
                });
            }

            if !seen_cols.insert(&data_col.id) {
                return Err(ModelError::DuplicateColumnId {
                    table: self.id.clone(),
                    column: data_col.id.clone(),
                });
            }

            if let Some(group) = &data_col.group {
                if group.trim().is_empty() {
                    return Err(ModelError::EmptyColumnGroup {
                        table: self.id.clone(),
                        column: data_col.id.clone(),
                    });
                }
                validate_utf16_len(&self.id, group, MAX_EXCEL_CELL_STRING_UTF16, || {
                    format!("column '{}' group", data_col.id)
                })?;
            }

            for (idx, header) in data_col.headers.iter().enumerate() {
                validate_utf16_len(&self.id, header, MAX_EXCEL_CELL_STRING_UTF16, || {
                    format!("column '{}' header #{idx}", data_col.id)
                })?;
            }

            if let Some(decimals) = data_col.decimals
                && decimals > MAX_DECIMAL_PRECISION
            {
                return Err(ModelError::PrecisionOutOfBounds {
                    table: self.id.clone(),
                    context: format!("column '{}'", data_col.id),
                    decimals,
                    max: MAX_DECIMAL_PRECISION,
                });
            }

            if let (Some(format), Some(currency)) = (data_col.format, data_col.currency)
                && format != FormatPreset::Currency
            {
                return Err(ModelError::InvalidCurrencyForPreset {
                    table: self.id.clone(),
                    context: format!("column '{}'", data_col.id),
                    preset: format,
                    currency,
                });
            }

            if let (Some(format), Some(decimals)) = (data_col.format, data_col.decimals)
                && !format.supports_decimals()
            {
                return Err(ModelError::InvalidPrecisionForPreset {
                    table: self.id.clone(),
                    context: format!("column '{}'", data_col.id),
                    preset: format,
                    decimals,
                });
            }
        }
        Ok(())
    }

    fn validate_rows(&self) -> Result<(), ModelError> {
        if !self.rows.iter().any(|row| matches!(row, RowSpec::Data(_))) {
            return Err(ModelError::EmptyRows {
                table: self.id.clone(),
            });
        }

        let mut seen_rows = IndexSet::new();
        for (row_idx, row) in self.rows.iter().enumerate() {
            let data_row = match row {
                RowSpec::Data(d) => d,
                RowSpec::SectionHeader(sh) => {
                    validate_utf16_len(&self.id, &sh.title, MAX_EXCEL_CELL_STRING_UTF16, || {
                        format!("section header #{row_idx} title")
                    })?;
                    if let Some(note) = &sh.note {
                        validate_utf16_len(&self.id, note, MAX_EXCEL_NOTE_UTF16, || {
                            format!("section header #{row_idx} note")
                        })?;
                    }
                    continue;
                }
                RowSpec::Gutter => continue,
            };

            if data_row.id.trim().is_empty() {
                return Err(ModelError::EmptyRowId {
                    table: self.id.clone(),
                });
            }

            if !seen_rows.insert(&data_row.id) {
                return Err(ModelError::DuplicateRowId {
                    table: self.id.clone(),
                    row: data_row.id.clone(),
                });
            }

            if let Some(decimals) = data_row.decimals
                && decimals > MAX_DECIMAL_PRECISION
            {
                return Err(ModelError::PrecisionOutOfBounds {
                    table: self.id.clone(),
                    context: format!("row '{}'", data_row.id),
                    decimals,
                    max: MAX_DECIMAL_PRECISION,
                });
            }

            if let (Some(format), Some(currency)) = (data_row.format, data_row.currency)
                && format != FormatPreset::Currency
            {
                return Err(ModelError::InvalidCurrencyForPreset {
                    table: self.id.clone(),
                    context: format!("row '{}'", data_row.id),
                    preset: format,
                    currency,
                });
            }

            if let (Some(format), Some(decimals)) = (data_row.format, data_row.decimals)
                && !format.supports_decimals()
            {
                return Err(ModelError::InvalidPrecisionForPreset {
                    table: self.id.clone(),
                    context: format!("row '{}'", data_row.id),
                    preset: format,
                    decimals,
                });
            }
        }
        Ok(())
    }

    fn validate_cells(&self) -> Result<(), ModelError> {
        let col_roles: IndexMap<&ColId, AxisRole> = self
            .columns
            .iter()
            .filter_map(|c| match c {
                ColumnSpec::Data(d) => Some((&d.id, d.role)),
                ColumnSpec::Gutter => None,
            })
            .collect();

        for row in &self.rows {
            let data_row = match row {
                RowSpec::Data(d) => d,
                RowSpec::SectionHeader(_) | RowSpec::Gutter => continue,
            };

            for (col_id, cell_input) in &data_row.cells {
                let Some(role) = col_roles.get(col_id) else {
                    return Err(ModelError::UnknownCellColumn {
                        table: self.id.clone(),
                        row: data_row.id.clone(),
                        column: col_id.clone(),
                    });
                };

                if let Some(indent) = cell_input.indent()
                    && indent > 0
                    && !role.is_descriptor()
                {
                    return Err(ModelError::InvalidIndentOnMeasureCell {
                        table: self.id.clone(),
                        row: data_row.id.clone(),
                        column: col_id.clone(),
                        indent,
                    });
                }

                if let Some(value) = cell_input.as_value() {
                    match value {
                        ValueLiteral::Number(n) if !n.is_finite() => {
                            return Err(ModelError::NonFiniteCellNumber {
                                table: self.id.clone(),
                                row: data_row.id.clone(),
                                column: col_id.clone(),
                                value: *n,
                            });
                        }
                        ValueLiteral::String(s) => {
                            validate_utf16_len(&self.id, s, MAX_EXCEL_CELL_STRING_UTF16, || {
                                format!("row '{}', column '{}' cell", data_row.id, col_id)
                            })?;
                        }
                        ValueLiteral::Number(_) | ValueLiteral::Boolean(_) | ValueLiteral::Null => {
                        }
                    }
                }

                if let CellInput::Detailed(d) = cell_input {
                    let has_value = d.value.is_some();
                    let has_expr = d.expr.is_some();
                    if has_value && has_expr {
                        return Err(ModelError::MutuallyExclusiveCellPayload {
                            table: self.id.clone(),
                            row: data_row.id.clone(),
                            column: col_id.clone(),
                        });
                    }
                    if !has_value && !has_expr {
                        return Err(ModelError::EmptyCellPayload {
                            table: self.id.clone(),
                            row: data_row.id.clone(),
                            column: col_id.clone(),
                        });
                    }
                    if let Some(note) = &d.note {
                        validate_utf16_len(&self.id, note, MAX_EXCEL_NOTE_UTF16, || {
                            format!("row '{}', column '{}' cell note", data_row.id, col_id)
                        })?;
                    }
                    if let Some(decimals) = d.decimals
                        && decimals > MAX_DECIMAL_PRECISION
                    {
                        return Err(ModelError::PrecisionOutOfBounds {
                            table: self.id.clone(),
                            context: format!("row '{}', column '{}' cell", data_row.id, col_id),
                            decimals,
                            max: MAX_DECIMAL_PRECISION,
                        });
                    }
                    if let (Some(format), Some(currency)) = (d.format, d.currency)
                        && format != FormatPreset::Currency
                    {
                        return Err(ModelError::InvalidCurrencyForPreset {
                            table: self.id.clone(),
                            context: format!("row '{}', column '{}' cell", data_row.id, col_id),
                            preset: format,
                            currency,
                        });
                    }
                    if let (Some(format), Some(decimals)) = (d.format, d.decimals)
                        && !format.supports_decimals()
                    {
                        return Err(ModelError::InvalidPrecisionForPreset {
                            table: self.id.clone(),
                            context: format!("row '{}', column '{}' cell", data_row.id, col_id),
                            preset: format,
                            decimals,
                        });
                    }
                }
            }
        }
        Ok(())
    }
}

/// Validates cross-table identifier uniqueness and per-table schema invariants across a workbook.
pub fn validate_tables(tables: &[TableSpec]) -> Result<(), ModelError> {
    let mut seen = IndexSet::with_capacity(tables.len());
    for table in tables {
        if !seen.insert(&table.id) {
            return Err(ModelError::DuplicateTableId {
                table: table.id.clone(),
            });
        }
        table.validate()?;
    }
    Ok(())
}
