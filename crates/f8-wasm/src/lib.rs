pub mod error;
pub mod model;

use f8_core::compiler::Compiler;
use f8_core::model::manifest::ProjectManifest;
use f8_core::model::table::TableSpec;
use f8_core::model::theme::Theme;
use serde::Serialize;
use serde::de::DeserializeOwned;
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
