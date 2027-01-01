#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use f8_core::compiler::emission::{
    CellFormatKey, EmissionError, FormatCache, parse_fill_color, parse_hex_color,
    translate_border_style,
};
use f8_core::compiler::layout::StyleRole;
use f8_core::model::format::{CurrencyCode, FormatPreset, SemanticStyle, Shade};
use f8_core::model::theme::{BorderStyle, Theme};
use rust_xlsxwriter::{Color, FormatBorder};

#[test]
fn test_hex_color_parser() {
    // 6 hex digits
    assert_eq!(
        parse_hex_color("test", "#1B365D").unwrap(),
        Color::RGB(0x1B365D)
    );
    // 3 hex digits
    assert_eq!(
        parse_hex_color("test", "#123").unwrap(),
        Color::RGB(0x112233)
    );
    // 8 hex digits with alpha channel
    assert_eq!(
        parse_hex_color("test", "#1B365DFF").unwrap(),
        Color::RGB(0x1B365D)
    );

    // Invalid formats
    assert!(parse_hex_color("test", "1B365D").is_err());
    assert!(parse_hex_color("test", "#12").is_err());
    assert!(parse_hex_color("test", "#12345").is_err());
    assert!(parse_hex_color("test", "#1234567").is_err());
    assert!(parse_hex_color("test", "#GGGGGG").is_err());
    assert!(parse_hex_color("test", "#1234567Z").is_err());
}

#[test]
fn test_translate_border_style() {
    assert_eq!(
        translate_border_style(BorderStyle::None),
        FormatBorder::None
    );
    assert_eq!(
        translate_border_style(BorderStyle::Thin),
        FormatBorder::Thin
    );
    assert_eq!(
        translate_border_style(BorderStyle::Medium),
        FormatBorder::Medium
    );
    assert_eq!(
        translate_border_style(BorderStyle::Thick),
        FormatBorder::Thick
    );
    assert_eq!(
        translate_border_style(BorderStyle::Double),
        FormatBorder::Double
    );
    assert_eq!(
        translate_border_style(BorderStyle::Dashed),
        FormatBorder::Dashed
    );
    assert_eq!(
        translate_border_style(BorderStyle::Dotted),
        FormatBorder::Dotted
    );
    assert_eq!(
        translate_border_style(BorderStyle::Hair),
        FormatBorder::Hair
    );
}

