use std::f64::consts::{FRAC_2_SQRT_PI, PI, SQRT_2};

use crate::functions::common::{require_args, scalar_bool, scalar_number};
use crate::functions::error::FunctionError;
use crate::functions::traits::{
    EvalContext, ExcelFunction, FunctionArg, FunctionCategory, ParamKind, ParamType, ParameterDef,
};
use crate::value::{CellValue, ExcelError, ValueType};

/// `1 / sqrt(pi)` computed exactly from `FRAC_2_SQRT_PI` without decimal truncation.
const INV_SQRT_PI: f64 = 0.5 * FRAC_2_SQRT_PI;

/// Cody (1969) `CALERF` Region 1 (`|x| <= 0.46875`) rational Chebyshev approximation for `erf(x)`.
fn erf_small(x: f64) -> f64 {
    const A: [f64; 5] = [
        3.1611237438705655,
        113.86415415105016,
        377.485237685302,
        3209.3775891384694,
        0.18577770618460315,
    ];
    const B: [f64; 4] = [
        23.601290952344122,
        244.02463793444417,
        1282.6165260773723,
        2844.236833439171,
    ];

    let xsq = x * x;
    let num = (((A[4] * xsq + A[0]) * xsq + A[1]) * xsq + A[2]) * xsq + A[3];
    let den = (((xsq + B[0]) * xsq + B[1]) * xsq + B[2]) * xsq + B[3];
    x * num / den
}

/// Cody (1969) `CALERF` Regions 2–3 (`x > 0.46875`) rational Chebyshev approximation for `erfc(x)`.
fn erfc_tail(x: f64) -> f64 {
    if x >= 27.0 {
        return 0.0;
    }

    const C: [f64; 9] = [
        0.5641884969886701,
        8.883149794388377,
        66.11919063714163,
        298.6351381974001,
        881.952221241769,
        1712.0476126340707,
        2051.0783778260716,
        1230.3393547979972,
        2.1531153547440383e-8,
    ];
    const D: [f64; 8] = [
        15.744926110709835,
        117.6939508913125,
        537.1811018620099,
        1621.3895745666903,
        3290.7992357334597,
        4362.619090143247,
        3439.3676741437216,
        1230.3393548037495,
    ];
    const P: [f64; 6] = [
        0.30532663496123236,
        0.36034489994980445,
        0.12578172611122926,
        0.016083785148742275,
        0.0006587491615298378,
        0.016315387137302097,
    ];
    const Q: [f64; 5] = [
        2.568520192289822,
        1.8729528499234604,
        0.5279051029514285,
        0.06051834131244132,
        0.0023352049762686918,
    ];

    let core = if x <= 4.0 {
        let mut num = C[8] * x;
        let mut den = x;
        for (&c_i, &d_i) in C[..7].iter().zip(D[..7].iter()) {
            num = (num + c_i) * x;
            den = (den + d_i) * x;
        }
        (num + C[7]) / (den + D[7])
    } else {
        let inv_xsq = 1.0 / (x * x);
        let mut num = P[5] * inv_xsq;
        let mut den = inv_xsq;
        for (&p_i, &q_i) in P[..4].iter().zip(Q[..4].iter()) {
            num = (num + p_i) * inv_xsq;
            den = (den + q_i) * inv_xsq;
        }
        let ratio = inv_xsq * (num + P[4]) / (den + Q[4]);
        (INV_SQRT_PI - ratio) / x
    };

    // Cody exact 4-bit binary split to avoid precision loss in exp(-x^2)
    let xsq = (x * 16.0).trunc() / 16.0;
    let delta = (x - xsq) * (x + xsq);
    (-xsq * xsq).exp() * (-delta).exp() * core
}

/// Evaluates polynomial `c[0] + c[1]*x + ... + c[k]*x^k` via Horner's method.
fn horner(coeffs: &[f64], x: f64) -> f64 {
    let Some((&last, init)) = coeffs.split_last() else {
        return 0.0;
    };
    init.iter().rev().copied().fold(last, |acc, c| acc * x + c)
}

