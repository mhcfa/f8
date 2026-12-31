use std::path::PathBuf;
use std::sync::Arc;

use f8_core::compiler::emission::EmissionOptions;
use f8_core::compiler::error::CompilerError;
use f8_core::compiler::ir::CellId;
use f8_core::compiler::{
    CheckOptions, CheckReport, CompiledModel, DependencyTraceFormat, DependencyTraceOptions,
    DiagnosticCode, DiagnosticFilter, DiagnosticSeverity, ModelMarkdownDetail,
    ModelMarkdownOptions, RecomputedModel, parse_coordinate_tokens,
};
use f8_core::model::id::{SheetId, TableId};
use f8_core::model::table::ValueLiteral;
use f8_core::value::CellValue;
use indexmap::IndexMap;
use pyo3::exceptions::PyTypeError;
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyByteArray, PyBytes, PyDict, PyFloat, PyInt, PyString, PyTuple};

use crate::de::depythonize_strict;
use crate::error::{
    make_emission_error, make_specification_error, map_compiler_error, map_inspection_error,
    map_pythonize_error,
};

/// Compiled, verified, and evaluated financial model ready for auditing and `.xlsx` emission.
#[pyclass(name = "CompiledModel", module = "f8._core", frozen)]
pub struct PyCompiledModel {
    pub(crate) inner: Arc<CompiledModel>,
}

impl PyCompiledModel {
    pub fn new(inner: CompiledModel) -> Self {
        Self {
            inner: Arc::new(inner),
        }
    }
}

/// Immutable, value-only recomputed view over a compiled financial model.
#[pyclass(name = "RecomputedModel", module = "f8._core", frozen)]
pub struct PyRecomputedModel {
    pub(crate) inner: RecomputedModel,
}

impl PyRecomputedModel {
    pub fn new(inner: RecomputedModel) -> Self {
        Self { inner }
    }
}

fn cell_value_to_py<'py>(py: Python<'py>, val: CellValue) -> PyResult<Bound<'py, PyAny>> {
    match val {
        CellValue::Number(n) => Ok(n.into_pyobject(py)?.into_any()),
        CellValue::Text(s) => Ok(s.into_pyobject(py)?.into_any()),
        CellValue::Boolean(b) => Ok(b.into_pyobject(py)?.to_owned().into_any()),
        CellValue::Empty => Ok(py.None().into_bound(py)),
        CellValue::Error(e) => Ok(e.as_str().into_pyobject(py)?.into_any()),
    }
}

fn cell_value_to_num(cell_id: &CellId, val: CellValue) -> PyResult<f64> {
    match val {
        CellValue::Number(n) => Ok(n),
        other @ (CellValue::Text(_)
        | CellValue::Boolean(_)
        | CellValue::Empty
        | CellValue::Error(_)) => Err(PyTypeError::new_err(format!(
            "Cell {cell_id} did not evaluate to a float (got {other:?})"
        ))),
    }
}

fn parse_override_key(py: Python<'_>, key_obj: &Bound<'_, PyAny>) -> PyResult<CellId> {
    if let Ok(s) = key_obj.downcast::<PyString>() {
        let coord_str = s.to_str()?;
        let (table_id, row_id, col_id) = parse_coordinate_tokens(coord_str, None, None)
            .map_err(|e| map_inspection_error(py, &e))?;
        return Ok(CellId::new(table_id, row_id, col_id));
    }

    if let Ok(tup) = key_obj.downcast::<PyTuple>() {
        if tup.len() != 3 {
            let msg = format!(
                "Invalid coordinate tuple key of length {}: expected a 3-tuple (table, row, col) of str",
                tup.len()
            );
            return Err(make_specification_error(py, msg.clone(), None, msg)?);
        }
        let t_obj = tup.get_item(0)?;
        let r_obj = tup.get_item(1)?;
        let c_obj = tup.get_item(2)?;
        let (Ok(t_str), Ok(r_str), Ok(c_str)) = (
            t_obj.downcast::<PyString>(),
            r_obj.downcast::<PyString>(),
            c_obj.downcast::<PyString>(),
        ) else {
            let msg = "Invalid coordinate tuple key: expected a 3-tuple (table, row, col) of str"
                .to_string();
            return Err(make_specification_error(py, msg.clone(), None, msg)?);
        };
        let (table_id, row_id, col_id) = parse_coordinate_tokens(
            t_str.to_str()?,
            Some(r_str.to_str()?),
            Some(c_str.to_str()?),
        )
        .map_err(|e| map_inspection_error(py, &e))?;
        return Ok(CellId::new(table_id, row_id, col_id));
    }

    let type_name = key_obj
        .get_type()
        .name()
        .map(|n| n.to_string())
        .unwrap_or_else(|_| "unknown".to_string());
    let msg =
        format!("Invalid override key of type '{type_name}': expected str or tuple[str, str, str]");
    Err(make_specification_error(py, msg.clone(), None, msg)?)
}

