#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use f8_core::model::{
    BorderStyle, CurrencyCode, FormatPreset, ModelError, ProjectManifest, Theme, ThemeSpec,
};

#[test]
fn test_scenario_1_builtin_theme_catalog_resolution() {
    let theme = Theme::resolve_builtin("corporate_navy").expect("failed to resolve built-in theme");
    assert_eq!(theme.name, "corporate_navy");

    // Validate theme passes all internal validation
    theme.validate().expect("built-in theme should be valid");

    // Verify typography and subtitle_size
    assert_eq!(theme.typography.title_size, 12.0);
    assert_eq!(theme.typography.subtitle_size, 9.0);
    assert!(theme.typography.title_size > theme.typography.data_size);
    assert!(theme.typography.section_header_underline);
    assert_eq!(theme.palette.table_title_fill, "#0B1F36");
    assert_eq!(theme.palette.total_border_color, "#0B1F36");
    assert_eq!(theme.palette.input_text, "#0F40FF");
    assert_eq!(theme.palette.section_header_fill, "none");
    assert_eq!(theme.palette.table_subtitle_text, "#525252");
    assert_eq!(theme.palette.super_header_fill, "#E5E5E5");
    assert_eq!(theme.palette.gridline_color, "#E5E5E5");

    // Verify metrics
    assert_eq!(theme.metrics.gutter_col_width, 2.0);
    assert_eq!(theme.metrics.col_padding, 0.0);
    assert!(theme.metrics.min_col_width > 0.0);
    assert_eq!(theme.metrics.max_col_width, 75.0);

    // Verify borders
    assert_eq!(theme.borders.subtotal_border_top, BorderStyle::Thin);
    assert_eq!(theme.borders.total_border_top, BorderStyle::Thin);
    assert_eq!(theme.borders.total_border_bottom, BorderStyle::Double);
    assert_eq!(theme.borders.col_subtotal_border_left, BorderStyle::Dashed);
    assert_eq!(theme.borders.col_total_border_left, BorderStyle::Thin);
    assert_eq!(theme.borders.col_total_border_right, BorderStyle::None);

    // Verify removed preset themes are rejected when resolved
    let removed_themes = ["classic_green", "modern_slate", "minimal_monochrome"];
    for name in removed_themes {
        let err = Theme::resolve_builtin(name).unwrap_err();
        assert!(matches!(
            err,
            ModelError::ThemeNotFound { name: ref n } if n == name
        ));
    }
}

#[test]
fn test_scenario_2_dynamic_dec_and_sym_expansion_zero_decimals() {
    let theme = Theme::corporate_navy();

    // Currency with zero decimals, currency None (defaults to USD / $)
    let curr_mask = theme
        .resolve_number_format(FormatPreset::Currency, Some(0), None)
        .expect("currency format resolution failed");
    assert_eq!(curr_mask, "$#,##0_);($#,##0);\"-\"_);@_)");

    // Number with zero decimals
    let num_mask = theme
        .resolve_number_format(FormatPreset::Number, Some(0), None)
        .expect("number format resolution failed");
    assert_eq!(num_mask, "#,##0_);(#,##0);\"-\"_);@_)");

    // Percentage with zero decimals
    let pct_mask = theme
        .resolve_number_format(FormatPreset::Percentage, Some(0), None)
        .expect("percentage format resolution failed");
    assert_eq!(pct_mask, "0%_);(0%);\"-\"_);@_)");

    // Multiple with zero decimals
    let mult_mask = theme
        .resolve_number_format(FormatPreset::Multiple, Some(0), None)
        .expect("multiple format resolution failed");
    assert_eq!(mult_mask, "0\"x\"_);(0\"x\");\"-\"_);@_)");

    // BasisPoints with zero decimals
    let bps_mask = theme
        .resolve_number_format(FormatPreset::BasisPoints, Some(0), None)
        .expect("basis points format resolution failed");
    assert_eq!(bps_mask, "#,##0\" bps\"_);(#,##0\" bps\");\"-\"_);@_)");
}

#[test]
fn test_scenario_3_dynamic_dec_and_sym_expansion_positive_decimals_and_currency() {
    let theme = Theme::corporate_navy();

    // Currency: 2 decimals, EUR
    let eur_mask = theme
        .resolve_number_format(FormatPreset::Currency, Some(2), Some(CurrencyCode::Eur))
        .expect("eur currency resolution failed");
    assert_eq!(eur_mask, "€#,##0.00_);(€#,##0.00);\"-\"_);@_)");

    // Currency: 2 decimals, CHF (quoted symbol)
    let chf_mask = theme
        .resolve_number_format(FormatPreset::Currency, Some(2), Some(CurrencyCode::Chf))
        .expect("chf currency resolution failed");
    assert_eq!(chf_mask, "\"CHF\"#,##0.00_);(\"CHF\"#,##0.00);\"-\"_);@_)");

    // Percentage: 1 decimal
    let pct_mask = theme
        .resolve_number_format(FormatPreset::Percentage, Some(1), None)
        .expect("percentage resolution failed");
    assert_eq!(pct_mask, "0.0%_);(0.0%);\"-\"_);@_)");

    // Number: 4 decimals
    let num_mask = theme
        .resolve_number_format(FormatPreset::Number, Some(4), None)
        .expect("number resolution failed");
    assert_eq!(num_mask, "#,##0.0000_);(#,##0.0000);\"-\"_);@_)");
}

