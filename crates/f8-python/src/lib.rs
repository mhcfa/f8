pub mod error;
pub mod model;

use f8_core::compiler::Compiler;
use f8_core::model::format::{CurrencyCode, FormatPreset};
use f8_core::model::manifest::ProjectManifest;
use f8_core::model::table::TableSpec;
use f8_core::model::theme::{FormatDefaults, Theme};
use f8_core::value::{CellValue, format_cell_value_with_unit};
use pyo3::prelude::*;

use crate::error::{map_compiler_error, map_pythonize_error, register_exceptions};
use crate::model::{PyCompiledModel, PyRecomputedModel};

/// Formats a Serde-tagged `CellValue` using core typed accounting formatting and an optional unit suffix.
#[pyfunction]
#[pyo3(signature = (value, format = None, decimals = None, currency = None, unit = "", format_defaults = None))]
pub fn format_cell_value<'py>(
    py: Python<'py>,
    value: &Bound<'py, PyAny>,
    format: Option<&Bound<'py, PyAny>>,
    decimals: Option<u32>,
    currency: Option<&Bound<'py, PyAny>>,
    unit: &str,
    format_defaults: Option<&Bound<'py, PyAny>>,
) -> PyResult<String> {
    let cell_val = if value.is_none() {
        CellValue::Empty
    } else {
        pythonize::depythonize::<CellValue>(value).map_err(|e| map_pythonize_error(py, e))?
    };
    let fmt = match format {
        Some(f) if !f.is_none() => Some(
            pythonize::depythonize::<FormatPreset>(f).map_err(|e| map_pythonize_error(py, e))?,
        ),
        _ => None,
    };
    let curr = match currency {
        Some(c) if !c.is_none() => Some(
            pythonize::depythonize::<CurrencyCode>(c).map_err(|e| map_pythonize_error(py, e))?,
        ),
        _ => None,
    };
    let defaults = match format_defaults {
        Some(d) if !d.is_none() => Some(
            pythonize::depythonize::<FormatDefaults>(d).map_err(|e| map_pythonize_error(py, e))?,
        ),
        _ => None,
    };
    let effective_decimals =
        decimals.or_else(|| fmt.and_then(|f| defaults.as_ref()?.default_decimals(f)));
    Ok(format_cell_value_with_unit(
        &cell_val,
        fmt,
        effective_decimals,
        curr,
        Some(unit),
    ))
}

/// Returns the built-in `corporate_navy` theme specification dictionary.
#[pyfunction]
pub fn default_theme<'py>(py: Python<'py>) -> PyResult<Bound<'py, PyAny>> {
    pythonize::pythonize(py, &Theme::corporate_navy()).map_err(|e| map_pythonize_error(py, e))
}

/// Compiles a project manifest and table specifications into an evaluated `CompiledModel`.
#[pyfunction]
#[pyo3(signature = (manifest, tables))]
pub fn compile<'py>(
    py: Python<'py>,
    manifest: &Bound<'py, PyAny>,
    tables: &Bound<'py, PyAny>,
) -> PyResult<PyCompiledModel> {
    let project_manifest: ProjectManifest =
        pythonize::depythonize(manifest).map_err(|e| map_pythonize_error(py, e))?;

    let table_specs: Vec<TableSpec> =
        pythonize::depythonize(tables).map_err(|e| map_pythonize_error(py, e))?;

    let compiled = py
        .allow_threads(|| Compiler::compile(&project_manifest, &table_specs))
        .map_err(|e| map_compiler_error(py, &e))?;

    Ok(PyCompiledModel::new(compiled))
}

/// Native Rust compiler bindings (`f8._core`).
#[pymodule]
fn _core(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    register_exceptions(m)?;
    m.add_class::<PyCompiledModel>()?;
    m.add_class::<PyRecomputedModel>()?;
    m.add_function(wrap_pyfunction!(compile, m)?)?;
    m.add_function(wrap_pyfunction!(default_theme, m)?)?;
    m.add_function(wrap_pyfunction!(format_cell_value, m)?)?;
    Ok(())
}
