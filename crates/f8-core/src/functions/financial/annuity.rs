use crate::functions::common::{optional_scalar_number, require_args, scalar_number};
use crate::functions::error::FunctionError;
use crate::functions::financial::solver::{
    ObjectiveEval, normalize_cash_flow_scale, solve_rate_root,
};
use crate::functions::traits::{
    EvalContext, ExcelFunction, FunctionArg, FunctionCategory, ParamKind, ParamType, ParameterDef,
    VariadicRule,
};
use crate::value::{CellValue, ExcelError, ValueType, f64_to_strict_integer, normalize_zero};

const RATE_TAYLOR_THRESHOLD: f64 = 1e-4;
const RATE_MAX_EXPONENT_CAP: f64 = 10_000.0;

/// Payment timing convention for TVM annuity functions (`0` = period end, `1` = period beginning).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnnuityType {
    /// Payments due at the end of each period (`type = 0`).
    End,
    /// Payments due at the beginning of each period (`type = 1`).
    Beginning,
}

impl AnnuityType {
    fn timing_factor(self, rate: f64) -> f64 {
        match self {
            Self::End => 1.0,
            Self::Beginning => 1.0 + rate,
        }
    }
}

/// Validates a discrete annuity timing code (`0` = end, `1` = beginning).
pub(crate) fn parse_annuity_type(val: f64) -> Result<AnnuityType, ExcelError> {
    match f64_to_strict_integer(val)? {
        0 => Ok(AnnuityType::End),
        1 => Ok(AnnuityType::Beginning),
        _ => Err(ExcelError::Num),
    }
}

/// Evaluates `(1 + rate * t) * delta / rate` without `1 + rate` overflow or subnormal underflow at huge `rate`
/// while preserving cancellation-free `(1 + rate)` near `rate = -1.0`.
fn annuity_factor(rate: f64, delta: f64, annuity_type: AnnuityType) -> f64 {
    match annuity_type {
        AnnuityType::End => delta / rate,
        AnnuityType::Beginning => {
            if rate > 0.0 {
                let inv_rate = 1.0 / rate;
                if inv_rate.is_finite() {
                    return (1.0 + inv_rate) * delta;
                }
            }
            (1.0 + rate) * (delta / rate)
        }
    }
}

/// Error-free two-sum (`a + b = s + e`).
#[inline]
fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let s = a + b;
    let v = s - a;
    let e = (a - (s - v)) + (b - v);
    (s, e)
}

/// Compensated sum of three finite values (`a + b + c`) avoiding order-dependent cancellation.
#[inline]
fn sum3(a: f64, b: f64, c: f64) -> f64 {
    let (s1, e1) = two_sum(a, b);
    let (s2, e2) = two_sum(s1, c);
    s2 + (e1 + e2)
}

/// Computes `ln(|fv / pv|)` for opposite-sign non-zero lump-sum cash flows `(pv, fv)`
/// without `fv / pv` overflow/underflow or cancellation near `fv == -pv`.
fn lump_sum_log_ratio(pv: f64, fv: f64) -> Result<f64, ExcelError> {
    if pv == 0.0 || fv == 0.0 || pv.signum() == fv.signum() {
        return Err(ExcelError::Num);
    }
    let log_ratio = if (fv + pv).abs() < 0.5 * pv.abs() {
        (-(fv + pv) / pv).ln_1p()
    } else {
        fv.abs().ln() - pv.abs().ln()
    };
    if !log_ratio.is_finite() {
        return Err(ExcelError::Num);
    }
    Ok(log_ratio)
}

/// Calculates the periodic payment for an annuity based on constant payments and a constant interest rate.
pub(crate) fn calculate_pmt(
    rate: f64,
    nper: f64,
    pv: f64,
    fv: f64,
    annuity_type: AnnuityType,
) -> Result<f64, ExcelError> {
    if !rate.is_finite() || !nper.is_finite() || !pv.is_finite() || !fv.is_finite() {
        return Err(ExcelError::Num);
    }
    if rate <= -1.0 || nper == 0.0 {
        return Err(ExcelError::Num);
    }
    if rate == 0.0 {
        let sum = pv + fv;
        let pmt = if sum.is_finite() {
            -sum / nper
        } else {
            -pv / nper - fv / nper
        };
        if !pmt.is_finite() {
            return Err(ExcelError::Num);
        }
        return Ok(normalize_zero(pmt));
    }

    let u = nper * rate.ln_1p();
    let (num, denom) = if u > 0.0 {
        let inv_term = (-u).exp();
        let one_minus_inv = -(-u).exp_m1();
        (
            pv + fv * inv_term,
            annuity_factor(rate, one_minus_inv, annuity_type),
        )
    } else {
        let term = u.exp();
        let term_minus_one = u.exp_m1();
        (
            pv * term + fv,
            annuity_factor(rate, term_minus_one, annuity_type),
        )
    };

    if !num.is_finite() || denom == 0.0 || !denom.is_finite() {
        return Err(ExcelError::Num);
    }
    let pmt = -num / denom;
    if !pmt.is_finite() {
        return Err(ExcelError::Num);
    }
    Ok(normalize_zero(pmt))
}

/// Calculates the present value of a loan or investment based on a constant interest rate.
pub(crate) fn calculate_pv(
    rate: f64,
    nper: f64,
    pmt: f64,
    fv: f64,
    annuity_type: AnnuityType,
) -> Result<f64, ExcelError> {
    if !rate.is_finite() || !nper.is_finite() || !pmt.is_finite() || !fv.is_finite() {
        return Err(ExcelError::Num);
    }
    if rate <= -1.0 {
        return Err(ExcelError::Num);
    }
    if rate == 0.0 {
        let pv = -(pmt * nper + fv);
        if !pv.is_finite() {
            return Err(ExcelError::Num);
        }
        return Ok(normalize_zero(pv));
    }

    let u = -nper * rate.ln_1p();
    let inv_term = u.exp();
    let one_minus_inv = -u.exp_m1();

    let fv_part = if fv == 0.0 {
        0.0
    } else {
        let v = fv * inv_term;
        if !v.is_finite() {
            return Err(ExcelError::Num);
        }
        v
    };

    let pmt_part = if pmt == 0.0 {
        0.0
    } else {
        let factor = annuity_factor(rate, one_minus_inv, annuity_type);
        let v = pmt * factor;
        if !v.is_finite() {
            return Err(ExcelError::Num);
        }
        v
    };

    let pv = -(fv_part + pmt_part);
    if !pv.is_finite() {
        return Err(ExcelError::Num);
    }
    Ok(normalize_zero(pv))
}

/// Calculates the future value of an investment based on periodic, constant payments and a constant interest rate.
pub(crate) fn calculate_fv(
    rate: f64,
    nper: f64,
    pmt: f64,
    pv: f64,
    annuity_type: AnnuityType,
) -> Result<f64, ExcelError> {
    if !rate.is_finite() || !nper.is_finite() || !pmt.is_finite() || !pv.is_finite() {
        return Err(ExcelError::Num);
    }
    if rate <= -1.0 {
        return Err(ExcelError::Num);
    }
    if rate == 0.0 {
        let fv = -(pv + pmt * nper);
        if !fv.is_finite() {
            return Err(ExcelError::Num);
        }
        return Ok(normalize_zero(fv));
    }

    let u = nper * rate.ln_1p();
    let term = u.exp();
    let term_minus_one = u.exp_m1();

    let pv_part = if pv == 0.0 {
        0.0
    } else {
        let v = pv * term;
        if !v.is_finite() {
            return Err(ExcelError::Num);
        }
        v
    };

    let pmt_part = if pmt == 0.0 {
        0.0
    } else {
        let factor = annuity_factor(rate, term_minus_one, annuity_type);
        let v = pmt * factor;
        if !v.is_finite() {
            return Err(ExcelError::Num);
        }
        v
    };

    let fv = -(pv_part + pmt_part);
    if !fv.is_finite() {
        return Err(ExcelError::Num);
    }
    Ok(normalize_zero(fv))
}