fn parse_override_value(
    py: Python<'_>,
    val_obj: &Bound<'_, PyAny>,
    cell_id: &CellId,
) -> PyResult<ValueLiteral> {
    if val_obj.is_none() {
        return Ok(ValueLiteral::Null);
    }

    // Must check PyBool strictly before PyInt because bool subclasses int in Python.
    if val_obj.is_instance_of::<PyBool>() {
        return Ok(ValueLiteral::Boolean(val_obj.extract::<bool>()?));
    }

    if let Ok(s) = val_obj.downcast::<PyString>() {
        return Ok(ValueLiteral::String(s.to_str()?.to_string()));
    }

    if val_obj.is_instance_of::<PyInt>() || val_obj.is_instance_of::<PyFloat>() {
        let n = match val_obj.extract::<f64>() {
            Ok(n) => n,
            Err(err) => {
                let msg = format!(
                    "Table '{}': row '{}', column '{}' numeric override cannot be represented as finite f64: {err}",
                    cell_id.table, cell_id.row, cell_id.col
                );
                let py_err = make_specification_error(
                    py,
                    msg.clone(),
                    Some(cell_id.table.to_string()),
                    msg,
                )?;
                py_err.set_cause(py, Some(err));
                return Err(py_err);
            }
        };
        if !n.is_finite() {
            let msg = format!(
                "Table '{}': row '{}', column '{}' cell specifies non-finite numeric value ({n})",
                cell_id.table, cell_id.row, cell_id.col
            );
            return Err(make_specification_error(
                py,
                msg.clone(),
                Some(cell_id.table.to_string()),
                msg,
            )?);
        }
        return Ok(ValueLiteral::Number(n));
    }

    let type_name = val_obj
        .get_type()
        .name()
        .map(|n| n.to_string())
        .unwrap_or_else(|_| "unknown".to_string());
    let msg = format!(
        "Invalid override value for cell {cell_id} of type '{type_name}': expected float, int, str, bool, or None"
    );
    Err(make_specification_error(
        py,
        msg.clone(),
        Some(cell_id.table.to_string()),
        msg,
    )?)
}

fn insert_override_entry(
    py: Python<'_>,
    parsed: &mut IndexMap<CellId, ValueLiteral>,
    key_obj: &Bound<'_, PyAny>,
    val_obj: &Bound<'_, PyAny>,
) -> PyResult<()> {
    let cell_id = parse_override_key(py, key_obj)?;
    if parsed.contains_key(&cell_id) {
        let msg =
            format!("Duplicate override coordinate '{cell_id}': each cell may appear at most once");
        return Err(make_specification_error(
            py,
            msg.clone(),
            Some(cell_id.table.to_string()),
            msg,
        )?);
    }
    let literal = parse_override_value(py, val_obj, &cell_id)?;
    parsed.insert(cell_id, literal);
    Ok(())
}

fn parse_overrides(
    py: Python<'_>,
    overrides: &Bound<'_, PyAny>,
) -> PyResult<IndexMap<CellId, ValueLiteral>> {
    if let Ok(dict) = overrides.downcast::<PyDict>() {
        let mut parsed = IndexMap::with_capacity(dict.len());
        for (key_obj, val_obj) in dict.iter() {
            insert_override_entry(py, &mut parsed, &key_obj, &val_obj)?;
        }
        return Ok(parsed);
    }

    let mapping_abc = py.import("collections.abc")?.getattr("Mapping")?;
    if !overrides.is_instance(&mapping_abc)? {
        let type_name = overrides
            .get_type()
            .name()
            .map(|n| n.to_string())
            .unwrap_or_else(|_| "unknown".to_string());
        let msg = format!(
            "Invalid overrides container of type '{type_name}': expected a dict or collections.abc.Mapping"
        );
        return Err(make_specification_error(py, msg.clone(), None, msg)?);
    }

    let mut parsed = IndexMap::new();
    let items_iter = overrides.call_method0("items")?.try_iter()?;
    for item in items_iter {
        let pair = item?;
        let (key_obj, val_obj): (Bound<'_, PyAny>, Bound<'_, PyAny>) = pair.extract()?;
        insert_override_entry(py, &mut parsed, &key_obj, &val_obj)?;
    }

    Ok(parsed)
}