#[test]
fn test_scenario_4_fallback_to_theme_defaults() {
    let theme = Theme::corporate_navy();

    // Currency default: 0 decimals, USD
    let curr_mask = theme
        .resolve_number_format(FormatPreset::Currency, None, None)
        .expect("default currency resolution failed");
    assert_eq!(curr_mask, "$#,##0_);($#,##0);\"-\"_);@_)");

    // Percentage default: 1 decimal
    let pct_mask = theme
        .resolve_number_format(FormatPreset::Percentage, None, None)
        .expect("default percentage resolution failed");
    assert_eq!(pct_mask, "0.0%_);(0.0%);\"-\"_);@_)");

    // Multiple default: 1 decimal
    let mult_mask = theme
        .resolve_number_format(FormatPreset::Multiple, None, None)
        .expect("default multiple resolution failed");
    assert_eq!(mult_mask, "0.0\"x\"_);(0.0\"x\");\"-\"_);@_)");

    // Number default: 0 decimals
    let num_mask = theme
        .resolve_number_format(FormatPreset::Number, None, None)
        .expect("default number resolution failed");
    assert_eq!(num_mask, "#,##0_);(#,##0);\"-\"_);@_)");

    // BasisPoints default: 0 decimals
    let bps_mask = theme
        .resolve_number_format(FormatPreset::BasisPoints, None, None)
        .expect("default basis points resolution failed");
    assert_eq!(bps_mask, "#,##0\" bps\"_);(#,##0\" bps\");\"-\"_);@_)");
}

#[test]
fn test_scenario_5_non_numeric_presets_ignore_decimals_and_currency() {
    let theme = Theme::corporate_navy();

    let date_mask = theme
        .resolve_number_format(FormatPreset::Date, Some(2), Some(CurrencyCode::Eur))
        .expect("date format resolution failed");
    assert_eq!(date_mask, "yyyy-mm-dd_)");

    let text_mask = theme
        .resolve_number_format(FormatPreset::Text, Some(2), Some(CurrencyCode::Eur))
        .expect("text format resolution failed");
    assert_eq!(text_mask, "@_)");

    let int_mask = theme
        .resolve_number_format(FormatPreset::Integer, Some(2), Some(CurrencyCode::Eur))
        .expect("integer format resolution failed");
    assert_eq!(int_mask, "0_);(0);\"-\"_);@_)");
}

#[test]
fn test_scenario_6_custom_theme_json_parsing_and_validation() {
    let custom_theme_json = r##"{
        "$schema": "https://f8.dev/schemas/theme.json",
        "name": "firm_custom",
        "typography": {
            "font_family": "Calibri",
            "title_size": 16.0,
            "subtitle_size": 10.0,
            "super_header_size": 11.0,
            "col_header_size": 11.0,
            "section_header_size": 11.0,
            "data_size": 11.0
        },
        "metrics": {
            "gutter_col_width": 4.0,
            "char_width_multiplier": 1.2,
            "col_padding": 2.5,
            "min_col_width": 14.0
        },
        "palette": {
            "table_title_fill": "#2B4C7E",
            "table_title_text": "#FFFFFF",
            "table_subtitle_text": "#555555",
            "super_header_fill": "#3B5C8E",
            "super_header_text": "#FFFFFF",
            "col_header_fill": "#EBF1F5",
            "col_header_text": "#2B4C7E",
            "section_header_fill": "#F5F8FA",
            "section_header_text": "#2B4C7E",
            "data_fill": "#FFFFFF",
            "data_text": "#222222",
            "subtotal_fill": "#F5F8FA",
            "subtotal_text": "#2B4C7E",
            "total_fill": "#EBF1F5",
            "total_text": "#2B4C7E",
            "input_text": "#002060",
            "formula_text": "#000000",
            "shade_muted_fill": "#F8FAFC",
            "shade_alt_fill": "#F1F5F9",
            "highlight_fill": "#FEF3C7",
            "highlight_text": "#92400E",
            "gridline_color": "#E5E7EB",
            "border_color": "#D1D5DB",
            "total_border_color": "#2B4C7E"
        },
        "borders": {
            "table_title_border_bottom": "none",
            "super_header_border_bottom": "thin",
            "header_border_bottom": "thin",
            "descriptor_border_right": "none",
            "subtotal_border_top": "thin",
            "total_border_top": "thin",
            "total_border_bottom": "double",
            "col_subtotal_border_left": "thin",
            "col_total_border_left": "thin",
            "col_total_border_right": "double"
        },
        "number_formats": {
            "currency": "{sym}#,##0{dec}_);({sym}#,##0{dec});\"-\"_)",
            "number": "#,##0{dec}_);(#,##0{dec});\"-\"_)",
            "percentage": "0{dec}%",
            "multiple": "0{dec}\"x\"",
            "basis_points": "#,##0{dec}\" bps\"",
            "date": "yyyy-mm-dd",
            "text": "@",
            "defaults": {
                "currency_decimals": 2,
                "number_decimals": 2,
                "percentage_decimals": 2,
                "multiple_decimals": 2,
                "basis_points_decimals": 0
            }
        }
    }"##;

    let loaded: Theme =
        serde_json::from_str(custom_theme_json).expect("failed to load custom theme");
    loaded.validate().expect("custom theme should validate");
    assert_eq!(loaded.name, "firm_custom");
    assert_eq!(loaded.typography.font_family, "Calibri");
    assert!(loaded.typography.section_header_underline);
    assert_eq!(loaded.number_formats.defaults.currency_decimals, 2);
    assert_eq!(loaded.number_formats.integer, "0_);(0);\"-\"_);@_)");
    assert_eq!(loaded.number_formats.general, "General_);(General);0_);@_)");

    // Also test inline custom theme inside ProjectManifest via ThemeSpec
    let manifest_json = format!(
        r#"{{"model_name": "CustomManifestModel", "theme": {custom_theme_json}, "sheets": []}}"#
    );
    let manifest: ProjectManifest = serde_json::from_str(&manifest_json)
        .expect("failed to deserialize manifest with custom theme");
    assert_eq!(manifest.theme, ThemeSpec::Custom(Box::new(loaded.clone())));
    let resolved = manifest
        .resolve_theme()
        .expect("manifest custom theme should resolve and validate");
    assert_eq!(resolved, loaded);
}

