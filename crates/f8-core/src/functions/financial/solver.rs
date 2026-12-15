use crate::value::{ExcelError, normalize_zero};

const MAX_NEWTON_ITERS: usize = 64;
const MAX_BRENT_ITERS: usize = 160;
const MAX_POLISH_ITERS: usize = 4;
const STEP_TOLERANCE: f64 = 1e-11;
const RESIDUAL_TOLERANCE: f64 = 1e-11;
const MAX_UNBRACKETED_ULP_TOLERANCE: f64 = 1e-3;
const DERIVATIVE_TOLERANCE: f64 = 1e-14;
const BRENT_LOG_TOLERANCE: f64 = 1e-14;
const INITIAL_LOG_STEP: f64 = 1e-4;
const LOG_STEP_GROWTH: f64 = 1.25;
const MAX_LOG_STEP: f64 = 32.0;
const LOG_MIN: f64 = -36.73;
const LOG_MAX: f64 = 709.78;

/// Gauge-normalized objective evaluation at a candidate discount rate `rate > -1.0`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ObjectiveEval {
    /// Objective value preserving exact sign of NPV across `(-1.0, +inf)`.
    pub(crate) f_val: f64,
    /// Exact derivative of `f_val` with respect to `rate` when finite.
    pub(crate) f_deriv: Option<f64>,
    /// Condition sum `sum(|cf_i| * weight_i) > 0.0` under the same gauge factor as `f_val`.
    pub(crate) mag_sum: f64,
}

impl ObjectiveEval {
    pub(crate) fn normalized_residual(self) -> f64 {
        self.f_val.abs() / self.mag_sum
    }
}

/// Scales cash flows by an exact power of two so `max(|cf|)` lands in `[0.5, 1.0]`.
///
/// Power-of-two scaling preserves IEEE-754 mantissa bits verbatim while preventing overflow
/// and underflow for extreme cash-flow magnitudes (`1e-300` to `1e308`).
pub(crate) fn normalize_cash_flow_scale(values: &mut [f64]) {
    let max_abs = values.iter().fold(0.0_f64, |acc, v| acc.max(v.abs()));
    if max_abs == 0.0 || !max_abs.is_finite() {
        return;
    }
    for _ in 0..2 {
        let cur_max = values.iter().fold(0.0_f64, |acc, v| acc.max(v.abs()));
        if (0.5..=1.0).contains(&cur_max) {
            break;
        }
        let exp = cur_max.log2().floor() as i32 + 1;
        let shift = (-exp).clamp(-1022, 1023);
        let factor = 2.0_f64.powi(shift);
        for v in values.iter_mut() {
            *v *= factor;
        }
    }
}

fn rate_from_log(x: f64) -> Option<f64> {
    if !x.is_finite() {
        return None;
    }
    let r = x.exp_m1();
    (r.is_finite() && r > -1.0).then_some(r)
}

fn effective_residual_tolerance(rate: f64, max_exponent: f64) -> f64 {
    let log_mag = rate.ln_1p().abs().max(1.0);
    RESIDUAL_TOLERANCE.max(max_exponent * 16.0 * f64::EPSILON * log_mag)
}

