//! `shape:` of a traffic profile: how the rate moves during a run. The profile's `rps` is the
//! rate at multiplier 1 and the shape is a multiplier on it over simulated time, so a profile
//! without a shape is the steady Poisson stream it always was.

use super::{Deserialize, Duration, JsonSchema, Located, keys};

/// Largest multiplier a shape may ask for (a ramp end, a spike or a burst factor).
pub const MAX_FACTOR: f64 = 100.0;
/// Shortest spike hold, and shortest mean burst or lull: below it a run spends its time on switches.
pub const MIN_SPAN: Duration = Duration::from_millis(1);
/// Longest mean burst or lull and longest spike hold.
pub const MAX_SPAN: Duration = Duration::from_secs(3600);

/// How the arrival rate of a profile moves over the run (a multiplier on `rps`).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ShapeConfig {
    /// The rate climbs (or falls) in a straight line from `from` times `rps` at the start of the
    /// run to `to` times `rps` at its end. Arrivals stay Poisson at each instant.
    Ramp {
        /// The multiplier at the start (0 to 100).
        from: f64,
        /// The multiplier at the end (0 to 100; not both 0).
        to: f64,
    },
    /// The rate is `rps` except for `hold` from `at`, when it is `factor` times `rps`.
    Spike {
        /// Simulated time the spike starts, from the start of the run.
        #[serde(with = "humantime_serde")]
        #[schemars(schema_with = "crate::schema::duration_text")]
        at: Duration,
        /// How long the spike lasts (1ms to 1h).
        #[serde(with = "humantime_serde")]
        #[schemars(schema_with = "crate::schema::duration_text")]
        hold: Duration,
        /// The multiplier during the spike (1 to 100).
        factor: f64,
    },
    /// Bursty arrivals: a two-state Markov-modulated Poisson process (MMPP). The stream
    /// alternates between a burst and a lull whose lengths are exponential with means `high` and
    /// `low`; the burst rate is `factor` times the lull rate, and both are scaled so the long-run
    /// average stays `rps`. Same mean load as a steady stream, with queues that fill in bursts.
    Bursty {
        /// How many times faster a burst is than a lull (1 to 100).
        factor: f64,
        /// Mean length of a burst (1ms to 1h).
        #[serde(with = "humantime_serde")]
        #[schemars(schema_with = "crate::schema::duration_text")]
        high: Duration,
        /// Mean length of a lull (1ms to 1h).
        #[serde(with = "humantime_serde")]
        #[schemars(schema_with = "crate::schema::duration_text")]
        low: Duration,
    },
}

/// What serde cannot place in a shape: ranges, finite numbers and spans, each at its own key under
/// `traffic.NAME.shape`.
pub(super) fn check_shape(name: &str, s: &ShapeConfig) -> Result<(), Located> {
    let at = |k: &str| keys(&["traffic", name, "shape", k]);
    let fail = |k: &str, m: &str| Err(Located::at_value(at(k), m.to_string()));
    let factor_ok = |v: f64, lo: f64| v.is_finite() && (lo..=MAX_FACTOR).contains(&v);
    let span_ok = |d: Duration| (MIN_SPAN..=MAX_SPAN).contains(&d);
    match *s {
        ShapeConfig::Ramp { from, to } => {
            if !factor_ok(from, 0.0) {
                return fail("from", "from must be between 0 and 100");
            }
            if !factor_ok(to, 0.0) {
                return fail("to", "to must be between 0 and 100");
            }
            if from == 0.0 && to == 0.0 {
                return fail(
                    "to",
                    "from and to cannot both be 0: the run would have no load",
                );
            }
        }
        ShapeConfig::Spike {
            at: _,
            hold,
            factor,
        } => {
            if !span_ok(hold) {
                return fail("hold", "hold must be between 1ms and 1h");
            }
            if !factor_ok(factor, 1.0) {
                return fail("factor", "factor must be between 1 and 100");
            }
        }
        ShapeConfig::Bursty { factor, high, low } => {
            if !factor_ok(factor, 1.0) {
                return fail("factor", "factor must be between 1 and 100");
            }
            if !span_ok(high) {
                return fail("high", "high must be between 1ms and 1h");
            }
            if !span_ok(low) {
                return fail("low", "low must be between 1ms and 1h");
            }
        }
    }
    Ok(())
}
