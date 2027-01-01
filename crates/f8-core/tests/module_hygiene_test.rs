#![allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]

use std::fs;
use std::path::{Path, PathBuf};

fn f8_core_src_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("src")
}

fn collect_rs_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("failed to read {}: {e}", dir.display()))
        .map(|entry| entry.unwrap().path())
        .collect();
    entries.sort();

    for path in entries {
        if path.is_dir() {
            collect_rs_files(&path, out);
        } else if path.extension().and_then(|ext| ext.to_str()) == Some("rs") {
            out.push(path);
        }
    }
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

/// Strips line comments, nested block comments, and string/char literal bodies from Rust source.
fn strip_comments_and_literals(source: &str) -> String {
    let bytes = source.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        // Line comment
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'/') {
            i += 2;
            while i < len && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }

        // Nested block comment
        if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
            i += 2;
            let mut depth = 1usize;
            while i < len && depth > 0 {
                if bytes[i] == b'/' && bytes.get(i + 1) == Some(&b'*') {
                    depth += 1;
                    i += 2;
                } else if bytes[i] == b'*' && bytes.get(i + 1) == Some(&b'/') {
                    depth -= 1;
                    i += 2;
                } else {
                    if bytes[i] == b'\n' {
                        out.push('\n');
                    }
                    i += 1;
                }
            }
            out.push(' ');
            continue;
        }

        // Raw string literal: r"...", r#"..."#, br#"..."#, cr#"..."#
        let prev_is_ident = i > 0 && is_ident_continue(bytes[i - 1]);
        if !prev_is_ident {
            let raw_prefix_len = if bytes[i] == b'r' {
                Some(1)
            } else if matches!(bytes[i], b'b' | b'c') && bytes.get(i + 1) == Some(&b'r') {
                Some(2)
            } else {
                None
            };
            if let Some(prefix_len) = raw_prefix_len {
                let mut j = i + prefix_len;
                let mut hashes = 0usize;
                while bytes.get(j) == Some(&b'#') {
                    hashes += 1;
                    j += 1;
                }
                if bytes.get(j) == Some(&b'"') {
                    i = j + 1;
                    while i < len {
                        if bytes[i] == b'"' {
                            let mut matched = 0usize;
                            while matched < hashes && bytes.get(i + 1 + matched) == Some(&b'#') {
                                matched += 1;
                            }
                            if matched == hashes {
                                i += 1 + hashes;
                                break;
                            }
                        }
                        if bytes[i] == b'\n' {
                            out.push('\n');
                        }
                        i += 1;
                    }
                    out.push_str("\"\"");
                    continue;
                }
            }
        }

        // Normal / byte / C string literal
        let str_start = if bytes[i] == b'"' {
            Some(i)
        } else if !prev_is_ident
            && matches!(bytes[i], b'b' | b'c')
            && bytes.get(i + 1) == Some(&b'"')
        {
            Some(i + 1)
        } else {
            None
        };
        if let Some(quote_pos) = str_start {
            i = quote_pos + 1;
            while i < len {
                if bytes[i] == b'\\' {
                    i = (i + 2).min(len);
                    continue;
                }
                if bytes[i] == b'"' {
                    i += 1;
                    break;
                }
                if bytes[i] == b'\n' {
                    out.push('\n');
                }
                i += 1;
            }
            out.push_str("\"\"");
            continue;
        }

        // Char / byte-char literal (distinct from lifetimes like 'a or 'static)
        let char_quote_pos = if bytes[i] == b'\'' {
            Some(i)
        } else if !prev_is_ident && bytes[i] == b'b' && bytes.get(i + 1) == Some(&b'\'') {
            Some(i + 1)
        } else {
            None
        };
        if let Some(q) = char_quote_pos {
            if bytes.get(q + 1) == Some(&b'\\') {
                let mut j = q + 2;
                while j < len {
                    if bytes[j] == b'\\' {
                        j = (j + 2).min(len);
                        continue;
                    }
                    if bytes[j] == b'\'' {
                        i = j + 1;
                        out.push_str("''");
                        break;
                    }
                    j += 1;
                }
                if i > q {
                    continue;
                }
            } else if let Some(rest) = source.get(q + 1..)
                && let Some(ch) = rest.chars().next()
            {
                let next_idx = q + 1 + ch.len_utf8();
                if ch != '\'' && ch != '\n' && bytes.get(next_idx) == Some(&b'\'') {
                    i = next_idx + 1;
                    out.push_str("''");
                    continue;
                }
            }
        }

        let ch = source[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn find_matching_delim(bytes: &[u8], open_pos: usize, open: u8, close: u8) -> Option<usize> {
    let mut depth = 0usize;
    let mut i = open_pos;
    while i < bytes.len() {
        if bytes[i] == open {
            depth += 1;
        } else if bytes[i] == close {
            depth -= 1;
            if depth == 0 {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

fn is_cfg_test_attr(attr_body: &str) -> bool {
    let compact: String = attr_body.chars().filter(|c| !c.is_whitespace()).collect();
    compact == "cfg(test)"
}

/// Strips comments, literal contents, and all `#[cfg(test)]`-annotated items from Rust source.
fn strip_comments_and_cfg_test(source: &str) -> String {
    let cleaned = strip_comments_and_literals(source);
    let bytes = cleaned.as_bytes();
    let len = bytes.len();
    let mut out = String::with_capacity(len);
    let mut i = 0;

    while i < len {
        if bytes[i] == b'#'
            && bytes.get(i + 1) == Some(&b'[')
            && let Some(close_bracket) = find_matching_delim(bytes, i + 1, b'[', b']')
            && is_cfg_test_attr(&cleaned[i + 2..close_bracket])
        {
            i = close_bracket + 1;

            // Skip any following outer attributes attached to the same #[cfg(test)] item
            loop {
                while i < len && bytes[i].is_ascii_whitespace() {
                    i += 1;
                }
                if bytes.get(i) == Some(&b'#')
                    && bytes.get(i + 1) == Some(&b'[')
                    && let Some(next_close) = find_matching_delim(bytes, i + 1, b'[', b']')
                {
                    i = next_close + 1;
                    continue;
                }
                break;
            }

            // Skip the annotated item: either up to `;` or through its matching `{ ... }` block
            let mut paren_depth = 0usize;
            let mut bracket_depth = 0usize;
            while i < len {
                match bytes[i] {
                    b'(' => paren_depth += 1,
                    b')' => paren_depth = paren_depth.saturating_sub(1),
                    b'[' => bracket_depth += 1,
                    b']' => bracket_depth = bracket_depth.saturating_sub(1),
                    b';' if paren_depth == 0 && bracket_depth == 0 => {
                        i += 1;
                        break;
                    }
                    b'{' if paren_depth == 0 && bracket_depth == 0 => {
                        if let Some(close_brace) = find_matching_delim(bytes, i, b'{', b'}') {
                            i = close_brace + 1;
                        } else {
                            i = len;
                        }
                        break;
                    }
                    _ => {}
                }
                i += 1;
            }
            out.push(' ');
            continue;
        }

        let ch = cleaned[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }

    out
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    i
}

fn read_ident(source: &str, i: usize) -> Option<(&str, usize)> {
    let bytes = source.as_bytes();
    if i >= bytes.len() || !is_ident_start(bytes[i]) {
        return None;
    }
    let mut end = i + 1;
    while end < bytes.len() && is_ident_continue(bytes[end]) {
        end += 1;
    }
    Some((&source[i..end], end))
}

fn split_top_level_comma(s: &str) -> Vec<&str> {
    let bytes = s.as_bytes();
    let mut parts = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    for (idx, &b) in bytes.iter().enumerate() {
        match b {
            b'{' => depth += 1,
            b'}' => depth = depth.saturating_sub(1),
            b',' if depth == 0 => {
                parts.push(s[start..idx].trim());
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = s[start..].trim();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

/// Extracted `crate::` module reference: `(top_segment, optional_compiler_subsegment)`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct CrateRef {
    top: String,
    compiler_sub: Option<String>,
}

fn parse_compiler_subrefs(fragment: &str, out: &mut Vec<CrateRef>) {
    let bytes = fragment.as_bytes();
    let i = skip_ws(bytes, 0);
    if i >= bytes.len() {
        out.push(CrateRef {
            top: "compiler".to_string(),
            compiler_sub: None,
        });
        return;
    }
    if bytes[i] == b'{'
        && let Some(close) = find_matching_delim(bytes, i, b'{', b'}')
    {
        let inner = &fragment[i + 1..close];
        for item in split_top_level_comma(inner) {
            if item.is_empty() {
                continue;
            }
            if let Some((seg, _)) = read_ident(item, 0) {
                if seg == "self" {
                    out.push(CrateRef {
                        top: "compiler".to_string(),
                        compiler_sub: None,
                    });
                } else {
                    out.push(CrateRef {
                        top: "compiler".to_string(),
                        compiler_sub: Some(seg.to_string()),
                    });
                }
            }
        }
        return;
    }
    if let Some((seg, _)) = read_ident(fragment, i) {
        out.push(CrateRef {
            top: "compiler".to_string(),
            compiler_sub: Some(seg.to_string()),
        });
    } else {
        out.push(CrateRef {
            top: "compiler".to_string(),
            compiler_sub: None,
        });
    }
}

fn parse_top_crate_ref_fragment(fragment: &str, out: &mut Vec<CrateRef>) {
    let bytes = fragment.as_bytes();
    let i = skip_ws(bytes, 0);
    if i >= bytes.len() {
        return;
    }
    if bytes[i] == b'{'
        && let Some(close) = find_matching_delim(bytes, i, b'{', b'}')
    {
        let inner = &fragment[i + 1..close];
        for item in split_top_level_comma(inner) {
            parse_top_crate_ref_fragment(item, out);
        }
        return;
    }
    if let Some((seg, after_seg)) = read_ident(fragment, i) {
        if seg == "compiler" {
            let next = skip_ws(bytes, after_seg);
            if bytes.get(next) == Some(&b':') && bytes.get(next + 1) == Some(&b':') {
                parse_compiler_subrefs(&fragment[next + 2..], out);
            } else {
                out.push(CrateRef {
                    top: "compiler".to_string(),
                    compiler_sub: None,
                });
            }
        } else {
            out.push(CrateRef {
                top: seg.to_string(),
                compiler_sub: None,
            });
        }
    }
}

/// Extracts all `crate::...` references (including braced `use crate::{...}` groups)
/// from stripped Rust source.
fn extract_crate_refs(stripped: &str) -> Vec<CrateRef> {
    let bytes = stripped.as_bytes();
    let len = bytes.len();
    let mut refs = Vec::new();
    let mut i = 0;

    while i < len {
        if is_ident_start(bytes[i]) {
            let start = i;
            let (ident, after_ident) = read_ident(stripped, start).unwrap();
            let prev_is_colon = start > 0 && bytes[start - 1] == b':';
            if ident == "crate" && !prev_is_colon {
                let next = skip_ws(bytes, after_ident);
                if bytes.get(next) == Some(&b':') && bytes.get(next + 1) == Some(&b':') {
                    let after_colons = skip_ws(bytes, next + 2);
                    if bytes.get(after_colons) == Some(&b'{')
                        && let Some(close) = find_matching_delim(bytes, after_colons, b'{', b'}')
                    {
                        parse_top_crate_ref_fragment(&stripped[after_colons..=close], &mut refs);
                        i = close + 1;
                        continue;
                    }
                    if let Some((seg, after_seg)) = read_ident(stripped, after_colons) {
                        if seg == "compiler" {
                            let next2 = skip_ws(bytes, after_seg);
                            if bytes.get(next2) == Some(&b':')
                                && bytes.get(next2 + 1) == Some(&b':')
                            {
                                let after_c2 = skip_ws(bytes, next2 + 2);
                                if bytes.get(after_c2) == Some(&b'{')
                                    && let Some(close) =
                                        find_matching_delim(bytes, after_c2, b'{', b'}')
                                {
                                    parse_compiler_subrefs(&stripped[after_c2..=close], &mut refs);
                                    i = close + 1;
                                    continue;
                                }
                                if let Some((sub, after_sub)) = read_ident(stripped, after_c2) {
                                    refs.push(CrateRef {
                                        top: "compiler".to_string(),
                                        compiler_sub: Some(sub.to_string()),
                                    });
                                    i = after_sub;
                                    continue;
                                }
                            }
                            refs.push(CrateRef {
                                top: "compiler".to_string(),
                                compiler_sub: None,
                            });
                            i = after_seg;
                            continue;
                        }
                        refs.push(CrateRef {
                            top: seg.to_string(),
                            compiler_sub: None,
                        });
                        i = after_seg;
                        continue;
                    }
                }
            }
            i = after_ident;
            continue;
        }
        i += 1;
    }

    refs
}

fn top_layer_rank(layer: &str) -> Option<usize> {
    match layer {
        "model" => Some(0),
        "expr" => Some(1),
        "value" => Some(2),
        "functions" => Some(3),
        "compiler" => Some(4),
        _ => None,
    }
}

fn compiler_pass_rank(pass: &str) -> Option<usize> {
    match pass {
        "ir" => Some(0),
        "graph" => Some(1),
        "eval" => Some(2),
        "layout" => Some(3),
        "lowering" => Some(4),
        "emission" => Some(5),
        _ => None,
    }
}

#[test]
fn test_intra_core_top_level_layering_is_unidirectional() {
    let src_dir = f8_core_src_dir();
    let layers = ["model", "expr", "value", "functions"];
    let mut violations = Vec::new();

    for layer in layers {
        let current_rank = top_layer_rank(layer).unwrap();
        let layer_dir = src_dir.join(layer);
        let mut files = Vec::new();
        collect_rs_files(&layer_dir, &mut files);
        assert!(
            !files.is_empty(),
            "expected source files in {}",
            layer_dir.display()
        );

        for file in files {
            let source = fs::read_to_string(&file).unwrap();
            let stripped = strip_comments_and_cfg_test(&source);
            for cref in extract_crate_refs(&stripped) {
                match top_layer_rank(&cref.top) {
                    Some(target_rank) if target_rank <= current_rank => {}
                    _ => {
                        let rel = file.strip_prefix(&src_dir).unwrap();
                        violations.push(format!(
                            "{} (layer '{layer}') references forbidden crate::{}",
                            rel.display(),
                            cref.top
                        ));
                    }
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "Intra-core top-level layering violations:\n{}",
        violations.join("\n")
    );
}

#[test]
fn test_compiler_six_pass_layering_is_unidirectional() {
    let src_dir = f8_core_src_dir();
    let compiler_dir = src_dir.join("compiler");
    let passes = ["ir", "graph", "eval", "layout", "lowering", "emission"];
    let mut violations = Vec::new();

    for pass in passes {
        let current_rank = compiler_pass_rank(pass).unwrap();
        let pass_dir = compiler_dir.join(pass);
        let mut files = Vec::new();
        collect_rs_files(&pass_dir, &mut files);
        assert!(
            !files.is_empty(),
            "expected source files in {}",
            pass_dir.display()
        );

        for file in files {
            let source = fs::read_to_string(&file).unwrap();
            let stripped = strip_comments_and_cfg_test(&source);
            let rel = file.strip_prefix(&src_dir).unwrap();

            // Pass root mod.rs must not reach into parent crate::compiler via `super::`
            if file.file_name().and_then(|n| n.to_str()) == Some("mod.rs")
                && stripped.contains("super::")
            {
                violations.push(format!(
                    "{} (pass '{pass}') uses `super::` from pass root mod.rs",
                    rel.display()
                ));
            }

            for cref in extract_crate_refs(&stripped) {
                if cref.top != "compiler" {
                    if top_layer_rank(&cref.top).is_none() {
                        violations.push(format!(
                            "{} (pass '{pass}') references non-layered crate::{}",
                            rel.display(),
                            cref.top
                        ));
                    }
                    continue;
                }

                match cref.compiler_sub.as_deref().and_then(compiler_pass_rank) {
                    Some(target_rank) if target_rank <= current_rank => {}
                    _ => {
                        let target = cref.compiler_sub.as_deref().unwrap_or("<compiler root>");
                        violations.push(format!(
                            "{} (pass '{pass}') references forbidden crate::compiler::{target}",
                            rel.display()
                        ));
                    }
                }
            }
        }
    }

    assert!(
        violations.is_empty(),
        "Compiler 6-pass layering violations:\n{}",
        violations.join("\n")
    );
}

#[test]
fn test_workbook_emitter_is_crate_private_and_not_reexported() {
    let src_dir = f8_core_src_dir();

    let workbook_src = strip_comments_and_cfg_test(
        &fs::read_to_string(src_dir.join("compiler/emission/workbook.rs")).unwrap(),
    );
    assert!(
        workbook_src.contains("pub(crate) struct WorkbookEmitter;"),
        "WorkbookEmitter must be declared pub(crate)"
    );
    assert!(
        !workbook_src.contains("pub struct WorkbookEmitter"),
        "WorkbookEmitter must not be pub"
    );
    assert!(
        !workbook_src.contains("pub fn emit_to_buffer"),
        "WorkbookEmitter::emit_to_buffer must not be pub"
    );

    let emission_mod_src = strip_comments_and_cfg_test(
        &fs::read_to_string(src_dir.join("compiler/emission/mod.rs")).unwrap(),
    );
    assert!(
        emission_mod_src.contains("pub(crate) use workbook::WorkbookEmitter;"),
        "compiler/emission/mod.rs must re-export WorkbookEmitter as pub(crate)"
    );
    for line in emission_mod_src.lines() {
        let trimmed = line.trim();
        assert!(
            !(trimmed.starts_with("pub use ") && trimmed.contains("WorkbookEmitter")),
            "compiler/emission/mod.rs must not publicly re-export WorkbookEmitter: {trimmed}"
        );
    }

    let compiler_mod_src =
        strip_comments_and_cfg_test(&fs::read_to_string(src_dir.join("compiler/mod.rs")).unwrap());
    assert!(
        !compiler_mod_src.contains("WorkbookEmitter"),
        "compiler/mod.rs must not reference or re-export WorkbookEmitter"
    );
}

#[test]
fn test_normalize_zero_reexport_parity() {
    let cases = [-0.0_f64, 0.0_f64, -1.5_f64, 42.25_f64];
    for val in cases {
        let from_value = f8_core::value::normalize_zero(val);
        let from_model = f8_core::model::normalize_zero(val);
        assert_eq!(from_value.to_bits(), from_model.to_bits());
    }
    assert_eq!(
        f8_core::value::normalize_zero(-0.0_f64).to_bits(),
        0.0_f64.to_bits()
    );
}

#[test]
fn test_format_cell_value_validated_diagnostic_maps_table_none() {
    let err = f8_core::format_cell_value_validated(
        &f8_core::value::CellValue::Number(1.0),
        Some(f8_core::model::FormatPreset::Number),
        Some(15),
        None,
        Some("M"),
        None,
    )
    .unwrap_err();
    let diag = f8_core::CompilerError::Model(err).diagnostic();
    assert!(matches!(
        diag,
        f8_core::compiler::ErrorDiagnostic::SpecificationError { table: None, .. }
    ));

    let bad_defaults = f8_core::FormatDefaults {
        currency_decimals: 15,
        ..f8_core::FormatDefaults::default()
    };
    let defaults_err = f8_core::format_cell_value_validated(
        &f8_core::value::CellValue::Number(1.0),
        Some(f8_core::model::FormatPreset::Currency),
        None,
        Some(f8_core::model::CurrencyCode::Usd),
        None,
        Some(&bad_defaults),
    )
    .unwrap_err();
    let defaults_diag = f8_core::CompilerError::Model(defaults_err).diagnostic();
    assert!(matches!(
        defaults_diag,
        f8_core::compiler::ErrorDiagnostic::SpecificationError { table: None, .. }
    ));
}

#[test]
fn test_scanner_strips_comments_strings_and_cfg_test_but_catches_real_refs() {
    let sample = r##"
        // crate::compiler::Compiler
        /* nested /* crate::value::CellValue */ crate::expr::Expr */
        const DOC: &str = "crate::compiler::compiled::CompiledModel";
        const RAW: &str = r#"crate::functions::FunctionRegistry"#;
        use crate::{
            model::id::TableId,
            compiler::{ir::CellId, compiled::CompiledModel, Compiler},
        };

        #[cfg(test)]
        #[allow(clippy::unwrap_used, reason = "test")]
        mod tests {
            use crate::compiler::Compiler;
            use crate::compiler::emission::WorkbookEmitter;
            fn helper() {
                let _ = crate::functions::FunctionRegistry::standard_ref();
            }
        }

        #[cfg(test)]
        use crate::value::ExcelError;
    "##;

    let stripped = strip_comments_and_cfg_test(sample);
    let refs = extract_crate_refs(&stripped);
    assert_eq!(
        refs,
        vec![
            CrateRef {
                top: "model".to_string(),
                compiler_sub: None,
            },
            CrateRef {
                top: "compiler".to_string(),
                compiler_sub: Some("ir".to_string()),
            },
            CrateRef {
                top: "compiler".to_string(),
                compiler_sub: Some("compiled".to_string()),
            },
            CrateRef {
                top: "compiler".to_string(),
                compiler_sub: Some("Compiler".to_string()),
            },
        ]
    );
}