/// Calculates the number of periods for an investment based on periodic, constant payments and a constant interest rate.
pub(crate) fn calculate_nper(
    rate: f64,
    pmt: f64,
    pv: f64,
    fv: f64,
    annuity_type: AnnuityType,
) -> Result<f64, ExcelError> {
    if !rate.is_finite() || !pmt.is_finite() || !pv.is_finite() || !fv.is_finite() {
        return Err(ExcelError::Num);
    }
    if rate <= -1.0 {
        return Err(ExcelError::Num);
    }
    if rate == 0.0 {
        if pmt == 0.0 {
            return Err(ExcelError::Div0);
        }
        if pv + fv == 0.0 {
            return Ok(0.0);
        }
        let mut scaled = [pmt, pv, fv];
        normalize_cash_flow_scale(&mut scaled);
        let [pmt_s, pv_s, fv_s] = scaled;
        let nper = -(pv_s + fv_s) / pmt_s;
        if !nper.is_finite() {
            return Err(ExcelError::Num);
        }
        return Ok(normalize_zero(nper));
    }

    // Lump-sum fast path on unscaled `(pv, fv)` avoids flushing tiny cash flows when `|fv / pv| > 2^1074`.
    if pmt == 0.0 {
        let log_ratio = lump_sum_log_ratio(pv, fv)?;
        let nper = log_ratio / rate.ln_1p();
        if !nper.is_finite() {
            return Err(ExcelError::Num);
        }
        return Ok(normalize_zero(nper));
    }

    let mut scaled = [pmt, pv, fv];
    normalize_cash_flow_scale(&mut scaled);
    let [pmt, pv, fv] = scaled;

    let (num, den, delta) = if rate > 1.0 {
        let pmt_over_r = pmt / rate;
        let (n_s, d_s) = match annuity_type {
            AnnuityType::End => (pmt_over_r - fv, pmt_over_r + pv),
            AnnuityType::Beginning => (pmt_over_r + (pmt - fv), pmt_over_r + (pmt + pv)),
        };
        (n_s, d_s, -(pv + fv) / d_s)
    } else {
        let p = pmt * annuity_type.timing_factor(rate);
        let raw_num = p - fv * rate;
        let raw_den = p + pv * rate;
        (raw_num, raw_den, -(pv + fv) * rate / raw_den)
    };

    if !num.is_finite()
        || !den.is_finite()
        || den == 0.0
        || num == 0.0
        || num.signum() != den.signum()
    {
        return Err(ExcelError::Num);
    }

    let ratio = num / den;
    let ln_ratio = if (0.5..=2.0).contains(&ratio) && delta.is_finite() {
        delta.ln_1p()
    } else {
        num.abs().ln() - den.abs().ln()
    };

    let nper = ln_ratio / rate.ln_1p();
    if !nper.is_finite() {
        return Err(ExcelError::Num);
    }
    Ok(normalize_zero(nper))
}

/// Evaluates the gauge-normalized time-separated TVM objective and its exact derivative for `RATE`.
///
/// Uses combined same-period cash flows `(c0, cn)` (`(pv + pmt, fv)` for `Beginning`,
/// `(pv, pmt + fv)` for `End`) on a single shared basis across both timing conventions:
/// PV gauge (`b1(r) = (1 - (1 + r)^(1 - n)) / r`) for `rate >= 0.0` and FV gauge
/// (`c1(r) = (1 + r) * ((1 + r)^(n - 1) - 1) / r`) for `-1.0 < rate < 0.0`, with a
/// scaled-term 6-term Taylor series across `rate = 0.0` when `nper.max(1.0) * |rate| < 1e-4`.
fn eval_tvm_objective(nper: f64, c0: f64, pmt: f64, cn: f64, rate: f64) -> Option<ObjectiveEval> {
    if !rate.is_finite() || rate <= -1.0 {
        return None;
    }
    let one_plus_r = 1.0 + rate;
    if !one_plus_r.is_finite() || one_plus_r <= 0.0 {
        return None;
    }
    let ln_1p_r = rate.ln_1p();
    if !ln_1p_r.is_finite() {
        return None;
    }

    let m_n = nper - 1.0;
    let in_taylor = nper.max(1.0) * rate.abs() < RATE_TAYLOR_THRESHOLD;

    if rate >= 0.0 {
        let u = -nper * ln_1p_r;
        let inv_term = u.exp();
        if !inv_term.is_finite() {
            return None;
        }

        let (f_val, mag_sum, db1) = if in_taylor {
            let t0 = m_n;
            let t1 = -t0 * ((m_n + 1.0) * rate / 2.0);
            let t2 = -t1 * ((m_n + 2.0) * rate / 3.0);
            let t3 = -t2 * ((m_n + 3.0) * rate / 4.0);
            let t4 = -t3 * ((m_n + 4.0) * rate / 5.0);
            let t5 = -t4 * ((m_n + 5.0) * rate / 6.0);
            let delta_b1 = (((t5 + t4) + t3) + t2) + t1;
            let b1 = t0 + delta_b1;

            let dt1 = -0.5 * m_n * (m_n + 1.0);
            let dt2 = -dt1 * 2.0 * ((m_n + 2.0) * rate / 3.0);
            let dt3 = -dt2 * (3.0 / 2.0) * ((m_n + 3.0) * rate / 4.0);
            let dt4 = -dt3 * (4.0 / 3.0) * ((m_n + 4.0) * rate / 5.0);
            let dt5 = -dt4 * (5.0 / 4.0) * ((m_n + 5.0) * rate / 6.0);
            let dt6 = -dt5 * (6.0 / 5.0) * ((m_n + 6.0) * rate / 7.0);
            let db1 = ((((dt6 + dt5) + dt4) + dt3) + dt2) + dt1;

            let f0 = sum3(c0, pmt * m_n, cn);
            let cn_delta = if cn == 0.0 { 0.0 } else { cn * u.exp_m1() };
            let f_val = sum3(f0, pmt * delta_b1, cn_delta);
            let cn_mag = if cn == 0.0 {
                0.0
            } else {
                (cn * inv_term).abs()
            };
            let mag_sum = c0.abs() + (pmt * b1).abs() + cn_mag;
            (f_val, mag_sum, db1)
        } else {
            let u_b1 = -m_n * ln_1p_r;
            let b1 = if u_b1 <= 1.0 {
                -u_b1.exp_m1() / rate
            } else {
                let a0 = -u.exp_m1() / rate;
                a0 - inv_term
            };
            let db1 = (m_n * inv_term - b1) / rate;
            let pmt_term = pmt * b1;
            let cn_term = if cn == 0.0 { 0.0 } else { cn * inv_term };
            let f_val = sum3(c0, pmt_term, cn_term);
            let mag_sum = c0.abs() + pmt_term.abs() + cn_term.abs();
            (f_val, mag_sum, db1)
        };

        if !f_val.is_finite() || !mag_sum.is_finite() || mag_sum <= 0.0 {
            return None;
        }

        let cn_deriv = if cn == 0.0 || inv_term == 0.0 {
            0.0
        } else {
            -cn * nper * inv_term / one_plus_r
        };
        let deriv_raw = pmt * db1 + cn_deriv;
        Some(ObjectiveEval {
            f_val,
            f_deriv: deriv_raw.is_finite().then_some(deriv_raw),
            mag_sum,
        })
    } else {
        let u = nper * ln_1p_r;
        let term = u.exp();
        if !term.is_finite() {
            return None;
        }

        let (f_val, mag_sum, dc1) = if in_taylor {
            let t0 = m_n;
            let t1 = t0 * ((m_n - 1.0) * rate / 2.0);
            let t2 = t1 * ((m_n - 2.0) * rate / 3.0);
            let t3 = t2 * ((m_n - 3.0) * rate / 4.0);
            let t4 = t3 * ((m_n - 4.0) * rate / 5.0);
            let t5 = t4 * ((m_n - 5.0) * rate / 6.0);
            let delta_s_mn = (((t5 + t4) + t3) + t2) + t1;
            let s_mn = t0 + delta_s_mn;

            let dt1 = 0.5 * m_n * (m_n - 1.0);
            let dt2 = dt1 * 2.0 * ((m_n - 2.0) * rate / 3.0);
            let dt3 = dt2 * (3.0 / 2.0) * ((m_n - 3.0) * rate / 4.0);
            let dt4 = dt3 * (4.0 / 3.0) * ((m_n - 4.0) * rate / 5.0);
            let dt5 = dt4 * (5.0 / 4.0) * ((m_n - 5.0) * rate / 6.0);
            let dt6 = dt5 * (6.0 / 5.0) * ((m_n - 6.0) * rate / 7.0);
            let ds_mn = ((((dt6 + dt5) + dt4) + dt3) + dt2) + dt1;

            let delta_c1 = rate * m_n + one_plus_r * delta_s_mn;
            let c1 = m_n + delta_c1;
            let dc1 = s_mn + one_plus_r * ds_mn;

            let f0 = sum3(c0, pmt * m_n, cn);
            let c0_delta = if c0 == 0.0 { 0.0 } else { c0 * u.exp_m1() };
            let f_val = sum3(f0, c0_delta, pmt * delta_c1);
            let c0_mag = if c0 == 0.0 { 0.0 } else { (c0 * term).abs() };
            let mag_sum = c0_mag + (pmt * c1).abs() + cn.abs();
            (f_val, mag_sum, dc1)
        } else {
            let u_c1 = m_n * ln_1p_r;
            let c1 = if u_c1 <= 1.0 {
                one_plus_r * u_c1.exp_m1() / rate
            } else {
                (term - one_plus_r) / rate
            };
            let dc1 = (nper * term / one_plus_r - 1.0 - c1) / rate;
            let c0_term = if c0 == 0.0 { 0.0 } else { c0 * term };
            let pmt_term = pmt * c1;
            let f_val = sum3(c0_term, pmt_term, cn);
            let mag_sum = c0_term.abs() + pmt_term.abs() + cn.abs();
            (f_val, mag_sum, dc1)
        };

        if !f_val.is_finite() || !mag_sum.is_finite() || mag_sum <= 0.0 {
            return None;
        }

        let c0_deriv = if c0 == 0.0 || term == 0.0 {
            0.0
        } else {
            c0 * nper * term / one_plus_r
        };
        let deriv_raw = c0_deriv + pmt * dc1;
        Some(ObjectiveEval {
            f_val,
            f_deriv: deriv_raw.is_finite().then_some(deriv_raw),
            mag_sum,
        })
    }
}