#[test]
fn test_scenario_7_rejection_of_invalid_theme_configurations() {
    // 1. Invalid color code (not starting with # or bad hex)
    let mut theme = Theme::corporate_navy();
    theme.palette.table_title_fill = "blue".to_string();
    assert!(matches!(
        theme.validate().unwrap_err(),
        ModelError::InvalidThemeColor { field, color } if field == "table_title_fill" && color == "blue"
    ));

    // 2. Out-of-range metric
    let mut theme = Theme::corporate_navy();
    theme.metrics.gutter_col_width = 0.0;
    assert!(matches!(
        theme.validate().unwrap_err(),
        ModelError::InvalidThemeMetric {
            metric,
            value,
            min,
            max,
        } if metric == "gutter_col_width" && value == 0.0 && min == 0.5 && max == 255.0
    ));

    let mut theme = Theme::corporate_navy();
    theme.metrics.col_padding = 0.0;
    assert!(theme.validate().is_ok());

    theme.metrics.col_padding = -1.0;
    assert!(matches!(
        theme.validate().unwrap_err(),
        ModelError::InvalidThemeMetric { metric, .. } if metric == "col_padding"
    ));

    // 3. Missing {dec} placeholder in number format template
    let mut theme = Theme::corporate_navy();
    theme.number_formats.number = "#,##0;(#,##0);\"-\"".to_string();
    assert!(matches!(
        theme.validate().unwrap_err(),
        ModelError::MissingDecimalPlaceholder { preset } if preset == FormatPreset::Number
    ));

    // 4. Missing {sym} placeholder in currency format template
    let mut theme = Theme::corporate_navy();
    theme.number_formats.currency = "$#,##0{dec}_);($#,##0{dec});\"-\"_)".to_string();
    assert!(matches!(
        theme.validate().unwrap_err(),
        ModelError::MissingCurrencySymbolPlaceholder
    ));

    // 5. Default precision exceeding maximum bounds (> 14)
    let mut theme = Theme::corporate_navy();
    theme.number_formats.defaults.currency_decimals = 15;
    assert!(matches!(
        theme.validate().unwrap_err(),
        ModelError::ThemePrecisionOutOfBounds { preset, decimals, max }
            if preset == FormatPreset::Currency && decimals == 15 && max == 14
    ));

    // 6. Format resolution precision exceeding bounds (> 14)
    let theme = Theme::corporate_navy();
    assert!(matches!(
        theme.resolve_number_format(FormatPreset::Percentage, Some(15), None).unwrap_err(),
        ModelError::ThemePrecisionOutOfBounds { preset, decimals, max }
            if preset == FormatPreset::Percentage && decimals == 15 && max == 14
    ));
}

#[test]
fn test_scenario_8_rejection_of_nonexistent_theme() {
    let err = Theme::resolve_builtin("neon_cyberpunk").unwrap_err();
    assert!(matches!(
        err,
        ModelError::ThemeNotFound { name } if name == "neon_cyberpunk"
    ));
}

