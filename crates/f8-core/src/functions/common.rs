use crate::functions::error::FunctionError;
use crate::functions::traits::{ExcelFunction, FunctionArg, ReferenceKind};
use crate::value::{CellValue, ExcelError, normalize_zero};

/// Enforces minimum and maximum argument count bounds and extracts the required prefix arguments.
pub(crate) fn require_args<'a, 'b, const MIN: usize>(
    func: &dyn ExcelFunction,
    args: &'b [FunctionArg<'a>],
) -> Result<&'b [FunctionArg<'a>; MIN], FunctionError> {
    if let Some(max) = func.max_args()
        && args.len() > max
    {
        return Err(FunctionError::TooManyArguments {
            function: func.name(),
            expected: max,
            found: args.len(),
        });
    }
    args.first_chunk::<MIN>()
        .ok_or_else(|| FunctionError::TooFewArguments {
            function: func.name(),
            expected: MIN,
            found: args.len(),
        })
}

/// Aggregated numeric statistics gathered across arguments for arithmetic functions.
#[derive(Debug, Clone, PartialEq)]
pub struct NumericCollector {
    /// Sum of all numbers and numeric scalars.
    pub sum: f64,
    /// Count of numbers collected.
    pub count: usize,
    /// Minimum numeric value encountered, or `None` if no numbers were collected.
    pub min: Option<f64>,
    /// Maximum numeric value encountered, or `None` if no numbers were collected.
    pub max: Option<f64>,
}

