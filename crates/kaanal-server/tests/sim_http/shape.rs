//! A profile's `shape:` reaches the simulator: bursty arrivals queue harder than a steady stream
//! of the same mean, a bad inline shape is refused with its reason.

use crate::common::*;
use serde_json::{Value, json};
use std::time::Duration;

/// An `app` with 8 slots of 20 ms (so 100/s is 25% busy and bursts make it queue), and one
/// profile per shape at the same `rps`.
fn config() -> String {
    "version: 1
seed: 42
nodes:
  nginx: { type: gateway }
  app: { type: service, spec: openapi.yaml, concurrency: 8, proc: 20ms }
edges:
  - { from: nginx, to: app }
traffic:
  steady:
    rps: 100
    journeys: [ { endpoint: 'GET /users' } ]
  bursty:
    rps: 100
    shape: { type: bursty, factor: 6, high: 1s, low: 5s }
    journeys: [ { endpoint: 'GET /users' } ]
  ramp:
    rps: 100
    shape: { type: ramp, from: 0.2, to: 2 }
    journeys: [ { endpoint: 'GET /users' } ]
"
    .to_string()
}

async fn run(s: &Srv, body: Value) -> (u16, Value) {
    let r = s
        .send(reqwest::Method::POST, "/__kaanal/sim/run", Some(body))
        .await;
    let code = r.status().as_u16();
    let v: Value = r.json().await.unwrap();
    if code != 202 {
        return (code, v);
    }
    let id = v["id"].as_str().unwrap().to_string();
    for _ in 0..1200 {
        let v: Value = s
            .get(&format!("/__kaanal/sim/runs/{id}"))
            .await
            .json()
            .await
            .unwrap();
        if v["state"] != "running" {
            return (200, v);
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("run {id} did not finish");
}

fn p99(done: &Value) -> f64 {
    done["summary"]["latency"]["p99_ms"].as_f64().unwrap()
}

#[tokio::test]
async fn bursty_arrivals_have_a_worse_tail_than_steady_at_the_same_mean() {
    let s = start(&config()).await;
    let (_, steady) = run(&s, json!({ "profile": "steady", "duration_s": 120 })).await;
    let (_, bursty) = run(&s, json!({ "profile": "bursty", "duration_s": 120 })).await;
    assert_eq!(
        (&steady["state"], &bursty["state"]),
        (&json!("done"), &json!("done"))
    );
    let (a, b) = (
        steady["summary"]["requests"].as_f64().unwrap(),
        bursty["summary"]["requests"].as_f64().unwrap(),
    );
    assert!(
        (b - a).abs() / a < 0.25,
        "same mean load: {a} vs {b} requests"
    );
    assert!(
        p99(&bursty) > p99(&steady) * 1.3,
        "{} vs {}",
        p99(&bursty),
        p99(&steady)
    );
}

#[tokio::test]
async fn a_ramp_offers_its_mean_rate_not_rps() {
    let s = start(&config()).await;
    let (_, done) = run(
        &s,
        json!({ "profile": "ramp", "duration_s": 100, "warmup_s": 10 }),
    )
    .await;
    assert_eq!(done["state"], "done", "{done}");
    // 100 * (0.2 + 1.8 * 0.55) = 119 a second over 90 s of window
    let n = done["summary"]["requests"].as_f64().unwrap();
    assert!((n - 119.0 * 90.0).abs() / (119.0 * 90.0) < 0.04, "{n}");
}

#[tokio::test]
async fn an_inline_profile_may_carry_a_shape_and_a_bad_one_is_refused() {
    let s = start(&config()).await;
    let ok = json!({ "rps": 50, "journeys": [{ "endpoint": "GET /users" }],
        "shape": { "type": "spike", "at": "5s", "hold": "5s", "factor": 4 } });
    let (code, done) = run(&s, json!({ "profile": ok, "duration_s": 20 })).await;
    assert_eq!((code, &done["state"]), (200, &json!("done")), "{done}");
    // 50/s with a 4x spike for 5 of 18 reported seconds: well above 50 * 18 = 900
    assert!(
        done["summary"]["requests"].as_u64().unwrap() > 1_300,
        "{done}"
    );
    let bad = json!({ "rps": 50, "journeys": [{ "endpoint": "GET /users" }],
        "shape": { "type": "spike", "at": "5s", "hold": "0s", "factor": 4 } });
    let (code, v) = run(&s, json!({ "profile": bad, "duration_s": 20 })).await;
    assert_eq!(code, 400, "{v}");
    assert!(v["error"].as_str().unwrap().contains("hold"), "{v}");
}

// `keep_shape` on a sweep and on a plan: each point or check runs the profile's own window under
// its shape, not a steady stream with a window sized for a request count.

/// The plan fixture (a database of 100 req/s behind the app) plus a `spiky` profile: 30 req/s
/// for 20 s with a 4 s spike to three times that.
fn spiky_config() -> String {
    format!(
        "{}  spiky:
    rps: 30
    duration: 20s
    shape: {{ type: spike, at: 6s, hold: 4s, factor: 3 }}
    journeys: [ {{ endpoint: 'GET /users/{{id}}' }} ]
",
        crate::plan::config()
    )
}

async fn sweep_done(s: &Srv, body: Value) -> Value {
    let r = s
        .send(reqwest::Method::POST, "/__kaanal/sim/sweep", Some(body))
        .await;
    assert_eq!(r.status(), 202);
    let v: Value = r.json().await.unwrap();
    crate::plan::finished(s, v["id"].as_str().unwrap()).await
}

#[tokio::test]
async fn a_sweep_keeps_the_profile_window_and_says_so_only_when_asked() {
    let s = start(&spiky_config()).await;
    let kept = sweep_done(
        &s,
        json!({ "profile": "spiky", "max_factor": 1, "keep_shape": true }),
    )
    .await;
    assert_eq!(kept["state"], "done", "{kept}");
    assert_eq!(kept["keep_shape"], true);
    // 20 s of the profile at most 30/s plus the spike: a few hundred requests a point, where the
    // default sizes every point for about 20 000
    let points = kept["sweep"]["points"].as_array().unwrap();
    assert_ne!(points.len(), 0);
    for p in points {
        assert!(p["requests"].as_u64().unwrap() < 3000, "{p}");
    }
    let plain = sweep_done(&s, json!({ "profile": "spiky", "max_factor": 1 })).await;
    assert!(plain.get("keep_shape").is_none(), "{plain}");
    assert!(plain["sweep"]["points"][0]["requests"].as_u64().unwrap() > 10_000);
}

#[tokio::test]
async fn the_sweep_report_repeats_keep_shape_in_its_command() {
    let s = start(&spiky_config()).await;
    let done = sweep_done(
        &s,
        json!({ "profile": "spiky", "max_factor": 1, "keep_shape": true }),
    )
    .await;
    let id = done["id"].as_str().unwrap();
    let v: Value = s
        .get(&format!("/__kaanal/sim/runs/{id}/report?format=json"))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(v["recipe"]["keep_shape"], true, "{v}");
    assert!(
        v["recipe"]["command"]
            .as_str()
            .unwrap()
            .contains(" --keep-shape"),
        "{v}"
    );
}

#[tokio::test]
async fn a_plan_keeps_the_shape_and_the_record_says_so() {
    let s = start(&spiky_config()).await;
    let done = crate::plan::planned(
        &s,
        json!({ "profile": "spiky", "seed": 7, "target": { "multiple": 1 }, "keep_shape": true }),
    )
    .await;
    assert_eq!(done["state"], "done", "{done}");
    assert_eq!(done["plan"]["request"]["keep_shape"], true, "{done}");
    let plain = crate::plan::planned(
        &s,
        json!({ "profile": "spiky", "seed": 7, "target": { "multiple": 1 } }),
    )
    .await;
    assert!(plain["plan"]["request"].get("keep_shape").is_none());
}

#[tokio::test]
async fn keep_shape_must_be_a_boolean() {
    let s = start(&spiky_config()).await;
    let r = s
        .send(
            reqwest::Method::POST,
            "/__kaanal/sim/sweep",
            Some(json!({ "profile": "spiky", "keep_shape": "yes" })),
        )
        .await;
    assert_eq!(r.status(), 400);
}