#[test]
fn test_scenario_9_manifest_theme_default_and_strict_name_resolution() {
    // 1. Manifest with omitted theme deserializes to ThemeSpec::Name("corporate_navy")
    let json = r#"{
        "model_name": "Test Model",
        "sheets": []
    }"#;
    let manifest: ProjectManifest =
        serde_json::from_str(json).expect("failed to deserialize manifest without theme");
    assert_eq!(
        manifest.theme,
        ThemeSpec::Name("corporate_navy".to_string())
    );

    let resolved = manifest
        .resolve_theme()
        .expect("failed to resolve theme from manifest");
    assert_eq!(resolved, Theme::corporate_navy());

    // 2. Empty, whitespace-only, and whitespace-padded theme names fail with ThemeNotFound
    for raw_name in ["", "   ", " corporate_navy "] {
        let json_named = serde_json::json!({
            "model_name": "Test Model",
            "theme": raw_name,
            "sheets": []
        })
        .to_string();
        let manifest_named: ProjectManifest = serde_json::from_str(&json_named)
            .expect("failed to deserialize manifest with named theme");
        assert_eq!(manifest_named.theme, ThemeSpec::Name(raw_name.to_string()));
        let err = manifest_named.resolve_theme().unwrap_err();
        assert!(
            matches!(err, ModelError::ThemeNotFound { ref name } if name == raw_name),
            "expected ThemeNotFound for {raw_name:?}, got {err:?}"
        );
    }

    // 3. Manifest with invalid custom theme fails resolve_theme()
    let mut bad_theme = Theme::corporate_navy();
    bad_theme.palette.table_title_fill = "invalid_hex".to_string();
    let bad_manifest = ProjectManifest {
        model_name: "BadThemeModel".to_string(),
        theme: ThemeSpec::Custom(Box::new(bad_theme)),
        sheets: vec![],
    };
    assert!(matches!(
        bad_manifest.resolve_theme().unwrap_err(),
        ModelError::InvalidThemeColor { ref field, .. } if field == "table_title_fill"
    ));
}

#[test]
fn test_scenario_10_transparent_fill_validation() {
    let mut theme = Theme::corporate_navy();

    // 1. Fill fields accept "none" and "transparent" in various casings
    theme.palette.data_fill = "none".to_string();
    theme.palette.subtotal_fill = "transparent".to_string();
    theme.palette.total_fill = "None".to_string();
    theme.palette.col_header_fill = "TRANSPARENT".to_string();
    theme.palette.section_header_fill = "none".to_string();
    theme.palette.super_header_fill = "none".to_string();
    theme.palette.table_title_fill = "none".to_string();
    theme.palette.shade_muted_fill = "transparent".to_string();
    theme.palette.shade_alt_fill = "transparent".to_string();
    theme.palette.highlight_fill = "none".to_string();
    theme.validate().expect("transparent fills should be valid");

    // 2. Text and border fields reject "none" and "transparent"
    let mut invalid_text_theme = Theme::corporate_navy();
    invalid_text_theme.palette.data_text = "none".to_string();
    assert!(matches!(
        invalid_text_theme.validate().unwrap_err(),
        ModelError::InvalidThemeColor { field, color }
            if field == "data_text" && color == "none"
    ));

    let mut invalid_border_theme = Theme::corporate_navy();
    invalid_border_theme.palette.border_color = "transparent".to_string();
    assert!(matches!(
        invalid_border_theme.validate().unwrap_err(),
        ModelError::InvalidThemeColor { field, color }
            if field == "border_color" && color == "transparent"
    ));

    // 3. Fill fields reject invalid non-hex strings
    let mut invalid_fill_theme = Theme::corporate_navy();
    invalid_fill_theme.palette.data_fill = "blurry_blue".to_string();
    assert!(matches!(
        invalid_fill_theme.validate().unwrap_err(),
        ModelError::InvalidThemeColor { field, color }
            if field == "data_fill" && color == "blurry_blue"
    ));
}

