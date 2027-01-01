//! Theme-to-OpenXML format synthesis, color translation, and style deduplication engine.

use indexmap::IndexMap;
use rust_xlsxwriter::{Color, Format, FormatAlign, FormatBorder, FormatUnderline};

use super::error::EmissionError;
use crate::compiler::layout::{HeaderTierPosition, StyleRole};
use crate::model::conditional_format::{
    DiscreteFormatStyle, ScaleDirection, SemanticTone, ToneStyleMode,
};
use crate::model::format::{CurrencyCode, FormatPreset, SemanticStyle, Shade};
use crate::model::table::AxisRole;
use crate::model::theme::{
    BorderStyle, ConditionalFormatThemeConfig, PaletteConfig, Theme, ToneStyle, parse_hex_rgb,
};

/// Parses a hexadecimal color string (`#RGB`, `#RRGGBB`, or `#RRGGBBAA`) into a `rust_xlsxwriter::Color`.
pub fn parse_hex_color(field: &str, s: &str) -> Result<Color, EmissionError> {
    let rgb_u32 = parse_hex_rgb(s).ok_or_else(|| EmissionError::InvalidColor {
        field: field.to_string(),
        color: s.to_string(),
    })?;

    Ok(Color::RGB(rgb_u32))
}

/// Parses a fill color string into `Option<rust_xlsxwriter::Color>`.
///
/// Accepts `"none"` and `"transparent"` (case-insensitive) as transparent (`Ok(None)`),
/// or standard hexadecimal colors (`#RGB`, `#RRGGBB`, `#RRGGBBAA`) as `Ok(Some(Color))`.
pub fn parse_fill_color(field: &str, s: &str) -> Result<Option<Color>, EmissionError> {
    if s.eq_ignore_ascii_case("none") || s.eq_ignore_ascii_case("transparent") {
        Ok(None)
    } else {
        parse_hex_color(field, s).map(Some)
    }
}

/// Returns true when a theme number format template should emit a custom OpenXML `<numFmt>`
/// instead of falling back to native General (`numFmtId="0"`).
fn is_custom_num_format(mask: &str) -> bool {
    !mask.is_empty() && !mask.eq_ignore_ascii_case("General")
}

