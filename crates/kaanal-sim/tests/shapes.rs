//! Load shapes against their closed forms. All runs are seeded, so each test is deterministic;
//! the tolerances are several standard deviations of the count they check.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "counts of a few hundred thousand and times of a few thousand seconds"
)]

use kaanal_core::chain::{EndpointsInput, RouteSpec, compile};
use kaanal_core::{ChaosState, Config, Topology};
use kaanal_sim::{Shape, SimConfig, SimReport, Stream, run, summarize};
use std::time::Duration;

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

/// Runs one stream at `rate` for `duration` seconds with `shape`, no warmup, on a service that
/// is never the bottleneck.
fn arrivals(rate: f64, shape: Shape, duration: u64, seed: u64) -> Result<SimReport, String> {
    let t = Topology::build(
        &Config::from_yaml(
            "version: 1\nnodes:\n  gw: { type: gateway }\n  app: { type: service, concurrency: 512, proc: 1ms }\nedges:\n  - { from: gw, to: app }\n",
        )
        .unwrap(),
    )
    .unwrap();
    let e = compile(
        &t,
        &[RouteSpec::inferred("GET /x", t.id("app").unwrap())],
        EndpointsInput::default(),
    )
    .unwrap();
    let cfg = SimConfig {
        streams: vec![Stream {
            endpoint_key: "GET /x".into(),
            rate_per_s: rate,
            shape,
            req_bytes: 0,
            resp_bytes: 0,
        }],
        duration: secs(duration),
        warmup: Duration::ZERO,
        seed,
    };
    run(&t, &e, &ChaosState::default(), &cfg)
}

fn times(r: &SimReport) -> Vec<f64> {
    r.requests.iter().map(|q| q.arrival.as_secs_f64()).collect()
}

fn count_in(ts: &[f64], from: f64, to: f64) -> f64 {
    ts.iter().filter(|t| (from..to).contains(*t)).count() as f64
}

/// `|got - want| / want`.
fn off(got: f64, want: f64) -> f64 {
    (got - want).abs() / want
}

#[test]
fn a_ramp_counts_the_area_under_its_line() {
    // m(t) goes 0.2 to 1.8 over 200 s: total = 100 * 200 * 1.0, first half 6000, second 14000
    let r = arrivals(100.0, Shape::Ramp { from: 0.2, to: 1.8 }, 200, 1).unwrap();
    let ts = times(&r);
    assert!(off(ts.len() as f64, 20_000.0) < 0.03, "{}", ts.len());
    assert!(off(count_in(&ts, 0.0, 100.0), 6_000.0) < 0.05);
    assert!(off(count_in(&ts, 100.0, 200.0), 14_000.0) < 0.05);
}

#[test]
fn a_ramp_down_to_nothing_ends_quiet() {
    // 1 down to 0: the last tenth of the run holds 0.5% of the load (100 * 20 * 0.1 / 2 = 100 of 10000)
    let r = arrivals(100.0, Shape::Ramp { from: 1.0, to: 0.0 }, 200, 2).unwrap();
    let ts = times(&r);
    assert!(off(ts.len() as f64, 10_000.0) < 0.04, "{}", ts.len());
    assert!(count_in(&ts, 180.0, 200.0) < 250.0);
    assert!(count_in(&ts, 0.0, 20.0) > 1_500.0);
}

#[test]
fn a_spike_multiplies_the_rate_only_inside_its_window() {
    let shape = Shape::Spike {
        at: secs(50),
        hold: secs(10),
        factor: 5.0,
    };
    let ts = times(&arrivals(100.0, shape, 100, 3).unwrap());
    // 100 * (90 + 10 * 5) = 14000, of which 5000 inside the window
    assert!(off(ts.len() as f64, 14_000.0) < 0.03, "{}", ts.len());
    assert!(off(count_in(&ts, 50.0, 60.0), 5_000.0) < 0.06);
    assert!(off(count_in(&ts, 0.0, 50.0), 5_000.0) < 0.06);
    assert!(off(count_in(&ts, 60.0, 100.0), 4_000.0) < 0.06);
}

#[test]
fn bursty_arrivals_keep_the_mean_rate() {
    let shape = Shape::Bursty {
        factor: 8.0,
        high: secs(1),
        low: secs(4),
    };
    let n = arrivals(100.0, shape, 1_000, 4).unwrap().requests.len();
    // 100 * 1000 = 100000; the MMPP count varies more than a Poisson one, so allow 4%
    assert!(off(n as f64, 100_000.0) < 0.04, "{n}");
}

/// Variance over mean of the arrivals per second: 1 for a Poisson stream.
fn dispersion(ts: &[f64], total: u64) -> f64 {
    let mut bins = vec![0.0; usize::try_from(total).unwrap()];
    for t in ts {
        bins[*t as usize] += 1.0;
    }
    let mean = bins.iter().sum::<f64>() / bins.len() as f64;
    bins.iter().map(|b| (b - mean).powi(2)).sum::<f64>() / bins.len() as f64 / mean
}

#[test]
fn bursty_arrivals_are_burstier_than_poisson_at_the_same_mean() {
    let steady = times(&arrivals(100.0, Shape::Steady, 1_000, 5).unwrap());
    let d = dispersion(&steady, 1_000);
    assert!(
        (0.85..1.15).contains(&d),
        "a Poisson stream has dispersion 1, got {d}"
    );
    let shape = Shape::Bursty {
        factor: 8.0,
        high: secs(1),
        low: secs(4),
    };
    let bursty = times(&arrivals(100.0, shape, 1_000, 5).unwrap());
    let d = dispersion(&bursty, 1_000);
    assert!(d > 10.0, "bursty dispersion should be far above 1, got {d}");
}