#[test]
fn test_scenario_11_section_header_underline_serde_and_corporate_navy() {
    // 1. Built-in corporate_navy defaults
    let theme = Theme::corporate_navy();
    assert!(theme.typography.section_header_underline);
    assert_eq!(theme.palette.section_header_fill, "none");

    // 2. Deserializing theme JSON with section_header_underline: false
    let json_false = r##"{
        "name": "no_underline_theme",
        "typography": {
            "font_family": "Aptos",
            "title_size": 14.0,
            "subtitle_size": 9.0,
            "super_header_size": 10.0,
            "col_header_size": 10.0,
            "section_header_size": 10.0,
            "data_size": 10.0,
            "section_header_underline": false
        },
        "metrics": {
            "gutter_col_width": 3.0,
            "char_width_multiplier": 1.15,
            "col_padding": 2.0,
            "min_col_width": 12.0
        },
        "palette": {
            "table_title_fill": "#1B365D",
            "table_title_text": "#FFFFFF",
            "table_subtitle_text": "#4B5563",
            "super_header_fill": "#2C4D75",
            "super_header_text": "#FFFFFF",
            "col_header_fill": "#F0F4F8",
            "col_header_text": "#1B365D",
            "section_header_fill": "none",
            "section_header_text": "#1B365D",
            "data_fill": "none",
            "data_text": "#1F2937",
            "subtotal_fill": "#F7F9FC",
            "subtotal_text": "#000000",
            "total_fill": "none",
            "total_text": "#000000",
            "input_text": "#0000FF",
            "formula_text": "#000000",
            "shade_muted_fill": "#F8FAFC",
            "shade_alt_fill": "#F1F5F9",
            "highlight_fill": "#FEF3C7",
            "highlight_text": "#000000",
            "gridline_color": "#E5E7EB",
            "border_color": "#000000",
            "total_border_color": "#1B365D"
        },
        "borders": {
            "table_title_border_bottom": "none",
            "super_header_border_bottom": "thick",
            "header_border_bottom": "thin",
            "descriptor_border_right": "none",
            "subtotal_border_top": "thin",
            "total_border_top": "thin",
            "total_border_bottom": "double",
            "col_subtotal_border_left": "thin",
            "col_total_border_left": "thin",
            "col_total_border_right": "double"
        },
        "number_formats": {
            "currency": "{sym}#,##0{dec}_);({sym}#,##0{dec});\"-\"_)",
            "number": "#,##0{dec}_);(#,##0{dec});\"-\"_)",
            "percentage": "0{dec}%",
            "multiple": "0{dec}\"x\"",
            "basis_points": "#,##0{dec}\" bps\"",
            "date": "yyyy-mm-dd",
            "text": "@",
            "defaults": {
                "currency_decimals": 0,
                "number_decimals": 0,
                "percentage_decimals": 1,
                "multiple_decimals": 1,
                "basis_points_decimals": 0
            }
        }
    }"##;

    let loaded_false: Theme = serde_json::from_str(json_false).expect("valid theme");
    loaded_false.validate().expect("valid theme");
    assert!(!loaded_false.typography.section_header_underline);

    // 3. Deserializing theme JSON omitting section_header_underline defaults to true
    let json_omitted = json_false.replace(",\n            \"section_header_underline\": false", "");
    let loaded_omitted: Theme = serde_json::from_str(&json_omitted).expect("valid theme");
    loaded_omitted.validate().expect("valid theme");
    assert!(loaded_omitted.typography.section_header_underline);
}

#[test]
fn test_scenario_12_shade_palette_defaults_and_validation() {
    let theme = Theme::corporate_navy();
    assert_eq!(theme.palette.shade_muted_fill, "#FAFAFA");
    assert_eq!(theme.palette.shade_alt_fill, "#F5F5F5");

    for field_name in ["shade_muted_fill", "shade_alt_fill"] {
        let mut bad_theme = Theme::corporate_navy();
        match field_name {
            "shade_muted_fill" => bad_theme.palette.shade_muted_fill = "invalid".to_string(),
            "shade_alt_fill" => bad_theme.palette.shade_alt_fill = "invalid".to_string(),
            _ => unreachable!(),
        }
        assert!(matches!(
            bad_theme.validate().unwrap_err(),
            ModelError::InvalidThemeColor { ref field, ref color }
                if field == field_name && color == "invalid"
        ));
    }
}

#[test]
fn test_scenario_13_max_col_width_defaults_and_validation() {
    // 1. Default corporate_navy max_col_width is 75.0
    let mut theme = Theme::corporate_navy();
    assert_eq!(theme.metrics.max_col_width, 75.0);

    // 2. Equal boundary (max_col_width == min_col_width) is valid
    theme.metrics.max_col_width = theme.metrics.min_col_width;
    theme
        .validate()
        .expect("max_col_width == min_col_width should be valid");

    // 3. Non-positive or non-finite max_col_width rejected with InvalidThemeMetric
    for invalid_val in [0.0, -10.0, f64::NAN, f64::INFINITY] {
        let mut bad_theme = Theme::corporate_navy();
        bad_theme.metrics.max_col_width = invalid_val;
        assert!(matches!(
            bad_theme.validate().unwrap_err(),
            ModelError::InvalidThemeMetric { ref metric, .. } if metric == "max_col_width"
        ));
    }

    // 4. max_col_width < min_col_width rejected with InvalidColWidthBounds
    let mut inverted_theme = Theme::corporate_navy();
    inverted_theme.metrics.min_col_width = 12.0;
    inverted_theme.metrics.max_col_width = 10.0;
    assert!(matches!(
        inverted_theme.validate().unwrap_err(),
        ModelError::InvalidColWidthBounds {
            min_col_width,
            max_col_width,
        } if min_col_width == 12.0 && max_col_width == 10.0
    ));
}