enum SaveError {
    Compiler(CompilerError),
    Io {
        message: String,
        source: std::io::Error,
    },
}

fn parse_opt_string_seq(
    py: Python<'_>,
    arg: Option<&Bound<'_, PyAny>>,
    name: &str,
) -> PyResult<Option<Vec<String>>> {
    let Some(obj) = arg else {
        return Ok(None);
    };
    if obj.is_none() {
        return Ok(None);
    }
    if obj.is_instance_of::<PyString>()
        || obj.is_instance_of::<PyBytes>()
        || obj.is_instance_of::<PyByteArray>()
    {
        let msg = format!("Invalid '{name}': expected a sequence of str, not str/bytes");
        return Err(make_specification_error(py, msg.clone(), None, msg)?);
    }
    let iter = obj.try_iter().map_err(|_| {
        let msg = format!("Invalid '{name}': expected a sequence of str");
        make_specification_error(py, msg.clone(), None, msg).unwrap_or_else(|e| e)
    })?;
    let mut out = Vec::new();
    for item in iter {
        let elem = item?;
        let Ok(s) = elem.downcast::<PyString>() else {
            let msg = format!("Invalid '{name}': all elements must be str");
            return Err(make_specification_error(py, msg.clone(), None, msg)?);
        };
        out.push(s.to_str()?.to_string());
    }
    Ok(Some(out))
}