/// Translates f8 model border style into `rust_xlsxwriter::FormatBorder`.
#[must_use]
pub const fn translate_border_style(style: BorderStyle) -> FormatBorder {
    match style {
        BorderStyle::None => FormatBorder::None,
        BorderStyle::Thin => FormatBorder::Thin,
        BorderStyle::Medium => FormatBorder::Medium,
        BorderStyle::Thick => FormatBorder::Thick,
        BorderStyle::Double => FormatBorder::Double,
        BorderStyle::Dashed => FormatBorder::Dashed,
        BorderStyle::Dotted => FormatBorder::Dotted,
        BorderStyle::Hair => FormatBorder::Hair,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ParsedPalette {
    table_title_fill: Option<Color>,
    table_title_text: Color,
    table_subtitle_text: Color,
    super_header_fill: Option<Color>,
    super_header_text: Color,
    col_header_fill: Option<Color>,
    col_header_text: Color,
    section_header_fill: Option<Color>,
    section_header_text: Color,
    data_fill: Option<Color>,
    data_text: Color,
    subtotal_fill: Option<Color>,
    subtotal_text: Color,
    total_fill: Option<Color>,
    total_text: Color,
    input_text: Color,
    formula_text: Color,
    shade_muted_fill: Option<Color>,
    shade_alt_fill: Option<Color>,
    highlight_fill: Option<Color>,
    highlight_text: Color,
    gridline_color: Color,
    border_color: Color,
    total_border_color: Color,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ParsedToneStyle {
    fill: Color,
    text: Color,
}

impl ParsedToneStyle {
    fn from_config(prefix: &str, tone: &ToneStyle) -> Result<Self, EmissionError> {
        Ok(Self {
            fill: parse_hex_color(&format!("{prefix}.fill"), &tone.fill)?,
            text: parse_hex_color(&format!("{prefix}.text"), &tone.text)?,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ParsedConditionalFormatTheme {
    positive: ParsedToneStyle,
    negative: ParsedToneStyle,
    warning: ParsedToneStyle,
    neutral: ParsedToneStyle,
    diverging_low: Color,
    diverging_mid: Color,
    diverging_high: Color,
    sequential_low: Color,
    sequential_high: Color,
}

impl ParsedConditionalFormatTheme {
    fn from_config(cf: &ConditionalFormatThemeConfig) -> Result<Self, EmissionError> {
        Ok(Self {
            positive: ParsedToneStyle::from_config("conditional_formats.positive", &cf.positive)?,
            negative: ParsedToneStyle::from_config("conditional_formats.negative", &cf.negative)?,
            warning: ParsedToneStyle::from_config("conditional_formats.warning", &cf.warning)?,
            neutral: ParsedToneStyle::from_config("conditional_formats.neutral", &cf.neutral)?,
            diverging_low: parse_hex_color("conditional_formats.diverging_low", &cf.diverging_low)?,
            diverging_mid: parse_hex_color("conditional_formats.diverging_mid", &cf.diverging_mid)?,
            diverging_high: parse_hex_color(
                "conditional_formats.diverging_high",
                &cf.diverging_high,
            )?,
            sequential_low: parse_hex_color(
                "conditional_formats.sequential_low",
                &cf.sequential_low,
            )?,
            sequential_high: parse_hex_color(
                "conditional_formats.sequential_high",
                &cf.sequential_high,
            )?,
        })
    }

    const fn tone_style(&self, tone: SemanticTone) -> ParsedToneStyle {
        match tone {
            SemanticTone::Positive => self.positive,
            SemanticTone::Negative => self.negative,
            SemanticTone::Warning => self.warning,
            SemanticTone::Neutral => self.neutral,
        }
    }
}

impl ParsedPalette {
    fn from_config(p: &PaletteConfig) -> Result<Self, EmissionError> {
        Ok(Self {
            table_title_fill: parse_fill_color("table_title_fill", &p.table_title_fill)?,
            table_title_text: parse_hex_color("table_title_text", &p.table_title_text)?,
            table_subtitle_text: parse_hex_color("table_subtitle_text", &p.table_subtitle_text)?,
            super_header_fill: parse_fill_color("super_header_fill", &p.super_header_fill)?,
            super_header_text: parse_hex_color("super_header_text", &p.super_header_text)?,
            col_header_fill: parse_fill_color("col_header_fill", &p.col_header_fill)?,
            col_header_text: parse_hex_color("col_header_text", &p.col_header_text)?,
            section_header_fill: parse_fill_color("section_header_fill", &p.section_header_fill)?,
            section_header_text: parse_hex_color("section_header_text", &p.section_header_text)?,
            data_fill: parse_fill_color("data_fill", &p.data_fill)?,
            data_text: parse_hex_color("data_text", &p.data_text)?,
            subtotal_fill: parse_fill_color("subtotal_fill", &p.subtotal_fill)?,
            subtotal_text: parse_hex_color("subtotal_text", &p.subtotal_text)?,
            total_fill: parse_fill_color("total_fill", &p.total_fill)?,
            total_text: parse_hex_color("total_text", &p.total_text)?,
            input_text: parse_hex_color("input_text", &p.input_text)?,
            formula_text: parse_hex_color("formula_text", &p.formula_text)?,
            shade_muted_fill: parse_fill_color("shade_muted_fill", &p.shade_muted_fill)?,
            shade_alt_fill: parse_fill_color("shade_alt_fill", &p.shade_alt_fill)?,
            highlight_fill: parse_fill_color("highlight_fill", &p.highlight_fill)?,
            highlight_text: parse_hex_color("highlight_text", &p.highlight_text)?,
            gridline_color: parse_hex_color("gridline_color", &p.gridline_color)?,
            border_color: parse_hex_color("border_color", &p.border_color)?,
            total_border_color: parse_hex_color("total_border_color", &p.total_border_color)?,
        })
    }
}

/// Horizontal position of a physical cell within a spanned column's range,
/// gating vertical left/right borders so they do not slice across overflowing text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum SpanEdge {
    #[default]
    Single,
    Start,
    Middle,
    End,
}

impl SpanEdge {
    /// Returns true if vertical left borders should emit on this span edge.
    #[must_use]
    pub const fn emits_left_border(self) -> bool {
        match self {
            Self::Single | Self::Start => true,
            Self::Middle | Self::End => false,
        }
    }

    /// Returns true if vertical right borders should emit on this span edge.
    #[must_use]
    pub const fn emits_right_border(self) -> bool {
        match self {
            Self::Single | Self::End => true,
            Self::Start | Self::Middle => false,
        }
    }
}

/// Semantic attributes defining a cell's presentation and style signature.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CellFormatKey {
    /// Semantic summary and highlight role.
    pub role: StyleRole,
    /// Optional number formatting preset.
    pub preset: Option<FormatPreset>,
    /// Optional decimal precision override.
    pub decimals: Option<u32>,
    /// Optional currency code.
    pub currency: Option<CurrencyCode>,
    /// Whether the cell value originates from a hardcoded input literal.
    pub is_input: bool,
    /// Whether the cell resides in a descriptor column/axis.
    pub is_descriptor: bool,
    /// Descriptor indentation level.
    pub indent: u8,
    /// Whether the cell requires multi-line text wrapping.
    pub wrap_text: bool,
    /// Horizontal span edge position controlling vertical left/right border gating.
    pub span_edge: SpanEdge,
}

impl CellFormatKey {
    /// Creates a new cell format key.
    #[must_use]
    pub const fn new(
        role: StyleRole,
        preset: Option<FormatPreset>,
        decimals: Option<u32>,
        currency: Option<CurrencyCode>,
        is_input: bool,
        is_descriptor: bool,
        indent: u8,
    ) -> Self {
        Self {
            role,
            preset,
            decimals,
            currency,
            is_input,
            is_descriptor,
            indent,
            wrap_text: false,
            span_edge: SpanEdge::Single,
        }
    }

    /// Builder method enabling or disabling text wrapping on the cell format.
    #[must_use]
    pub const fn with_wrap_text(mut self, wrap_text: bool) -> Self {
        self.wrap_text = wrap_text;
        self
    }

    /// Builder method configuring the horizontal span edge position for vertical border gating.
    #[must_use]
    pub const fn with_span_edge(mut self, span_edge: SpanEdge) -> Self {
        self.span_edge = span_edge;
        self
    }
}

/// Format synthesizer and deduplication cache mapping semantic cell keys and structural headers
/// to OpenXML `rust_xlsxwriter::Format` instances.
#[derive(Debug, Clone)]
pub struct FormatCache {
    theme: Theme,
    palette: ParsedPalette,
    cf_theme: ParsedConditionalFormatTheme,
    title_format: Format,
    subtitle_format: Format,
    super_header_format: Format,
    col_header_upper_descriptor_format: Format,
    col_header_upper_measure_format: Format,
    col_header_descriptor_format: Format,
    col_header_measure_format: Format,
    section_header_format: Format,
    cache: IndexMap<CellFormatKey, Format>,
}

impl FormatCache {
    /// Initializes a new format cache for the given theme, validating and pre-parsing all palette colors.
    pub fn new(theme: &Theme) -> Result<Self, EmissionError> {
        let palette = ParsedPalette::from_config(&theme.palette)?;
        let cf_theme = ParsedConditionalFormatTheme::from_config(&theme.conditional_formats)?;

        // 1. Table Title
        let mut title_format = Format::new()
            .set_font_name(&theme.typography.font_family)
            .set_font_size(theme.typography.title_size)
            .set_bold()
            .set_font_color(palette.table_title_text)
            .set_align(FormatAlign::Left);
        if let Some(fill) = palette.table_title_fill {
            title_format = title_format.set_background_color(fill);
        }
        if theme.borders.table_title_border_bottom != BorderStyle::None {
            title_format = title_format
                .set_border_bottom(translate_border_style(
                    theme.borders.table_title_border_bottom,
                ))
                .set_border_bottom_color(palette.border_color);
        }

        // 2. Table Subtitle
        let subtitle_format = Format::new()
            .set_font_name(&theme.typography.font_family)
            .set_font_size(theme.typography.subtitle_size)
            .set_font_color(palette.table_subtitle_text)
            .set_align(FormatAlign::Left);

        // 3. Super-Header
        let mut super_header_format = Format::new()
            .set_font_name(&theme.typography.font_family)
            .set_font_size(theme.typography.super_header_size)
            .set_bold()
            .set_font_color(palette.super_header_text)
            .set_align(FormatAlign::CenterAcross);
        if let Some(fill) = palette.super_header_fill {
            super_header_format = super_header_format.set_background_color(fill);
        }
        if theme.borders.super_header_border_bottom != BorderStyle::None {
            super_header_format = super_header_format
                .set_border_bottom(translate_border_style(
                    theme.borders.super_header_border_bottom,
                ))
                .set_border_bottom_color(palette.border_color);
        }

        // 4. Column Header (Descriptor - Left Aligned)
        let mut col_header_upper_descriptor_format = Format::new()
            .set_font_name(&theme.typography.font_family)
            .set_font_size(theme.typography.col_header_size)
            .set_bold()
            .set_font_color(palette.col_header_text)
            .set_align(FormatAlign::Left);
        if let Some(fill) = palette.col_header_fill {
            col_header_upper_descriptor_format =
                col_header_upper_descriptor_format.set_background_color(fill);
        }
        let mut col_header_descriptor_format = col_header_upper_descriptor_format.clone();
        if theme.borders.header_border_bottom != BorderStyle::None {
            col_header_descriptor_format = col_header_descriptor_format
                .set_border_bottom(translate_border_style(theme.borders.header_border_bottom))
                .set_border_bottom_color(palette.border_color);
        }

        // 5. Column Header (Measure - Right Aligned)
        let mut col_header_upper_measure_format = Format::new()
            .set_font_name(&theme.typography.font_family)
            .set_font_size(theme.typography.col_header_size)
            .set_bold()
            .set_font_color(palette.col_header_text)
            .set_align(FormatAlign::Right);
        if is_custom_num_format(&theme.number_formats.text) {
            col_header_upper_measure_format =
                col_header_upper_measure_format.set_num_format(&theme.number_formats.text);
        }
        if let Some(fill) = palette.col_header_fill {
            col_header_upper_measure_format =
                col_header_upper_measure_format.set_background_color(fill);
        }
        let mut col_header_measure_format = col_header_upper_measure_format.clone();
        if theme.borders.header_border_bottom != BorderStyle::None {
            col_header_measure_format = col_header_measure_format
                .set_border_bottom(translate_border_style(theme.borders.header_border_bottom))
                .set_border_bottom_color(palette.border_color);
        }

        // 6. Section Header
        let mut section_header_format = Format::new()
            .set_font_name(&theme.typography.font_family)
            .set_font_size(theme.typography.section_header_size)
            .set_bold()
            .set_font_color(palette.section_header_text)
            .set_align(FormatAlign::Left);
        if theme.typography.section_header_underline {
            section_header_format = section_header_format.set_underline(FormatUnderline::Single);
        }
        if let Some(fill) = palette.section_header_fill {
            section_header_format = section_header_format.set_background_color(fill);
        }

        Ok(Self {
            theme: theme.clone(),
            palette,
            cf_theme,
            title_format,
            subtitle_format,
            super_header_format,
            col_header_upper_descriptor_format,
            col_header_upper_measure_format,
            col_header_descriptor_format,
            col_header_measure_format,
            section_header_format,
            cache: IndexMap::new(),
        })
    }

    /// Returns the cached format for the given cell format key, or synthesizes, caches, and returns it.
    pub fn get_cell_format(&mut self, key: &CellFormatKey) -> Result<Format, EmissionError> {
        if let Some(format) = self.cache.get(key) {
            return Ok(format.clone());
        }

        let mut format = Format::new()
            .set_font_name(&self.theme.typography.font_family)
            .set_font_size(self.theme.typography.data_size);

        // 1. Bolding (Bold, Subtotal, and Total are bold)
        if key.role.horizontal.uses_bold_font() || key.role.vertical.uses_bold_font() {
            format = format.set_bold();
        }

        // 2. Alignment, Indentation, and Wrapping (Descriptor Left with optional indent, Measure Right, VerticalCenter)
        format = if key.is_descriptor {
            let mut fmt = format.set_align(FormatAlign::Left);
            if key.indent > 0 {
                fmt = fmt.set_indent(key.indent);
            }
            fmt
        } else {
            format.set_align(FormatAlign::Right)
        }
        .set_align(FormatAlign::VerticalCenter);

        if key.wrap_text {
            format = format.set_text_wrap();
        }

        // 3. Background Fill Precedence:
        // is_highlight > total (or shade) > subtotal (or shade) > shade > data
        let shade_fill = match key.role.shade {
            Some(Shade::Muted) => self.palette.shade_muted_fill,
            Some(Shade::Alt) => self.palette.shade_alt_fill,
            Some(Shade::None) | None => None,
        };
        let fill = if key.role.is_highlight {
            self.palette.highlight_fill
        } else if key.role.horizontal.is_total() || key.role.vertical.is_total() {
            self.palette.total_fill.or(shade_fill)
        } else if key.role.horizontal.is_subtotal() || key.role.vertical.is_subtotal() {
            self.palette.subtotal_fill.or(shade_fill)
        } else {
            shade_fill.or(self.palette.data_fill)
        };
        if let Some(fill_color) = fill {
            format = format.set_background_color(fill_color);
        }

        // 4. Text Color Precedence:
        // Input measure literal overrides everything (highlight, total, subtotal, formula/data)
        // Then: is_highlight > total > subtotal > (descriptor ? data : formula)
        format = if key.is_input && !key.is_descriptor {
            format.set_font_color(self.palette.input_text)
        } else if key.role.is_highlight {
            format.set_font_color(self.palette.highlight_text)
        } else if key.role.horizontal.is_total() || key.role.vertical.is_total() {
            format.set_font_color(self.palette.total_text)
        } else if key.role.horizontal.is_subtotal() || key.role.vertical.is_subtotal() {
            format.set_font_color(self.palette.subtotal_text)
        } else if key.is_descriptor {
            format.set_font_color(self.palette.data_text)
        } else {
            format.set_font_color(self.palette.formula_text)
        };

        // 5. Accounting Borders
        // Horizontal: Subtotal -> Thin top border; Total -> Thin top + Double bottom; Data/Bold -> none
        match key.role.horizontal {
            SemanticStyle::Data | SemanticStyle::Bold => {}
            SemanticStyle::Subtotal => {
                if self.theme.borders.subtotal_border_top != BorderStyle::None {
                    format = format
                        .set_border_top(translate_border_style(
                            self.theme.borders.subtotal_border_top,
                        ))
                        .set_border_top_color(self.palette.border_color);
                }
            }
            SemanticStyle::Total => {
                if self.theme.borders.total_border_top != BorderStyle::None {
                    format = format
                        .set_border_top(translate_border_style(self.theme.borders.total_border_top))
                        .set_border_top_color(self.palette.total_border_color);
                }
                if self.theme.borders.total_border_bottom != BorderStyle::None {
                    format = format
                        .set_border_bottom(translate_border_style(
                            self.theme.borders.total_border_bottom,
                        ))
                        .set_border_bottom_color(self.palette.total_border_color);
                }
            }
        }

        // Vertical: Subtotal -> Left border; Total -> Left (+ optional Right) border; Data/Bold -> none
        let mut emitted_col_total_right = false;
        match key.role.vertical {
            SemanticStyle::Data | SemanticStyle::Bold => {}
            SemanticStyle::Subtotal => {
                if key.span_edge.emits_left_border()
                    && self.theme.borders.col_subtotal_border_left != BorderStyle::None
                {
                    format = format
                        .set_border_left(translate_border_style(
                            self.theme.borders.col_subtotal_border_left,
                        ))
                        .set_border_left_color(self.palette.border_color);
                }
            }
            SemanticStyle::Total => {
                if key.span_edge.emits_left_border()
                    && self.theme.borders.col_total_border_left != BorderStyle::None
                {
                    format = format
                        .set_border_left(translate_border_style(
                            self.theme.borders.col_total_border_left,
                        ))
                        .set_border_left_color(self.palette.total_border_color);
                }
                if key.span_edge.emits_right_border()
                    && self.theme.borders.col_total_border_right != BorderStyle::None
                {
                    format = format
                        .set_border_right(translate_border_style(
                            self.theme.borders.col_total_border_right,
                        ))
                        .set_border_right_color(self.palette.total_border_color);
                    emitted_col_total_right = true;
                }
            }
        }

        // Descriptor right border (if configured in theme and not overridden by col_total_border_right)
        if key.is_descriptor
            && key.span_edge.emits_right_border()
            && self.theme.borders.descriptor_border_right != BorderStyle::None
            && !emitted_col_total_right
        {
            format = format
                .set_border_right(translate_border_style(
                    self.theme.borders.descriptor_border_right,
                ))
                .set_border_right_color(self.palette.border_color);
        }

        // 6. Number Format Mask
        let resolved_preset = key
            .preset
            .or_else(|| key.decimals.map(|_| FormatPreset::Number));
        if let Some(preset) = resolved_preset {
            let mask = self
                .theme
                .resolve_number_format(preset, key.decimals, key.currency)?;
            if is_custom_num_format(&mask) {
                format = format.set_num_format(&mask);
            }
        } else if !key.is_descriptor && is_custom_num_format(&self.theme.number_formats.general) {
            format = format.set_num_format(&self.theme.number_formats.general);
        }

        // 7. Cache insertion
        self.cache.insert(key.clone(), format.clone());
        Ok(format)
    }

    /// Returns the table title format.
    #[must_use]
    pub fn title_format(&self) -> Format {
        self.title_format.clone()
    }

    /// Returns the table subtitle format.
    #[must_use]
    pub fn subtitle_format(&self) -> Format {
        self.subtitle_format.clone()
    }

    /// Returns the super-header format.
    #[must_use]
    pub fn super_header_format(&self) -> Format {
        self.super_header_format.clone()
    }

    /// Returns the super-header format, optionally enabling OpenXML text wrapping (`wrapText="1"`).
    #[must_use]
    pub(crate) fn super_header_format_for(&self, wrap_text: bool) -> Format {
        let fmt = self.super_header_format.clone();
        if wrap_text { fmt.set_text_wrap() } else { fmt }
    }

    /// Returns the upper-tier stacked column header format (descriptor or measure, without bottom border).
    #[must_use]
    pub fn col_header_upper_format(&self, is_descriptor: bool) -> Format {
        if is_descriptor {
            self.col_header_upper_descriptor_format.clone()
        } else {
            self.col_header_upper_measure_format.clone()
        }
    }

    /// Returns the column header format (descriptor or measure).
    #[must_use]
    pub fn col_header_format(&self, is_descriptor: bool) -> Format {
        if is_descriptor {
            self.col_header_descriptor_format.clone()
        } else {
            self.col_header_measure_format.clone()
        }
    }

    /// Returns the column header format for the given tier position and axis role,
    /// optionally enabling OpenXML text wrapping (`wrapText="1"`).
    #[must_use]
    pub(crate) fn col_header_format_for(
        &self,
        position: HeaderTierPosition,
        role: AxisRole,
        wrap_text: bool,
    ) -> Format {
        let fmt = match (position, role) {
            (HeaderTierPosition::Upper, AxisRole::Descriptor) => {
                self.col_header_upper_descriptor_format.clone()
            }
            (HeaderTierPosition::Upper, AxisRole::Measure) => {
                self.col_header_upper_measure_format.clone()
            }
            (HeaderTierPosition::Bottom, AxisRole::Descriptor) => {
                self.col_header_descriptor_format.clone()
            }
            (HeaderTierPosition::Bottom, AxisRole::Measure) => {
                self.col_header_measure_format.clone()
            }
        };
        if wrap_text { fmt.set_text_wrap() } else { fmt }
    }

    /// Returns true if the theme defines a background fill for column headers.
    #[must_use]
    pub fn has_col_header_fill(&self) -> bool {
        self.palette.col_header_fill.is_some()
    }

    /// Returns the section header format with optional indentation level.
    #[must_use]
    pub fn section_header_format(&self, indent: Option<u8>) -> Format {
        let mut fmt = self.section_header_format.clone();
        if let Some(indent) = indent
            && indent > 0
        {
            fmt = fmt.set_indent(indent);
        }
        fmt
    }

    /// Returns true if a descriptor overflow runway cell carries visible fill or border styling.
    #[must_use]
    pub fn has_visible_runway_style(&self, role: StyleRole, span_edge: SpanEdge) -> bool {
        let has_horizontal_summary = match role.horizontal {
            SemanticStyle::Subtotal | SemanticStyle::Total => true,
            SemanticStyle::Data | SemanticStyle::Bold => false,
        };
        let has_vertical_fill = match role.vertical {
            SemanticStyle::Subtotal => self.palette.subtotal_fill.is_some(),
            SemanticStyle::Total => self.palette.total_fill.is_some(),
            SemanticStyle::Data | SemanticStyle::Bold => false,
        };
        let has_shade = role.shade.is_some_and(|s| !s.is_none());
        let has_right_border = span_edge.emits_right_border()
            && ((role.vertical.is_total()
                && self.theme.borders.col_total_border_right != BorderStyle::None)
                || self.theme.borders.descriptor_border_right != BorderStyle::None);

        has_horizontal_summary
            || role.is_highlight
            || has_shade
            || has_vertical_fill
            || self.palette.data_fill.is_some()
            || has_right_border
    }

    /// Returns true if the theme defines a background fill for section headers.
    #[must_use]
    pub fn has_section_header_fill(&self) -> bool {
        self.palette.section_header_fill.is_some()
    }

    /// Returns the number of cached data cell formats.
    #[must_use]
    pub fn len(&self) -> usize {
        self.cache.len()
    }

    /// Returns true if the cache contains no entries.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.cache.is_empty()
    }

    /// Synthesizes an OpenXML `<dxf>` delta format for a discrete conditional formatting style,
    /// modifying only fill and/or font color without touching font weight, borders, alignment, or number format.
    #[must_use]
    pub fn conditional_format_dxf(&self, style: DiscreteFormatStyle) -> Format {
        let colors = self.cf_theme.tone_style(style.tone);
        match style.mode {
            ToneStyleMode::FillAndText => Format::new()
                .set_background_color(colors.fill)
                .set_font_color(colors.text),
            ToneStyleMode::FillOnly => Format::new().set_background_color(colors.fill),
            ToneStyleMode::TextOnly => Format::new().set_font_color(colors.text),
        }
    }

    /// Resolves `(min_color, max_color)` for a two-color sequential scale honoring scale direction.
    #[must_use]
    pub const fn two_color_scale_colors(&self, direction: ScaleDirection) -> (Color, Color) {
        match direction {
            ScaleDirection::HighIsGood => {
                (self.cf_theme.sequential_low, self.cf_theme.sequential_high)
            }
            ScaleDirection::LowIsGood => {
                (self.cf_theme.sequential_high, self.cf_theme.sequential_low)
            }
        }
    }

    /// Resolves `(min_color, mid_color, max_color)` for a three-color diverging scale honoring scale direction.
    #[must_use]
    pub const fn three_color_scale_colors(
        &self,
        direction: ScaleDirection,
    ) -> (Color, Color, Color) {
        match direction {
            ScaleDirection::HighIsGood => (
                self.cf_theme.diverging_low,
                self.cf_theme.diverging_mid,
                self.cf_theme.diverging_high,
            ),
            ScaleDirection::LowIsGood => (
                self.cf_theme.diverging_high,
                self.cf_theme.diverging_mid,
                self.cf_theme.diverging_low,
            ),
        }
    }

    /// Returns a reference to the active theme.
    #[must_use]
    pub const fn theme(&self) -> &Theme {
        &self.theme
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
mod tests {
    use super::*;

    #[test]
    fn test_header_format_for_helpers_toggle_wrap_text_exhaustively() {
        let theme = Theme::corporate_navy();
        let cache = FormatCache::new(&theme).unwrap();

        let super_unwrapped = format!("{:?}", cache.super_header_format_for(false));
        let super_wrapped = format!("{:?}", cache.super_header_format_for(true));
        assert_eq!(
            super_unwrapped,
            format!("{:?}", cache.super_header_format())
        );
        assert!(super_unwrapped.contains("text_wrap: false"));
        assert!(super_wrapped.contains("text_wrap: true"));
        assert!(super_wrapped.contains("horizontal: CenterAcross"));

        for (position, role, public_fmt) in [
            (
                HeaderTierPosition::Upper,
                AxisRole::Descriptor,
                cache.col_header_upper_format(true),
            ),
            (
                HeaderTierPosition::Upper,
                AxisRole::Measure,
                cache.col_header_upper_format(false),
            ),
            (
                HeaderTierPosition::Bottom,
                AxisRole::Descriptor,
                cache.col_header_format(true),
            ),
            (
                HeaderTierPosition::Bottom,
                AxisRole::Measure,
                cache.col_header_format(false),
            ),
        ] {
            let unwrapped = format!("{:?}", cache.col_header_format_for(position, role, false));
            let wrapped = format!("{:?}", cache.col_header_format_for(position, role, true));
            assert_eq!(unwrapped, format!("{public_fmt:?}"));
            assert!(unwrapped.contains("text_wrap: false"));
            assert!(wrapped.contains("text_wrap: true"));
        }
    }
}