#[test]
fn test_scenario_14_rejection_of_removed_shade_accent() {
    // 1. Shade deserialization rejects "accent"
    let err = serde_json::from_str::<f8_core::model::Shade>("\"accent\"").unwrap_err();
    assert!(err.to_string().contains("unknown variant `accent`"));

    // 2. PaletteConfig deserialization rejects unknown field "shade_accent_fill"
    let mut palette_val = serde_json::to_value(Theme::corporate_navy().palette).unwrap();
    palette_val.as_object_mut().unwrap().insert(
        "shade_accent_fill".to_string(),
        serde_json::Value::String("#EFF6FF".to_string()),
    );
    let err = serde_json::from_value::<f8_core::model::PaletteConfig>(palette_val).unwrap_err();
    assert!(
        err.to_string()
            .contains("unknown field `shade_accent_fill`")
    );

    // 3. MetricsConfig deserialization rejects retired row-height fields
    let mut metrics_val = serde_json::to_value(Theme::corporate_navy().metrics).unwrap();
    metrics_val.as_object_mut().unwrap().insert(
        "title_row_height".to_string(),
        serde_json::Value::from(24.0),
    );
    let err_metrics =
        serde_json::from_value::<f8_core::model::MetricsConfig>(metrics_val).unwrap_err();
    assert!(
        err_metrics
            .to_string()
            .contains("unknown field `title_row_height`")
    );
}

#[test]
fn test_scenario_15_uniform_trailing_alignment_defaults_and_general_serde() {
    let theme = Theme::corporate_navy();
    theme.validate().expect("corporate_navy must validate");

    // All 6 numeric presets end with ";@_)"
    for preset in [
        FormatPreset::Currency,
        FormatPreset::Number,
        FormatPreset::Percentage,
        FormatPreset::Multiple,
        FormatPreset::BasisPoints,
        FormatPreset::Integer,
    ] {
        let resolved = theme
            .resolve_number_format(preset, None, None)
            .expect("numeric preset resolution failed");
        assert!(
            resolved.ends_with(";@_)"),
            "Preset {preset:?} must include 4th text alignment section ;@_): {resolved}"
        );
    }

    assert_eq!(
        theme.number_formats.currency,
        "{sym}#,##0{dec}_);({sym}#,##0{dec});\"-\"_);@_)"
    );
    assert_eq!(
        theme.number_formats.number,
        "#,##0{dec}_);(#,##0{dec});\"-\"_);@_)"
    );
    assert_eq!(
        theme.number_formats.percentage,
        "0{dec}%_);(0{dec}%);\"-\"_);@_)"
    );
    assert_eq!(
        theme.number_formats.multiple,
        "0{dec}\"x\"_);(0{dec}\"x\");\"-\"_);@_)"
    );
    assert_eq!(
        theme.number_formats.basis_points,
        "#,##0{dec}\" bps\"_);(#,##0{dec}\" bps\");\"-\"_);@_)"
    );
    assert_eq!(theme.number_formats.date, "yyyy-mm-dd_)");
    assert_eq!(theme.number_formats.text, "@_)");
    assert_eq!(theme.number_formats.integer, "0_);(0);\"-\"_);@_)");
    assert_eq!(theme.number_formats.general, "General_);(General);0_);@_)");

    // Backward-compatible deserialization when theme.json omits number_formats.general
    let mut theme_val = serde_json::to_value(&theme).unwrap();
    theme_val["number_formats"]
        .as_object_mut()
        .unwrap()
        .remove("general");
    let deserialized: Theme =
        serde_json::from_value(theme_val).expect("theme JSON omitting general must deserialize");
    deserialized.validate().expect("deserialized theme valid");
    assert_eq!(
        deserialized.number_formats.general,
        "General_);(General);0_);@_)"
    );

    // Explicit opt-out values ("General" and "") deserialize and validate cleanly
    for opt_out in ["General", ""] {
        let mut opt_out_val = serde_json::to_value(&theme).unwrap();
        opt_out_val["number_formats"]["general"] = serde_json::Value::String(opt_out.to_string());
        let parsed: Theme = serde_json::from_value(opt_out_val).expect("opt-out theme valid");
        parsed.validate().expect("opt-out theme validates");
        assert_eq!(parsed.number_formats.general, opt_out);
    }
}

