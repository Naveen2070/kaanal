//! `stream:` on an endpoint: server-sent events over real HTTP.

use serde_json::json;
use std::time::{Duration, Instant};

use crate::common::{GW_APP_DB, start_yaml};

fn with(entry: &str) -> String {
    format!("{GW_APP_DB}{entry}")
}

#[tokio::test]
async fn a_stream_route_sends_its_events_as_text_event_stream() {
    let s = start_yaml(&with(
        "  \"GET /users\":\n    stream:\n      interval: 10ms\n      events:\n        - { event: hello, id: \"1\", data: { n: 1 } }\n        - { data: \"line one\\nline two\" }\n",
    ))
    .await;
    let r = s.get("/users").await;
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-type"], "text/event-stream");
    assert_eq!(r.headers()["cache-control"], "no-cache");
    assert!(r.headers().contains_key("x-kaanal-trace"));
    assert_eq!(
        r.text().await.unwrap(),
        "event: hello\nid: 1\ndata: {\"n\":1}\n\ndata: line one\ndata: line two\n\n"
    );
}

#[tokio::test]
async fn events_arrive_one_interval_apart_and_the_list_repeats() {
    let s = start_yaml(&with(
        "  \"GET /users\":\n    stream:\n      interval: 100ms\n      repeat: 2\n      events:\n        - { data: a }\n        - { data: b }\n",
    ))
    .await;
    let t = Instant::now();
    let mut r = s.get("/users").await;
    let mut seen = Vec::new();
    while let Some(chunk) = r.chunk().await.unwrap() {
        seen.push((t.elapsed(), String::from_utf8(chunk.to_vec()).unwrap()));
    }
    let frames: Vec<&str> = seen.iter().map(|(_, c)| c.as_str()).collect();
    assert_eq!(
        frames,
        ["data: a\n\n", "data: b\n\n", "data: a\n\n", "data: b\n\n"]
    );
    // the first at once, the last after three gaps
    assert!(seen[0].0 < Duration::from_millis(80), "{:?}", seen[0].0);
    assert!(seen[3].0 >= Duration::from_millis(280), "{:?}", seen[3].0);
}

#[tokio::test]
async fn a_failure_answers_as_json_before_any_event() {
    let s = start_yaml(&with(
        "  \"GET /users\":\n    stream:\n      events: [{ data: x }]\n",
    ))
    .await;
    s.put_chaos("app", json!({ "down": true })).await;
    let r = s.get("/users").await;
    assert_eq!(r.status(), 503);
    assert_eq!(r.headers()["content-type"], "application/json");
}

#[tokio::test]
async fn the_request_is_logged_once_with_its_status() {
    let s = start_yaml(&with(
        "  \"GET /users\":\n    stream:\n      interval: 1ms\n      events: [{ data: x }]\n",
    ))
    .await;
    s.get("/users").await.text().await.unwrap();
    let logs: serde_json::Value = s.get_authed("/__kaanal/logs").await.json().await.unwrap();
    let entries = logs["entries"].as_array().unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0]["status"], 200);
}

#[tokio::test]
async fn a_head_gets_the_head_and_no_events() {
    let s = start_yaml(&with(
        "  \"GET /users\":\n    stream:\n      events: [{ data: x }]\n",
    ))
    .await;
    let r = s
        .client
        .head(format!("{}/users", s.base))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-type"], "text/event-stream");
}

#[tokio::test]
async fn a_client_that_hangs_up_stops_the_stream() {
    let s = start_yaml(&with(
        "  \"GET /users\":\n    stream:\n      interval: 20ms\n      repeat: 5000\n      events: [{ data: x }]\n",
    ))
    .await;
    let mut r = s.get("/users").await;
    assert!(r.chunk().await.unwrap().is_some());
    drop(r);
    // the server stays healthy and answers the next request
    let again = s.get("/users").await;
    assert_eq!(again.status(), 200);
}

/// The docs' own example: a stream on a route no spec defines is a static endpoint, like one with
/// an `override`.
#[tokio::test]
async fn a_stream_route_needs_no_spec_entry() {
    let s = start_yaml(&with(
        "  \"GET /prices\":\n    stream:\n      interval: 0s\n      events: [{ data: a }]\n",
    ))
    .await;
    let r = s.get("/prices").await;
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-type"], "text/event-stream");
    assert_eq!(r.text().await.unwrap(), "data: a\n\n");
    let head = s
        .client
        .head(format!("{}/prices", s.base))
        .send()
        .await
        .unwrap();
    assert_eq!(head.status(), 200);
    assert_eq!(head.headers()["content-type"], "text/event-stream");
}