#[test]
fn a_burst_factor_of_one_is_a_poisson_stream() {
    let shape = Shape::Bursty {
        factor: 1.0,
        high: secs(1),
        low: secs(4),
    };
    let ts = times(&arrivals(100.0, shape, 1_000, 6).unwrap());
    let d = dispersion(&ts, 1_000);
    assert!((0.85..1.15).contains(&d), "{d}");
    assert!(off(ts.len() as f64, 100_000.0) < 0.02);
}

#[test]
fn shaped_runs_repeat_exactly_and_the_seed_changes_them() {
    for shape in [
        Shape::Ramp { from: 0.5, to: 2.0 },
        Shape::Spike {
            at: secs(5),
            hold: secs(5),
            factor: 3.0,
        },
        Shape::Bursty {
            factor: 4.0,
            high: secs(1),
            low: secs(2),
        },
    ] {
        let a = times(&arrivals(50.0, shape, 30, 9).unwrap());
        assert_eq!(
            a,
            times(&arrivals(50.0, shape, 30, 9).unwrap()),
            "{shape:?}"
        );
        assert_ne!(
            a,
            times(&arrivals(50.0, shape, 30, 10).unwrap()),
            "{shape:?}"
        );
        assert!(
            a.windows(2).all(|w| w[0] <= w[1]),
            "{shape:?}: arrivals in order"
        );
    }
}

#[test]
fn the_size_limit_counts_a_shape_at_its_peak() {
    // 1000/s for an hour is 3.6 million arrivals steady; a 100x spike over all of it is 360 million
    let spiky = Shape::Spike {
        at: secs(0),
        hold: secs(3_600),
        factor: 100.0,
    };
    let e = arrivals(1_000.0, spiky, 3_600, 1).unwrap_err();
    assert!(e.contains("too large"), "{e}");
}

#[test]
fn a_shape_the_engine_cannot_draw_is_refused() {
    for (shape, text) in [
        (Shape::Ramp { from: 0.0, to: 0.0 }, "cannot both be 0"),
        (
            Shape::Ramp {
                from: -1.0,
                to: 1.0,
            },
            "between 0 and 100",
        ),
        (
            Shape::Ramp {
                from: f64::NAN,
                to: 1.0,
            },
            "between 0 and 100",
        ),
        (
            Shape::Spike {
                at: secs(1),
                hold: Duration::ZERO,
                factor: 2.0,
            },
            "between 1ms and 1h",
        ),
        (
            Shape::Bursty {
                factor: 0.5,
                high: secs(1),
                low: secs(1),
            },
            "between 1 and 100",
        ),
    ] {
        let e = arrivals(10.0, shape, 10, 1).unwrap_err();
        assert!(e.contains(text), "{shape:?}: {e}");
    }
}

#[test]
fn the_mean_multiplier_over_a_window_is_the_closed_form() {
    let close = |a: f64, b: f64| (a - b).abs() < 1e-9;
    // a ramp 0.2 to 1.8 over 200 s: the mean of a line is its midpoint value
    let ramp = Shape::Ramp { from: 0.2, to: 1.8 };
    assert!(close(ramp.mean_over(0.0, 200.0, 200.0), 1.0));
    assert!(close(ramp.mean_over(100.0, 200.0, 200.0), 1.4));
    // a spike of 5x for 10 s inside a 100 s window: (10 * 5 + 90) / 100
    let spike = Shape::Spike {
        at: secs(50),
        hold: secs(10),
        factor: 5.0,
    };
    assert!(close(spike.mean_over(0.0, 100.0, 100.0), 1.4));
    // a window that cuts the spike in half, and one that misses it
    assert!(close(
        spike.mean_over(55.0, 100.0, 100.0),
        (5.0 * 5.0 + 40.0) / 45.0
    ));
    assert!(close(spike.mean_over(60.0, 100.0, 100.0), 1.0));
    let bursty = Shape::Bursty {
        factor: 8.0,
        high: secs(1),
        low: secs(4),
    };
    assert!(close(bursty.mean_over(10.0, 100.0, 100.0), 1.0));
    assert!(close(Shape::Steady.mean_over(0.0, 1.0, 1.0), 1.0));
}

#[test]
fn a_report_expects_the_rate_the_shape_actually_offers() {
    // 100/s ramping 0.2 to 1.8 over 100 s, reported after a 10 s warmup: the mean offered rate is
    // 100 * (0.2 + 1.6 * 0.55) = 108, not 100, and the measured visits must agree with it
    let t = Topology::build(
        &Config::from_yaml(
            "version: 1\nnodes:\n  gw: { type: gateway }\n  app: { type: service, concurrency: 512, proc: 1ms }\nedges:\n  - { from: gw, to: app }\n",
        )
        .unwrap(),
    )
    .unwrap();
    let e = compile(
        &t,
        &[RouteSpec::inferred("GET /x", t.id("app").unwrap())],
        EndpointsInput::default(),
    )
    .unwrap();
    let cfg = SimConfig {
        streams: vec![Stream {
            endpoint_key: "GET /x".into(),
            rate_per_s: 100.0,
            shape: Shape::Ramp { from: 0.2, to: 1.8 },
            req_bytes: 0,
            resp_bytes: 0,
        }],
        duration: secs(100),
        warmup: secs(10),
        seed: 2,
    };
    let rep = run(&t, &e, &ChaosState::default(), &cfg).unwrap();
    let sum = summarize(&t, &e, &cfg, &rep);
    let app = sum.nodes.iter().find(|n| n.name == "app").unwrap();
    assert!(
        off(app.expected_visits_per_s, 108.0) < 0.001,
        "{}",
        app.expected_visits_per_s
    );
    assert!(
        off(app.visits_per_s, app.expected_visits_per_s) < 0.04,
        "{}",
        app.visits_per_s
    );
}