/// Calculates the interest rate per period of an annuity.
pub(crate) fn calculate_rate(
    nper: f64,
    pmt: f64,
    pv: f64,
    fv: f64,
    annuity_type: AnnuityType,
    guess: f64,
) -> Result<f64, ExcelError> {
    if !nper.is_finite()
        || !pmt.is_finite()
        || !pv.is_finite()
        || !fv.is_finite()
        || !guess.is_finite()
        || nper <= 0.0
        || guess <= -1.0
    {
        return Err(ExcelError::Num);
    }

    let has_pos = pv > 0.0 || pmt > 0.0 || fv > 0.0;
    let has_neg = pv < 0.0 || pmt < 0.0 || fv < 0.0;
    if !has_pos || !has_neg {
        return Err(ExcelError::Num);
    }

    // Closed-form fast path 1: lump-sum (`pmt == 0.0`) on unscaled `(pv, fv)`.
    if pmt == 0.0 {
        if nper == 1.0 {
            if pv == 0.0 || fv == 0.0 || pv.signum() == fv.signum() {
                return Err(ExcelError::Num);
            }
            let q = -fv / pv;
            let r = if (0.5..=2.0).contains(&q) {
                -(pv + fv) / pv
            } else {
                q - 1.0
            };
            if !r.is_finite() || r <= -1.0 {
                return Err(ExcelError::Num);
            }
            return Ok(normalize_zero(r));
        }
        let log_ratio = lump_sum_log_ratio(pv, fv)?;
        let r = (log_ratio / nper).exp_m1();
        if !r.is_finite() || r <= -1.0 {
            return Err(ExcelError::Num);
        }
        return Ok(normalize_zero(r));
    }

    let mut scaled = [pv, pmt, fv];
    normalize_cash_flow_scale(&mut scaled);
    let [pv, pmt, fv] = scaled;

    let scaled_has_pos = pv > 0.0 || pmt > 0.0 || fv > 0.0;
    let scaled_has_neg = pv < 0.0 || pmt < 0.0 || fv < 0.0;
    if !scaled_has_pos || !scaled_has_neg {
        return Err(ExcelError::Num);
    }

    // Closed-form fast path 2: single period (`nper == 1.0`, `pmt != 0.0`).
    if nper == 1.0 {
        let (denom, q) = match annuity_type {
            AnnuityType::End => {
                if pv == 0.0 {
                    return Err(ExcelError::Num);
                }
                (pv, -(pmt + fv) / pv)
            }
            AnnuityType::Beginning => {
                let denom = pv + pmt;
                if denom == 0.0 {
                    return Err(ExcelError::Num);
                }
                (denom, -fv / denom)
            }
        };
        if !q.is_finite() || q <= 0.0 {
            return Err(ExcelError::Num);
        }
        let r = if (0.5..=2.0).contains(&q) {
            -sum3(pv, pmt, fv) / denom
        } else {
            q - 1.0
        };
        if !r.is_finite() || r <= -1.0 {
            return Err(ExcelError::Num);
        }
        return Ok(normalize_zero(r));
    }

    // Combine same-period cash flows into time-separated effective coefficients.
    let (c0, cn) = match annuity_type {
        AnnuityType::Beginning => (pv + pmt, fv),
        AnnuityType::End => (pv, pmt + fv),
    };
    let c_mid = if nper > 1.0 { pmt } else { -pmt };
    let eff_has_pos = c0 > 0.0 || c_mid > 0.0 || cn > 0.0;
    let eff_has_neg = c0 < 0.0 || c_mid < 0.0 || cn < 0.0;
    if !eff_has_pos || !eff_has_neg {
        return Err(ExcelError::Num);
    }

    let max_exponent = nper.clamp(1.0, RATE_MAX_EXPONENT_CAP);
    let root = solve_rate_root(guess, max_exponent, |rate| {
        eval_tvm_objective(nper, c0, pmt, cn, rate)
    })?;
    if root != 0.0
        && nper.max(1.0) * root.abs() < 1e-12
        && let Some(ev_zero) = eval_tvm_objective(nper, c0, pmt, cn, 0.0)
        && ev_zero.f_val == 0.0
    {
        return Ok(0.0);
    }
    Ok(root)
}

/// Positional parameter definitions for `PMT`.
static PMT_PARAMS: &[ParameterDef] = &[
    ParameterDef::required(
        "rate",
        "The interest rate per period for the loan.",
        ParamKind::Scalar,
        ParamType::Number,
    ),
    ParameterDef::required(
        "nper",
        "The total number of payment periods for the loan.",
        ParamKind::Scalar,
        ParamType::Number,
    ),
    ParameterDef::required(
        "pv",
        "The present value, or the total amount that a series of future payments is worth now.",
        ParamKind::Scalar,
        ParamType::Number,
    ),
    ParameterDef::with_default(
        "fv",
        "The future value, or cash balance you want after the last payment is made.",
        ParamKind::Scalar,
        ParamType::Number,
        CellValue::Number(0.0),
    ),
    ParameterDef::with_default(
        "type",
        "The integer 0 or 1 indicating when payments are due (0 = end, 1 = beginning).",
        ParamKind::Scalar,
        ParamType::Number,
        CellValue::Number(0.0),
    ),
];

/// `PMT(rate, nper, pv, [fv], [type])`: Calculates the payment for a loan based on constant payments and a constant interest rate.
#[derive(Debug, Default, Clone, Copy)]
pub struct PmtFunction;

impl ExcelFunction for PmtFunction {
    fn name(&self) -> &'static str {
        "PMT"
    }

    fn category(&self) -> FunctionCategory {
        FunctionCategory::Financial
    }

    fn parameters(&self) -> &'static [ParameterDef] {
        PMT_PARAMS
    }

    fn return_type(&self) -> Option<ValueType> {
        Some(ValueType::Number)
    }

    fn variadic_rule(&self) -> VariadicRule {
        VariadicRule::None
    }

    fn evaluate(
        &self,
        args: &[FunctionArg<'_>],
        _ctx: &dyn EvalContext,
    ) -> Result<CellValue, FunctionError> {
        let [rate_arg, nper_arg, pv_arg] = require_args(self, args)?;
        let eval = || {
            let rate = scalar_number(rate_arg)?;
            let nper = scalar_number(nper_arg)?;
            let pv = scalar_number(pv_arg)?;
            let fv = optional_scalar_number(args, 3, 0.0)?;
            let type_f = optional_scalar_number(args, 4, 0.0)?;
            let annuity_type = parse_annuity_type(type_f)?;
            calculate_pmt(rate, nper, pv, fv, annuity_type)
        };

        match eval() {
            Ok(val) => Ok(CellValue::number(val)),
            Err(e) => Ok(CellValue::Error(e)),
        }
    }
}

