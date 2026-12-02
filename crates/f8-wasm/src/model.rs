use f8_core::compiler::emission::EmissionOptions;
use f8_core::compiler::{CompiledModel, ModelMarkdownOptions, apply_unit_suffix};
use f8_core::model::id::{SheetId, TableId};
use f8_core::value::CellValue;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::error::{
    WasmErrorPayload, diagnostic_to_js_value, map_compiler_error, map_inspection_error,
};
use crate::{from_json, to_json};

/// Compiled, verified, and evaluated financial model ready for auditing and `.xlsx` emission.
#[wasm_bindgen]
pub struct WasmCompiledModel {
    inner: CompiledModel,
}

impl WasmCompiledModel {
    #[must_use]
    pub fn new(inner: CompiledModel) -> Self {
        Self { inner }
    }
}

#[wasm_bindgen]
impl WasmCompiledModel {
    /// Emits the compiled OpenXML (`.xlsx`) workbook into an in-memory byte buffer.
    #[wasm_bindgen(js_name = "emitWorkbook")]
    pub fn emit_workbook(&self, options_json: Option<String>) -> Result<Vec<u8>, JsValue> {
        let opts: EmissionOptions = match options_json.as_deref() {
            None => EmissionOptions::default(),
            Some(json) => from_json(json)?,
        };

        self.inner
            .emit_workbook(&opts)
            .map_err(|e| map_compiler_error(&e))
    }

    /// Returns high-level structural and cell classification statistics as a JSON string.
    pub fn summary(&self) -> Result<String, JsValue> {
        to_json(&self.inner.summary())
    }

    /// Returns all runtime Excel domain errors discovered during workbook evaluation as a JSON string.
    pub fn errors(&self) -> Result<String, JsValue> {
        to_json(&self.inner.errors())
    }

    /// Renders a compact whole-workbook GitHub-Flavored Markdown summary.
    #[wasm_bindgen(js_name = "toMarkdown")]
    pub fn to_markdown(&self, options_json: Option<String>) -> Result<String, JsValue> {
        let opts: ModelMarkdownOptions = match options_json.as_deref() {
            None => ModelMarkdownOptions::default(),
            Some(json) => from_json(json)?,
        };

        self.inner
            .to_markdown(&opts)
            .map_err(|e| map_inspection_error(&e))
    }

    /// Returns the unboxed scalar value (`number | string | boolean | null`) for a cell coordinate.
    pub fn value(
        &self,
        target: &str,
        row: Option<String>,
        col: Option<String>,
    ) -> Result<JsValue, JsValue> {
        let cell_id = self
            .inner
            .parse_coordinate(target, row.as_deref(), col.as_deref())
            .map_err(|e| map_inspection_error(&e))?;

        let val = self
            .inner
            .cell_value(&cell_id.table, &cell_id.row, &cell_id.col)
            .map_err(|e| map_inspection_error(&e))?;

        match val {
            CellValue::Number(n) => Ok(JsValue::from_f64(n)),
            CellValue::Text(s) => Ok(JsValue::from_str(&s)),
            CellValue::Boolean(b) => Ok(JsValue::from_bool(b)),
            CellValue::Empty => Ok(JsValue::NULL),
            CellValue::Error(e) => Ok(JsValue::from_str(e.as_str())),
        }
    }

    /// Returns the evaluated numeric cell value as a number (throws TypeError otherwise).
    pub fn num(
        &self,
        target: &str,
        row: Option<String>,
        col: Option<String>,
    ) -> Result<f64, JsValue> {
        let cell_id = self
            .inner
            .parse_coordinate(target, row.as_deref(), col.as_deref())
            .map_err(|e| map_inspection_error(&e))?;

        let val = self
            .inner
            .cell_value(&cell_id.table, &cell_id.row, &cell_id.col)
            .map_err(|e| map_inspection_error(&e))?;

        match val {
            CellValue::Number(n) => Ok(n),
            other @ (CellValue::Text(_)
            | CellValue::Boolean(_)
            | CellValue::Empty
            | CellValue::Error(_)) => Err(diagnostic_to_js_value(&WasmErrorPayload::TypeError {
                message: format!("Cell {cell_id} did not evaluate to a number (got {other:?})"),
            })),
        }
    }

