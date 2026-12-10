use std::fmt;
use std::sync::Arc;

use f8_core::compiler::InspectionError as CoreInspectionError;
use f8_core::compiler::emission::EmissionOptions;
use f8_core::compiler::ir::CellId;
use f8_core::compiler::{
    CompiledModel, ModelMarkdownOptions, RecomputedModel, apply_unit_suffix,
    parse_coordinate_tokens,
};
use f8_core::model::id::{SheetId, TableId};
use f8_core::model::table::ValueLiteral;
use f8_core::value::CellValue;
use indexmap::IndexMap;
use serde::de::{DeserializeSeed, MapAccess, Visitor};
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::wasm_bindgen;

use crate::error::{
    WasmErrorPayload, deserialize_error_diagnostic, diagnostic_to_js_value, map_compiler_error,
    map_inspection_error,
};
use crate::{from_json, to_json};

/// Compiled, verified, and evaluated financial model ready for auditing and `.xlsx` emission.
#[wasm_bindgen]
pub struct WasmCompiledModel {
    inner: Arc<CompiledModel>,
}

impl WasmCompiledModel {
    #[must_use]
    pub fn new(inner: CompiledModel) -> Self {
        Self {
            inner: Arc::new(inner),
        }
    }
}

/// Immutable, value-only recomputed view over a compiled financial model.
#[wasm_bindgen]
pub struct WasmRecomputedModel {
    inner: RecomputedModel,
}

impl WasmRecomputedModel {
    #[must_use]
    pub fn new(inner: RecomputedModel) -> Self {
        Self { inner }
    }
}

enum OverrideParseError {
    Inspection(CoreInspectionError),
    DuplicateCoordinate { cell_id: CellId },
}

struct OverridesSeed<'a> {
    error: &'a mut Option<OverrideParseError>,
}

impl<'de> DeserializeSeed<'de> for OverridesSeed<'_> {
    type Value = IndexMap<CellId, ValueLiteral>;

    fn deserialize<D>(self, deserializer: D) -> Result<Self::Value, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        deserializer.deserialize_map(self)
    }
}

impl<'de> Visitor<'de> for OverridesSeed<'_> {
    type Value = IndexMap<CellId, ValueLiteral>;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("a JSON object mapping cell coordinates to literal values")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut parsed: IndexMap<CellId, ValueLiteral> =
            IndexMap::with_capacity(map.size_hint().unwrap_or(0));

        while let Some((raw_key, literal)) = map.next_entry::<String, ValueLiteral>()? {
            let (table_id, row_id, col_id) = match parse_coordinate_tokens(&raw_key, None, None) {
                Ok(parts) => parts,
                Err(insp_err) => {
                    *self.error = Some(OverrideParseError::Inspection(insp_err));
                    return Err(serde::de::Error::custom("invalid override coordinate"));
                }
            };
            let cell_id = CellId::new(table_id, row_id, col_id);
            if parsed.contains_key(&cell_id) {
                *self.error = Some(OverrideParseError::DuplicateCoordinate { cell_id });
                return Err(serde::de::Error::custom("duplicate override coordinate"));
            }
            parsed.insert(cell_id, literal);
        }

        Ok(parsed)
    }
}

pub(crate) fn parse_overrides_json(
    json: &str,
) -> Result<IndexMap<CellId, ValueLiteral>, WasmErrorPayload> {
    let mut custom_err: Option<OverrideParseError> = None;
    let mut de = serde_json::Deserializer::from_str(json);
    let parsed = match (OverridesSeed {
        error: &mut custom_err,
    })
    .deserialize(&mut de)
    {
        Ok(map) => map,
        Err(de_err) => {
            return Err(match custom_err {
                Some(OverrideParseError::Inspection(insp_err)) => insp_err.diagnostic(),
                Some(OverrideParseError::DuplicateCoordinate { cell_id }) => {
                    let msg = format!(
                        "Duplicate override coordinate '{cell_id}': each cell may appear at most once"
                    );
                    WasmErrorPayload::SpecificationError {
                        message: msg.clone(),
                        table: Some(cell_id.table.to_string()),
                        reason: msg,
                    }
                }
                None => deserialize_error_diagnostic(&de_err),
            });
        }
    };
    if let Err(de_err) = de.end() {
        return Err(deserialize_error_diagnostic(&de_err));
    }
    Ok(parsed)
}