/// Positional parameter definitions for `PV`.
static PV_PARAMS: &[ParameterDef] = &[
    ParameterDef::required(
        "rate",
        "The interest rate per period.",
        ParamKind::Scalar,
        ParamType::Number,
    ),
    ParameterDef::required(
        "nper",
        "The total number of payment periods in an annuity.",
        ParamKind::Scalar,
        ParamType::Number,
    ),
    ParameterDef::required(
        "pmt",
        "The payment made each period.",
        ParamKind::Scalar,
        ParamType::Number,
    ),
    ParameterDef::with_default(
        "fv",
        "The future value, or cash balance you want after the last payment is made.",
        ParamKind::Scalar,
        ParamType::Number,
        CellValue::Number(0.0),
    ),
    ParameterDef::with_default(
        "type",
        "The integer 0 or 1 indicating when payments are due (0 = end, 1 = beginning).",
        ParamKind::Scalar,
        ParamType::Number,
        CellValue::Number(0.0),
    ),
];

/// `PV(rate, nper, pmt, [fv], [type])`: Calculates the present value of a loan or investment based on a constant interest rate.
#[derive(Debug, Default, Clone, Copy)]
pub struct PvFunction;

impl ExcelFunction for PvFunction {
    fn name(&self) -> &'static str {
        "PV"
    }

    fn category(&self) -> FunctionCategory {
        FunctionCategory::Financial
    }

    fn parameters(&self) -> &'static [ParameterDef] {
        PV_PARAMS
    }

    fn return_type(&self) -> Option<ValueType> {
        Some(ValueType::Number)
    }

    fn variadic_rule(&self) -> VariadicRule {
        VariadicRule::None
    }

    fn evaluate(
        &self,
        args: &[FunctionArg<'_>],
        _ctx: &dyn EvalContext,
    ) -> Result<CellValue, FunctionError> {
        let [rate_arg, nper_arg, pmt_arg] = require_args(self, args)?;
        let eval = || {
            let rate = scalar_number(rate_arg)?;
            let nper = scalar_number(nper_arg)?;
            let pmt = scalar_number(pmt_arg)?;
            let fv = optional_scalar_number(args, 3, 0.0)?;
            let type_f = optional_scalar_number(args, 4, 0.0)?;
            let annuity_type = parse_annuity_type(type_f)?;
            calculate_pv(rate, nper, pmt, fv, annuity_type)
        };

        match eval() {
            Ok(val) => Ok(CellValue::number(val)),
            Err(e) => Ok(CellValue::Error(e)),
        }
    }
}

/// Positional parameter definitions for `FV`.
static FV_PARAMS: &[ParameterDef] = &[
    ParameterDef::required(
        "rate",
        "The interest rate per period.",
        ParamKind::Scalar,
        ParamType::Number,
    ),
    ParameterDef::required(
        "nper",
        "The total number of payment periods in an annuity.",
        ParamKind::Scalar,
        ParamType::Number,
    ),
    ParameterDef::required(
        "pmt",
        "The payment made each period.",
        ParamKind::Scalar,
        ParamType::Number,
    ),
    ParameterDef::with_default(
        "pv",
        "The present value, or lump-sum amount that a series of future payments is worth now.",
        ParamKind::Scalar,
        ParamType::Number,
        CellValue::Number(0.0),
    ),
    ParameterDef::with_default(
        "type",
        "The integer 0 or 1 indicating when payments are due (0 = end, 1 = beginning).",
        ParamKind::Scalar,
        ParamType::Number,
        CellValue::Number(0.0),
    ),
];

/// `FV(rate, nper, pmt, [pv], [type])`: Calculates the future value of an investment based on a constant interest rate.
#[derive(Debug, Default, Clone, Copy)]
pub struct FvFunction;

impl ExcelFunction for FvFunction {
    fn name(&self) -> &'static str {
        "FV"
    }

    fn category(&self) -> FunctionCategory {
        FunctionCategory::Financial
    }

    fn parameters(&self) -> &'static [ParameterDef] {
        FV_PARAMS
    }

    fn return_type(&self) -> Option<ValueType> {
        Some(ValueType::Number)
    }

    fn variadic_rule(&self) -> VariadicRule {
        VariadicRule::None
    }

    fn evaluate(
        &self,
        args: &[FunctionArg<'_>],
        _ctx: &dyn EvalContext,
    ) -> Result<CellValue, FunctionError> {
        let [rate_arg, nper_arg, pmt_arg] = require_args(self, args)?;
        let eval = || {
            let rate = scalar_number(rate_arg)?;
            let nper = scalar_number(nper_arg)?;
            let pmt = scalar_number(pmt_arg)?;
            let pv = optional_scalar_number(args, 3, 0.0)?;
            let type_f = optional_scalar_number(args, 4, 0.0)?;
            let annuity_type = parse_annuity_type(type_f)?;
            calculate_fv(rate, nper, pmt, pv, annuity_type)
        };

        match eval() {
            Ok(val) => Ok(CellValue::number(val)),
            Err(e) => Ok(CellValue::Error(e)),
        }
    }
}

/// Positional parameter definitions for `NPER`.
static NPER_PARAMS: &[ParameterDef] = &[
    ParameterDef::required(
        "rate",
        "The interest rate per period.",
        ParamKind::Scalar,
        ParamType::Number,
    ),
    ParameterDef::required(
        "pmt",
        "The payment made each period.",
        ParamKind::Scalar,
        ParamType::Number,
    ),
    ParameterDef::required(
        "pv",
        "The present value, or lump-sum amount that a series of future payments is worth now.",
        ParamKind::Scalar,
        ParamType::Number,
    ),
    ParameterDef::with_default(
        "fv",
        "The future value, or cash balance you want after the last payment is made.",
        ParamKind::Scalar,
        ParamType::Number,
        CellValue::Number(0.0),
    ),
    ParameterDef::with_default(
        "type",
        "The integer 0 or 1 indicating when payments are due (0 = end, 1 = beginning).",
        ParamKind::Scalar,
        ParamType::Number,
        CellValue::Number(0.0),
    ),
];

/// `NPER(rate, pmt, pv, [fv], [type])`: Calculates the number of periods for an investment based on periodic, constant payments and a constant interest rate.
#[derive(Debug, Default, Clone, Copy)]
pub struct NperFunction;

impl ExcelFunction for NperFunction {
    fn name(&self) -> &'static str {
        "NPER"
    }

    fn category(&self) -> FunctionCategory {
        FunctionCategory::Financial
    }

    fn parameters(&self) -> &'static [ParameterDef] {
        NPER_PARAMS
    }

    fn return_type(&self) -> Option<ValueType> {
        Some(ValueType::Number)
    }

    fn variadic_rule(&self) -> VariadicRule {
        VariadicRule::None
    }

    fn evaluate(
        &self,
        args: &[FunctionArg<'_>],
        _ctx: &dyn EvalContext,
    ) -> Result<CellValue, FunctionError> {
        let [rate_arg, pmt_arg, pv_arg] = require_args(self, args)?;
        let eval = || {
            let rate = scalar_number(rate_arg)?;
            let pmt = scalar_number(pmt_arg)?;
            let pv = scalar_number(pv_arg)?;
            let fv = optional_scalar_number(args, 3, 0.0)?;
            let type_f = optional_scalar_number(args, 4, 0.0)?;
            let annuity_type = parse_annuity_type(type_f)?;
            calculate_nper(rate, pmt, pv, fv, annuity_type)
        };

        match eval() {
            Ok(val) => Ok(CellValue::number(val)),
            Err(e) => Ok(CellValue::Error(e)),
        }
    }
}

/// Positional parameter definitions for `RATE`.
static RATE_PARAMS: &[ParameterDef] = &[
    ParameterDef::required(
        "nper",
        "The total number of payment periods in an annuity.",
        ParamKind::Scalar,
        ParamType::Number,
    ),
    ParameterDef::required(
        "pmt",
        "The payment made each period.",
        ParamKind::Scalar,
        ParamType::Number,
    ),
    ParameterDef::required(
        "pv",
        "The present value, or lump-sum amount that a series of future payments is worth now.",
        ParamKind::Scalar,
        ParamType::Number,
    ),
    ParameterDef::with_default(
        "fv",
        "The future value, or cash balance you want after the last payment is made.",
        ParamKind::Scalar,
        ParamType::Number,
        CellValue::Number(0.0),
    ),
    ParameterDef::with_default(
        "type",
        "The integer 0 or 1 indicating when payments are due (0 = end, 1 = beginning).",
        ParamKind::Scalar,
        ParamType::Number,
        CellValue::Number(0.0),
    ),
    ParameterDef::with_default(
        "guess",
        "Your guess for what the rate will be.",
        ParamKind::Scalar,
        ParamType::Number,
        CellValue::Number(0.10),
    ),
];

