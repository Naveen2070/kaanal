//! `keep_shape` on a sweep and on a plan check: the run keeps the profile's shape and window
//! instead of a steady stream sized for a request count. Checked against what the shape implies,
//! not against the run's own output.

#![allow(
    clippy::cast_precision_loss,
    reason = "request counts of a few thousand"
)]

use kaanal_core::chain::{EndpointsInput, RouteSpec, compile};
use kaanal_core::{Config, EffectiveChaos, Endpoints, Topology};
use kaanal_sim::plan::check;
use kaanal_sim::sweep::{Limit, Options, sweep};
use kaanal_sim::{Limits, Shape, SimConfig, Stream};
use std::time::Duration;

fn secs(s: u64) -> Duration {
    Duration::from_secs(s)
}

/// One service of 100 requests a second (a single 10 ms worker) behind a gateway.
fn fixture() -> (Topology, Endpoints) {
    let t = Topology::build(
        &Config::from_yaml(
            "version: 1\nnodes:\n  gw: { type: gateway }\n  app: { type: service, concurrency: 1, proc: 10ms }\nedges:\n  - { from: gw, to: app }\n",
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
    (t, e)
}

/// 40 requests a second for 20 s (2 s of warmup), with `shape`.
fn base(shape: Shape) -> SimConfig {
    SimConfig {
        streams: vec![Stream {
            endpoint_key: "GET /x".into(),
            rate_per_s: 40.0,
            shape,
            req_bytes: 0,
            resp_bytes: 0,
        }],
        duration: secs(20),
        warmup: secs(2),
        seed: 11,
    }
}

/// A spike of 6x (240 a second, well over the 100 the service does) from 6 s for 4 s.
const SPIKE: Shape = Shape::Spike {
    at: Duration::from_secs(6),
    hold: Duration::from_secs(4),
    factor: 6.0,
};

fn run_check(shape: Shape, keep: bool) -> kaanal_sim::plan::Check {
    let (t, e) = fixture();
    check(
        &t,
        &e,
        &EffectiveChaos::default(),
        &base(shape),
        1.0,
        &Limit::default(),
        &Limits::default(),
        keep,
    )
    .unwrap()
}

#[test]
fn a_plan_check_keeps_the_window_and_the_shape_of_the_profile() {
    // reported window 18 s at 40/s = 720, plus 4 s of 5 extra x 40/s = 800 of the spike: 1520
    let p = run_check(SPIKE, true).point;
    let want = 1520.0;
    let got = p.requests as f64;
    assert!((got - want).abs() / want < 0.1, "{got} vs {want}");
}

#[test]
fn without_keep_shape_the_check_is_steady_and_sized_for_its_target() {
    let p = run_check(SPIKE, false).point;
    assert!(p.requests > 15_000, "{}", p.requests);
}

#[test]
fn a_spike_a_steady_stream_hides_breaks_the_limit_only_when_the_shape_is_kept() {
    // 40/s is far under what the service does, so a steady run holds...
    assert!(run_check(SPIKE, false).holds);
    // ...but 240/s for 4 s builds a queue of about 560 requests, a wait of several seconds.
    let kept = run_check(SPIKE, true);
    assert!(!kept.holds, "{:?}", kept.point);
    assert!(kept.point.p99_ms > 1000.0, "{}", kept.point.p99_ms);
}

#[test]
fn a_steady_profile_is_the_same_with_or_without_keep_shape_in_its_rate() {
    // with no shape the kept run is the profile's window of a steady stream: 18 s at 40/s
    let p = run_check(Shape::Steady, true).point;
    let got = p.requests as f64;
    assert!((got - 720.0).abs() / 720.0 < 0.1, "{got}");
}

#[test]
fn a_sweep_with_keep_shape_runs_the_profile_window_at_every_point() {
    let (t, e) = fixture();
    let go = |keep: bool| {
        sweep(
            &t,
            &e,
            &EffectiveChaos::default(),
            &base(SPIKE),
            &Options {
                max_factor: 2.0,
                keep_shape: keep,
                ..Options::default()
            },
            &Limits::default(),
            &mut |_| {},
        )
        .unwrap()
    };
    let steady = go(false);
    let kept = go(true);
    // the default sizes each point for 20 000 requests; the kept run is 18 s of the profile
    assert!(steady.points.iter().all(|p| p.requests > 15_000));
    assert!(
        kept.points.iter().all(|p| p.requests < 5_000),
        "{:?}",
        kept.points
    );
}
