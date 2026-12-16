pub mod error;
pub mod model;

use f8_core::compiler::Compiler;
use f8_core::model::format::{CurrencyCode, FormatPreset};
use f8_core::model::manifest::ProjectManifest;
use f8_core::model::table::TableSpec;
use f8_core::model::theme::{FormatDefaults, Theme};
use f8_core::value::{CellValue, format_cell_value_with_unit};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::error::{map_compiler_error, map_deserialize_error, map_serialize_error};
use crate::model::WasmCompiledModel;

pub(crate) fn to_json<T: Serialize>(value: &T) -> Result<String, JsValue> {
    serde_json::to_string(value).map_err(|e| map_serialize_error(&e))
}

pub(crate) fn from_json<T: DeserializeOwned>(json: &str) -> Result<T, JsValue> {
    serde_json::from_str(json).map_err(|e| map_deserialize_error(&e))
}

/// Returns the package version string.
#[wasm_bindgen]
#[must_use]
pub fn version() -> String {
    env!("CARGO_PKG_VERSION").to_string()
}

/// Returns the built-in `corporate_navy` theme specification as a JSON string.
#[wasm_bindgen(js_name = "defaultTheme")]
pub fn default_theme() -> Result<String, JsValue> {
    to_json(&Theme::corporate_navy())
}

/// Compiles JSON-encoded project manifest and table specifications into an evaluated `WasmCompiledModel`.
#[wasm_bindgen]
pub fn compile(manifest_json: &str, tables_json: &str) -> Result<WasmCompiledModel, JsValue> {
    let project_manifest: ProjectManifest = from_json(manifest_json)?;
    let table_specs: Vec<TableSpec> = from_json(tables_json)?;

    let compiled =
        Compiler::compile(&project_manifest, &table_specs).map_err(|e| map_compiler_error(&e))?;

    Ok(WasmCompiledModel::new(compiled))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FormatCellValueRequest {
    #[serde(default)]
    value: Option<CellValue>,
    #[serde(default)]
    format: Option<FormatPreset>,
    #[serde(default)]
    decimals: Option<u32>,
    #[serde(default)]
    currency: Option<CurrencyCode>,
    #[serde(default)]
    unit: String,
    #[serde(default)]
    format_defaults: Option<FormatDefaults>,
}

/// Formats a JSON-encoded `CellValue` using core typed accounting formatting and an optional unit suffix.
#[wasm_bindgen(js_name = "formatCellValue")]
pub fn format_cell_value(request_json: &str) -> Result<String, JsValue> {
    let req: FormatCellValueRequest = from_json(request_json)?;
    let cell_val = req.value.unwrap_or(CellValue::Empty);
    let effective_decimals = req.decimals.or_else(|| {
        req.format
            .and_then(|f| req.format_defaults.as_ref()?.default_decimals(f))
    });
    Ok(format_cell_value_with_unit(
        &cell_val,
        req.format,
        effective_decimals,
        req.currency,
        Some(&req.unit),
    ))
}