fn cell_value_to_js(val: CellValue) -> JsValue {
    match val {
        CellValue::Number(n) => JsValue::from_f64(n),
        CellValue::Text(s) => JsValue::from_str(&s),
        CellValue::Boolean(b) => JsValue::from_bool(b),
        CellValue::Empty => JsValue::NULL,
        CellValue::Error(e) => JsValue::from_str(e.as_str()),
    }
}

fn cell_value_to_num(cell_id: &CellId, val: CellValue) -> Result<f64, JsValue> {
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

    /// Incrementally recomputes affected downstream cells after pinning JSON-encoded `overrides_json`.
    pub fn recompute(&self, overrides_json: &str) -> Result<WasmRecomputedModel, JsValue> {
        let parsed =
            parse_overrides_json(overrides_json).map_err(|diag| diagnostic_to_js_value(&diag))?;
        let recomputed = self
            .inner
            .recompute(&parsed)
            .map_err(|e| map_compiler_error(&e))?;
        Ok(WasmRecomputedModel::new(recomputed))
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

        Ok(cell_value_to_js(val))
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

        cell_value_to_num(&cell_id, val)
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

#[wasm_bindgen]
impl WasmRecomputedModel {
    /// Chains another incremental recompute on top of this recomputed view.
    pub fn recompute(&self, overrides_json: &str) -> Result<WasmRecomputedModel, JsValue> {
        let parsed =
            parse_overrides_json(overrides_json).map_err(|diag| diagnostic_to_js_value(&diag))?;
        let recomputed = self
            .inner
            .recompute(&parsed)
            .map_err(|e| map_compiler_error(&e))?;
        Ok(WasmRecomputedModel::new(recomputed))
    }

    /// Returns all active runtime Excel domain errors as a JSON string.
    pub fn errors(&self) -> Result<String, JsValue> {
        to_json(&self.inner.errors())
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

        Ok(cell_value_to_js(val))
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

        cell_value_to_num(&cell_id, val)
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
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, reason = "test code")]
mod tests {
    use super::*;

    #[test]
    fn test_parse_overrides_json_valid_and_duplicates() {
        let parsed = parse_overrides_json(
            r#"{"T[\"r1\", \"c1\"]": 42.5, "T[r2, c1]": "abc", "T[r3, c1]": true, "T[r4, c1]": null}"#,
        )
        .expect("valid overrides json");
        assert_eq!(parsed.len(), 4);
        assert_eq!(
            parsed.get(&CellId::new("T", "r1", "c1")),
            Some(&ValueLiteral::Number(42.5))
        );
        assert_eq!(
            parsed.get(&CellId::new("T", "r2", "c1")),
            Some(&ValueLiteral::String("abc".into()))
        );
        assert_eq!(
            parsed.get(&CellId::new("T", "r3", "c1")),
            Some(&ValueLiteral::Boolean(true))
        );
        assert_eq!(
            parsed.get(&CellId::new("T", "r4", "c1")),
            Some(&ValueLiteral::Null)
        );

        // Literal duplicate JSON keys fail with SpecificationError
        let lit_dup = parse_overrides_json(r#"{"T[r1, c1]": 1, "T[r1, c1]": 2}"#).unwrap_err();
        assert!(matches!(
            lit_dup,
            WasmErrorPayload::SpecificationError {
                table: Some(ref t),
                ..
            } if t == "T"
        ));

        // Distinct-syntax duplicate resolved CellId fails with SpecificationError
        let syntax_dup =
            parse_overrides_json(r#"{"T[\"r1\", \"c1\"]": 1, "T[r1, c1]": 2}"#).unwrap_err();
        assert!(matches!(
            syntax_dup,
            WasmErrorPayload::SpecificationError {
                table: Some(ref t),
                ..
            } if t == "T"
        ));

        // Malformed coordinate fails with InspectionError
        let bad_coord = parse_overrides_json(r#"{"not_a_coord": 1}"#).unwrap_err();
        assert!(matches!(
            bad_coord,
            WasmErrorPayload::InspectionError { ref entity, .. } if entity == "not_a_coord"
        ));

        // Non-object JSON, non-literal values, and trailing tokens fail with SpecificationError
        for bad_json in [
            "[]",
            "null",
            "123",
            r#"{"T[r1, c1]": [1, 2]}"#,
            r#"{"T[r1, c1]": {"nested": 1}}"#,
            r#"{} trailing"#,
        ] {
            assert!(
                matches!(
                    parse_overrides_json(bad_json),
                    Err(WasmErrorPayload::SpecificationError { .. })
                ),
                "expected SpecificationError for {bad_json}"
            );
        }
    }
}