/// `RATE(nper, pmt, pv, [fv], [type], [guess])`: Calculates the interest rate per period of an annuity.
#[derive(Debug, Default, Clone, Copy)]
pub struct RateFunction;

impl ExcelFunction for RateFunction {
    fn name(&self) -> &'static str {
        "RATE"
    }

    fn category(&self) -> FunctionCategory {
        FunctionCategory::Financial
    }

    fn parameters(&self) -> &'static [ParameterDef] {
        RATE_PARAMS
    }

    fn return_type(&self) -> Option<ValueType> {
        Some(ValueType::Number)
    }

    fn variadic_rule(&self) -> VariadicRule {
        VariadicRule::None
    }

    fn evaluate(
        &self,
        args: &[FunctionArg<'_>],
        _ctx: &dyn EvalContext,
    ) -> Result<CellValue, FunctionError> {
        let [nper_arg, pmt_arg, pv_arg] = require_args(self, args)?;
        let eval = || {
            let nper = scalar_number(nper_arg)?;
            let pmt = scalar_number(pmt_arg)?;
            let pv = scalar_number(pv_arg)?;
            let fv = optional_scalar_number(args, 3, 0.0)?;
            let type_f = optional_scalar_number(args, 4, 0.0)?;
            let guess = optional_scalar_number(args, 5, 0.10)?;
            let annuity_type = parse_annuity_type(type_f)?;
            calculate_rate(nper, pmt, pv, fv, annuity_type, guess)
        };

        match eval() {
            Ok(val) => Ok(CellValue::number(val)),
            Err(e) => Ok(CellValue::Error(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        AnnuityType, calculate_fv, calculate_nper, calculate_pmt, calculate_pv, calculate_rate,
        eval_tvm_objective, parse_annuity_type,
    };
    use crate::value::ExcelError;

    #[test]
    fn parse_annuity_type_accepts_binary_integers_only() {
        assert_eq!(parse_annuity_type(0.0), Ok(AnnuityType::End));
        assert_eq!(parse_annuity_type(-0.0), Ok(AnnuityType::End));
        assert_eq!(parse_annuity_type(1.0), Ok(AnnuityType::Beginning));

        for bad in [
            -1.0,
            2.0,
            0.5,
            1.5,
            f64::NAN,
            f64::INFINITY,
            f64::NEG_INFINITY,
        ] {
            assert_eq!(parse_annuity_type(bad), Err(ExcelError::Num));
        }
    }

    #[test]
    fn calculate_pmt_rejects_non_finite_inputs_and_overflow() -> Result<(), ExcelError> {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                calculate_pmt(bad, 10.0, 1000.0, 0.0, AnnuityType::End),
                Err(ExcelError::Num)
            );
            assert_eq!(
                calculate_pmt(0.0, bad, 1000.0, 0.0, AnnuityType::End),
                Err(ExcelError::Num)
            );
            assert_eq!(
                calculate_pmt(0.0, 10.0, bad, 0.0, AnnuityType::End),
                Err(ExcelError::Num)
            );
            assert_eq!(
                calculate_pmt(0.0, 10.0, 1000.0, bad, AnnuityType::End),
                Err(ExcelError::Num)
            );
        }

        // Zero-rate pv + fv overflow when true pmt overflows f64 fails, while finite true pmt succeeds
        assert_eq!(
            calculate_pmt(0.0, 1.0, 1e308, 1e308, AnnuityType::End),
            Err(ExcelError::Num)
        );
        let pmt_zero_rate_huge = calculate_pmt(0.0, 10.0, 1e308, 1e308, AnnuityType::End)?;
        assert!((pmt_zero_rate_huge - (-2e307)).abs() <= 1e-12 * 2e307);

        // Zero principal/future value normalizes -0.0 to +0.0
        let zero_pmt = calculate_pmt(0.0, 10.0, 0.0, 0.0, AnnuityType::End)?;
        assert_eq!(zero_pmt.to_bits(), 0.0_f64.to_bits());
        Ok(())
    }

    #[test]
    fn calculate_pmt_large_nper_and_tiny_rate_conditioning() -> Result<(), ExcelError> {
        // Large positive u = nper * ln(1 + rate) -> perpetuity limit
        let pmt_pos_u = calculate_pmt(0.1, 10_000.0, -1000.0, 0.0, AnnuityType::End)?;
        assert!((pmt_pos_u - 100.0).abs() <= 1e-12 * 100.0);

        // Large negative u = nper * ln(1 + rate)
        let pmt_neg_u = calculate_pmt(-0.1, 10_000.0, -1000.0, 500.0, AnnuityType::End)?;
        assert!((pmt_neg_u - (-50.0)).abs() <= 1e-12 * 50.0);

        // Tiny rate avoids (1 + r)^n - 1 cancellation
        let pmt_tiny = calculate_pmt(1e-12, 360.0, -10_000.0, 0.0, AnnuityType::End)?;
        let expected_tiny = 27.777_777_782_791_667;
        assert!((pmt_tiny - expected_tiny).abs() <= 1e-12 * expected_tiny);

        // Huge rate with Beginning timing avoids 1 + rate overflow / subnormal underflow
        let pmt_huge_beg = calculate_pmt(1e308, 5.0, -1000.0, 0.0, AnnuityType::Beginning)?;
        assert!((pmt_huge_beg - 1000.0).abs() <= 1e-12 * 1000.0);
        Ok(())
    }

    #[test]
    fn calculate_pv_and_fv_accuracy_zero_short_circuit_and_bounds() -> Result<(), ExcelError> {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                calculate_pv(bad, 10.0, -100.0, 0.0, AnnuityType::End),
                Err(ExcelError::Num)
            );
            assert_eq!(
                calculate_pv(0.05, bad, -100.0, 0.0, AnnuityType::End),
                Err(ExcelError::Num)
            );
            assert_eq!(
                calculate_pv(0.05, 10.0, bad, 0.0, AnnuityType::End),
                Err(ExcelError::Num)
            );
            assert_eq!(
                calculate_pv(0.05, 10.0, -100.0, bad, AnnuityType::End),
                Err(ExcelError::Num)
            );
            assert_eq!(
                calculate_fv(bad, 10.0, -100.0, 0.0, AnnuityType::End),
                Err(ExcelError::Num)
            );
            assert_eq!(
                calculate_fv(0.05, bad, -100.0, 0.0, AnnuityType::End),
                Err(ExcelError::Num)
            );
            assert_eq!(
                calculate_fv(0.05, 10.0, bad, 0.0, AnnuityType::End),
                Err(ExcelError::Num)
            );
            assert_eq!(
                calculate_fv(0.05, 10.0, -100.0, bad, AnnuityType::End),
                Err(ExcelError::Num)
            );
        }

        // Large nper limits
        let pv_perp = calculate_pv(0.1, 10_000.0, -100.0, 0.0, AnnuityType::End)?;
        assert!((pv_perp - 1000.0).abs() <= 1e-12 * 1000.0);
        let fv_lim = calculate_fv(-0.1, 10_000.0, -100.0, 0.0, AnnuityType::End)?;
        assert!((fv_lim - 1000.0).abs() <= 1e-12 * 1000.0);

        // Zero cash-flow short-circuit avoids 0.0 * inf = NaN
        let pv_zero = calculate_pv(-0.1, 10_000.0, 0.0, 0.0, AnnuityType::End)?;
        assert_eq!(pv_zero.to_bits(), 0.0_f64.to_bits());
        let fv_zero = calculate_fv(0.1, 10_000.0, 0.0, 0.0, AnnuityType::End)?;
        assert_eq!(fv_zero.to_bits(), 0.0_f64.to_bits());

        // Non-zero overflow returns #NUM!
        assert_eq!(
            calculate_pv(-0.1, 10_000.0, 100.0, 0.0, AnnuityType::End),
            Err(ExcelError::Num)
        );
        assert_eq!(
            calculate_fv(0.1, 10_000.0, 0.0, -100.0, AnnuityType::End),
            Err(ExcelError::Num)
        );

        // Tiny rates avoid cancellation
        let pv_tiny = calculate_pv(1e-12, 360.0, -100.0, 0.0, AnnuityType::End)?;
        assert!((pv_tiny - 35_999.999_993_502).abs() <= 1e-12 * 36_000.0);
        let fv_tiny = calculate_fv(1e-12, 360.0, -100.0, 0.0, AnnuityType::End)?;
        assert!((fv_tiny - 36_000.000_006_462).abs() <= 1e-12 * 36_000.0);

        // Huge rate with Beginning timing
        let pv_huge_beg = calculate_pv(1e308, 5.0, -100.0, 0.0, AnnuityType::Beginning)?;
        assert!((pv_huge_beg - 100.0).abs() <= 1e-12 * 100.0);
        Ok(())
    }

    #[test]
    fn calculate_nper_conditioning_and_error_taxonomy() -> Result<(), ExcelError> {
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                calculate_nper(bad, -100.0, 1000.0, 0.0, AnnuityType::End),
                Err(ExcelError::Num)
            );
            assert_eq!(
                calculate_nper(0.05, bad, 1000.0, 0.0, AnnuityType::End),
                Err(ExcelError::Num)
            );
            assert_eq!(
                calculate_nper(0.05, -100.0, bad, 0.0, AnnuityType::End),
                Err(ExcelError::Num)
            );
            assert_eq!(
                calculate_nper(0.05, -100.0, 1000.0, bad, AnnuityType::End),
                Err(ExcelError::Num)
            );
        }

        // Zero-rate error taxonomy: pmt == 0 -> #DIV/0!, including all zeros
        assert_eq!(
            calculate_nper(0.0, 0.0, 0.0, 0.0, AnnuityType::End),
            Err(ExcelError::Div0)
        );
        assert_eq!(
            calculate_nper(0.0, 0.0, 1000.0, -1000.0, AnnuityType::End),
            Err(ExcelError::Div0)
        );
        // Tiny non-zero pmt overflowing at rate == 0 -> #NUM!, not #DIV/0!
        assert_eq!(
            calculate_nper(0.0, 1e-300, 1e308, 0.0, AnnuityType::End),
            Err(ExcelError::Num)
        );

        // Unique nper = 0 when pv + fv == 0 and den != 0
        let n_zero = calculate_nper(0.1, -200.0, 1000.0, -1000.0, AnnuityType::End)?;
        assert_eq!(n_zero.to_bits(), 0.0_f64.to_bits());

        // Indeterminate num == den == 0 and perpetuity den == 0 -> #NUM!
        assert_eq!(
            calculate_nper(0.1, -100.0, 1000.0, -1000.0, AnnuityType::End),
            Err(ExcelError::Num)
        );
        assert_eq!(
            calculate_nper(0.1, -100.0, 1000.0, 0.0, AnnuityType::End),
            Err(ExcelError::Num)
        );
        assert_eq!(
            calculate_nper(0.1, 0.0, 0.0, 0.0, AnnuityType::End),
            Err(ExcelError::Num)
        );

        // Tiny rate accuracy
        let n_tiny = calculate_nper(1e-12, -100.0, 1000.0, 0.0, AnnuityType::End)?;
        let expected_tiny = 10.000_000_000_055_001;
        assert!((n_tiny - expected_tiny).abs() <= 1e-12 * expected_tiny);

        // Extreme equal-magnitude cash flows do not spuriously overflow
        let n_huge = calculate_nper(0.1, -2e307, 1e308, 0.0, AnnuityType::End)?;
        let n_ref = calculate_nper(0.1, -200.0, 1000.0, 0.0, AnnuityType::End)?;
        assert!((n_huge - n_ref).abs() <= 1e-12 * n_ref);

        let n_huge_zero_rate = calculate_nper(0.0, -1e308, 1e308, 1e308, AnnuityType::End)?;
        assert!((n_huge_zero_rate - 2.0).abs() <= 1e-12);

        // Zero-rate canceling pv + fv == 0 with extreme |pv| / |pmt| > 2^1074 returns exact +0.0
        let n_zero_rate_cancel = calculate_nper(0.0, 1e-200, 1e200, -1e200, AnnuityType::End)?;
        assert_eq!(n_zero_rate_cancel.to_bits(), 0.0_f64.to_bits());

        // High-rate (`rate > 1.0`) overflow-rescaling & Beginning-timing cancellation immunity
        let n_high_beg_one = calculate_nper(1e16, -1.0, 1.0, 0.0, AnnuityType::Beginning)?;
        assert!((n_high_beg_one - 1.0).abs() <= 1e-12);

        let n_high_beg_zero = calculate_nper(1e16, -1.0, 1.0, -1.0, AnnuityType::Beginning)?;
        assert_eq!(n_high_beg_zero.to_bits(), 0.0_f64.to_bits());

        let n_high_beg_half = calculate_nper(1e16, -1.0, 1.0, -0.5, AnnuityType::Beginning)?;
        let expected_high_beg_half = (0.5e16_f64 + 1.0).ln() / 1e16_f64.ln_1p();
        assert!((n_high_beg_half - expected_high_beg_half).abs() <= 1e-12 * expected_high_beg_half);

        let n_extreme_rate_beg = calculate_nper(1e308, -1.0, -0.5, 1.0, AnnuityType::Beginning)?;
        let expected_extreme = (4.0_f64 / 3.0).ln() / 1e308_f64.ln_1p();
        assert!((n_extreme_rate_beg - expected_extreme).abs() <= 1e-12 * expected_extreme);
        let pv_rt = calculate_pv(1e308, n_extreme_rate_beg, -1.0, 1.0, AnnuityType::Beginning)?;
        assert!((pv_rt - (-0.5)).abs() <= 1e-12);
        let pmt_rt = calculate_pmt(1e308, n_extreme_rate_beg, -0.5, 1.0, AnnuityType::Beginning)?;
        assert!((pmt_rt - (-1.0)).abs() <= 1e-12);

        let n_extreme_rate_end = calculate_nper(1e308, -1.0, -0.5, 1.0, AnnuityType::End)?;
        let expected_extreme_end = (1.0_f64 / 0.5).ln() / 1e308_f64.ln_1p();
        assert!((n_extreme_rate_end - expected_extreme_end).abs() <= 1e-12 * expected_extreme_end);
        let pv_rt_end = calculate_pv(1e308, n_extreme_rate_end, -1.0, 1.0, AnnuityType::End)?;
        assert!((pv_rt_end - (-0.5)).abs() <= 1e-12);

        // Lump-sum (pmt == 0) extreme |fv / pv| > 2^1074 avoids premature scale-flush underflow
        let n_lump_neg = calculate_nper(0.1, 0.0, -1e200, 1e-200, AnnuityType::End)?;
        let expected_lump_neg = -400.0 * 10.0_f64.ln() / 0.1_f64.ln_1p();
        assert!((n_lump_neg - expected_lump_neg).abs() <= 1e-12 * expected_lump_neg.abs());
        let n_lump_pos = calculate_nper(0.1, 0.0, -1e-200, 1e200, AnnuityType::End)?;
        assert!((n_lump_pos - (-expected_lump_neg)).abs() <= 1e-12 * expected_lump_neg.abs());
        let n_lump_zero = calculate_nper(0.1, 0.0, -1e308, 1e308, AnnuityType::End)?;
        assert_eq!(n_lump_zero.to_bits(), 0.0_f64.to_bits());
        assert_eq!(
            calculate_nper(0.1, 0.0, -1000.0, -1000.0, AnnuityType::End),
            Err(ExcelError::Num)
        );
        assert_eq!(
            calculate_nper(0.1, 0.0, 0.0, 1000.0, AnnuityType::End),
            Err(ExcelError::Num)
        );
        Ok(())
    }

    #[test]
    fn eval_tvm_objective_derivatives_match_finite_differences() -> Result<(), &'static str> {
        let cases = [
            // (nper, c0, pmt, cn, rate)
            // Standard nper > 1 outside Taylor window (u_b1 <= 1.0 and u_c1 <= 1.0)
            (10.0, 800.0, -100.0, -50.0, 0.05),
            (10.0, 700.0, -100.0, 50.0, 0.05),
            (10.0, 0.0, -100.0, 1000.0, 0.05),
            (10.0, 800.0, -100.0, -50.0, -0.05),
            (10.0, 700.0, -100.0, 50.0, -0.05),
            (10.0, 0.0, -100.0, 50.0, -0.5),
            // Inside Taylor window (both sides of 0, including nper near 1.0)
            (10.0, 999.0, -100.0, -100.0, 1e-6),
            (10.0, 899.0, -100.0, 0.0, 1e-6),
            (10.0, 999.0, -100.0, -100.0, -1e-6),
            (10.0, 899.0, -100.0, 0.0, -1e-6),
            (1.000_01, 100.0, -100.0, -100.0, 1e-6),
            (1.000_01, 100.0, -100.0, -100.0, -1e-6),
            (0.999_99, 100.0, -100.0, -100.0, 1e-6),
            (0.999_99, 100.0, -100.0, -100.0, -1e-6),
            // Fractional 0 < nper < 1: u_b1 <= 1.0, u_b1 > 1.0, u_c1 <= 1.0, u_c1 > 1.0, and Taylor
            (0.5, 48.0, -100.0, -100.0, 0.04),
            (0.5, -52.0, -100.0, 0.0, 0.04),
            (0.5, -1.0, -100.0, 0.0, 100.0),
            (0.5, -1.0, -100.0, 50.0, 100.0),
            (0.5, 48.0, -100.0, -100.0, -0.04),
            (0.5, -52.0, -100.0, 0.0, -0.04),
            (0.5, 48.0, -100.0, -100.0, -0.95),
            (0.5, 0.0, -100.0, 50.0, -0.95),
            (0.5, 50.0, -100.0, -100.0, 1e-6),
            (0.5, -50.0, -100.0, 0.0, -1e-6),
        ];

        for (nper, c0, pmt, cn, rate) in cases {
            let h = 1e-7 * (1.0 + rate);
            let ev =
                eval_tvm_objective(nper, c0, pmt, cn, rate).ok_or("expected valid evaluation")?;
            let analytic = ev.f_deriv.ok_or("expected finite derivative")?;
            let f_plus = eval_tvm_objective(nper, c0, pmt, cn, rate + h)
                .ok_or("expected valid r+h")?
                .f_val;
            let f_minus = eval_tvm_objective(nper, c0, pmt, cn, rate - h)
                .ok_or("expected valid r-h")?
                .f_val;
            let fd = (f_plus - f_minus) / (2.0 * h);
            let scale = analytic.abs().max(fd.abs()).max(1e-12);
            assert!(
                (analytic - fd).abs() <= 1e-6 * scale,
                "derivative mismatch for nper={nper}, c0={c0}, pmt={pmt}, cn={cn}, rate={rate}: analytic={analytic}, fd={fd}"
            );
        }
        Ok(())
    }

    #[test]
    fn calculate_rate_fast_paths_general_solver_and_rejections() -> Result<(), ExcelError> {
        // Fast path 1: nper == 1
        let r_1_end = calculate_rate(1.0, 0.0, -1000.0, 1100.0, AnnuityType::End, 0.10)?;
        assert!((r_1_end - 0.10).abs() < 1e-14);
        let r_1_near = calculate_rate(1.0, 0.0, -1000.0, 1000.001, AnnuityType::End, 0.10)?;
        assert!((r_1_near - 1e-6).abs() < 1e-14);
        let r_1_beg = calculate_rate(1.0, -100.0, -100.0, 220.0, AnnuityType::Beginning, 0.10)?;
        assert!((r_1_beg - 0.10).abs() < 1e-14);
        assert_eq!(
            calculate_rate(1.0, -100.0, 0.0, 100.0, AnnuityType::End, 0.10),
            Err(ExcelError::Num)
        );
        assert_eq!(
            calculate_rate(1.0, -100.0, 100.0, 0.0, AnnuityType::Beginning, 0.10),
            Err(ExcelError::Num)
        );

        // Fast path 2: pmt == 0
        let r_lump = calculate_rate(10.0, 0.0, -1000.0, 2000.0, AnnuityType::End, 0.10)?;
        let expected_lump = 2.0_f64.powf(0.1) - 1.0;
        assert!((r_lump - expected_lump).abs() <= 1e-14);
        let r_lump_zero = calculate_rate(10.0, 0.0, -1000.0, 1000.0, AnnuityType::End, 0.10)?;
        assert_eq!(r_lump_zero.to_bits(), 0.0_f64.to_bits());
        let r_lump_near = calculate_rate(10.0, 0.0, -1000.0, 1000.001, AnnuityType::End, 0.10)?;
        let expected_near = ((1e-6_f64).ln_1p() / 10.0).exp_m1();
        assert!((r_lump_near - expected_near).abs() <= 1e-15);

        // Lump-sum (pmt == 0) extreme |fv / pv| > 2^1074 avoids premature scale-flush underflow
        let r_lump_huge_neg = calculate_rate(1000.0, 0.0, -1e200, 1e-200, AnnuityType::End, 0.10)?;
        let expected_lump_huge_neg = (-0.4 * 10.0_f64.ln()).exp_m1();
        assert!(
            (r_lump_huge_neg - expected_lump_huge_neg).abs()
                <= 1e-12 * expected_lump_huge_neg.abs()
        );
        let r_lump_huge_pos = calculate_rate(1000.0, 0.0, -1e-200, 1e200, AnnuityType::End, 0.10)?;
        let expected_lump_huge_pos = (0.4 * 10.0_f64.ln()).exp_m1();
        assert!(
            (r_lump_huge_pos - expected_lump_huge_pos).abs()
                <= 1e-12 * expected_lump_huge_pos.abs()
        );
        let r_n1_lump_extreme = calculate_rate(1.0, 0.0, -1e-200, 1e100, AnnuityType::End, 0.10)?;
        assert!((r_n1_lump_extreme - 1e300).abs() <= 1e-12 * 1e300);
        let r_n1_lump_zero = calculate_rate(1.0, 0.0, -1e308, 1e308, AnnuityType::End, 0.10)?;
        assert_eq!(r_n1_lump_zero.to_bits(), 0.0_f64.to_bits());

        // Extreme nper tiny-rate polish accuracy and no silent bad-residual acceptance
        let r_1e12_small = calculate_rate(1e12, -100.0, 5e13, 0.0, AnnuityType::End, 0.10)?;
        let pv_1e12_small = calculate_pv(r_1e12_small, 1e12, -100.0, 0.0, AnnuityType::End)?;
        assert!(
            (pv_1e12_small - 5e13).abs() <= 1e-12 * 5e13,
            "RATE(1e12, -100, 5e13)={r_1e12_small} gave PV={pv_1e12_small}"
        );
        if let Ok(r_1e15_neg) = calculate_rate(1e15, -100.0, 2e17, 0.0, AnnuityType::End, 0.10) {
            let pv_1e15_neg = calculate_pv(r_1e15_neg, 1e15, -100.0, 0.0, AnnuityType::End)?;
            assert!(
                (pv_1e15_neg - 2e17).abs() <= 1e-10 * 2e17,
                "RATE(1e15, -100, 2e17)={r_1e15_neg} silently accepted bad PV={pv_1e15_neg}"
            );
        }

        // General solver: difficult guess, huge nper, fractional nper, multi-root, extreme scales
        let r_zero_hard = calculate_rate(10.0, -100.0, 1000.0, 0.0, AnnuityType::End, -0.999)?;
        assert_eq!(r_zero_hard.to_bits(), 0.0_f64.to_bits());

        // Multi-root with roots at 0.0 and 0.5 preserves guess affinity
        let r_zero_and_pos_high =
            calculate_rate(2.0, -2500.0, 1000.0, 4000.0, AnnuityType::End, 0.6)?;
        assert!((r_zero_and_pos_high - 0.5).abs() <= 1e-12);
        let r_zero_and_pos_low =
            calculate_rate(2.0, -2500.0, 1000.0, 4000.0, AnnuityType::End, -0.05)?;
        assert_eq!(r_zero_and_pos_low.to_bits(), 0.0_f64.to_bits());

        // Tiny non-zero root recovers accurately without false zero snapping
        let pmt_tiny = calculate_pmt(1e-12, 360.0, -10_000.0, 0.0, AnnuityType::End)?;
        let r_tiny_back = calculate_rate(360.0, pmt_tiny, -10_000.0, 0.0, AnnuityType::End, 0.01)?;
        assert!((r_tiny_back - 1e-12).abs() <= 1e-14);

        for n in [10_000.0, 1e12] {
            let r_perp = calculate_rate(n, -100.0, 1000.0, 0.0, AnnuityType::End, 0.05)?;
            assert!((r_perp - 0.10).abs() <= 1e-12);
        }

        // Multi-root guess affinity: roots at 0.10 and 0.20
        let r_low = calculate_rate(2.0, 2300.0, -1000.0, -3620.0, AnnuityType::End, 0.05)?;
        assert!((r_low - 0.10).abs() <= 1e-12);
        let r_high = calculate_rate(2.0, 2300.0, -1000.0, -3620.0, AnnuityType::End, 0.25)?;
        assert!((r_high - 0.20).abs() <= 1e-12);

        // Extreme cash flow magnitudes
        let r_huge = calculate_rate(
            10.0,
            -1.627_453_948_825_115e249,
            1e250,
            0.0,
            AnnuityType::End,
            0.10,
        )?;
        assert!((r_huge - 0.10).abs() <= 1e-12);
        let r_tiny = calculate_rate(
            10.0,
            -1.627_453_948_825_115e-251,
            1e-250,
            0.0,
            AnnuityType::End,
            0.10,
        )?;
        assert!((r_tiny - 0.10).abs() <= 1e-12);

        // Rootless same-period-canceling Beginning & near-nper=1 End cases
        for (nper, pmt, pv, fv, annuity_type, guess) in [
            (2.0, -100.0, 100.0, 0.0, AnnuityType::Beginning, 0.10),
            (10.0, -100.0, 100.0, 0.0, AnnuityType::Beginning, 0.10),
            (10.0, -100.0, 100.0, -50.0, AnnuityType::Beginning, 0.10),
            (0.5, -100.0, 100.0, 0.0, AnnuityType::Beginning, 0.10),
            (2.0, -100.0, 100.0, 0.0, AnnuityType::Beginning, 1e20),
            (1.000_01, -100.0, 0.0, 100.0, AnnuityType::End, 0.10),
            (
                1.000_000_000_000_000_2,
                -100.0,
                0.0,
                100.0,
                AnnuityType::End,
                0.10,
            ),
            (
                0.999_999_999_999_999_9,
                -100.0,
                0.0,
                100.0,
                AnnuityType::End,
                0.10,
            ),
        ] {
            assert_eq!(
                calculate_rate(nper, pmt, pv, fv, annuity_type, guess),
                Err(ExcelError::Num),
                "expected #NUM! for rootless ({nper}, {pmt}, {pv}, {fv}, {annuity_type:?}, {guess})"
            );
        }

        // Valid Beginning with pv + pmt == 0 under extreme high guesses
        let r_beg_pos = calculate_rate(10.0, -100.0, 100.0, 1000.0, AnnuityType::Beginning, 1e10)?;
        assert!((r_beg_pos - 0.021_001_695_148_480_437).abs() <= 1e-12);
        let r_beg_neg = calculate_rate(10.0, -100.0, 100.0, 50.0, AnnuityType::Beginning, 1e10)?;
        assert!((r_beg_neg - (-0.666_655_372_782_285_9)).abs() <= 1e-12);

        // Valid high-rate Beginning accuracy (including u_b1 > 1.0 branch on nper = 0.5)
        let pv_hi_1 = 100.000_001_f64;
        let expected_hi_1 = 100.0 / (pv_hi_1 - 100.0) - 1.0;
        let r_hi_1 = calculate_rate(2.0, -100.0, pv_hi_1, 0.0, AnnuityType::Beginning, 0.10)?;
        assert!((r_hi_1 - expected_hi_1).abs() <= 1e-12 * expected_hi_1);

        let pv_hi_2 = 100.000_000_000_1_f64;
        let expected_hi_2 = 100.0 / (pv_hi_2 - 100.0) - 1.0;
        let r_hi_2 = calculate_rate(2.0, -100.0, pv_hi_2, 0.0, AnnuityType::Beginning, 0.10)?;
        assert!((r_hi_2 - expected_hi_2).abs() <= 1e-12 * expected_hi_2);

        // Exact dyadic high-rate Beginning input (zero decimal rounding in pv + pmt)
        let pv_dyadic = 100.0 + 2.0_f64.powi(-33);
        let expected_dyadic = 100.0 * 2.0_f64.powi(33) - 1.0;
        let r_dyadic = calculate_rate(2.0, -100.0, pv_dyadic, 0.0, AnnuityType::Beginning, 0.10)?;
        assert!((r_dyadic - expected_dyadic).abs() <= 1e-12 * expected_dyadic);

        // High-rate fractional nper = 0.5 Beginning: c0 - pmt / (sqrt(1 + r) + 1) = 0
        let pv_frac_hi = 99.999_999_f64;
        let c0_frac_hi = pv_frac_hi - 100.0;
        let q_frac_hi = -100.0 / c0_frac_hi - 1.0;
        let expected_frac_hi = q_frac_hi * q_frac_hi - 1.0;
        let r_frac_hi = calculate_rate(0.5, -100.0, pv_frac_hi, 0.0, AnnuityType::Beginning, 0.10)?;
        assert!((r_frac_hi - expected_frac_hi).abs() <= 1e-12 * expected_frac_hi);

        // Rootless and invalid domain inputs
        assert_eq!(
            calculate_rate(0.0, -100.0, 1000.0, 0.0, AnnuityType::End, 0.10),
            Err(ExcelError::Num)
        );
        assert_eq!(
            calculate_rate(-5.0, -100.0, 1000.0, 0.0, AnnuityType::End, 0.10),
            Err(ExcelError::Num)
        );
        assert_eq!(
            calculate_rate(10.0, -100.0, 1000.0, 0.0, AnnuityType::End, -1.0),
            Err(ExcelError::Num)
        );
        assert_eq!(
            calculate_rate(10.0, -100.0, 1000.0, 0.0, AnnuityType::End, -1.5),
            Err(ExcelError::Num)
        );
        assert_eq!(
            calculate_rate(10.0, 0.0, 0.0, 0.0, AnnuityType::End, 0.10),
            Err(ExcelError::Num)
        );
        assert_eq!(
            calculate_rate(2.0, 0.0, -1000.0, 0.0, AnnuityType::End, 0.10),
            Err(ExcelError::Num)
        );
        assert_eq!(
            calculate_rate(10.0, -100.0, 0.0, 50.0, AnnuityType::End, 0.10),
            Err(ExcelError::Num)
        );
        Ok(())
    }

    #[test]
    fn tvm_quintet_round_trip_identities() -> Result<(), ExcelError> {
        // (rate, nper, pv, fv, annuity_type)
        let scenarios = [
            // Standard 30-year monthly mortgage
            (0.06 / 12.0, 360.0, 300_000.0, 0.0, AnnuityType::End),
            // 10-year semi-annual bond pricing / YTM
            (0.04, 20.0, -920.0, 1000.0, AnnuityType::End),
            // Lease (annuity due, type = 1) with residual value
            (
                0.05 / 12.0,
                60.0,
                50_000.0,
                -15_000.0,
                AnnuityType::Beginning,
            ),
            // Negative rate scenario
            (-0.02, 12.0, 10_000.0, -2_000.0, AnnuityType::End),
            // Negative rate annuity due
            (-0.015, 24.0, 25_000.0, 0.0, AnnuityType::Beginning),
            // Zero interest rate
            (0.0, 12.0, 12_000.0, -3_000.0, AnnuityType::End),
            // Fractional 0 < nper < 1
            (0.08, 0.5, 1000.0, 0.0, AnnuityType::End),
            (0.08, 0.5, 1000.0, 0.0, AnnuityType::Beginning),
        ];

        for (rate, nper, pv, fv, annuity_type) in scenarios {
            let pmt = calculate_pmt(rate, nper, pv, fv, annuity_type)?;
            let pv_back = calculate_pv(rate, nper, pmt, fv, annuity_type)?;
            let fv_back = calculate_fv(rate, nper, pmt, pv, annuity_type)?;
            let nper_back = calculate_nper(rate, pmt, pv, fv, annuity_type)?;
            let rate_back = calculate_rate(nper, pmt, pv, fv, annuity_type, 0.10)?;

            let tol_pv = 1e-12 * pv.abs().max(1.0);
            let tol_fv = 1e-12 * fv.abs().max(pv.abs()).max(1.0);
            let tol_nper = 1e-12 * nper.abs().max(1.0);
            let tol_rate = 1e-12 * rate.abs().max(1.0);

            assert!(
                (pv_back - pv).abs() <= tol_pv,
                "PV round-trip failed for rate={rate}, nper={nper}, type={annuity_type:?}: expected {pv}, got {pv_back}"
            );
            assert!(
                (fv_back - fv).abs() <= tol_fv,
                "FV round-trip failed for rate={rate}, nper={nper}, type={annuity_type:?}: expected {fv}, got {fv_back}"
            );
            assert!(
                (nper_back - nper).abs() <= tol_nper,
                "NPER round-trip failed for rate={rate}, nper={nper}, type={annuity_type:?}: expected {nper}, got {nper_back}"
            );
            assert!(
                (rate_back - rate).abs() <= tol_rate,
                "RATE round-trip failed for rate={rate}, nper={nper}, type={annuity_type:?}: expected {rate}, got {rate_back}"
            );
        }
        Ok(())
    }
}