impl NumericCollector {
    /// Constructs a new, empty `NumericCollector`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            sum: 0.0,
            count: 0,
            min: None,
            max: None,
        }
    }

    /// Records a single numeric observation, updating sum, count, min, and max.
    pub fn record(&mut self, val: f64) {
        self.sum += val;
        self.count += 1;
        self.min = Some(match self.min {
            Some(curr) => curr.min(val),
            None => val,
        });
        self.max = Some(match self.max {
            Some(curr) => curr.max(val),
            None => val,
        });
    }

    /// Iterates over validated numeric observations across arguments, skipping sparse `Empty` cells in slices.
    fn for_each_numeric<F>(args: &[FunctionArg<'_>], mut f: F) -> Result<(), ExcelError>
    where
        F: FnMut(f64),
    {
        for arg in args {
            match arg {
                FunctionArg::Scalar(val) => f(val.strict_number()?),
                FunctionArg::Range {
                    values, ref_kind, ..
                } => {
                    for v in values {
                        match v {
                            CellValue::Number(n) => {
                                if !n.is_finite() {
                                    return Err(ExcelError::Num);
                                }
                                f(normalize_zero(*n));
                            }
                            CellValue::Error(e) => return Err(*e),
                            CellValue::Empty => match ref_kind {
                                ReferenceKind::Slice => {}
                                ReferenceKind::SingleCell => return Err(ExcelError::Value),
                            },
                            CellValue::Text(_) | CellValue::Boolean(_) => {
                                return Err(ExcelError::Value);
                            }
                        }
                    }
                }
                FunctionArg::Lazy(_) | FunctionArg::Omitted => return Err(ExcelError::Value),
            }
        }
        Ok(())
    }

    /// Collects numbers across arguments for arithmetic aggregators (`SUM`, `AVERAGE`, `MIN`, `MAX`).
    pub fn collect(args: &[FunctionArg<'_>]) -> Result<Self, ExcelError> {
        let mut collector = Self::new();
        Self::for_each_numeric(args, |n| collector.record(n))?;
        collector.sum = normalize_zero(collector.sum);
        Ok(collector)
    }

    /// Returns the minimum value, defaulting to `0.0` if no numbers were collected.
    #[must_use]
    pub fn min_or_zero(&self) -> f64 {
        normalize_zero(self.min.unwrap_or(0.0))
    }

    /// Returns the maximum value, defaulting to `0.0` if no numbers were collected.
    #[must_use]
    pub fn max_or_zero(&self) -> f64 {
        normalize_zero(self.max.unwrap_or(0.0))
    }

    /// Collects all numeric observations across arguments into a vector following Excel parity rules.
    pub fn collect_values(args: &[FunctionArg<'_>]) -> Result<Vec<f64>, ExcelError> {
        let mut values = Vec::new();
        Self::for_each_numeric(args, |n| values.push(n))?;
        Ok(values)
    }
}

impl Default for NumericCollector {
    fn default() -> Self {
        Self::new()
    }
}

/// Aggregated logical truth statistics gathered across arguments for boolean functions (`AND`, `OR`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogicalCollector {
    /// Number of valid logical values collected.
    pub count: usize,
    /// Whether all collected values are true (logical conjunction).
    pub all_true: bool,
    /// Whether any collected value is true (logical disjunction).
    pub any_true: bool,
}

impl LogicalCollector {
    /// Constructs a new, empty `LogicalCollector`.
    #[must_use]
    pub fn new() -> Self {
        Self {
            count: 0,
            all_true: true,
            any_true: false,
        }
    }

    /// Records a single logical truth observation.
    pub fn record(&mut self, b: bool) {
        self.count += 1;
        self.all_true = self.all_true && b;
        self.any_true = self.any_true || b;
    }

    /// Collects boolean observations across arguments for `AND` and `OR`,
    /// skipping sparse `Empty` cells in `ReferenceKind::Slice` arguments and returning `ExcelError::Value`
    /// when `count == 0` (all-empty slice).
    pub fn collect(args: &[FunctionArg<'_>]) -> Result<Self, ExcelError> {
        let mut collector = Self::new();

        for arg in args {
            match arg {
                FunctionArg::Scalar(val) => collector.record(val.strict_bool()?),
                FunctionArg::Range {
                    values, ref_kind, ..
                } => {
                    for v in values {
                        match v {
                            CellValue::Boolean(b) => collector.record(*b),
                            CellValue::Error(e) => return Err(*e),
                            CellValue::Empty => match ref_kind {
                                ReferenceKind::Slice => {}
                                ReferenceKind::SingleCell => return Err(ExcelError::Value),
                            },
                            CellValue::Number(_) | CellValue::Text(_) => {
                                return Err(ExcelError::Value);
                            }
                        }
                    }
                }
                FunctionArg::Lazy(_) | FunctionArg::Omitted => return Err(ExcelError::Value),
            }
        }

        if collector.count == 0 {
            return Err(ExcelError::Value);
        }

        Ok(collector)
    }
}

impl Default for LogicalCollector {
    fn default() -> Self {
        Self::new()
    }
}

/// Extracts a finite numeric scalar, bubbling `CellValue::Error(e)` as `Err(e)`.
pub fn scalar_number(arg: &FunctionArg<'_>) -> Result<f64, ExcelError> {
    match arg {
        FunctionArg::Scalar(val) => val.strict_number(),
        FunctionArg::Range { .. } | FunctionArg::Lazy(_) | FunctionArg::Omitted => {
            Err(ExcelError::Value)
        }
    }
}

/// Extracts an optional finite numeric scalar at `idx`, returning `Ok(default)` when omitted or out of bounds.
pub fn optional_scalar_number(
    args: &[FunctionArg<'_>],
    idx: usize,
    default: f64,
) -> Result<f64, ExcelError> {
    match args.get(idx) {
        None | Some(FunctionArg::Omitted) => Ok(default),
        Some(arg) => scalar_number(arg),
    }
}

/// Extracts a safe integer scalar, bubbling `CellValue::Error(e)` as `Err(e)`.
pub fn scalar_integer(arg: &FunctionArg<'_>) -> Result<i64, ExcelError> {
    match arg {
        FunctionArg::Scalar(val) => val.strict_integer(),
        FunctionArg::Range { .. } | FunctionArg::Lazy(_) | FunctionArg::Omitted => {
            Err(ExcelError::Value)
        }
    }
}

/// Extracts a boolean scalar, bubbling `CellValue::Error(e)` as `Err(e)`.
pub fn scalar_bool(arg: &FunctionArg<'_>) -> Result<bool, ExcelError> {
    match arg {
        FunctionArg::Scalar(val) => val.strict_bool(),
        FunctionArg::Range { .. } | FunctionArg::Lazy(_) | FunctionArg::Omitted => {
            Err(ExcelError::Value)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::expr::ast::Expr;

    #[test]
    fn test_numeric_collector_rejects_omitted_and_lazy_arguments() {
        let lazy_expr = Expr::number(42.0);

        for bad_args in [
            vec![FunctionArg::Omitted],
            vec![
                FunctionArg::Scalar(CellValue::Number(10.0)),
                FunctionArg::Omitted,
            ],
            vec![FunctionArg::Lazy(&lazy_expr)],
            vec![
                FunctionArg::Scalar(CellValue::Number(10.0)),
                FunctionArg::Lazy(&lazy_expr),
            ],
        ] {
            assert_eq!(NumericCollector::collect(&bad_args), Err(ExcelError::Value));
            assert_eq!(
                NumericCollector::collect_values(&bad_args),
                Err(ExcelError::Value)
            );
        }
    }

    #[test]
    fn test_logical_collector_rejects_omitted_and_lazy_arguments() {
        let lazy_expr = Expr::boolean(true);

        for bad_args in [
            vec![
                FunctionArg::Scalar(CellValue::Boolean(true)),
                FunctionArg::Omitted,
            ],
            vec![
                FunctionArg::Scalar(CellValue::Boolean(true)),
                FunctionArg::Lazy(&lazy_expr),
            ],
            vec![FunctionArg::Omitted],
            vec![FunctionArg::Lazy(&lazy_expr)],
        ] {
            assert_eq!(LogicalCollector::collect(&bad_args), Err(ExcelError::Value));
        }
    }
}