fn parse_opt_codes(
    py: Python<'_>,
    arg: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<Vec<DiagnosticCode>>> {
    let Some(obj) = arg else {
        return Ok(None);
    };
    if obj.is_none() {
        return Ok(None);
    }
    if obj.is_instance_of::<PyString>()
        || obj.is_instance_of::<PyBytes>()
        || obj.is_instance_of::<PyByteArray>()
    {
        let msg = "Invalid 'codes': expected a sequence of DiagnosticCode strings, not str/bytes"
            .to_string();
        return Err(make_specification_error(py, msg.clone(), None, msg)?);
    }
    let iter = obj.try_iter().map_err(|_| {
        let msg = "Invalid 'codes': expected a sequence of DiagnosticCode strings".to_string();
        make_specification_error(py, msg.clone(), None, msg).unwrap_or_else(|e| e)
    })?;
    let mut out = Vec::new();
    for item in iter {
        let elem = item?;
        let code: DiagnosticCode =
            depythonize_strict(&elem).map_err(|e| map_pythonize_error(py, e))?;
        out.push(code);
    }
    Ok(Some(out))
}

fn parse_opt_severity(
    py: Python<'_>,
    arg: Option<&Bound<'_, PyAny>>,
) -> PyResult<Option<DiagnosticSeverity>> {
    let Some(obj) = arg else {
        return Ok(None);
    };
    if obj.is_none() {
        return Ok(None);
    }
    let sev: DiagnosticSeverity =
        depythonize_strict(obj).map_err(|e| map_pythonize_error(py, e))?;
    Ok(Some(sev))
}

fn parse_detail_str<'a>(obj: &'a Bound<'_, PyAny>) -> PyResult<&'a str> {
    let py = obj.py();
    let Ok(s) = obj.downcast::<PyString>() else {
        let msg = "Invalid 'detail': expected str ('values', 'index', or 'layout')".to_string();
        return Err(make_specification_error(py, msg.clone(), None, msg)?);
    };
    s.to_str()
}

fn parse_strict_bool_with_expected(
    obj: &Bound<'_, PyAny>,
    name: &str,
    expected: &str,
) -> PyResult<bool> {
    let py = obj.py();
    let Ok(b) = obj.downcast::<PyBool>() else {
        let msg = format!("Invalid '{name}': expected {expected}");
        return Err(make_specification_error(py, msg.clone(), None, msg)?);
    };
    Ok(b.is_true())
}

fn parse_strict_bool(obj: &Bound<'_, PyAny>, name: &str) -> PyResult<bool> {
    parse_strict_bool_with_expected(obj, name, "bool")
}

fn parse_show_ids(obj: &Bound<'_, PyAny>) -> PyResult<bool> {
    parse_strict_bool(obj, "show_ids")
}

fn parse_roots_only(obj: &Bound<'_, PyAny>) -> PyResult<bool> {
    parse_strict_bool(obj, "roots_only")
}

fn parse_opt_bool(arg: Option<&Bound<'_, PyAny>>, name: &str) -> PyResult<Option<bool>> {
    let Some(obj) = arg else {
        return Ok(None);
    };
    if obj.is_none() {
        return Ok(None);
    }
    parse_strict_bool_with_expected(obj, name, "bool or None").map(Some)
}

fn parse_opt_max_depth(py: Python<'_>, arg: Option<&Bound<'_, PyAny>>) -> PyResult<Option<usize>> {
    let Some(obj) = arg else {
        return Ok(None);
    };
    if obj.is_none() {
        return Ok(None);
    }
    // Check PyBool strictly before PyInt because bool subclasses int in Python.
    if obj.is_instance_of::<PyBool>() {
        let msg = "Invalid 'max_depth': expected positive int, got bool".to_string();
        return Err(make_specification_error(py, msg.clone(), None, msg)?);
    }
    if !obj.is_instance_of::<PyInt>() {
        let msg = "Invalid 'max_depth': expected positive int".to_string();
        return Err(make_specification_error(py, msg.clone(), None, msg)?);
    }
    match obj.extract::<usize>() {
        Ok(depth) => Ok(Some(depth)),
        Err(_) => {
            let msg = "Invalid 'max_depth': must be a positive integer >= 1".to_string();
            Err(make_specification_error(py, msg.clone(), None, msg)?)
        }
    }
}

fn parse_trace_options(
    py: Python<'_>,
    recursive: Option<&Bound<'_, PyAny>>,
    max_depth: Option<&Bound<'_, PyAny>>,
    format: &str,
) -> PyResult<DependencyTraceOptions> {
    let parsed_recursive = parse_opt_bool(recursive, "recursive")?;
    let parsed_max_depth = parse_opt_max_depth(py, max_depth)?;
    let parsed_format = match format {
        "tree" => DependencyTraceFormat::Tree,
        "flat" => DependencyTraceFormat::Flat,
        other => {
            let msg =
                format!("Invalid dependency trace format '{other}'. Expected 'tree' or 'flat'.");
            return Err(make_specification_error(py, msg.clone(), None, msg)?);
        }
    };
    Ok(DependencyTraceOptions {
        recursive: parsed_recursive,
        max_depth: parsed_max_depth,
        format: parsed_format,
    })
}

fn parse_check_options(
    py: Python<'_>,
    input_tables: Option<&Bound<'_, PyAny>>,
) -> PyResult<CheckOptions> {
    let tables = parse_opt_string_seq(py, input_tables, "input_tables")?;
    Ok(CheckOptions {
        input_tables: tables.map(|v| v.into_iter().map(TableId::from).collect()),
    })
}

struct RawDiagnosticFilterArgs<'a, 'py> {
    codes: Option<&'a Bound<'py, PyAny>>,
    severity: Option<&'a Bound<'py, PyAny>>,
    sheets: Option<&'a Bound<'py, PyAny>>,
    tables: Option<&'a Bound<'py, PyAny>>,
    roots_only: bool,
    input_tables: Option<&'a Bound<'py, PyAny>>,
}

fn parse_diagnostic_filter(
    py: Python<'_>,
    args: RawDiagnosticFilterArgs<'_, '_>,
) -> PyResult<DiagnosticFilter> {
    Ok(DiagnosticFilter {
        codes: parse_opt_codes(py, args.codes)?,
        severity: parse_opt_severity(py, args.severity)?,
        sheets: parse_opt_string_seq(py, args.sheets, "sheets")?
            .map(|v| v.into_iter().map(SheetId::from).collect()),
        tables: parse_opt_string_seq(py, args.tables, "tables")?
            .map(|v| v.into_iter().map(TableId::from).collect()),
        roots_only: args.roots_only,
        input_tables: parse_opt_string_seq(py, args.input_tables, "input_tables")?
            .map(|v| v.into_iter().map(TableId::from).collect()),
    })
}

fn wrap_check_report<'py>(py: Python<'py>, report: &CheckReport) -> PyResult<Bound<'py, PyAny>> {
    let raw = pythonize::pythonize(py, report).map_err(|e| map_pythonize_error(py, e))?;
    let audit_mod = py.import("f8.audit")?;
    let report_cls = audit_mod.getattr("CheckReport")?;
    report_cls.call1((raw,))
}

