use crate::functions::common::{NumericCollector, require_args, scalar_number};
use crate::functions::error::FunctionError;
use crate::functions::traits::{
    EvalContext, ExcelFunction, FunctionArg, FunctionCategory, ParamKind, ParamType, ParameterDef,
    ValidationPolicy, VariadicRule,
};
use crate::value::{CellValue, ExcelError, ValueType};

/// Positional parameter definitions for `MEDIAN`.
static MEDIAN_PARAMS: &[ParameterDef] = &[ParameterDef::required(
    "number1",
    "The first number, cell reference, or range for which you want the median.",
    ParamKind::ScalarOrRange,
    ParamType::Number,
)
.measure_only()
.allow_empty_in_slice()];

/// `MEDIAN(number1, [number2], ...)`: Returns the median (middle number) of the given numbers.
#[derive(Debug, Default, Clone, Copy)]
pub struct MedianFunction;

impl ExcelFunction for MedianFunction {
    fn name(&self) -> &'static str {
        "MEDIAN"
    }

    fn category(&self) -> FunctionCategory {
        FunctionCategory::Statistical
    }

    fn parameters(&self) -> &'static [ParameterDef] {
        MEDIAN_PARAMS
    }

    fn return_type(&self) -> Option<ValueType> {
        Some(ValueType::Number)
    }

    fn variadic_rule(&self) -> VariadicRule {
        VariadicRule::Single
    }

    fn validation_policy(&self) -> ValidationPolicy {
        ValidationPolicy::UniqueCellAggregation
    }

    fn evaluate(
        &self,
        args: &[FunctionArg<'_>],
        _ctx: &dyn EvalContext,
    ) -> Result<CellValue, FunctionError> {
        if args.is_empty() {
            return Err(FunctionError::TooFewArguments {
                function: self.name(),
                expected: 1,
                found: 0,
            });
        }
        match NumericCollector::collect_values(args) {
            Ok(mut values) => {
                if values.is_empty() {
                    Ok(CellValue::Error(ExcelError::Num))
                } else {
                    values.sort_by(f64::total_cmp);
                    let n = values.len();
                    let median = if n % 2 == 1 {
                        let Some(&mid) = values.get(n / 2) else {
                            return Ok(CellValue::Error(ExcelError::Num));
                        };
                        mid
                    } else {
                        let (Some(&lo), Some(&hi)) = (values.get(n / 2 - 1), values.get(n / 2))
                        else {
                            return Ok(CellValue::Error(ExcelError::Num));
                        };
                        (lo + hi) / 2.0
                    };
                    Ok(CellValue::number(median))
                }
            }
            Err(err) => Ok(CellValue::Error(err)),
        }
    }
}

/// Positional parameter definitions for `STDEV.S`.
static STDEV_S_PARAMS: &[ParameterDef] = &[ParameterDef::required(
    "number1",
    "The first number, cell reference, or range corresponding to a sample of a population.",
    ParamKind::ScalarOrRange,
    ParamType::Number,
)
.measure_only()
.allow_empty_in_slice()];

/// `STDEV.S(number1, [number2], ...)`: Estimates sample standard deviation (`n - 1` denominator).
#[derive(Debug, Default, Clone, Copy)]
pub struct StdevSFunction;

