//! **Private.** When each stream's next request arrives. A steady stream is a Poisson process:
//! exponential gaps at one rate, drawn exactly as the simulator always has. A shaped stream moves
//! its rate over the run: a ramp or a spike is a non-homogeneous Poisson process, drawn by
//! thinning (Lewis and Shedler: draw at the peak rate, keep a candidate with probability
//! `rate(t) / peak`), and bursty arrivals are a two-state Markov-modulated Poisson process
//! (MMPP-2) that alternates between a burst rate and a lull rate with exponential sojourns. All
//! draws come from the stream's own seeded generator, so a run is repeatable.

use std::time::Duration;

use kaanal_core::Dist;
use rand::RngExt;
use rand_chacha::ChaCha8Rng;

/// How a stream's rate moves over a run, as a multiplier on its `rate_per_s`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum Shape {
    /// The rate never changes: a homogeneous Poisson stream.
    #[default]
    Steady,
    /// A straight line from `from` times the rate at the start of the run to `to` times it at the end.
    Ramp {
        /// Multiplier at time 0.
        from: f64,
        /// Multiplier at the end of the run.
        to: f64,
    },
    /// The rate, except `factor` times it from `at` for `hold`.
    Spike {
        /// When the spike starts.
        at: Duration,
        /// How long it lasts.
        hold: Duration,
        /// The multiplier during the spike.
        factor: f64,
    },
    /// An MMPP-2 whose long-run mean is the rate: bursts `factor` times faster than lulls, with
    /// exponential sojourns of mean `high` (burst) and `low` (lull).
    Bursty {
        /// Burst rate over lull rate.
        factor: f64,
        /// Mean burst length.
        high: Duration,
        /// Mean lull length.
        low: Duration,
    },
}

impl Shape {
    /// Whether the numbers make a run the engine can draw: finite multipliers in `0..=100` (not a
    /// ramp that is 0 throughout), a spike factor of at least 1, spans of 1 ms to 1 h.
    ///
    /// # Errors
    /// A message naming the field.
    pub fn validate(&self) -> Result<(), String> {
        let factor = |name: &str, v: f64, lo: f64| {
            if v.is_finite() && (lo..=100.0).contains(&v) {
                Ok(())
            } else {
                Err(format!(
                    "shape {name} must be between {lo} and 100 (got {v})"
                ))
            }
        };
        let span = |name: &str, d: Duration| {
            if (Duration::from_millis(1)..=Duration::from_hours(1)).contains(&d) {
                Ok(())
            } else {
                Err(format!(
                    "shape {name} must be between 1ms and 1h (got {d:?})"
                ))
            }
        };
        match *self {
            Shape::Steady => Ok(()),
            Shape::Ramp { from, to } => {
                factor("from", from, 0.0)?;
                factor("to", to, 0.0)?;
                if from == 0.0 && to == 0.0 {
                    return Err("shape from and to cannot both be 0".into());
                }
                Ok(())
            }
            Shape::Spike {
                hold, factor: f, ..
            } => {
                span("hold", hold)?;
                factor("factor", f, 1.0)
            }
            Shape::Bursty {
                factor: f,
                high,
                low,
            } => {
                factor("factor", f, 1.0)?;
                span("high", high)?;
                span("low", low)
            }
        }
    }

    /// The largest multiplier the rate reaches: what a size check must plan for.
    #[must_use]
    pub fn peak(&self) -> f64 {
        match *self {
            Shape::Steady => 1.0,
            Shape::Ramp { from, to } => from.max(to),
            Shape::Spike { factor, .. } => factor.max(1.0),
            Shape::Bursty { factor, high, low } => Self::bursty_levels(factor, high, low).0,
        }
    }

    /// `(burst multiplier, lull multiplier)` of an MMPP-2 whose mean multiplier is 1: with the
    /// fraction `p` of time in a burst, `lull * (1 - p) + burst * p = 1` and `burst = factor * lull`.
    fn bursty_levels(factor: f64, high: Duration, low: Duration) -> (f64, f64) {
        let p = high.as_secs_f64() / (high.as_secs_f64() + low.as_secs_f64());
        let lull = 1.0 / (1.0 - p + p * factor);
        (factor * lull, lull)
    }

    /// The mean multiplier over `from..to` seconds of a run of `total` seconds: the closed form
    /// for a ramp and a spike, 1 for a steady stream and for bursty arrivals (their long-run
    /// mean, by construction). What a report compares the measured rate with.
    #[must_use]
    pub fn mean_over(&self, from: f64, to: f64, total: f64) -> f64 {
        if to <= from {
            return 1.0;
        }
        match *self {
            Shape::Steady | Shape::Bursty { .. } => 1.0,
            Shape::Ramp { .. } => {
                // the line is exact at its two ends, so its mean is the value at the midpoint
                self.at(f64::midpoint(from, to), total)
            }
            Shape::Spike { at, hold, factor } => {
                let (s, e) = (
                    at.as_secs_f64().max(from),
                    (at + hold).as_secs_f64().min(to),
                );
                let inside = (e - s).max(0.0);
                (inside * factor + (to - from - inside)) / (to - from)
            }
        }
    }