    /// Returns the formatted display string for a coordinate with an optional unit suffix.
    pub fn formatted(
        &self,
        target: &str,
        row: Option<String>,
        col: Option<String>,
        unit: Option<String>,
    ) -> Result<String, JsValue> {
        let cell_id = self
            .inner
            .parse_coordinate(target, row.as_deref(), col.as_deref())
            .map_err(|e| map_inspection_error(&e))?;

        let formatted = self
            .inner
            .cell_formatted(&cell_id.table, &cell_id.row, &cell_id.col)
            .map_err(|e| map_inspection_error(&e))?;

        let unit_str = match &unit {
            Some(u) => u.as_str(),
            None => "",
        };

        Ok(apply_unit_suffix(formatted, unit_str))
    }

    /// Returns the cell inspection payload including formulas, formatting, and neighbors as a JSON string.
    #[wasm_bindgen(js_name = "inspectCell")]
    pub fn inspect_cell(
        &self,
        target: &str,
        row: Option<String>,
        col: Option<String>,
    ) -> Result<String, JsValue> {
        let cell_id = self
            .inner
            .parse_coordinate(target, row.as_deref(), col.as_deref())
            .map_err(|e| map_inspection_error(&e))?;

        let inspection = self
            .inner
            .inspect_cell(&cell_id.table, &cell_id.row, &cell_id.col)
            .map_err(|e| map_inspection_error(&e))?;

        to_json(&inspection)
    }

    /// Returns the raw 2D `TableInspection` record for `table` as a JSON string.
    #[wasm_bindgen(js_name = "inspectTable")]
    pub fn inspect_table(&self, table: &str) -> Result<String, JsValue> {
        let table_id = TableId::from(table);
        let inspection = self
            .inner
            .inspect_table(&table_id)
            .map_err(|e| map_inspection_error(&e))?;

        to_json(&inspection)
    }

    /// Returns the physical grid `SheetInspection` record for `sheet` as a JSON string.
    #[wasm_bindgen(js_name = "inspectSheet")]
    pub fn inspect_sheet(&self, sheet: &str) -> Result<String, JsValue> {
        let sheet_id = SheetId::from(sheet);
        let inspection = self
            .inner
            .inspect_sheet(&sheet_id)
            .map_err(|e| map_inspection_error(&e))?;

        to_json(&inspection)
    }

    /// Traces direct or recursive upstream precedent cells for the target coordinate as a JSON string.
    #[wasm_bindgen(js_name = "precedentsOf")]
    pub fn precedents_of(
        &self,
        target: &str,
        row: Option<String>,
        col: Option<String>,
        recursive: Option<bool>,
    ) -> Result<String, JsValue> {
        let cell_id = self
            .inner
            .parse_coordinate(target, row.as_deref(), col.as_deref())
            .map_err(|e| map_inspection_error(&e))?;

        let is_recursive = recursive.unwrap_or_default();

        let tree = self
            .inner
            .precedents_of(&cell_id, is_recursive)
            .map_err(|e| map_inspection_error(&e))?;

        to_json(&tree)
    }

    /// Traces direct or recursive downstream dependent cells for the target coordinate as a JSON string.
    #[wasm_bindgen(js_name = "dependentsOf")]
    pub fn dependents_of(
        &self,
        target: &str,
        row: Option<String>,
        col: Option<String>,
        recursive: Option<bool>,
    ) -> Result<String, JsValue> {
        let cell_id = self
            .inner
            .parse_coordinate(target, row.as_deref(), col.as_deref())
            .map_err(|e| map_inspection_error(&e))?;

        let is_recursive = recursive.unwrap_or_default();

        let tree = self
            .inner
            .dependents_of(&cell_id, is_recursive)
            .map_err(|e| map_inspection_error(&e))?;

        to_json(&tree)
    }
}