#[test]
fn test_scenario_1_dynamic_number_format_mask_synthesis() {
    let theme = Theme::corporate_navy();
    let mut cache = FormatCache::new(&theme).expect("valid theme");

    let key = CellFormatKey::new(
        StyleRole::data(),
        Some(FormatPreset::Currency),
        Some(2),
        Some(CurrencyCode::Usd),
        false,
        false,
        0,
    );
    let format = cache.get_cell_format(&key).expect("format ok");
    let debug = format!("{format:?}");

    assert!(
        debug.contains(r#"num_format: "$#,##0.00_);($#,##0.00);\"-\"_);@_)""#),
        "Expected currency number format mask in: {debug}"
    );
}

#[test]
fn test_scenario_2_hardcode_input_vs_formula_text_color() {
    let theme = Theme::corporate_navy();
    let mut cache = FormatCache::new(&theme).expect("valid theme");

    let input_key = CellFormatKey::new(
        StyleRole::data(),
        Some(FormatPreset::Number),
        Some(0),
        None,
        true,  // is_input
        false, // is_descriptor
        0,
    );
    let formula_key = CellFormatKey::new(
        StyleRole::data(),
        Some(FormatPreset::Number),
        Some(0),
        None,
        false, // is_input
        false, // is_descriptor
        0,
    );

    let input_format = cache.get_cell_format(&input_key).expect("input ok");
    let formula_format = cache.get_cell_format(&formula_key).expect("formula ok");

    let input_debug = format!("{input_format:?}");
    let formula_debug = format!("{formula_format:?}");

    let expected_input_color = format!(
        "{:?}",
        parse_hex_color("input_text", &theme.palette.input_text).unwrap()
    );
    let expected_formula_color = format!(
        "{:?}",
        parse_hex_color("formula_text", &theme.palette.formula_text).unwrap()
    );

    assert!(
        input_debug.contains(&format!("color: {expected_input_color}")),
        "Input cell should use input_text ({}): {input_debug}",
        theme.palette.input_text
    );
    assert!(
        formula_debug.contains(&format!("color: {expected_formula_color}")),
        "Formula cell should use formula_text ({}): {formula_debug}",
        theme.palette.formula_text
    );
}

#[test]
fn test_scenario_3_descriptor_labels_suppress_input_blue_text() {
    let theme = Theme::corporate_navy();
    let mut cache = FormatCache::new(&theme).expect("valid theme");

    let descriptor_key = CellFormatKey::new(
        StyleRole::data(),
        Some(FormatPreset::Text),
        None,
        None,
        true, // is_input (literal row title)
        true, // is_descriptor
        0,
    );

    let format = cache.get_cell_format(&descriptor_key).expect("format ok");
    let debug = format!("{format:?}");

    let expected_data_color = format!(
        "{:?}",
        parse_hex_color("data_text", &theme.palette.data_text).unwrap()
    );
    let expected_input_color = format!(
        "{:?}",
        parse_hex_color("input_text", &theme.palette.input_text).unwrap()
    );

    assert!(
        debug.contains(&format!("color: {expected_data_color}")),
        "Descriptor cell must use data_text: {debug}"
    );
    assert!(
        !debug.contains(&format!("color: {expected_input_color}")),
        "Descriptor cell must never use input_text: {debug}"
    );
    assert!(
        debug.contains("horizontal: Left"),
        "Descriptor cell must be left-aligned: {debug}"
    );
}

#[test]
fn test_scenario_4_subtotal_and_total_accounting_borders_and_colors() {
    let theme = Theme::corporate_navy();
    let mut cache = FormatCache::new(&theme).expect("valid theme");

    let subtotal_role = StyleRole {
        horizontal: SemanticStyle::Subtotal,
        vertical: SemanticStyle::Data,
        is_highlight: false,
        shade: None,
    };
    let total_role = StyleRole {
        horizontal: SemanticStyle::Total,
        vertical: SemanticStyle::Data,
        is_highlight: false,
        shade: None,
    };

    let subtotal_key = CellFormatKey::new(
        subtotal_role,
        Some(FormatPreset::Currency),
        Some(0),
        Some(CurrencyCode::Usd),
        false,
        false,
        0,
    );
    let total_key = CellFormatKey::new(
        total_role,
        Some(FormatPreset::Currency),
        Some(0),
        Some(CurrencyCode::Usd),
        false,
        false,
        0,
    );

    let subtotal_fmt = cache.get_cell_format(&subtotal_key).expect("subtotal ok");
    let total_fmt = cache.get_cell_format(&total_key).expect("total ok");

    let subtotal_debug = format!("{subtotal_fmt:?}");
    let total_debug = format!("{total_fmt:?}");

    let border_color = format!(
        "{:?}",
        parse_hex_color("border_color", &theme.palette.border_color).unwrap()
    );
    let total_border_color = format!(
        "{:?}",
        parse_hex_color("total_border_color", &theme.palette.total_border_color).unwrap()
    );
    let subtotal_border_style = format!(
        "{:?}",
        translate_border_style(theme.borders.subtotal_border_top)
    );
    let total_top_style = format!(
        "{:?}",
        translate_border_style(theme.borders.total_border_top)
    );
    let total_bottom_style = format!(
        "{:?}",
        translate_border_style(theme.borders.total_border_bottom)
    );

    assert!(
        subtotal_debug.contains(&format!("top_style: {subtotal_border_style}")),
        "Subtotal must have configured top border: {subtotal_debug}"
    );
    assert!(
        subtotal_debug.contains(&format!("top_color: {border_color}")),
        "Subtotal top border color must match palette.border_color: {subtotal_debug}"
    );
    assert!(
        subtotal_debug.contains("bold: true"),
        "Subtotal must be bold: {subtotal_debug}"
    );

    assert!(
        total_debug.contains(&format!("top_style: {total_top_style}")),
        "Total must have configured top border: {total_debug}"
    );
    assert!(
        total_debug.contains(&format!("bottom_style: {total_bottom_style}")),
        "Total must have configured bottom border: {total_debug}"
    );
    assert!(
        total_debug.contains(&format!("top_color: {total_border_color}")),
        "Total top border must match palette.total_border_color: {total_debug}"
    );
    assert!(
        total_debug.contains(&format!("bottom_color: {total_border_color}")),
        "Total bottom border must match palette.total_border_color: {total_debug}"
    );
    assert!(
        total_debug.contains("bold: true"),
        "Total must be bold: {total_debug}"
    );
}

#[test]
fn test_scenario_5_highlight_style_role_emphasis() {
    let theme = Theme::corporate_navy();
    let mut cache = FormatCache::new(&theme).expect("valid theme");

    let highlight_role = StyleRole {
        horizontal: SemanticStyle::Data,
        vertical: SemanticStyle::Data,
        is_highlight: true,
        shade: None,
    };
    let key = CellFormatKey::new(
        highlight_role,
        Some(FormatPreset::Percentage),
        Some(1),
        None,
        false,
        false,
        0,
    );

    let format = cache.get_cell_format(&key).expect("format ok");
    let debug = format!("{format:?}");

    let expected_fill = format!(
        "{:?}",
        parse_hex_color("highlight_fill", &theme.palette.highlight_fill).unwrap()
    );
    let expected_text = format!(
        "{:?}",
        parse_hex_color("highlight_text", &theme.palette.highlight_text).unwrap()
    );

    assert!(
        debug.contains(&format!("background_color: {expected_fill}")),
        "Highlight cell must have highlight_fill: {debug}"
    );
    assert!(
        debug.contains(&format!("color: {expected_text}")),
        "Highlight cell must have highlight_text: {debug}"
    );
}

#[test]
fn test_scenario_6_structural_header_formats_and_alignments() {
    let theme = Theme::corporate_navy();
    let cache = FormatCache::new(&theme).expect("valid theme");

    let title_fmt = cache.title_format();
    let title_debug = format!("{title_fmt:?}");
    assert!(title_debug.contains(r#"name: "Aptos""#));
    assert!(title_debug.contains(r#"size: "12""#));
    assert!(title_debug.contains("bold: true"));
    assert!(title_debug.contains("horizontal: Left"));

    let subtitle_fmt = cache.subtitle_format();
    let subtitle_debug = format!("{subtitle_fmt:?}");
    assert!(subtitle_debug.contains(r#"size: "9""#));
    assert!(subtitle_debug.contains("horizontal: Left"));

    let super_fmt = cache.super_header_format();
    let super_debug = format!("{super_fmt:?}");
    assert!(super_debug.contains(r#"size: "10""#));
    assert!(super_debug.contains("bold: true"));
    assert!(super_debug.contains("horizontal: Center"));
    let super_border = format!(
        "{:?}",
        translate_border_style(theme.borders.super_header_border_bottom)
    );
    assert!(
        super_debug.contains(&format!("bottom_style: {super_border}")),
        "Super header must match borders.super_header_border_bottom: {super_debug}"
    );

    let col_desc_fmt = cache.col_header_format(true);
    let col_desc_debug = format!("{col_desc_fmt:?}");
    assert!(col_desc_debug.contains("horizontal: Left"));
    assert!(col_desc_debug.contains("bold: true"));
    let header_border = format!(
        "{:?}",
        translate_border_style(theme.borders.header_border_bottom)
    );
    assert!(
        col_desc_debug.contains(&format!("bottom_style: {header_border}")),
        "Descriptor header must match borders.header_border_bottom: {col_desc_debug}"
    );

    let col_meas_fmt = cache.col_header_format(false);
    let col_meas_debug = format!("{col_meas_fmt:?}");
    assert!(col_meas_debug.contains("horizontal: Right"));
    assert!(col_meas_debug.contains("bold: true"));
    assert!(
        col_meas_debug.contains(&format!("bottom_style: {header_border}")),
        "Measure header must match borders.header_border_bottom: {col_meas_debug}"
    );

    let col_upper_desc_fmt = cache.col_header_upper_format(true);
    let col_upper_desc_debug = format!("{col_upper_desc_fmt:?}");
    assert!(col_upper_desc_debug.contains("horizontal: Left"));
    assert!(col_upper_desc_debug.contains("bold: true"));
    assert!(
        col_upper_desc_debug.contains("bottom_style: None"),
        "Upper descriptor header must have no bottom border: {col_upper_desc_debug}"
    );

    let col_upper_meas_fmt = cache.col_header_upper_format(false);
    let col_upper_meas_debug = format!("{col_upper_meas_fmt:?}");
    assert!(col_upper_meas_debug.contains("horizontal: Right"));
    assert!(col_upper_meas_debug.contains("bold: true"));
    assert!(
        col_upper_meas_debug.contains("bottom_style: None"),
        "Upper measure header must have no bottom border: {col_upper_meas_debug}"
    );
    assert!(!cache.has_col_header_fill());

    let sec_fmt = cache.section_header_format(None);
    let sec_debug = format!("{sec_fmt:?}");
    assert!(sec_debug.contains("horizontal: Left"));
    assert!(sec_debug.contains("bold: true"));
    assert!(sec_debug.contains("underline: Single"));
}

#[test]
fn test_scenario_7_format_deduplication_cache_hits() {
    let theme = Theme::corporate_navy();
    let mut cache = FormatCache::new(&theme).expect("valid theme");

    let key = CellFormatKey::new(
        StyleRole::data(),
        Some(FormatPreset::Number),
        Some(0),
        None,
        false,
        false,
        0,
    );

    assert_eq!(cache.len(), 0);
    assert!(cache.is_empty());

    let _fmt1 = cache.get_cell_format(&key).expect("ok");
    assert_eq!(cache.len(), 1);

    let _fmt2 = cache.get_cell_format(&key).expect("ok");
    assert_eq!(cache.len(), 1);

    let _fmt3 = cache.get_cell_format(&key).expect("ok");
    assert_eq!(cache.len(), 1);
    assert!(!cache.is_empty());
}

#[test]
fn test_scenario_8_unformatted_general_preset_handling() {
    let theme = Theme::corporate_navy();
    let mut cache = FormatCache::new(&theme).expect("valid theme");

    // Unformatted measure cell uses theme.number_formats.general
    let measure_key = CellFormatKey::new(
        StyleRole::data(),
        None, // preset is None
        None,
        None,
        false,
        false,
        0,
    );
    let measure_format = cache.get_cell_format(&measure_key).expect("ok");
    let measure_debug = format!("{measure_format:?}");
    assert!(
        measure_debug.contains(r#"num_format: "General_);(General);0_);@_)""#),
        "Unformatted measure cell must use default general alignment mask: {measure_debug}"
    );
    assert!(measure_debug.contains(r#"name: "Aptos""#));
    assert!(measure_debug.contains(r#"size: "10""#));

    // Unformatted descriptor cell emits no custom num_format
    let desc_key = CellFormatKey::new(
        StyleRole::data(),
        None, // preset is None
        None,
        None,
        false,
        true,
        0,
    );
    let desc_format = cache.get_cell_format(&desc_key).expect("ok");
    let desc_debug = format!("{desc_format:?}");
    assert!(
        desc_debug.contains(r#"num_format: """#),
        "Unformatted descriptor cell must not set custom num_format: {desc_debug}"
    );
}

#[test]
fn test_scenario_9_invalid_hex_color_diagnostics() {
    let mut invalid_theme = Theme::corporate_navy();
    invalid_theme.palette.table_title_fill = "not-a-color".to_string();

    let result = FormatCache::new(&invalid_theme);
    match result {
        Err(EmissionError::InvalidColor { field, color }) => {
            assert_eq!(field, "table_title_fill");
            assert_eq!(color, "not-a-color");
        }
        other => panic!("Expected EmissionError::InvalidColor, got: {other:?}"),
    }
}

#[test]
fn test_orthogonal_2d_total_box_borders() {
    let theme = Theme::corporate_navy();
    let mut cache = FormatCache::new(&theme).expect("valid theme");

    // Both horizontal total and vertical total
    let total_box_role = StyleRole {
        horizontal: SemanticStyle::Total,
        vertical: SemanticStyle::Total,
        is_highlight: false,
        shade: None,
    };
    let key = CellFormatKey::new(
        total_box_role,
        Some(FormatPreset::Currency),
        Some(0),
        Some(CurrencyCode::Usd),
        false,
        false,
        0,
    );

    let format = cache.get_cell_format(&key).expect("ok");
    let debug = format!("{format:?}");

    let total_border_color = format!(
        "{:?}",
        parse_hex_color("total_border_color", &theme.palette.total_border_color).unwrap()
    );
    assert!(debug.contains("top_style: Thin"));
    assert!(debug.contains("bottom_style: Double"));
    assert!(debug.contains("left_style: Thin"));
    assert!(debug.contains("right_style: None"));
    assert!(debug.contains(&format!("top_color: {total_border_color}")));
    assert!(debug.contains(&format!("bottom_color: {total_border_color}")));
    assert!(debug.contains(&format!("left_color: {total_border_color}")));

    // Custom theme opting into col_total_border_right emits right border in total_border_color
    let mut custom_theme = Theme::corporate_navy();
    custom_theme.borders.col_total_border_right = BorderStyle::Double;
    let mut custom_cache = FormatCache::new(&custom_theme).expect("valid theme");
    let custom_debug = format!("{:?}", custom_cache.get_cell_format(&key).expect("ok"));
    assert!(custom_debug.contains("right_style: Double"));
    assert!(custom_debug.contains(&format!("right_color: {total_border_color}")));
}

#[test]
fn test_parse_fill_color() {
    // Transparent keywords
    assert_eq!(parse_fill_color("test", "none").unwrap(), None);
    assert_eq!(parse_fill_color("test", "None").unwrap(), None);
    assert_eq!(parse_fill_color("test", "NONE").unwrap(), None);
    assert_eq!(parse_fill_color("test", "transparent").unwrap(), None);
    assert_eq!(parse_fill_color("test", "Transparent").unwrap(), None);
    assert_eq!(parse_fill_color("test", "TRANSPARENT").unwrap(), None);

    // Standard hex colors
    assert_eq!(
        parse_fill_color("test", "#1B365D").unwrap(),
        Some(Color::RGB(0x1B365D))
    );
    assert_eq!(
        parse_fill_color("test", "#FFFFFF").unwrap(),
        Some(Color::RGB(0xFFFFFF))
    );

    // Invalid colors
    assert!(parse_fill_color("test", "not_valid").is_err());
    assert!(parse_fill_color("test", "#12").is_err());
}

#[test]
fn test_transparent_cell_format() {
    // 1. Theme with explicit solid fill has background color set
    let mut filled_theme = Theme::corporate_navy();
    filled_theme.palette.data_fill = "#FFFFFF".to_string();
    let mut filled_cache = FormatCache::new(&filled_theme).expect("valid theme");
    let key = CellFormatKey::new(StyleRole::data(), None, None, None, false, false, 0);
    let filled_format = filled_cache.get_cell_format(&key).expect("ok");
    let filled_debug = format!("{filled_format:?}");
    assert!(
        filled_debug.contains("background_color: RGB(16777215)"),
        "Theme with solid data_fill must set background_color: {filled_debug}"
    );

    // 2. Theme with data_fill = "none" leaves background color as Default (transparent)
    let mut transparent_theme = Theme::corporate_navy();
    transparent_theme.palette.data_fill = "none".to_string();
    let mut trans_cache = FormatCache::new(&transparent_theme).expect("valid theme");
    let trans_format = trans_cache.get_cell_format(&key).expect("ok");
    let trans_debug = format!("{trans_format:?}");
    assert!(
        trans_debug.contains("background_color: Default"),
        "Transparent data_fill must leave background_color as Default: {trans_debug}"
    );
}

#[test]
fn test_transparent_summary_and_headers() {
    let mut theme = Theme::corporate_navy();
    theme.palette.table_title_fill = "none".to_string();
    theme.palette.super_header_fill = "transparent".to_string();
    theme.palette.col_header_fill = "none".to_string();
    theme.palette.section_header_fill = "transparent".to_string();
    theme.palette.total_fill = "none".to_string();

    let mut cache = FormatCache::new(&theme).expect("valid theme");

    // Title format has bold and font size 14, but no custom fill
    let title_fmt = cache.title_format();
    let title_debug = format!("{title_fmt:?}");
    assert!(title_debug.contains("background_color: Default"));
    assert!(title_debug.contains("bold: true"));

    // Super-header format has CenterAcross, but no custom fill
    let super_fmt = cache.super_header_format();
    let super_debug = format!("{super_fmt:?}");
    assert!(super_debug.contains("background_color: Default"));
    assert!(super_debug.contains("CenterAcross"));

    // Column header formats have bold, but no custom fill
    let col_desc = cache.col_header_format(true);
    let col_desc_debug = format!("{col_desc:?}");
    assert!(col_desc_debug.contains("background_color: Default"));

    let col_meas = cache.col_header_format(false);
    let col_meas_debug = format!("{col_meas:?}");
    assert!(col_meas_debug.contains("background_color: Default"));

    // Section header format has bold, but no custom fill
    let sec_fmt = cache.section_header_format(None);
    let sec_debug = format!("{sec_fmt:?}");
    assert!(sec_debug.contains("background_color: Default"));

    // Total format retains accounting borders and bold, but no custom fill
    let total_key = CellFormatKey::new(
        StyleRole {
            horizontal: SemanticStyle::Total,
            vertical: SemanticStyle::Data,
            is_highlight: false,
            shade: None,
        },
        None,
        None,
        None,
        false,
        false,
        0,
    );
    let total_fmt = cache.get_cell_format(&total_key).expect("ok");
    let total_debug = format!("{total_fmt:?}");
    assert!(total_debug.contains("background_color: Default"));
    assert!(total_debug.contains("bold: true"));
    assert!(total_debug.contains("top_style: Thin"));
    assert!(total_debug.contains("bottom_style: Double"));
}

#[test]
fn test_input_text_color_overrides_everything() {
    let theme = Theme::corporate_navy();
    let mut cache = FormatCache::new(&theme).expect("valid theme");
    let input_color = format!(
        "{:?}",
        parse_hex_color("input_text", &theme.palette.input_text).unwrap()
    );
    let highlight_fill = format!(
        "{:?}",
        parse_hex_color("highlight_fill", &theme.palette.highlight_fill).unwrap()
    );
    let total_text = format!(
        "{:?}",
        parse_hex_color("total_text", &theme.palette.total_text).unwrap()
    );
    let highlight_text = format!(
        "{:?}",
        parse_hex_color("highlight_text", &theme.palette.highlight_text).unwrap()
    );

    // 1. Input measure in a Total row -> input_text overrides total_text, retains accounting borders and bold
    let total_top_style = format!(
        "{:?}",
        translate_border_style(theme.borders.total_border_top)
    );
    let total_bottom_style = format!(
        "{:?}",
        translate_border_style(theme.borders.total_border_bottom)
    );
    let input_total_key = CellFormatKey::new(
        StyleRole {
            horizontal: SemanticStyle::Total,
            vertical: SemanticStyle::Data,
            is_highlight: false,
            shade: None,
        },
        Some(FormatPreset::Currency),
        Some(0),
        Some(CurrencyCode::Usd),
        true,  // is_input
        false, // is_descriptor
        0,
    );
    let fmt = cache.get_cell_format(&input_total_key).expect("ok");
    let debug = format!("{fmt:?}");
    assert!(
        debug.contains(&format!("color: {input_color}")),
        "Input in total row must use input_text: {debug}"
    );
    assert!(
        debug.contains("bold: true"),
        "Input in total row must be bold: {debug}"
    );
    assert!(
        debug.contains(&format!("top_style: {total_top_style}")),
        "Input in total row must have total top border: {debug}"
    );
    assert!(
        debug.contains(&format!("bottom_style: {total_bottom_style}")),
        "Input in total row must have total bottom border: {debug}"
    );

    // 2. Formula in a Total row -> uses total_text
    let formula_total_key = CellFormatKey::new(
        StyleRole {
            horizontal: SemanticStyle::Total,
            vertical: SemanticStyle::Data,
            is_highlight: false,
            shade: None,
        },
        Some(FormatPreset::Currency),
        Some(0),
        Some(CurrencyCode::Usd),
        false, // is_input
        false, // is_descriptor
        0,
    );
    let fmt = cache.get_cell_format(&formula_total_key).expect("ok");
    let debug = format!("{fmt:?}");
    assert!(
        debug.contains(&format!("color: {total_text}")),
        "Formula in total row must use total_text: {debug}"
    );

    // 3. Input measure with Highlight -> input_text overrides highlight_text, retains highlight_fill
    let input_highlight_key = CellFormatKey::new(
        StyleRole {
            horizontal: SemanticStyle::Data,
            vertical: SemanticStyle::Data,
            is_highlight: true,
            shade: None,
        },
        Some(FormatPreset::Number),
        Some(2),
        None,
        true,  // is_input
        false, // is_descriptor
        0,
    );
    let fmt = cache.get_cell_format(&input_highlight_key).expect("ok");
    let debug = format!("{fmt:?}");
    assert!(
        debug.contains(&format!("color: {input_color}")),
        "Input with highlight must use input_text: {debug}"
    );
    assert!(
        debug.contains(&format!("background_color: {highlight_fill}")),
        "Input with highlight must retain highlight_fill: {debug}"
    );

    // 4. Formula with Highlight -> uses highlight_text
    let formula_highlight_key = CellFormatKey::new(
        StyleRole {
            horizontal: SemanticStyle::Data,
            vertical: SemanticStyle::Data,
            is_highlight: true,
            shade: None,
        },
        Some(FormatPreset::Number),
        Some(2),
        None,
        false, // is_input
        false, // is_descriptor
        0,
    );
    let fmt = cache.get_cell_format(&formula_highlight_key).expect("ok");
    let debug = format!("{fmt:?}");
    assert!(
        debug.contains(&format!("color: {highlight_text}")),
        "Formula with highlight must use highlight_text: {debug}"
    );

    // 5. Descriptor with Highlight -> uses highlight_text, NEVER input_text
    let descriptor_highlight_key = CellFormatKey::new(
        StyleRole {
            horizontal: SemanticStyle::Data,
            vertical: SemanticStyle::Data,
            is_highlight: true,
            shade: None,
        },
        Some(FormatPreset::Text),
        None,
        None,
        true, // is_input (literal)
        true, // is_descriptor
        0,
    );
    let fmt = cache
        .get_cell_format(&descriptor_highlight_key)
        .expect("ok");
    let debug = format!("{fmt:?}");
    assert!(
        debug.contains(&format!("color: {highlight_text}")),
        "Descriptor with highlight must use highlight_text: {debug}"
    );
    assert!(
        !debug.contains(&format!("color: {input_color}")),
        "Descriptor must never use input_text: {debug}"
    );
}

#[test]
fn test_scenario_13_row_group_and_section_header_indentation() {
    let theme = Theme::corporate_navy();
    let mut cache = FormatCache::new(&theme).expect("valid theme");

    // 1. Descriptor cells with different indentation levels
    let desc_indent_0 = CellFormatKey::new(
        StyleRole::data(),
        Some(FormatPreset::Text),
        None,
        None,
        false, // is_input
        true,  // is_descriptor
        0,     // indent
    );
    let desc_indent_1 = CellFormatKey::new(
        StyleRole::data(),
        Some(FormatPreset::Text),
        None,
        None,
        false, // is_input
        true,  // is_descriptor
        1,     // indent
    );
    let desc_indent_2 = CellFormatKey::new(
        StyleRole::data(),
        Some(FormatPreset::Text),
        None,
        None,
        false, // is_input
        true,  // is_descriptor
        2,     // indent
    );

    let fmt_0 = cache.get_cell_format(&desc_indent_0).expect("ok");
    let fmt_1 = cache.get_cell_format(&desc_indent_1).expect("ok");
    let fmt_2 = cache.get_cell_format(&desc_indent_2).expect("ok");

    let debug_0 = format!("{fmt_0:?}");
    let debug_1 = format!("{fmt_1:?}");
    let debug_2 = format!("{fmt_2:?}");

    assert!(
        debug_0.contains("indent: 0"),
        "indent 0 expected: {debug_0}"
    );
    assert!(
        debug_1.contains("indent: 1"),
        "indent 1 expected: {debug_1}"
    );
    assert!(
        debug_2.contains("indent: 2"),
        "indent 2 expected: {debug_2}"
    );

    // 2. Measure cells must NEVER be indented even if key has indent: 0
    let measure_key = CellFormatKey::new(
        StyleRole::data(),
        Some(FormatPreset::Number),
        Some(2),
        None,
        false, // is_input
        false, // is_descriptor
        0,     // indent
    );
    let measure_fmt = cache.get_cell_format(&measure_key).expect("ok");
    let measure_debug = format!("{measure_fmt:?}");
    assert!(
        measure_debug.contains("indent: 0"),
        "measure indent 0 expected: {measure_debug}"
    );

    // 3. Section headers: None is unindented (indent 0), Some(1) has indent 1, Some(2) has indent 2
    let section_l1 = cache.section_header_format(None);
    let section_l2 = cache.section_header_format(Some(1));
    let section_l3 = cache.section_header_format(Some(2));

    let debug_s1 = format!("{section_l1:?}");
    let debug_s2 = format!("{section_l2:?}");
    let debug_s3 = format!("{section_l3:?}");

    assert!(
        debug_s1.contains("indent: 0"),
        "section level 1 must have indent 0: {debug_s1}"
    );
    assert!(
        debug_s2.contains("indent: 1"),
        "section level 2 must have indent 1: {debug_s2}"
    );
    assert!(
        debug_s3.contains("indent: 2"),
        "section level 3 must have indent 2: {debug_s3}"
    );
}

#[test]
fn test_scenario_14_section_header_underline_and_fill_suppression() {
    // 1. Corporate navy theme has underline true and fill none
    let theme = Theme::corporate_navy();
    let cache = FormatCache::new(&theme).expect("valid theme");
    assert!(!cache.has_section_header_fill());
    let sec_fmt = cache.section_header_format(None);
    let sec_debug = format!("{sec_fmt:?}");
    assert!(sec_debug.contains("underline: Single"));

    // 2. Disabled underline produces underline: None
    let mut no_underline_theme = Theme::corporate_navy();
    no_underline_theme.typography.section_header_underline = false;
    let cache_no_underline = FormatCache::new(&no_underline_theme).expect("valid theme");
    let sec_fmt_none = cache_no_underline.section_header_format(None);
    let sec_debug_none = format!("{sec_fmt_none:?}");
    assert!(sec_debug_none.contains("underline: None"));

    // 3. Hex fill color enables has_section_header_fill
    let mut hex_fill_theme = Theme::corporate_navy();
    hex_fill_theme.palette.section_header_fill = "#E0E0E0".to_string();
    let cache_hex = FormatCache::new(&hex_fill_theme).expect("valid theme");
    assert!(cache_hex.has_section_header_fill());
}

#[test]
fn test_scenario_15_shade_fill_precedence_and_summary_fallthrough() {
    let theme = Theme::corporate_navy();
    let mut cache = FormatCache::new(&theme).expect("valid theme");

    let muted_color = format!(
        "{:?}",
        parse_hex_color("shade_muted_fill", &theme.palette.shade_muted_fill).unwrap()
    );
    let alt_color = format!(
        "{:?}",
        parse_hex_color("shade_alt_fill", &theme.palette.shade_alt_fill).unwrap()
    );
    let highlight_color = format!(
        "{:?}",
        parse_hex_color("highlight_fill", &theme.palette.highlight_fill).unwrap()
    );
    let input_color = format!(
        "{:?}",
        parse_hex_color("input_text", &theme.palette.input_text).unwrap()
    );
    let formula_color = format!(
        "{:?}",
        parse_hex_color("formula_text", &theme.palette.formula_text).unwrap()
    );

    // 1. Muted and Alt shades on data cells
    for (shade, expected_bg) in [(Shade::Muted, &muted_color), (Shade::Alt, &alt_color)] {
        let input_key = CellFormatKey::new(
            StyleRole::data().with_shade(Some(shade)),
            Some(FormatPreset::Number),
            Some(0),
            None,
            true,
            false,
            0,
        );
        let input_fmt = cache.get_cell_format(&input_key).expect("ok");
        let input_debug = format!("{input_fmt:?}");
        assert!(
            input_debug.contains(&format!("background_color: {expected_bg}")),
            "Expected shade fill {expected_bg} for {shade}: {input_debug}"
        );
        assert!(
            input_debug.contains(&format!("color: {input_color}")),
            "Shade must not alter input_text color: {input_debug}"
        );

        let formula_key = CellFormatKey::new(
            StyleRole::data().with_shade(Some(shade)),
            Some(FormatPreset::Number),
            Some(0),
            None,
            false,
            false,
            0,
        );
        let formula_fmt = cache.get_cell_format(&formula_key).expect("ok");
        let formula_debug = format!("{formula_fmt:?}");
        assert!(
            formula_debug.contains(&format!("background_color: {expected_bg}")),
            "Expected shade fill {expected_bg} for {shade}: {formula_debug}"
        );
        assert!(
            formula_debug.contains(&format!("color: {formula_color}")),
            "Shade must not alter formula_text color: {formula_debug}"
        );
    }

    // 2. Highlight always overrides shade
    let highlight_shaded_key = CellFormatKey::new(
        StyleRole {
            horizontal: SemanticStyle::Data,
            vertical: SemanticStyle::Data,
            is_highlight: true,
            shade: Some(Shade::Alt),
        },
        None,
        None,
        None,
        false,
        false,
        0,
    );
    let highlight_fmt = cache.get_cell_format(&highlight_shaded_key).expect("ok");
    let highlight_debug = format!("{highlight_fmt:?}");
    assert!(
        highlight_debug.contains(&format!("background_color: {highlight_color}")),
        "is_highlight must override shade: {highlight_debug}"
    );

    // 3. Transparent total_fill and subtotal_fill in corporate_navy fall back to shade_fill
    let total_shaded_key = CellFormatKey::new(
        StyleRole {
            horizontal: SemanticStyle::Total,
            vertical: SemanticStyle::Data,
            is_highlight: false,
            shade: Some(Shade::Muted),
        },
        None,
        None,
        None,
        false,
        false,
        0,
    );
    let total_fmt = cache.get_cell_format(&total_shaded_key).expect("ok");
    let total_debug = format!("{total_fmt:?}");
    assert!(
        total_debug.contains(&format!("background_color: {muted_color}")),
        "Transparent total_fill must fall back to shade_fill: {total_debug}"
    );

    let subtotal_shaded_key = CellFormatKey::new(
        StyleRole {
            horizontal: SemanticStyle::Subtotal,
            vertical: SemanticStyle::Data,
            is_highlight: false,
            shade: Some(Shade::Alt),
        },
        None,
        None,
        None,
        false,
        false,
        0,
    );
    let subtotal_fmt = cache.get_cell_format(&subtotal_shaded_key).expect("ok");
    let subtotal_debug = format!("{subtotal_fmt:?}");
    assert!(
        subtotal_debug.contains(&format!("background_color: {alt_color}")),
        "Transparent subtotal_fill must fall back to shade_fill: {subtotal_debug}"
    );

    // 4. Opaque total_fill and subtotal_fill in custom theme override shade_fill
    let mut opaque_theme = Theme::corporate_navy();
    opaque_theme.palette.total_fill = "#D1D5DB".to_string();
    opaque_theme.palette.subtotal_fill = "#E5E7EB".to_string();
    let mut opaque_cache = FormatCache::new(&opaque_theme).expect("valid theme");
    let opaque_total_color = format!(
        "{:?}",
        parse_hex_color("total_fill", &opaque_theme.palette.total_fill).unwrap()
    );
    let opaque_subtotal_color = format!(
        "{:?}",
        parse_hex_color("subtotal_fill", &opaque_theme.palette.subtotal_fill).unwrap()
    );

    let opaque_total_fmt = opaque_cache.get_cell_format(&total_shaded_key).expect("ok");
    let opaque_total_debug = format!("{opaque_total_fmt:?}");
    assert!(
        opaque_total_debug.contains(&format!("background_color: {opaque_total_color}")),
        "Opaque total_fill must override shade_fill: {opaque_total_debug}"
    );

    let opaque_subtotal_fmt = opaque_cache
        .get_cell_format(&subtotal_shaded_key)
        .expect("ok");
    let opaque_subtotal_debug = format!("{opaque_subtotal_fmt:?}");
    assert!(
        opaque_subtotal_debug.contains(&format!("background_color: {opaque_subtotal_color}")),
        "Opaque subtotal_fill must override shade_fill: {opaque_subtotal_debug}"
    );

    // 5. Column headers remain unshaded in corporate_navy
    let col_header_desc = format!("{:?}", cache.col_header_format(true));
    let col_header_meas = format!("{:?}", cache.col_header_format(false));
    assert!(col_header_desc.contains("background_color: Default"));
    assert!(col_header_meas.contains("background_color: Default"));
}

#[test]
fn test_scenario_16_vertical_center_alignment_and_text_wrap() {
    let theme = Theme::corporate_navy();
    let mut cache = FormatCache::new(&theme).expect("valid theme");

    let unwrapped_key = CellFormatKey::new(
        StyleRole::data(),
        Some(FormatPreset::Text),
        None,
        None,
        true,
        true,
        0,
    );
    assert!(!unwrapped_key.wrap_text);

    let wrapped_key = unwrapped_key.clone().with_wrap_text(true);
    assert!(wrapped_key.wrap_text);

    let unwrapped_fmt = cache.get_cell_format(&unwrapped_key).expect("ok");
    let wrapped_fmt = cache.get_cell_format(&wrapped_key).expect("ok");

    let unwrapped_debug = format!("{unwrapped_fmt:?}");
    let wrapped_debug = format!("{wrapped_fmt:?}");

    assert!(
        unwrapped_debug.contains("horizontal: Left"),
        "Unwrapped descriptor must be left-aligned: {unwrapped_debug}"
    );
    assert!(
        unwrapped_debug.contains("vertical: VerticalCenter"),
        "Unwrapped cell must be vertically centered: {unwrapped_debug}"
    );
    assert!(
        unwrapped_debug.contains("text_wrap: false"),
        "Unwrapped cell must have text_wrap false: {unwrapped_debug}"
    );

    assert!(
        wrapped_debug.contains("horizontal: Left"),
        "Wrapped descriptor must be left-aligned: {wrapped_debug}"
    );
    assert!(
        wrapped_debug.contains("vertical: VerticalCenter"),
        "Wrapped cell must be vertically centered: {wrapped_debug}"
    );
    assert!(
        wrapped_debug.contains("text_wrap: true"),
        "Wrapped cell must have text_wrap true: {wrapped_debug}"
    );

    assert_eq!(cache.len(), 2);
}

#[test]
fn test_scenario_17_measure_vs_descriptor_column_header_number_formats() {
    let theme = Theme::corporate_navy();
    let cache = FormatCache::new(&theme).expect("valid theme");

    // Measure column headers (both bottom and upper tiers) inherit theme.number_formats.text ("@_)")
    let measure_bottom = format!("{:?}", cache.col_header_format(false));
    let measure_upper = format!("{:?}", cache.col_header_upper_format(false));
    assert!(
        measure_bottom.contains(r#"num_format: "@_)""#),
        "Bottom measure header must carry @_): {measure_bottom}"
    );
    assert!(
        measure_upper.contains(r#"num_format: "@_)""#),
        "Upper measure header must carry @_): {measure_upper}"
    );

    // Descriptor column headers (both tiers), super-headers, title, subtitle, and section headers carry no custom num_format
    let desc_bottom = format!("{:?}", cache.col_header_format(true));
    let desc_upper = format!("{:?}", cache.col_header_upper_format(true));
    let super_hdr = format!("{:?}", cache.super_header_format());
    let title = format!("{:?}", cache.title_format());
    let subtitle = format!("{:?}", cache.subtitle_format());
    let section = format!("{:?}", cache.section_header_format(None));

    for (label, debug) in [
        ("descriptor bottom header", desc_bottom),
        ("descriptor upper header", desc_upper),
        ("super-header", super_hdr),
        ("title", title),
        ("subtitle", subtitle),
        ("section header", section),
    ] {
        assert!(
            debug.contains(r#"num_format: """#),
            "{label} must carry empty num_format: {debug}"
        );
    }
}

#[test]
fn test_scenario_18_unformatted_general_format_and_theme_opt_out() {
    // 1. Default theme: measure unformatted gets general mask; descriptor unformatted stays ""
    let default_theme = Theme::corporate_navy();
    let mut default_cache = FormatCache::new(&default_theme).expect("valid theme");

    let measure_key = CellFormatKey::new(StyleRole::data(), None, None, None, false, false, 0);
    let desc_key = CellFormatKey::new(StyleRole::data(), None, None, None, false, true, 0);
    let text_key = CellFormatKey::new(
        StyleRole::data(),
        Some(FormatPreset::Text),
        None,
        None,
        false,
        false,
        0,
    );

    let measure_debug = format!("{:?}", default_cache.get_cell_format(&measure_key).unwrap());
    let desc_debug = format!("{:?}", default_cache.get_cell_format(&desc_key).unwrap());
    assert!(
        measure_debug.contains(r#"num_format: "General_);(General);0_);@_)""#),
        "Default unformatted measure cell must use general alignment mask: {measure_debug}"
    );
    assert!(
        desc_debug.contains(r#"num_format: """#),
        "Default unformatted descriptor cell must stay empty: {desc_debug}"
    );

    // 2. Opt-out custom themes: "General" (any ASCII case) and "" emit native General ("")
    for (general_val, text_val) in [
        ("General", "General"),
        ("general", "general"),
        ("GENERAL", "GENERAL"),
        ("", ""),
    ] {
        let mut opt_out_theme = Theme::corporate_navy();
        opt_out_theme.number_formats.general = general_val.to_string();
        opt_out_theme.number_formats.text = text_val.to_string();

        let mut cache = FormatCache::new(&opt_out_theme).expect("valid opt-out theme");
        let m_cell = format!("{:?}", cache.get_cell_format(&measure_key).unwrap());
        let d_cell = format!("{:?}", cache.get_cell_format(&desc_key).unwrap());
        let t_cell = format!("{:?}", cache.get_cell_format(&text_key).unwrap());
        let m_hdr = format!("{:?}", cache.col_header_format(false));
        let m_upper = format!("{:?}", cache.col_header_upper_format(false));

        assert!(
            m_cell.contains(r#"num_format: """#),
            "Opt-out general={general_val:?} must leave measure cell num_format empty: {m_cell}"
        );
        assert!(
            d_cell.contains(r#"num_format: """#),
            "Descriptor cell num_format must stay empty: {d_cell}"
        );
        assert!(
            t_cell.contains(r#"num_format: """#),
            "Opt-out text={text_val:?} must leave FormatPreset::Text cell num_format empty: {t_cell}"
        );
        assert!(
            m_hdr.contains(r#"num_format: """#),
            "Opt-out text={text_val:?} must leave measure header num_format empty: {m_hdr}"
        );
        assert!(
            m_upper.contains(r#"num_format: """#),
            "Opt-out text={text_val:?} must leave upper measure header num_format empty: {m_upper}"
        );
    }

    // 3. Custom non-General templates propagate cleanly to measure headers, text cells, and unformatted measure cells
    let mut custom_theme = Theme::corporate_navy();
    custom_theme.number_formats.general = "0.00_)".to_string();
    custom_theme.number_formats.text = "@_ ".to_string();
    let mut custom_cache = FormatCache::new(&custom_theme).expect("valid custom theme");

    let custom_measure_cell = format!("{:?}", custom_cache.get_cell_format(&measure_key).unwrap());
    let custom_desc_cell = format!("{:?}", custom_cache.get_cell_format(&desc_key).unwrap());
    let custom_text_cell = format!("{:?}", custom_cache.get_cell_format(&text_key).unwrap());
    let custom_measure_hdr = format!("{:?}", custom_cache.col_header_format(false));
    let custom_measure_upper = format!("{:?}", custom_cache.col_header_upper_format(false));
    let custom_desc_hdr = format!("{:?}", custom_cache.col_header_format(true));

    assert!(custom_measure_cell.contains(r#"num_format: "0.00_)""#));
    assert!(custom_desc_cell.contains(r#"num_format: """#));
    assert!(custom_text_cell.contains(r#"num_format: "@_ ""#));
    assert!(custom_measure_hdr.contains(r#"num_format: "@_ ""#));
    assert!(custom_measure_upper.contains(r#"num_format: "@_ ""#));
    assert!(custom_desc_hdr.contains(r#"num_format: """#));
}

#[test]
fn test_bold_style_sets_bold_without_borders_or_summary_colors() {
    let mut theme = Theme::corporate_navy();
    // Use distinct subtotal/total fills and text colors to prove Bold ignores them
    theme.palette.subtotal_fill = "#DDEEFF".to_string();
    theme.palette.subtotal_text = "#112233".to_string();
    theme.palette.total_fill = "#CCDDEE".to_string();
    theme.palette.total_text = "#445566".to_string();
    let mut cache = FormatCache::new(&theme).expect("valid theme");

    let formula_color = format!(
        "{:?}",
        parse_hex_color("formula_text", &theme.palette.formula_text).unwrap()
    );
    let input_color = format!(
        "{:?}",
        parse_hex_color("input_text", &theme.palette.input_text).unwrap()
    );
    let subtotal_fill_color = format!(
        "{:?}",
        parse_hex_color("subtotal_fill", &theme.palette.subtotal_fill).unwrap()
    );
    let total_fill_color = format!(
        "{:?}",
        parse_hex_color("total_fill", &theme.palette.total_fill).unwrap()
    );
    let shade_muted_color = format!(
        "{:?}",
        parse_hex_color("shade_muted_fill", &theme.palette.shade_muted_fill).unwrap()
    );

    // 1. Row-bold and Col-bold: bold=true, zero borders, standard formula/input colors, no summary fill
    for role in [
        StyleRole {
            horizontal: SemanticStyle::Bold,
            vertical: SemanticStyle::Data,
            is_highlight: false,
            shade: None,
        },
        StyleRole {
            horizontal: SemanticStyle::Data,
            vertical: SemanticStyle::Bold,
            is_highlight: false,
            shade: None,
        },
    ] {
        let formula_key = CellFormatKey::new(
            role,
            Some(FormatPreset::Percentage),
            Some(1),
            None,
            false,
            false,
            0,
        );
        let debug = format!("{:?}", cache.get_cell_format(&formula_key).unwrap());
        assert!(
            debug.contains("bold: true"),
            "Bold style must set bold: {debug}"
        );
        assert!(
            debug.contains("top_style: None"),
            "Bold must have no top border: {debug}"
        );
        assert!(
            debug.contains("bottom_style: None"),
            "Bold must have no bottom border: {debug}"
        );
        assert!(
            debug.contains("left_style: None"),
            "Bold must have no left border: {debug}"
        );
        assert!(
            debug.contains("right_style: None"),
            "Bold must have no right border: {debug}"
        );
        assert!(
            debug.contains(&format!("color: {formula_color}")),
            "Bold formula must use formula_text color: {debug}"
        );
        assert!(
            !debug.contains(&subtotal_fill_color),
            "Bold must not inherit subtotal_fill: {debug}"
        );
        assert!(
            !debug.contains(&total_fill_color),
            "Bold must not inherit total_fill: {debug}"
        );

        let input_key = CellFormatKey::new(
            role,
            Some(FormatPreset::Currency),
            Some(0),
            Some(CurrencyCode::Usd),
            true,
            false,
            0,
        );
        let input_debug = format!("{:?}", cache.get_cell_format(&input_key).unwrap());
        assert!(input_debug.contains("bold: true"));
        assert!(
            input_debug.contains(&format!("color: {input_color}")),
            "Bold measure literal must preserve input_text blue: {input_debug}"
        );
    }

    // 2. Bold + Shade applies shade fill with bold text and no borders
    let shaded_bold_key = CellFormatKey::new(
        StyleRole {
            horizontal: SemanticStyle::Bold,
            vertical: SemanticStyle::Data,
            is_highlight: false,
            shade: Some(Shade::Muted),
        },
        None,
        None,
        None,
        false,
        false,
        0,
    );
    let shaded_debug = format!("{:?}", cache.get_cell_format(&shaded_bold_key).unwrap());
    assert!(shaded_debug.contains("bold: true"));
    assert!(shaded_debug.contains(&format!("background_color: {shade_muted_color}")));
    assert!(shaded_debug.contains("top_style: None"));
    assert!(shaded_debug.contains("left_style: None"));

    // 3. Orthogonal composition: Total row x Bold col has top/bottom borders only (no left/right)
    let total_x_bold = CellFormatKey::new(
        StyleRole {
            horizontal: SemanticStyle::Total,
            vertical: SemanticStyle::Bold,
            is_highlight: false,
            shade: None,
        },
        None,
        None,
        None,
        false,
        false,
        0,
    );
    let tb_debug = format!("{:?}", cache.get_cell_format(&total_x_bold).unwrap());
    assert!(tb_debug.contains("bold: true"));
    assert!(tb_debug.contains("top_style: Thin"));
    assert!(tb_debug.contains("bottom_style: Double"));
    assert!(tb_debug.contains("left_style: None"));
    assert!(tb_debug.contains("right_style: None"));

    // 4. Orthogonal composition: Bold row x Subtotal col has left border only (no top/bottom)
    let bold_x_sub = CellFormatKey::new(
        StyleRole {
            horizontal: SemanticStyle::Bold,
            vertical: SemanticStyle::Subtotal,
            is_highlight: false,
            shade: None,
        },
        None,
        None,
        None,
        false,
        false,
        0,
    );
    let bs_debug = format!("{:?}", cache.get_cell_format(&bold_x_sub).unwrap());
    assert!(bs_debug.contains("bold: true"));
    assert!(bs_debug.contains("top_style: None"));
    assert!(bs_debug.contains("bottom_style: None"));
    assert!(bs_debug.contains("left_style: Dashed"));
    assert!(bs_debug.contains("right_style: None"));
}

#[test]
fn test_span_edge_vertical_border_gating_and_runway_visibility() {
    use f8_core::compiler::emission::SpanEdge;

    let mut theme = Theme::corporate_navy();
    theme.borders.descriptor_border_right = BorderStyle::Thin;
    let mut cache = FormatCache::new(&theme).expect("valid theme");

    // 1. Descriptor column with vertical Subtotal (dashed left) + theme descriptor_border_right=Thin
    let desc_sub_role = StyleRole {
        horizontal: SemanticStyle::Data,
        vertical: SemanticStyle::Subtotal,
        is_highlight: false,
        shade: None,
    };
    let check_borders = |cache: &mut FormatCache, role: StyleRole, edge: SpanEdge| {
        let key = CellFormatKey::new(role, None, None, None, false, true, 0).with_span_edge(edge);
        format!("{:?}", cache.get_cell_format(&key).unwrap())
    };

    let single = check_borders(&mut cache, desc_sub_role, SpanEdge::Single);
    assert!(single.contains("left_style: Dashed"));
    assert!(single.contains("right_style: Thin"));

    let start = check_borders(&mut cache, desc_sub_role, SpanEdge::Start);
    assert!(start.contains("left_style: Dashed"));
    assert!(start.contains("right_style: None"));

    let middle = check_borders(&mut cache, desc_sub_role, SpanEdge::Middle);
    assert!(middle.contains("left_style: None"));
    assert!(middle.contains("right_style: None"));

    let end = check_borders(&mut cache, desc_sub_role, SpanEdge::End);
    assert!(end.contains("left_style: None"));
    assert!(end.contains("right_style: Thin"));

    // 2. Descriptor column with vertical Total (default col_total_border_right=None falls through to descriptor_border_right=Thin)
    let desc_total_role = StyleRole {
        horizontal: SemanticStyle::Data,
        vertical: SemanticStyle::Total,
        is_highlight: false,
        shade: None,
    };
    let tot_start = check_borders(&mut cache, desc_total_role, SpanEdge::Start);
    assert!(tot_start.contains("left_style: Thin"));
    assert!(tot_start.contains("right_style: None"));

    let tot_middle = check_borders(&mut cache, desc_total_role, SpanEdge::Middle);
    assert!(tot_middle.contains("left_style: None"));
    assert!(tot_middle.contains("right_style: None"));

    let tot_end = check_borders(&mut cache, desc_total_role, SpanEdge::End);
    assert!(tot_end.contains("left_style: None"));
    assert!(tot_end.contains("right_style: Thin"));
    assert!(cache.has_visible_runway_style(desc_total_role, SpanEdge::End));

    // Custom col_total_border_right=Double overrides descriptor_border_right=Thin on End
    let mut double_right_theme = theme.clone();
    double_right_theme.borders.col_total_border_right = BorderStyle::Double;
    let mut double_right_cache = FormatCache::new(&double_right_theme).expect("valid theme");
    let custom_tot_end = check_borders(&mut double_right_cache, desc_total_role, SpanEdge::End);
    assert!(custom_tot_end.contains("left_style: None"));
    assert!(custom_tot_end.contains("right_style: Double"));
    assert!(double_right_cache.has_visible_runway_style(desc_total_role, SpanEdge::End));

    // 3. has_visible_runway_style on default theme (descriptor_border_right=None, col_total_border_right=None, data_fill=none, subtotal_fill=none)
    let default_cache = FormatCache::new(&Theme::corporate_navy()).unwrap();
    assert!(!default_cache.has_visible_runway_style(StyleRole::data(), SpanEdge::Middle));
    assert!(!default_cache.has_visible_runway_style(StyleRole::data(), SpanEdge::End));
    assert!(!default_cache.has_visible_runway_style(desc_sub_role, SpanEdge::Middle));
    assert!(!default_cache.has_visible_runway_style(desc_sub_role, SpanEdge::End));
    assert!(default_cache.has_visible_runway_style(
        StyleRole {
            horizontal: SemanticStyle::Total,
            ..StyleRole::data()
        },
        SpanEdge::Middle
    ));
    assert!(default_cache.has_visible_runway_style(
        StyleRole {
            shade: Some(Shade::Muted),
            ..StyleRole::data()
        },
        SpanEdge::Middle
    ));
    assert!(default_cache.has_visible_runway_style(
        StyleRole {
            is_highlight: true,
            ..StyleRole::data()
        },
        SpanEdge::Middle
    ));
    // Vertical Total in corporate_navy has total_fill="none" and col_total_border_right=None:
    // both Middle and End have no visible runway fill or right border
    assert!(!default_cache.has_visible_runway_style(desc_total_role, SpanEdge::Middle));
    assert!(!default_cache.has_visible_runway_style(desc_total_role, SpanEdge::End));

    // Custom col_total_border_right=Double makes End runway visible even with descriptor_border_right=None
    let mut right_only_theme = Theme::corporate_navy();
    right_only_theme.borders.col_total_border_right = BorderStyle::Double;
    let right_only_cache = FormatCache::new(&right_only_theme).unwrap();
    assert!(!right_only_cache.has_visible_runway_style(desc_total_role, SpanEdge::Middle));
    assert!(right_only_cache.has_visible_runway_style(desc_total_role, SpanEdge::End));

    // When theme configures total_fill / subtotal_fill, Middle runway also becomes visible
    let mut filled_theme = Theme::corporate_navy();
    filled_theme.palette.total_fill = "#D9E1F2".to_string();
    filled_theme.palette.subtotal_fill = "#EDF2F8".to_string();
    let filled_cache = FormatCache::new(&filled_theme).unwrap();
    assert!(filled_cache.has_visible_runway_style(desc_total_role, SpanEdge::Middle));
    assert!(filled_cache.has_visible_runway_style(desc_sub_role, SpanEdge::Middle));

    // With descriptor_border_right=Thin: plain data row skips Middle, emits End
    assert!(!cache.has_visible_runway_style(StyleRole::data(), SpanEdge::Middle));
    assert!(cache.has_visible_runway_style(StyleRole::data(), SpanEdge::End));
}

#[test]
fn test_preset_free_decimals_synthesizes_number_mask_and_opt_out() {
    let default_theme = Theme::corporate_navy();
    let mut cache = FormatCache::new(&default_theme).expect("valid theme");

    // 1. Both measure and descriptor cells with preset: None, decimals: Some(d) match FormatPreset::Number for d in 0..=6
    for d in 0..=6 {
        let expected_mask = default_theme
            .resolve_number_format(FormatPreset::Number, Some(d), None)
            .unwrap();
        for is_descriptor in [false, true] {
            let none_key = CellFormatKey::new(
                StyleRole::data(),
                None,
                Some(d),
                None,
                false,
                is_descriptor,
                0,
            );
            let num_key = CellFormatKey::new(
                StyleRole::data(),
                Some(FormatPreset::Number),
                Some(d),
                None,
                false,
                is_descriptor,
                0,
            );
            let none_debug = format!("{:?}", cache.get_cell_format(&none_key).unwrap());
            let num_debug = format!("{:?}", cache.get_cell_format(&num_key).unwrap());
            assert_eq!(
                none_debug, num_debug,
                "preset: None with decimals: Some({d}) must match Number (is_descriptor={is_descriptor})"
            );
            assert!(
                none_debug.contains(&format!("num_format: {:?}", expected_mask)),
                "expected resolved Number mask {expected_mask:?}, got {none_debug}"
            );
        }
    }

    // 2. Companion cells with preset: None, decimals: None preserve general (measure) and native General (descriptor)
    let measure_none = format!(
        "{:?}",
        cache
            .get_cell_format(&CellFormatKey::new(
                StyleRole::data(),
                None,
                None,
                None,
                false,
                false,
                0
            ))
            .unwrap()
    );
    let desc_none = format!(
        "{:?}",
        cache
            .get_cell_format(&CellFormatKey::new(
                StyleRole::data(),
                None,
                None,
                None,
                false,
                true,
                0
            ))
            .unwrap()
    );
    assert!(measure_none.contains(r#"num_format: "General_);(General);0_);@_)""#));
    assert!(desc_none.contains(r#"num_format: """#));

    // 3. Direct FormatCache opt-out: "General", "general", "" suppress custom num_format
    for opt_out in ["General", "general", "GENERAL", ""] {
        let mut t = Theme::corporate_navy();
        t.number_formats.number = opt_out.to_string();
        let mut opt_cache = FormatCache::new(&t).expect("valid cache");
        for is_descriptor in [false, true] {
            let key = CellFormatKey::new(
                StyleRole::data(),
                None,
                Some(2),
                None,
                false,
                is_descriptor,
                0,
            );
            let dbg = format!("{:?}", opt_cache.get_cell_format(&key).unwrap());
            assert!(
                dbg.contains(r#"num_format: """#),
                "opt-out number={opt_out:?} must emit native General: {dbg}"
            );
        }
    }

    // 4. Validated theme opt-out templates ("General{dec}" and "{dec}") at decimals: Some(0) emit native General
    for template in ["General{dec}", "{dec}"] {
        let mut t = Theme::corporate_navy();
        t.number_formats.number = template.to_string();
        t.validate().expect("template with {dec} must validate");
        let mut opt_cache = FormatCache::new(&t).expect("valid cache");
        let key0 = CellFormatKey::new(StyleRole::data(), None, Some(0), None, false, false, 0);
        let dbg0 = format!("{:?}", opt_cache.get_cell_format(&key0).unwrap());
        assert!(
            dbg0.contains(r#"num_format: """#),
            "template={template:?} at decimals=0 must emit native General: {dbg0}"
        );
    }

    // 5. Public single-line header methods remain unwrapped
    assert!(format!("{:?}", cache.super_header_format()).contains("text_wrap: false"));
    assert!(format!("{:?}", cache.col_header_format(false)).contains("text_wrap: false"));
    assert!(format!("{:?}", cache.col_header_format(true)).contains("text_wrap: false"));
    assert!(format!("{:?}", cache.col_header_upper_format(false)).contains("text_wrap: false"));
    assert!(format!("{:?}", cache.col_header_upper_format(true)).contains("text_wrap: false"));
}