#[pymethods]
impl PyCompiledModel {
    /// Emits and writes the compiled OpenXML (`.xlsx`) workbook to `path`.
    #[pyo3(signature = (path, options = None))]
    pub fn save<'py>(
        &self,
        py: Python<'py>,
        path: PathBuf,
        options: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<()> {
        let opts = match options {
            Some(opt) if !opt.is_none() => depythonize_strict::<EmissionOptions>(opt)
                .map_err(|e| map_pythonize_error(py, e))?,
            _ => EmissionOptions::default(),
        };

        match py.allow_threads(|| -> Result<(), SaveError> {
            let bytes = self
                .inner
                .emit_workbook(&opts)
                .map_err(SaveError::Compiler)?;

            if let Some(parent) = path.parent()
                && !parent.as_os_str().is_empty()
                && !parent.exists()
            {
                std::fs::create_dir_all(parent).map_err(|e| SaveError::Io {
                    message: format!(
                        "Failed to create parent directory '{}': {}",
                        parent.display(),
                        e
                    ),
                    source: e,
                })?;
            }

            std::fs::write(&path, &bytes).map_err(|e| SaveError::Io {
                message: format!("Failed to write workbook to '{}': {}", path.display(), e),
                source: e,
            })?;

            Ok(())
        }) {
            Ok(()) => Ok(()),
            Err(SaveError::Compiler(compiler_err)) => Err(map_compiler_error(py, &compiler_err)),
            Err(SaveError::Io { message, source }) => {
                let py_err = make_emission_error(py, message)?;
                py_err.set_cause(py, Some(PyErr::from(source)));
                Err(py_err)
            }
        }
    }

    /// Emits the compiled OpenXML (`.xlsx`) workbook into an in-memory `bytes` buffer.
    #[pyo3(signature = (options = None))]
    pub fn emit_workbook<'py>(
        &self,
        py: Python<'py>,
        options: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyBytes>> {
        let opts = match options {
            Some(opt) if !opt.is_none() => depythonize_strict::<EmissionOptions>(opt)
                .map_err(|e| map_pythonize_error(py, e))?,
            _ => EmissionOptions::default(),
        };

        let bytes = py
            .allow_threads(|| self.inner.emit_workbook(&opts))
            .map_err(|e| map_compiler_error(py, &e))?;

        Ok(PyBytes::new(py, &bytes))
    }

