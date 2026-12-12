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