/// Returns `Some(df)` when `ev.f_deriv` is finite and non-degenerate relative to the
/// dimensionless log-rate slope scale `ev.mag_sum / (1 + rate)`.
fn has_usable_derivative(rate: f64, ev: ObjectiveEval) -> Option<f64> {
    let df = ev.f_deriv?;
    let log_slope = df.abs() * (1.0 + rate);
    (df.is_finite() && log_slope >= DERIVATIVE_TOLERANCE * ev.mag_sum).then_some(df)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RootContext {
    Unbracketed,
    ConvergedBracket,
}

/// Checks whether `ev.normalized_residual()` lies within floating-point root tolerance,
/// accounting for `1 + rate` ULP cancellation when `rate` approaches `-1.0`.
fn residual_within_tolerance(
    rate: f64,
    ev: ObjectiveEval,
    max_exponent: f64,
    context: RootContext,
) -> bool {
    let base_tol = effective_residual_tolerance(rate, max_exponent);
    let rate_ulp = f64::EPSILON * rate.abs();
    let raw_ulp_tol = ev
        .f_deriv
        .map_or(0.0, |df| (df.abs() * 16.0 * rate_ulp) / ev.mag_sum);
    let ulp_tol = match context {
        RootContext::ConvergedBracket => raw_ulp_tol,
        RootContext::Unbracketed => raw_ulp_tol.min(MAX_UNBRACKETED_ULP_TOLERANCE),
    };
    ev.normalized_residual() <= base_tol.max(ulp_tol)
}

/// Applies up to `MAX_POLISH_ITERS` safeguarded rate-space Newton polish steps while each
/// step stays within `bounds` (and within `max_step` when specified) and strictly reduces
/// `normalized_residual()`.
fn polish_root_candidate<F>(
    mut r_cand: f64,
    mut ev_cand: ObjectiveEval,
    bounds: Option<(f64, f64)>,
    max_step: Option<f64>,
    eval: &F,
) -> (f64, ObjectiveEval)
where
    F: Fn(f64) -> Option<ObjectiveEval>,
{
    for _ in 0..MAX_POLISH_ITERS {
        if ev_cand.f_val == 0.0 {
            break;
        }
        let Some(df) = has_usable_derivative(r_cand, ev_cand) else {
            break;
        };
        let step = ev_cand.f_val / df;
        if !step.is_finite() {
            break;
        }
        if let Some(limit) = max_step
            && step.abs() > limit
        {
            break;
        }
        let r_polish = r_cand - step;
        if !r_polish.is_finite() || r_polish <= -1.0 {
            break;
        }
        if let Some((lo, hi)) = bounds
            && (r_polish < lo || r_polish > hi)
        {
            break;
        }
        let Some(ev_polish) = eval(r_polish) else {
            break;
        };
        if ev_polish.normalized_residual() < ev_cand.normalized_residual() {
            r_cand = r_polish;
            ev_cand = ev_polish;
        } else {
            break;
        }
    }
    (r_cand, ev_cand)
}

fn has_opposite_sign(a: f64, b: f64) -> bool {
    (a > 0.0 && b < 0.0) || (a < 0.0 && b > 0.0)
}

fn update_tightest_bracket(
    bracket: &mut Option<(f64, f64, f64, f64)>,
    prev_r: f64,
    prev_f: f64,
    curr_r: f64,
    curr_f: f64,
) {
    if !has_opposite_sign(prev_f, curr_f) || prev_r == curr_r {
        return;
    }
    let (lo, f_lo, hi, f_hi) = if prev_r < curr_r {
        (prev_r, prev_f, curr_r, curr_f)
    } else {
        (curr_r, curr_f, prev_r, prev_f)
    };
    let should_replace = match *bracket {
        None => true,
        Some((old_lo, _, old_hi, _)) => (hi - lo) < (old_hi - old_lo),
    };
    if should_replace {
        *bracket = Some((lo, f_lo, hi, f_hi));
    }
}

/// Unified root finder for `IRR`, `XIRR`, and `RATE`:
/// 1. Safeguarded Newton-Raphson from `guess` (preserving local multi-root `guess` affinity).
/// 2. Local outward bracket expansion in `x = ln(1 + rate)` around `ln(1 + guess)` plus Brent's method.
pub(crate) fn solve_rate_root<F>(guess: f64, max_exponent: f64, eval: F) -> Result<f64, ExcelError>
where
    F: Fn(f64) -> Option<ObjectiveEval>,
{
    let mut rate = guess;
    let mut bracket: Option<(f64, f64, f64, f64)> = None;
    let mut prev_sample: Option<(f64, f64)> = None;

    for _ in 0..MAX_NEWTON_ITERS {
        let Some(ev) = eval(rate) else {
            break;
        };

        if ev.f_val == 0.0 {
            return Ok(normalize_zero(rate));
        }

        if let Some((prev_r, prev_f)) = prev_sample {
            update_tightest_bracket(&mut bracket, prev_r, prev_f, rate, ev.f_val);
        }
        prev_sample = Some((rate, ev.f_val));

        let Some(df) = has_usable_derivative(rate, ev) else {
            break;
        };

        let delta = ev.f_val / df;
        if !delta.is_finite() {
            break;
        }

        let next_rate = rate - delta;
        if !next_rate.is_finite() || next_rate <= -1.0 {
            break;
        }

        if let Some((lo, f_lo, hi, f_hi)) = bracket
            && !(next_rate > lo && next_rate < hi)
        {
            return solve_brent_from_rates(lo, f_lo, hi, f_hi, max_exponent, &eval);
        }

        let step_limit = (STEP_TOLERANCE * (1.0 + next_rate)).max(4.0 * f64::EPSILON);
        if delta.abs() <= step_limit
            && let Some(ev_next) = eval(next_rate)
        {
            if ev_next.f_val == 0.0 {
                return Ok(normalize_zero(next_rate));
            }
            update_tightest_bracket(&mut bracket, rate, ev.f_val, next_rate, ev_next.f_val);

            let bounds = bracket.map(|(lo, _, hi, _)| (lo, hi));
            let (best_rate, ev_best) =
                polish_root_candidate(next_rate, ev_next, bounds, Some(step_limit), &eval);
            if residual_within_tolerance(best_rate, ev_best, max_exponent, RootContext::Unbracketed)
            {
                return Ok(normalize_zero(best_rate));
            }
        }

        rate = next_rate;
    }

    if let Some((lo, f_lo, hi, f_hi)) = bracket {
        return solve_brent_from_rates(lo, f_lo, hi, f_hi, max_exponent, &eval);
    }

    expand_and_solve_from_guess(guess, max_exponent, &eval)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FrontierDirection {
    Left,
    Right,
}

enum FrontierStep {
    Advanced,
    ExactRoot(f64),
    Bracket {
        r_lo: f64,
        f_lo: f64,
        r_hi: f64,
        f_hi: f64,
    },
}

struct FrontierArm {
    x: f64,
    r: f64,
    f: f64,
    step: f64,
    bound: f64,
    dir: FrontierDirection,
    active: bool,
}

impl FrontierArm {
    fn new(x0: f64, r0: f64, f0: f64, bound: f64, dir: FrontierDirection) -> Self {
        let active = match dir {
            FrontierDirection::Left => x0 > bound,
            FrontierDirection::Right => x0 < bound,
        };
        Self {
            x: x0,
            r: r0,
            f: f0,
            step: INITIAL_LOG_STEP,
            bound,
            dir,
            active,
        }
    }

    fn distance_from(&self, x0: f64) -> f64 {
        (self.x - x0).abs()
    }

    fn step_once<F>(&mut self, eval: &F) -> FrontierStep
    where
        F: Fn(f64) -> Option<ObjectiveEval>,
    {
        if !self.active {
            return FrontierStep::Advanced;
        }
        let local_cap = 0.02 + 0.10 * self.x.abs();
        let dx = self.step.min(local_cap);
        self.step = (self.step * LOG_STEP_GROWTH).min(MAX_LOG_STEP);

        let (next_x, progressed, hit_bound) = match self.dir {
            FrontierDirection::Left => {
                let nx = (self.x - dx).max(self.bound);
                (nx, nx < self.x, nx <= self.bound)
            }
            FrontierDirection::Right => {
                let nx = (self.x + dx).min(self.bound);
                (nx, nx > self.x, nx >= self.bound)
            }
        };

        if !progressed {
            self.active = false;
            return FrontierStep::Advanced;
        }
        if hit_bound {
            self.active = false;
        }

        let Some(next_r) = rate_from_log(next_x) else {
            self.active = false;
            return FrontierStep::Advanced;
        };
        let Some(ev_next) = eval(next_r) else {
            self.active = false;
            return FrontierStep::Advanced;
        };
        if ev_next.f_val == 0.0 {
            self.active = false;
            return FrontierStep::ExactRoot(next_r);
        }

        if has_opposite_sign(self.f, ev_next.f_val) {
            self.active = false;
            let (r_lo, f_lo, r_hi, f_hi) = if next_r < self.r {
                (next_r, ev_next.f_val, self.r, self.f)
            } else {
                (self.r, self.f, next_r, ev_next.f_val)
            };
            return FrontierStep::Bracket {
                r_lo,
                f_lo,
                r_hi,
                f_hi,
            };
        }

        self.x = next_x;
        self.r = next_r;
        self.f = ev_next.f_val;
        FrontierStep::Advanced
    }
}

/// Expands symmetrically outward from `x0 = ln(1 + guess)` in log-space, advancing whichever
/// active frontier is closer to `x0` while decelerating smoothly near `x = 0` so narrow
/// multi-root intervals are never skipped even from extreme guesses.
fn expand_and_solve_from_guess<F>(
    guess: f64,
    max_exponent: f64,
    eval: &F,
) -> Result<f64, ExcelError>
where
    F: Fn(f64) -> Option<ObjectiveEval>,
{
    let x0 = guess.ln_1p();
    if !x0.is_finite() {
        return Err(ExcelError::Num);
    }

    let Some(ev0) = eval(guess) else {
        return Err(ExcelError::Num);
    };
    if ev0.f_val == 0.0 {
        return Ok(normalize_zero(guess));
    }

    let mut left = FrontierArm::new(
        x0,
        guess,
        ev0.f_val,
        LOG_MIN.min(x0),
        FrontierDirection::Left,
    );
    let mut right = FrontierArm::new(
        x0,
        guess,
        ev0.f_val,
        LOG_MAX.max(x0),
        FrontierDirection::Right,
    );

    while left.active || right.active {
        let step_left = if left.active && right.active {
            left.distance_from(x0) <= right.distance_from(x0)
        } else {
            left.active
        };

        let (primary, secondary) = if step_left {
            (&mut left, &mut right)
        } else {
            (&mut right, &mut left)
        };

        let found_root = match primary.step_once(eval) {
            FrontierStep::Advanced => continue,
            FrontierStep::ExactRoot(r) => r,
            FrontierStep::Bracket {
                r_lo,
                f_lo,
                r_hi,
                f_hi,
            } => solve_brent_from_rates(r_lo, f_lo, r_hi, f_hi, max_exponent, eval)?,
        };

        let found_dist = (found_root.ln_1p() - x0).abs();
        while secondary.active && secondary.distance_from(x0) < found_dist {
            match secondary.step_once(eval) {
                FrontierStep::Advanced => {}
                FrontierStep::ExactRoot(alt_r) => {
                    if (alt_r.ln_1p() - x0).abs() < found_dist {
                        return Ok(normalize_zero(alt_r));
                    }
                    break;
                }
                FrontierStep::Bracket {
                    r_lo,
                    f_lo,
                    r_hi,
                    f_hi,
                } => {
                    if let Ok(alt_r) =
                        solve_brent_from_rates(r_lo, f_lo, r_hi, f_hi, max_exponent, eval)
                        && (alt_r.ln_1p() - x0).abs() < found_dist
                    {
                        return Ok(normalize_zero(alt_r));
                    }
                    break;
                }
            }
        }

        return Ok(normalize_zero(found_root));
    }

    Err(ExcelError::Num)
}

/// Solves a sign-change bracket `[r_lo, r_hi]` using Brent's method in `x = ln(1 + r)` space
/// followed by a safeguarded rate-space Newton polish step.
fn solve_brent_from_rates<F>(
    r_lo: f64,
    f_lo_orig: f64,
    r_hi: f64,
    f_hi_orig: f64,
    max_exponent: f64,
    eval: &F,
) -> Result<f64, ExcelError>
where
    F: Fn(f64) -> Option<ObjectiveEval>,
{
    if f_lo_orig == 0.0 {
        return Ok(normalize_zero(r_lo));
    }
    if f_hi_orig == 0.0 {
        return Ok(normalize_zero(r_hi));
    }
    if !has_opposite_sign(f_lo_orig, f_hi_orig) {
        return Err(ExcelError::Num);
    }

    let x_lo = r_lo.ln_1p();
    let x_hi = r_hi.ln_1p();
    if !x_lo.is_finite() || !x_hi.is_finite() {
        return Err(ExcelError::Num);
    }

    let bound_lo = r_lo.min(r_hi);
    let bound_hi = r_lo.max(r_hi);

    // Handle 1-ULP round-trip boundary shifts between `r` and `r.ln_1p().exp_m1()`.
    let (mut a, mut fa) = match rate_from_log(x_lo).and_then(eval) {
        Some(ev) if ev.f_val == 0.0 => return Ok(normalize_zero(r_lo)),
        Some(ev) if has_opposite_sign(ev.f_val, f_lo_orig) => {
            return finalize_root_candidate(
                r_lo,
                bound_lo,
                bound_hi,
                max_exponent,
                RootContext::ConvergedBracket,
                eval,
            );
        }
        Some(ev) => (x_lo, ev.f_val),
        None => (x_lo, f_lo_orig),
    };

    let (mut b, mut fb) = match rate_from_log(x_hi).and_then(eval) {
        Some(ev) if ev.f_val == 0.0 => return Ok(normalize_zero(r_hi)),
        Some(ev) if has_opposite_sign(ev.f_val, f_hi_orig) => {
            return finalize_root_candidate(
                r_hi,
                bound_lo,
                bound_hi,
                max_exponent,
                RootContext::ConvergedBracket,
                eval,
            );
        }
        Some(ev) => (x_hi, ev.f_val),
        None => (x_hi, f_hi_orig),
    };

    if !has_opposite_sign(fa, fb) {
        return Err(ExcelError::Num);
    }

    let mut c = a;
    let mut fc = fa;
    let mut d = b - a;
    let mut e = d;
    let mut context = RootContext::Unbracketed;

    for _ in 0..MAX_BRENT_ITERS {
        if (fb > 0.0) == (fc > 0.0) {
            c = a;
            fc = fa;
            d = b - a;
            e = d;
        }

        if fc.abs() < fb.abs() {
            a = b;
            b = c;
            c = a;
            fa = fb;
            fb = fc;
            fc = fa;
        }

        let r_b = b.exp_m1();
        let dx_ulp = (f64::EPSILON * r_b.abs().max(0.5)) / (1.0 + r_b);
        let tol = 2.0 * f64::EPSILON * b.abs() + 0.5 * BRENT_LOG_TOLERANCE.max(dx_ulp);
        let m = 0.5 * (c - b);
        if m.abs() <= tol || fb == 0.0 {
            context = RootContext::ConvergedBracket;
            break;
        }

        if e.abs() >= tol && fa.abs() > fb.abs() {
            let s = fb / fa;
            let (mut p, mut q) = if (a - c).abs() <= f64::EPSILON {
                (2.0 * m * s, 1.0 - s)
            } else {
                let q_iqi = fa / fc;
                let r_iqi = fb / fc;
                (
                    s * (2.0 * m * q_iqi * (q_iqi - r_iqi) - (b - a) * (r_iqi - 1.0)),
                    (q_iqi - 1.0) * (r_iqi - 1.0) * (s - 1.0),
                )
            };

            if p > 0.0 {
                q = -q;
            } else {
                p = -p;
            }

            let bound_m = 3.0 * m * q - (tol * q).abs();
            let bound_e = (e * q).abs();
            if 2.0 * p < bound_m.min(bound_e) {
                e = d;
                d = p / q;
            } else {
                d = m;
                e = m;
            }
        } else {
            d = m;
            e = m;
        }

        a = b;
        fa = fb;
        if d.abs() > tol {
            b += d;
        } else if m > 0.0 {
            b += tol;
        } else {
            b -= tol;
        }

        let Some(r_b) = rate_from_log(b) else {
            return Err(ExcelError::Num);
        };
        let Some(ev_b) = eval(r_b) else {
            return Err(ExcelError::Num);
        };
        fb = ev_b.f_val;
    }

    let r_cand = rate_from_log(b).unwrap_or(if f_lo_orig.abs() <= f_hi_orig.abs() {
        r_lo
    } else {
        r_hi
    });
    finalize_root_candidate(r_cand, bound_lo, bound_hi, max_exponent, context, eval)
}

fn finalize_root_candidate<F>(
    r_cand: f64,
    bound_lo: f64,
    bound_hi: f64,
    max_exponent: f64,
    context: RootContext,
    eval: &F,
) -> Result<f64, ExcelError>
where
    F: Fn(f64) -> Option<ObjectiveEval>,
{
    let r_clamped = r_cand.clamp(bound_lo, bound_hi);
    let Some(ev_cand) = eval(r_clamped) else {
        return Err(ExcelError::Num);
    };
    let (best_r, ev_best) =
        polish_root_candidate(r_clamped, ev_cand, Some((bound_lo, bound_hi)), None, eval);

    if residual_within_tolerance(best_r, ev_best, max_exponent, context) {
        Ok(normalize_zero(best_r))
    } else {
        Err(ExcelError::Num)
    }
}