    /// Incrementally recomputes affected downstream cells after pinning `overrides`.
    #[pyo3(signature = (overrides,))]
    pub fn recompute<'py>(
        &self,
        py: Python<'py>,
        overrides: &Bound<'py, PyAny>,
    ) -> PyResult<PyRecomputedModel> {
        let parsed = parse_overrides(py, overrides)?;
        let recomputed = py
            .allow_threads(|| self.inner.recompute(&parsed))
            .map_err(|e| map_compiler_error(py, &e))?;
        Ok(PyRecomputedModel::new(recomputed))
    }

    /// Returns high-level structural and cell classification statistics for the model.
    pub fn summary<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let res = py.allow_threads(|| self.inner.summary());
        pythonize::pythonize(py, &res).map_err(|e| map_pythonize_error(py, e))
    }

    /// Runs the unified model health check and returns a bounded `CheckReport`.
    #[pyo3(signature = (*, input_tables = None))]
    pub fn check<'py>(
        &self,
        py: Python<'py>,
        input_tables: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let opts = parse_check_options(py, input_tables)?;
        let report = py
            .allow_threads(|| self.inner.check(&opts))
            .map_err(|e| map_inspection_error(py, &e))?;
        wrap_check_report(py, &report)
    }

    /// Queries structured model diagnostics with optional filtering.
    #[pyo3(signature = (*, codes = None, severity = None, sheets = None, tables = None, roots_only = false, input_tables = None))]
    pub fn diagnostics<'py>(
        slf: PyRef<'py, Self>,
        codes: Option<&Bound<'py, PyAny>>,
        severity: Option<&Bound<'py, PyAny>>,
        sheets: Option<&Bound<'py, PyAny>>,
        tables: Option<&Bound<'py, PyAny>>,
        #[pyo3(from_py_with = parse_roots_only)] roots_only: bool,
        input_tables: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        let filter = parse_diagnostic_filter(
            py,
            RawDiagnosticFilterArgs {
                codes,
                severity,
                sheets,
                tables,
                roots_only,
                input_tables,
            },
        )?;
        let inner = Arc::clone(&slf.inner);
        let res = py
            .allow_threads(|| inner.diagnostics(&filter))
            .map_err(|e| map_inspection_error(py, &e))?;
        pythonize::pythonize(py, &res).map_err(|e| map_pythonize_error(py, e))
    }

    /// Returns `True` iff the model contains at least one error-severity runtime error.
    pub fn has_errors(&self, py: Python<'_>) -> bool {
        py.allow_threads(|| self.inner.has_errors())
    }

    /// Returns non-null measure literal cells that have zero downstream dependents.
    #[pyo3(signature = (*, sheets = None, tables = None))]
    pub fn unreferenced_inputs<'py>(
        &self,
        py: Python<'py>,
        sheets: Option<&Bound<'py, PyAny>>,
        tables: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let sheet_ids: Option<Vec<SheetId>> = parse_opt_string_seq(py, sheets, "sheets")?
            .map(|v| v.into_iter().map(SheetId::from).collect());
        let table_ids: Option<Vec<TableId>> = parse_opt_string_seq(py, tables, "tables")?
            .map(|v| v.into_iter().map(TableId::from).collect());
        let res = py
            .allow_threads(|| {
                self.inner
                    .unreferenced_inputs(sheet_ids.as_deref(), table_ids.as_deref())
            })
            .map_err(|e| map_inspection_error(py, &e))?;
        pythonize::pythonize(py, &res).map_err(|e| map_pythonize_error(py, e))
    }

    /// Returns all runtime Excel domain errors sorted roots-first in canonical order.
    pub fn errors<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let res = py.allow_threads(|| self.inner.errors());
        pythonize::pythonize(py, &res).map_err(|e| map_pythonize_error(py, e))
    }

    /// Renders a compact whole-workbook GitHub-Flavored Markdown summary.
    #[pyo3(signature = (detail = "values", *, sheets = None, tables = None, show_ids = true))]
    pub fn to_markdown(
        &self,
        py: Python<'_>,
        #[pyo3(from_py_with = parse_detail_str)] detail: &str,
        sheets: Option<&Bound<'_, PyAny>>,
        tables: Option<&Bound<'_, PyAny>>,
        #[pyo3(from_py_with = parse_show_ids)] show_ids: bool,
    ) -> PyResult<String> {
        let detail_mode = match detail {
            "values" => ModelMarkdownDetail::Values,
            "index" => ModelMarkdownDetail::Index,
            "layout" => ModelMarkdownDetail::Layout,
            other => {
                let msg = format!(
                    "Invalid detail mode '{other}'. Expected one of 'values', 'index', 'layout'."
                );
                return Err(make_specification_error(py, msg.clone(), None, msg)?);
            }
        };

        let sheet_ids = parse_opt_string_seq(py, sheets, "sheets")?
            .map(|items| items.into_iter().map(SheetId::from).collect());
        let table_ids = parse_opt_string_seq(py, tables, "tables")?
            .map(|items| items.into_iter().map(TableId::from).collect());

        let options = ModelMarkdownOptions {
            detail: detail_mode,
            sheets: sheet_ids,
            tables: table_ids,
            show_ids,
        };

        py.allow_threads(|| self.inner.to_markdown(&options))
            .map_err(|e| map_inspection_error(py, &e))
    }

    /// Returns the unboxed scalar value (`float | str | bool | None`) for a cell coordinate.
    #[pyo3(signature = (target, row = None, col = None))]
    pub fn value<'py>(
        &self,
        py: Python<'py>,
        target: &str,
        row: Option<&str>,
        col: Option<&str>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let cell_id = self
            .inner
            .parse_coordinate(target, row, col)
            .map_err(|e| map_inspection_error(py, &e))?;

        let val = self
            .inner
            .cell_value(&cell_id.table, &cell_id.row, &cell_id.col)
            .map_err(|e| map_inspection_error(py, &e))?;

        cell_value_to_py(py, val)
    }

    /// Returns the evaluated numeric cell value as a `float` (raises `TypeError` otherwise).
    #[pyo3(signature = (target, row = None, col = None))]
    pub fn num(
        &self,
        py: Python<'_>,
        target: &str,
        row: Option<&str>,
        col: Option<&str>,
    ) -> PyResult<f64> {
        let cell_id = self
            .inner
            .parse_coordinate(target, row, col)
            .map_err(|e| map_inspection_error(py, &e))?;

        let val = self
            .inner
            .cell_value(&cell_id.table, &cell_id.row, &cell_id.col)
            .map_err(|e| map_inspection_error(py, &e))?;

        cell_value_to_num(&cell_id, val)
    }

    /// Returns the formatted display string for a coordinate with an optional unit suffix.
    #[pyo3(signature = (target, row = None, col = None, *, unit = ""))]
    pub fn formatted(
        &self,
        py: Python<'_>,
        target: &str,
        row: Option<&str>,
        col: Option<&str>,
        unit: &str,
    ) -> PyResult<String> {
        let cell_id = self
            .inner
            .parse_coordinate(target, row, col)
            .map_err(|e| map_inspection_error(py, &e))?;

        self.inner
            .cell_formatted_with_unit(&cell_id.table, &cell_id.row, &cell_id.col, Some(unit))
            .map_err(|e| map_inspection_error(py, &e))
    }

    /// Returns the cell inspection payload including formulas, formatting, and neighbors.
    #[pyo3(signature = (target, row = None, col = None))]
    pub fn inspect_cell<'py>(
        &self,
        py: Python<'py>,
        target: &str,
        row: Option<&str>,
        col: Option<&str>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let inspection = py
            .allow_threads(|| {
                let cell_id = self.inner.parse_coordinate(target, row, col)?;
                self.inner
                    .inspect_cell(&cell_id.table, &cell_id.row, &cell_id.col)
            })
            .map_err(|e| map_inspection_error(py, &e))?;

        pythonize::pythonize(py, &inspection).map_err(|e| map_pythonize_error(py, e))
    }

    /// Returns the raw 2D `TableInspection` dictionary for `table`.
    #[pyo3(signature = (table,))]
    pub fn inspect_table<'py>(&self, py: Python<'py>, table: &str) -> PyResult<Bound<'py, PyAny>> {
        let inspection = py
            .allow_threads(|| {
                let table_id = TableId::from(table);
                self.inner.inspect_table(&table_id)
            })
            .map_err(|e| map_inspection_error(py, &e))?;

        pythonize::pythonize(py, &inspection).map_err(|e| map_pythonize_error(py, e))
    }

    /// Returns a high-level `TableAuditor` wrapper for inspecting and exporting `table`.
    #[pyo3(signature = (table,))]
    pub fn table<'py>(&self, py: Python<'py>, table: &str) -> PyResult<Bound<'py, PyAny>> {
        let raw = self.inspect_table(py, table)?;
        let audit_mod = py.import("f8.audit")?;
        let auditor_cls = audit_mod.getattr("TableAuditor")?;
        auditor_cls.call1((raw,))
    }

    /// Returns the physical grid `SheetInspection` dictionary for `sheet`.
    #[pyo3(signature = (sheet,))]
    pub fn inspect_sheet<'py>(&self, py: Python<'py>, sheet: &str) -> PyResult<Bound<'py, PyAny>> {
        let inspection = py
            .allow_threads(|| {
                let sheet_id = SheetId::from(sheet);
                self.inner.inspect_sheet(&sheet_id)
            })
            .map_err(|e| map_inspection_error(py, &e))?;

        pythonize::pythonize(py, &inspection).map_err(|e| map_pythonize_error(py, e))
    }

    /// Traces direct or recursive upstream precedent cells for the target coordinate.
    #[pyo3(signature = (target, row = None, col = None, recursive = None, *, max_depth = None, format = "tree"))]
    pub fn precedents_of<'py>(
        slf: PyRef<'py, Self>,
        target: &str,
        row: Option<&str>,
        col: Option<&str>,
        recursive: Option<&Bound<'py, PyAny>>,
        max_depth: Option<&Bound<'py, PyAny>>,
        format: &str,
    ) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        let options = parse_trace_options(py, recursive, max_depth, format)?;
        let inner = Arc::clone(&slf.inner);
        let tree = py
            .allow_threads(|| {
                let cell_id = inner.parse_coordinate(target, row, col)?;
                inner.precedents_of(&cell_id, &options)
            })
            .map_err(|e| map_inspection_error(py, &e))?;

        pythonize::pythonize(py, &tree).map_err(|e| map_pythonize_error(py, e))
    }

    /// Traces direct or recursive downstream dependent cells for the target coordinate.
    #[pyo3(signature = (target, row = None, col = None, recursive = None, *, max_depth = None, format = "tree"))]
    pub fn dependents_of<'py>(
        slf: PyRef<'py, Self>,
        target: &str,
        row: Option<&str>,
        col: Option<&str>,
        recursive: Option<&Bound<'py, PyAny>>,
        max_depth: Option<&Bound<'py, PyAny>>,
        format: &str,
    ) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        let options = parse_trace_options(py, recursive, max_depth, format)?;
        let inner = Arc::clone(&slf.inner);
        let tree = py
            .allow_threads(|| {
                let cell_id = inner.parse_coordinate(target, row, col)?;
                inner.dependents_of(&cell_id, &options)
            })
            .map_err(|e| map_inspection_error(py, &e))?;

        pythonize::pythonize(py, &tree).map_err(|e| map_pythonize_error(py, e))
    }
}