/// Wichura (1988) Algorithm AS 241 (`PPND16`) standard normal quantile for `p` strictly in `(0, 1)`.
fn ppnd16(p: f64) -> f64 {
    const A: [f64; 8] = [
        3.3871328727963665,
        133.14166789178438,
        1971.5909503065513,
        13731.69376550946,
        45921.95393154987,
        67265.7709270087,
        33430.57558358813,
        2509.0809287301227,
    ];
    const B: [f64; 8] = [
        1.0,
        42.31333070160091,
        687.1870074920579,
        5394.196021424751,
        21213.794301586597,
        39307.89580009271,
        28729.085735721943,
        5226.495278852854,
    ];
    const C: [f64; 8] = [
        1.4234371107496835,
        4.630337846156546,
        5.769497221460691,
        3.6478483247632045,
        1.2704582524523684,
        0.2417807251774506,
        0.022723844989269184,
        0.0007745450142783414,
    ];
    const D: [f64; 8] = [
        1.0,
        2.053191626637759,
        1.6763848301838038,
        0.6897673349851,
        0.14810397642748008,
        0.015198666563616457,
        0.0005475938084995345,
        1.0507500716444169e-9,
    ];
    const E: [f64; 8] = [
        6.657904643501103,
        5.463784911164114,
        1.7848265399172913,
        0.29656057182850487,
        0.026532189526576124,
        0.0012426609473880784,
        2.7115555687434876e-5,
        2.0103343992922881e-7,
    ];
    const F: [f64; 8] = [
        1.0,
        0.599832206555888,
        0.1369298809227358,
        0.014875361290850615,
        0.0007868691311456133,
        1.8463183175100548e-5,
        1.421511758316446e-7,
        2.0442631033899397e-15,
    ];

    let q = p - 0.5;
    if q.abs() <= 0.425 {
        let r = 0.180625 - q * q;
        return q * horner(&A, r) / horner(&B, r);
    }

    let tail = if q < 0.0 { p } else { 1.0 - p };
    let r = (-tail.ln()).sqrt();
    let mag = if r <= 5.0 {
        let u = r - 1.6;
        horner(&C, u) / horner(&D, u)
    } else {
        let u = r - 5.0;
        horner(&E, u) / horner(&F, u)
    };

    if q < 0.0 { -mag } else { mag }
}

/// Positional parameter definitions for `NORM.S.DIST`.
static NORM_S_DIST_PARAMS: &[ParameterDef] = &[
    ParameterDef::required(
        "z",
        "The value for which you want the standard normal distribution.",
        ParamKind::Scalar,
        ParamType::Number,
    ),
    ParameterDef::required(
        "cumulative",
        "Boolean selecting cumulative distribution function (TRUE) or probability density function (FALSE).",
        ParamKind::Scalar,
        ParamType::Boolean,
    ),
];

/// `NORM.S.DIST(z, cumulative)`: Returns the standard normal distribution CDF or PDF.
#[derive(Debug, Default, Clone, Copy)]
pub struct NormSDistFunction;

impl ExcelFunction for NormSDistFunction {
    fn name(&self) -> &'static str {
        "NORM.S.DIST"
    }

    fn category(&self) -> FunctionCategory {
        FunctionCategory::Statistical
    }

    fn parameters(&self) -> &'static [ParameterDef] {
        NORM_S_DIST_PARAMS
    }

    fn return_type(&self) -> Option<ValueType> {
        Some(ValueType::Number)
    }

    fn evaluate(
        &self,
        args: &[FunctionArg<'_>],
        _ctx: &dyn EvalContext,
    ) -> Result<CellValue, FunctionError> {
        let [z_arg, cum_arg] = require_args::<2>(self, args)?;
        let z = match scalar_number(z_arg) {
            Ok(v) => v,
            Err(err) => return Ok(CellValue::Error(err)),
        };
        let cumulative = match scalar_bool(cum_arg) {
            Ok(v) => v,
            Err(err) => return Ok(CellValue::Error(err)),
        };

        let raw = if cumulative {
            let x = z / SQRT_2;
            if x.abs() <= 0.46875 {
                0.5 + 0.5 * erf_small(x)
            } else if x > 0.46875 {
                1.0 - 0.5 * erfc_tail(x)
            } else {
                0.5 * erfc_tail(-x)
            }
        } else {
            let z_sq = z * z;
            if !z_sq.is_finite() {
                return Ok(CellValue::Error(ExcelError::Num));
            }
            (-0.5 * z_sq).exp() / (2.0 * PI).sqrt()
        };

        let flushed = if raw < f64::MIN_POSITIVE { 0.0 } else { raw };
        Ok(CellValue::number(flushed))
    }
}

/// Positional parameter definitions for `NORM.S.INV`.
static NORM_S_INV_PARAMS: &[ParameterDef] = &[ParameterDef::required(
    "probability",
    "A probability strictly between 0 and 1 corresponding to the standard normal distribution.",
    ParamKind::Scalar,
    ParamType::Number,
)];

/// `NORM.S.INV(probability)`: Returns the inverse of the standard normal cumulative distribution.
#[derive(Debug, Default, Clone, Copy)]
pub struct NormSInvFunction;

impl ExcelFunction for NormSInvFunction {
    fn name(&self) -> &'static str {
        "NORM.S.INV"
    }

    fn category(&self) -> FunctionCategory {
        FunctionCategory::Statistical
    }

    fn parameters(&self) -> &'static [ParameterDef] {
        NORM_S_INV_PARAMS
    }

    fn return_type(&self) -> Option<ValueType> {
        Some(ValueType::Number)
    }

    fn evaluate(
        &self,
        args: &[FunctionArg<'_>],
        _ctx: &dyn EvalContext,
    ) -> Result<CellValue, FunctionError> {
        let [prob_arg] = require_args::<1>(self, args)?;
        let p = match scalar_number(prob_arg) {
            Ok(v) => v,
            Err(err) => return Ok(CellValue::Error(err)),
        };

        if !p.is_finite() || p <= 0.0 || p >= 1.0 {
            return Ok(CellValue::Error(ExcelError::Num));
        }
        if p == 0.5 {
            return Ok(CellValue::Number(0.0));
        }

        Ok(CellValue::number(ppnd16(p)))
    }
}
