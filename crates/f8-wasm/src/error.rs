use f8_core::compiler::InspectionError as CoreInspectionError;
use f8_core::compiler::error::CompilerError;
pub use f8_core::compiler::error::ErrorDiagnostic as WasmErrorPayload;
use wasm_bindgen::JsValue;

#[must_use]
pub fn diagnostic_to_js_value(diag: &WasmErrorPayload) -> JsValue {
    match serde_json::to_string(diag) {
        Ok(json) => JsValue::from_str(&json),
        Err(e) => JsValue::from_str(&e.to_string()),
    }
}

#[must_use]
pub fn map_inspection_error(err: &CoreInspectionError) -> JsValue {
    diagnostic_to_js_value(&err.diagnostic())
}

#[must_use]
pub fn map_compiler_error(err: &CompilerError) -> JsValue {
    diagnostic_to_js_value(&err.diagnostic())
}

#[must_use]
pub(crate) fn deserialize_error_diagnostic(err: &serde_json::Error) -> WasmErrorPayload {
    let msg = err.to_string();
    WasmErrorPayload::SpecificationError {
        message: msg.clone(),
        table: None,
        reason: msg,
    }
}

#[must_use]
pub(crate) fn serialize_error_diagnostic(err: &serde_json::Error) -> WasmErrorPayload {
    WasmErrorPayload::F8Error {
        message: err.to_string(),
    }
}

#[must_use]
pub fn map_deserialize_error(err: &serde_json::Error) -> JsValue {
    diagnostic_to_js_value(&deserialize_error_diagnostic(err))
}

#[must_use]
pub fn map_serialize_error(err: &serde_json::Error) -> JsValue {
    diagnostic_to_js_value(&serialize_error_diagnostic(err))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_json_error_diagnostic_mapping() {
        let Err(de_err) = serde_json::from_str::<serde_json::Value>("{bad") else {
            panic!("expected invalid JSON to fail deserialization");
        };
        assert!(matches!(
            deserialize_error_diagnostic(&de_err),
            WasmErrorPayload::SpecificationError { table: None, .. }
        ));

        let mut bad_map = std::collections::BTreeMap::new();
        bad_map.insert((1_u8, 2_u8), "x");
        let Err(ser_err) = serde_json::to_string(&bad_map) else {
            panic!("expected non-string map key to fail JSON serialization");
        };
        assert!(matches!(
            serialize_error_diagnostic(&ser_err),
            WasmErrorPayload::F8Error { .. }
        ));
    }
}