#[test]
fn test_excel_safe_theme_metric_and_font_family_bounds() {
    use f8_core::compiler::{Compiler, CompilerError, ErrorDiagnostic, LayoutError};
    use f8_core::model::{
        ColumnSpec, HeaderFooterSpec, MAX_CHAR_WIDTH_MULTIPLIER, MAX_COL_PADDING,
        MAX_EXCEL_FONT_FAMILY_UTF16, MAX_THEME_COL_WIDTH, MAX_THEME_FONT_SIZE,
        MIN_CHAR_WIDTH_MULTIPLIER, MIN_COL_PADDING, MIN_THEME_COL_WIDTH, MIN_THEME_FONT_SIZE,
        PaperSize, RowSpec, SheetLayoutSpec, SheetPrintSpec, SheetSpec, TableId, TableSpec,
    };

    assert_eq!(MIN_THEME_FONT_SIZE, 1.0);
    assert_eq!(MAX_THEME_FONT_SIZE, 409.0);
    assert_eq!(MAX_EXCEL_FONT_FAMILY_UTF16, 31);
    assert_eq!(MIN_THEME_COL_WIDTH, 0.5);
    assert_eq!(MAX_THEME_COL_WIDTH, 255.0);
    assert_eq!(MIN_CHAR_WIDTH_MULTIPLIER, 0.1);
    assert_eq!(MAX_CHAR_WIDTH_MULTIPLIER, 10.0);
    assert_eq!(MIN_COL_PADDING, 0.0);
    assert_eq!(MAX_COL_PADDING, 255.0);

    let make_table = || {
        let mut t = TableSpec::new("T1", "Theme Bounds");
        t.columns.push(ColumnSpec::new("c1").with_header("Val"));
        t.rows.push(RowSpec::new("r1").with_cell("c1", 10.0));
        t
    };
    let manifest_with_theme =
        |theme: Theme, layout: SheetLayoutSpec, print: Option<SheetPrintSpec>| ProjectManifest {
            model_name: "ThemeBounds".to_string(),
            theme: ThemeSpec::Custom(Box::new(theme)),
            sheets: vec![SheetSpec {
                name: "Model".to_string(),
                tab_color: None,
                freeze_panes: None,
                show_gridlines: false,
                layout,
                print,
                bands: SheetSpec::stacked_bands([TableId::from("T1")]),
            }],
        };

    // 1. Out-of-bounds width metrics (0.5..=255.0)
    let bad_widths = [
        -0.0,
        0.0,
        0.01,
        0.49,
        255.01,
        1e9,
        1e-300,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ];
    for metric_name in ["gutter_col_width", "min_col_width", "max_col_width"] {
        for bad in bad_widths {
            let mut theme = Theme::corporate_navy();
            match metric_name {
                "gutter_col_width" => theme.metrics.gutter_col_width = bad,
                "min_col_width" => theme.metrics.min_col_width = bad,
                "max_col_width" => theme.metrics.max_col_width = bad,
                _ => unreachable!(),
            }
            let err = theme.validate().unwrap_err();
            assert!(
                matches!(
                    err,
                    ModelError::InvalidThemeMetric { ref metric, min, max, .. }
                        if metric == metric_name && min == 0.5 && max == 255.0
                ),
                "expected InvalidThemeMetric(0.5..=255.0) for {metric_name}={bad:?}, got {err:?}"
            );
            let comp_err = Compiler::compile(
                &manifest_with_theme(theme, SheetLayoutSpec::Auto, None),
                &[make_table()],
            )
            .unwrap_err();
            assert!(matches!(
                comp_err.diagnostic(),
                ErrorDiagnostic::SpecificationError { table: None, .. }
            ));
        }
    }

    // 2. Out-of-bounds char_width_multiplier (0.1..=10.0)
    for bad in [0.0, -0.0, 0.05, 0.099, 10.1, 1e308, f64::NAN, f64::INFINITY] {
        let mut theme = Theme::corporate_navy();
        theme.metrics.char_width_multiplier = bad;
        let err = theme.validate().unwrap_err();
        assert!(
            matches!(
                err,
                ModelError::InvalidThemeMetric { ref metric, min, max, .. }
                    if metric == "char_width_multiplier" && min == 0.1 && max == 10.0
            ),
            "expected InvalidThemeMetric(0.1..=10.0) for char_width_multiplier={bad:?}, got {err:?}"
        );
    }

    // 3. Out-of-bounds col_padding (0.0..=255.0)
    for bad in [
        -0.1,
        -1.0,
        255.1,
        1e9,
        f64::NAN,
        f64::INFINITY,
        f64::NEG_INFINITY,
    ] {
        let mut theme = Theme::corporate_navy();
        theme.metrics.col_padding = bad;
        let err = theme.validate().unwrap_err();
        assert!(
            matches!(
                err,
                ModelError::InvalidThemeMetric { ref metric, min, max, .. }
                    if metric == "col_padding" && min == 0.0 && max == 255.0
            ),
            "expected InvalidThemeMetric(0.0..=255.0) for col_padding={bad:?}, got {err:?}"
        );
    }

    // 4. Out-of-bounds typography sizes (1.0..=409.0)
    let bad_sizes = [0.0, 0.5, 0.99, 409.5, 500.0, f64::NAN, f64::INFINITY];
    for size_field in [
        "title_size",
        "subtitle_size",
        "super_header_size",
        "col_header_size",
        "section_header_size",
        "data_size",
    ] {
        for bad in bad_sizes {
            let mut theme = Theme::corporate_navy();
            match size_field {
                "title_size" => theme.typography.title_size = bad,
                "subtitle_size" => theme.typography.subtitle_size = bad,
                "super_header_size" => theme.typography.super_header_size = bad,
                "col_header_size" => theme.typography.col_header_size = bad,
                "section_header_size" => theme.typography.section_header_size = bad,
                "data_size" => theme.typography.data_size = bad,
                _ => unreachable!(),
            }
            let err = theme.validate().unwrap_err();
            assert!(
                matches!(
                    err,
                    ModelError::InvalidThemeMetric { ref metric, min, max, .. }
                        if metric == size_field && min == 1.0 && max == 409.0
                ),
                "expected InvalidThemeMetric(1.0..=409.0) for {size_field}={bad:?}, got {err:?}"
            );
        }
    }

    // 5. Invalid font_family (empty, whitespace, control chars, > 31 UTF-16 code units)
    let too_long_bmp = "A".repeat(32);
    let too_long_astral = "😀".repeat(16); // 32 UTF-16 code units
    for bad_font in [
        "",
        "   ",
        "Aptos\0Bad",
        "Aptos\nBad",
        "Aptos\tBad",
        "Aptos\rBad",
        too_long_bmp.as_str(),
        too_long_astral.as_str(),
    ] {
        let mut theme = Theme::corporate_navy();
        theme.typography.font_family = bad_font.to_string();
        let err = theme.validate().unwrap_err();
        assert!(
            matches!(err, ModelError::InvalidThemeFontFamily { ref font_family, .. } if font_family == bad_font),
            "expected InvalidThemeFontFamily for {bad_font:?}, got {err:?}"
        );
        let comp_err = Compiler::compile(
            &manifest_with_theme(theme, SheetLayoutSpec::Auto, None),
            &[make_table()],
        )
        .unwrap_err();
        assert!(matches!(
            comp_err.diagnostic(),
            ErrorDiagnostic::SpecificationError { table: None, .. }
        ));
    }

    // 6. Boundary-valid themes succeed
    let mut min_bound_theme = Theme::corporate_navy();
    min_bound_theme.metrics.gutter_col_width = 0.5;
    min_bound_theme.metrics.min_col_width = 0.5;
    min_bound_theme.metrics.max_col_width = 0.5;
    min_bound_theme.metrics.char_width_multiplier = 0.1;
    min_bound_theme.metrics.col_padding = -0.0;
    min_bound_theme.typography.title_size = 1.0;
    min_bound_theme.typography.subtitle_size = 1.0;
    min_bound_theme.typography.super_header_size = 1.0;
    min_bound_theme.typography.col_header_size = 1.0;
    min_bound_theme.typography.section_header_size = 1.0;
    min_bound_theme.typography.data_size = 1.0;
    min_bound_theme.typography.font_family = "A".repeat(31);
    min_bound_theme
        .validate()
        .expect("min boundary theme must validate");

    let mut max_bound_theme = Theme::corporate_navy();
    max_bound_theme.metrics.gutter_col_width = 255.0;
    max_bound_theme.metrics.min_col_width = 255.0;
    max_bound_theme.metrics.max_col_width = 255.0;
    max_bound_theme.metrics.char_width_multiplier = 10.0;
    max_bound_theme.metrics.col_padding = 255.0;
    max_bound_theme.typography.title_size = 409.0;
    max_bound_theme.typography.subtitle_size = 409.0;
    max_bound_theme.typography.super_header_size = 409.0;
    max_bound_theme.typography.col_header_size = 409.0;
    max_bound_theme.typography.section_header_size = 409.0;
    max_bound_theme.typography.data_size = 409.0;
    max_bound_theme.typography.font_family = format!("{}A", "😀".repeat(15)); // 31 UTF-16 units
    max_bound_theme
        .validate()
        .expect("max boundary theme must validate");

    // 7. min_col_width = 0.5 still yields LayoutError::GridColWidthOutOfBounds on grid sheets
    let mut narrow_grid_theme = Theme::corporate_navy();
    narrow_grid_theme.metrics.min_col_width = 0.5;
    let grid_err = Compiler::compile(
        &manifest_with_theme(narrow_grid_theme, SheetLayoutSpec::grid(), None),
        &[make_table()],
    )
    .unwrap_err();
    assert!(matches!(
        grid_err,
        CompilerError::Layout(LayoutError::GridColWidthOutOfBounds { width, min, max, .. })
            if width == 0.5 && min == 1.0 && max == 255.0
    ));

    // 8. "Aptos\"Bad" passes theme.validate() without print headers/footers, and yields
    //    InvalidPrintThemeFont when print headers/footers are configured
    let mut quote_font_theme = Theme::corporate_navy();
    quote_font_theme.typography.font_family = "Aptos\"Bad".to_string();
    quote_font_theme
        .validate()
        .expect("quote in font_family allowed outside print headers/footers");
    Compiler::compile(
        &manifest_with_theme(quote_font_theme.clone(), SheetLayoutSpec::Auto, None),
        &[make_table()],
    )
    .expect("compile without print headers/footers must succeed");

    let mut print_with_hf = SheetPrintSpec::new(PaperSize::A4);
    print_with_hf.header = Some(HeaderFooterSpec {
        left: Some("Header".to_string()),
        center: None,
        right: None,
    });
    let print_err = Compiler::compile(
        &manifest_with_theme(quote_font_theme, SheetLayoutSpec::Auto, Some(print_with_hf)),
        &[make_table()],
    )
    .unwrap_err();
    assert!(matches!(
        print_err,
        CompilerError::Model(ModelError::InvalidPrintThemeFont { ref sheet, .. })
            if sheet == "Model"
    ));
}