impl ExcelFunction for StdevSFunction {
    fn name(&self) -> &'static str {
        "STDEV.S"
    }

    fn category(&self) -> FunctionCategory {
        FunctionCategory::Statistical
    }

    fn parameters(&self) -> &'static [ParameterDef] {
        STDEV_S_PARAMS
    }

    fn return_type(&self) -> Option<ValueType> {
        Some(ValueType::Number)
    }

    fn variadic_rule(&self) -> VariadicRule {
        VariadicRule::Single
    }

    fn validation_policy(&self) -> ValidationPolicy {
        ValidationPolicy::UniqueCellAggregation
    }

    fn evaluate(
        &self,
        args: &[FunctionArg<'_>],
        _ctx: &dyn EvalContext,
    ) -> Result<CellValue, FunctionError> {
        if args.is_empty() {
            return Err(FunctionError::TooFewArguments {
                function: self.name(),
                expected: 1,
                found: 0,
            });
        }

        let values = match NumericCollector::collect_values(args) {
            Ok(v) => v,
            Err(err) => return Ok(CellValue::Error(err)),
        };

        let n = values.len();
        if n < 2 {
            return Ok(CellValue::Error(ExcelError::Div0));
        }

        let n_f64 = n as f64;
        let sum: f64 = values.iter().copied().sum();
        let mean = sum / n_f64;
        if !mean.is_finite() {
            return Ok(CellValue::Error(ExcelError::Num));
        }

        // Compensated two-pass centered variance: ss - (sdev / n) * sdev
        let mut ss = 0.0_f64;
        let mut sdev = 0.0_f64;
        for &x in &values {
            let d = x - mean;
            ss += d * d;
            sdev += d;
        }
        if !ss.is_finite() {
            return Ok(CellValue::Error(ExcelError::Num));
        }
        let corr = ss - (sdev / n_f64) * sdev;
        if !corr.is_finite() {
            return Ok(CellValue::Error(ExcelError::Num));
        }
        let variance = corr.max(0.0) / (n_f64 - 1.0);
        Ok(CellValue::number(variance.sqrt()))
    }
}

/// Positional parameter definitions for `PERCENTILE.INC`.
static PERCENTILE_INC_PARAMS: &[ParameterDef] = &[
    ParameterDef::required(
        "array",
        "The range of numeric data that defines relative standing.",
        ParamKind::Range,
        ParamType::Number,
    )
    .measure_only()
    .allow_empty_in_slice(),
    ParameterDef::required(
        "k",
        "The percentile value in the inclusive range [0, 1].",
        ParamKind::Scalar,
        ParamType::Number,
    ),
];

/// `PERCENTILE.INC(array, k)`: Returns the k-th inclusive percentile of values in a range.
#[derive(Debug, Default, Clone, Copy)]
pub struct PercentileIncFunction;

impl ExcelFunction for PercentileIncFunction {
    fn name(&self) -> &'static str {
        "PERCENTILE.INC"
    }

    fn category(&self) -> FunctionCategory {
        FunctionCategory::Statistical
    }

    fn parameters(&self) -> &'static [ParameterDef] {
        PERCENTILE_INC_PARAMS
    }

    fn return_type(&self) -> Option<ValueType> {
        Some(ValueType::Number)
    }

    fn evaluate(
        &self,
        args: &[FunctionArg<'_>],
        _ctx: &dyn EvalContext,
    ) -> Result<CellValue, FunctionError> {
        let [array_arg, k_arg] = require_args::<2>(self, args)?;

        if !matches!(array_arg, FunctionArg::Range { .. }) {
            return Err(FunctionError::InvalidArgumentKind {
                function: self.name(),
                expected: "range",
                found: array_arg.kind_name(),
            });
        }

        // Extract both arguments before domain checks so propagated errors beat domain #NUM!.
        let mut values = match NumericCollector::collect_values(std::slice::from_ref(array_arg)) {
            Ok(v) => v,
            Err(err) => return Ok(CellValue::Error(err)),
        };
        let k = match scalar_number(k_arg) {
            Ok(v) => v,
            Err(err) => return Ok(CellValue::Error(err)),
        };

        if values.is_empty() || !(0.0..=1.0).contains(&k) {
            return Ok(CellValue::Error(ExcelError::Num));
        }

        values.sort_by(f64::total_cmp);
        let n = values.len();
        let pos = k * (n - 1) as f64;
        let lo = (pos.floor() as usize).min(n - 1);
        let hi = (pos.ceil() as usize).min(n - 1);

        let Some(&v_lo) = values.get(lo) else {
            return Ok(CellValue::Error(ExcelError::Num));
        };
        if lo == hi {
            return Ok(CellValue::number(v_lo));
        }
        let Some(&v_hi) = values.get(hi) else {
            return Ok(CellValue::Error(ExcelError::Num));
        };
        let frac = pos - lo as f64;
        Ok(CellValue::number(v_lo + frac * (v_hi - v_lo)))
    }
}