#[pymethods]
impl PyRecomputedModel {
    /// Chains another incremental recompute on top of this recomputed view.
    #[pyo3(signature = (overrides,))]
    pub fn recompute<'py>(
        &self,
        py: Python<'py>,
        overrides: &Bound<'py, PyAny>,
    ) -> PyResult<PyRecomputedModel> {
        let parsed = parse_overrides(py, overrides)?;
        let recomputed = py
            .allow_threads(|| self.inner.recompute(&parsed))
            .map_err(|e| map_compiler_error(py, &e))?;
        Ok(PyRecomputedModel::new(recomputed))
    }

    /// Runs the unified model health check on this recomputed view and returns a `CheckReport`.
    #[pyo3(signature = (*, input_tables = None))]
    pub fn check<'py>(
        &self,
        py: Python<'py>,
        input_tables: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let opts = parse_check_options(py, input_tables)?;
        let report = py
            .allow_threads(|| self.inner.check(&opts))
            .map_err(|e| map_inspection_error(py, &e))?;
        wrap_check_report(py, &report)
    }

    /// Queries structured model diagnostics on this recomputed view with optional filtering.
    #[pyo3(signature = (*, codes = None, severity = None, sheets = None, tables = None, roots_only = false, input_tables = None))]
    pub fn diagnostics<'py>(
        slf: PyRef<'py, Self>,
        codes: Option<&Bound<'py, PyAny>>,
        severity: Option<&Bound<'py, PyAny>>,
        sheets: Option<&Bound<'py, PyAny>>,
        tables: Option<&Bound<'py, PyAny>>,
        #[pyo3(from_py_with = parse_roots_only)] roots_only: bool,
        input_tables: Option<&Bound<'py, PyAny>>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let py = slf.py();
        let filter = parse_diagnostic_filter(
            py,
            RawDiagnosticFilterArgs {
                codes,
                severity,
                sheets,
                tables,
                roots_only,
                input_tables,
            },
        )?;
        let inner = &slf.inner;
        let res = py
            .allow_threads(|| inner.diagnostics(&filter))
            .map_err(|e| map_inspection_error(py, &e))?;
        pythonize::pythonize(py, &res).map_err(|e| map_pythonize_error(py, e))
    }

    /// Returns `True` iff this recomputed view contains at least one error-severity runtime error.
    pub fn has_errors(&self, py: Python<'_>) -> bool {
        py.allow_threads(|| self.inner.has_errors())
    }

    /// Returns all active runtime Excel domain errors sorted roots-first in canonical order.
    pub fn errors<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
        let res = py.allow_threads(|| self.inner.errors());
        pythonize::pythonize(py, &res).map_err(|e| map_pythonize_error(py, e))
    }

    /// Returns the unboxed scalar value (`float | str | bool | None`) for a cell coordinate.
    #[pyo3(signature = (target, row = None, col = None))]
    pub fn value<'py>(
        &self,
        py: Python<'py>,
        target: &str,
        row: Option<&str>,
        col: Option<&str>,
    ) -> PyResult<Bound<'py, PyAny>> {
        let cell_id = self
            .inner
            .parse_coordinate(target, row, col)
            .map_err(|e| map_inspection_error(py, &e))?;

        let val = self
            .inner
            .cell_value(&cell_id.table, &cell_id.row, &cell_id.col)
            .map_err(|e| map_inspection_error(py, &e))?;

        cell_value_to_py(py, val)
    }

    /// Returns the evaluated numeric cell value as a `float` (raises `TypeError` otherwise).
    #[pyo3(signature = (target, row = None, col = None))]
    pub fn num(
        &self,
        py: Python<'_>,
        target: &str,
        row: Option<&str>,
        col: Option<&str>,
    ) -> PyResult<f64> {
        let cell_id = self
            .inner
            .parse_coordinate(target, row, col)
            .map_err(|e| map_inspection_error(py, &e))?;

        let val = self
            .inner
            .cell_value(&cell_id.table, &cell_id.row, &cell_id.col)
            .map_err(|e| map_inspection_error(py, &e))?;

        cell_value_to_num(&cell_id, val)
    }

    /// Returns the formatted display string for a coordinate with an optional unit suffix.
    #[pyo3(signature = (target, row = None, col = None, *, unit = ""))]
    pub fn formatted(
        &self,
        py: Python<'_>,
        target: &str,
        row: Option<&str>,
        col: Option<&str>,
        unit: &str,
    ) -> PyResult<String> {
        let cell_id = self
            .inner
            .parse_coordinate(target, row, col)
            .map_err(|e| map_inspection_error(py, &e))?;

        self.inner
            .cell_formatted_with_unit(&cell_id.table, &cell_id.row, &cell_id.col, Some(unit))
            .map_err(|e| map_inspection_error(py, &e))
    }
}
