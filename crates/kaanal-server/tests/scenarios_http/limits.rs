//! A scenario's `limits:` on the live mocks.

use crate::common::*;
use serde_json::{Value, json};

const TIGHT: &str =
    "scenarios:\n  tight: { limits: [ { node: app, rate_limit: { rps: 0.001, burst: 1 } } ] }\n";

#[tokio::test]
async fn limits_hold_while_the_scenario_is_active_and_only_then() {
    let s = start_with_scenarios(TIGHT).await;
    assert_eq!(s.status("/users/1").await, 200);
    assert_eq!(s.status("/users/1").await, 200);
    assert!(s.active().await.get("limits").is_none());
    s.post("/__kaanal/scenarios/tight/activate").await;
    let limits = &s.active().await["limits"];
    assert_eq!(limits[0]["node"], "app", "{limits}");
    assert_eq!(limits[0]["rate_limit"]["burst"], 1, "{limits}");
    assert_eq!(s.status("/users/1").await, 200);
    assert_eq!(s.status("/users/1").await, 429);
    s.post("/__kaanal/scenarios/tight/deactivate").await;
    assert_eq!(s.status("/users/1").await, 200);
    assert_eq!(s.status("/users/1").await, 200);
}

#[tokio::test]
async fn a_scoped_request_does_not_bring_its_scenarios_limits() {
    let s = start_with_scenarios(TIGHT).await;
    for _ in 0..3 {
        let r = s
            .client
            .get(format!("{}/users/1", s.base))
            .header("x-kaanal-scenario", "tight")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
    }
}

#[tokio::test]
async fn show_and_save_keep_the_limits() {
    let s = start_with_scenarios(TIGHT).await;
    let shown: Value = s
        .ctl("/__kaanal/scenarios/tight")
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(shown["limits"][0]["node"], "app", "{shown}");
    let r = s
        .post_json(
            "/__kaanal/scenarios/save",
            json!({ "name": "copy", "from": { "scenario": "tight" } }),
        )
        .await;
    assert_eq!(r.status(), 200);
    let copy: Value = s
        .ctl("/__kaanal/scenarios/copy")
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(copy["limits"], shown["limits"], "{copy}");
}