    /// The multiplier at `t` seconds into a run of `total` seconds (a ramp and a spike only).
    fn at(&self, t: f64, total: f64) -> f64 {
        match *self {
            Shape::Ramp { from, to } => from + (to - from) * (t / total).clamp(0.0, 1.0),
            Shape::Spike { at, hold, factor } => {
                let (s, e) = (at.as_secs_f64(), (at + hold).as_secs_f64());
                if (s..e).contains(&t) { factor } else { 1.0 }
            }
            Shape::Steady | Shape::Bursty { .. } => 1.0,
        }
    }
}

/// **Private.** Nanoseconds as seconds. Validated durations stay under a year (3.2e16 ns), where
/// an `f64` still resolves a few nanoseconds: far below any service time.
#[expect(
    clippy::cast_precision_loss,
    reason = "a run is at most a year of nanoseconds; f64 resolves a few ns there"
)]
fn to_secs(ns: u64) -> f64 {
    ns as f64 / 1e9
}

/// **Private.** Seconds as nanoseconds, never below zero (a float that rounds to a negative is 0).
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to zero below, and a run is at most a year of nanoseconds"
)]
fn to_ns(s: f64) -> u64 {
    (s * 1e9).max(0.0) as u64
}

/// **Private.** `Exp(rate)` from one uniform draw: `1 - u` is in `(0, 1]`, so `ln` never sees 0.
fn exp_s(rng: &mut ChaCha8Rng, rate: f64) -> f64 {
    let u: f64 = rng.random();
    -(1.0_f64 - u).ln() / rate
}

/// **Private.** The MMPP state: which level it is in and when that sojourn ends (seconds).
struct Modulator {
    /// `(burst, lull)` rates in requests a second.
    rates: (f64, f64),
    /// Mean sojourn in seconds, `(burst, lull)`.
    means: (f64, f64),
    in_burst: bool,
    until: f64,
}

/// **Private.** How the next gap is drawn.
enum Process {
    /// Exponential gaps at a fixed rate.
    Steady(Dist),
    /// Thinning against the peak rate.
    Thinned {
        shape: Shape,
        rate: f64,
        peak: f64,
        total: f64,
    },
    /// An MMPP-2.
    Bursty(Modulator),
}

/// **Private.** One stream's arrival process, its RNG and its request counter.
pub(crate) struct Arrivals {
    /// Seeded from `(seed, "arrivals", endpoint_key)`.
    rng: ChaCha8Rng,
    process: Process,
    /// Next request counter.
    pub(crate) n: u64,
}

impl Arrivals {
    /// A stream at `rate` requests a second moving as `shape` over a run of `total`.
    pub(crate) fn new(mut rng: ChaCha8Rng, rate: f64, shape: Shape, total: Duration) -> Self {
        let process = match shape {
            Shape::Steady => Process::Steady(Dist::Exp {
                mean: Duration::from_secs_f64(1.0 / rate),
            }),
            Shape::Ramp { .. } | Shape::Spike { .. } => Process::Thinned {
                shape,
                rate,
                peak: rate * shape.peak(),
                total: total.as_secs_f64(),
            },
            Shape::Bursty { factor, high, low } => {
                let (hi, lo) = Shape::bursty_levels(factor, high, low);
                let means = (high.as_secs_f64(), low.as_secs_f64());
                // start in the stationary distribution, so the mean holds from time 0
                let in_burst = rng.random::<f64>() < means.0 / (means.0 + means.1);
                let mean = if in_burst { means.0 } else { means.1 };
                let until = exp_s(&mut rng, 1.0 / mean);
                Process::Bursty(Modulator {
                    rates: (rate * hi, rate * lo),
                    means,
                    in_burst,
                    until,
                })
            }
        };
        Self { rng, process, n: 0 }
    }

    /// The next arrival after `base` (nanoseconds), or `None` when it would be at or after `end`.
    /// `Err` is a clock overflow.
    pub(crate) fn next(&mut self, base: u64, end: u64) -> Result<Option<u64>, ()> {
        let ns = to_ns;
        match &mut self.process {
            Process::Steady(gap) => {
                let g = u64::try_from(gap.sample(&mut self.rng).as_nanos()).map_err(|_| ())?;
                let at = base.checked_add(g).ok_or(())?;
                Ok((at < end).then_some(at))
            }
            Process::Thinned {
                shape,
                rate,
                peak,
                total,
            } => {
                let mut t = to_secs(base);
                loop {
                    t += exp_s(&mut self.rng, *peak);
                    if ns(t) >= end {
                        return Ok(None);
                    }
                    if self.rng.random::<f64>() * *peak < *rate * shape.at(t, *total) {
                        return Ok(Some(ns(t).max(base)));
                    }
                }
            }
            Process::Bursty(m) => {
                let mut t = to_secs(base);
                loop {
                    let rate = if m.in_burst { m.rates.0 } else { m.rates.1 };
                    let candidate = t + exp_s(&mut self.rng, rate);
                    if candidate < m.until {
                        return Ok((ns(candidate) < end).then_some(ns(candidate).max(base)));
                    }
                    // the sojourn ends first: switch level (the gap is memoryless, so redraw)
                    t = m.until;
                    if ns(t) >= end {
                        return Ok(None);
                    }
                    m.in_burst = !m.in_burst;
                    let mean = if m.in_burst { m.means.0 } else { m.means.1 };
                    m.until = t + exp_s(&mut self.rng, 1.0 / mean);
                }
            }
        }
    }
}
