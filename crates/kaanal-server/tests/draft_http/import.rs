//! `POST /__kaanal/openapi/import`: Studio's "Import `OpenAPI`" turns spec text into a starter draft.

use crate::common::*;
use reqwest::Method;
use serde_json::{Value, json};

const URL: &str = "/__kaanal/openapi/import";
const SPEC: &str = include_str!("../fixtures/openapi.yaml");

async fn import(s: &Srv, body: Value) -> (u16, Value) {
    let r = s.send(Method::POST, URL, Some(body)).await;
    (r.status().as_u16(), r.json().await.unwrap())
}

#[tokio::test]
async fn an_import_saves_the_spec_and_answers_a_starter_that_loads() {
    let s = start_blank_in(new_dir()).await;
    let (code, v) = import(&s, json!({ "spec": SPEC, "name": "shop.yaml" })).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!(
        (&v["spec_file"], &v["routes"]),
        (&json!("shop.yaml"), &json!(3))
    );
    assert_eq!(
        std::fs::read_to_string(s.dir.join("shop.yaml")).unwrap(),
        SPEC
    );
    let text = v["text"].as_str().unwrap();
    assert!(text.contains("spec: \"shop.yaml\""), "{text}");
    assert!(text.contains("\"GET /users/{id}\""), "{text}");
    // the draft takes it, and it validates against the saved file
    let r = s.put("/__kaanal/draft", json!({ "text": text })).await;
    assert_eq!(r.status(), 200);
    let v: Value = s
        .send(Method::POST, "/__kaanal/draft/validate", None)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(v["ok"], true, "{v}");
}

#[tokio::test]
async fn without_a_name_the_file_is_openapi_yaml_or_json_by_content() {
    let s = start_blank_in(new_dir()).await;
    let (code, v) = import(&s, json!({ "spec": SPEC })).await;
    assert_eq!(
        (code, &v["spec_file"]),
        (200, &json!("openapi.yaml")),
        "{v}"
    );
    let as_json = serde_yaml_ng::from_str::<Value>(SPEC).unwrap();
    let s = start_blank_in(new_dir()).await;
    let (code, v) = import(&s, json!({ "spec": as_json.to_string() })).await;
    assert_eq!(
        (code, &v["spec_file"]),
        (200, &json!("openapi.json")),
        "{v}"
    );
}

#[tokio::test]
async fn an_existing_file_is_never_overwritten() {
    let dir = new_dir();
    std::fs::write(dir.join("openapi.yaml"), "mine").unwrap();
    let s = start_blank_in(dir).await;
    let (code, v) = import(&s, json!({ "spec": SPEC })).await;
    assert_eq!(code, 409, "{v}");
    assert!(
        v["error"].as_str().unwrap().contains("already exists"),
        "{v}"
    );
    assert_eq!(
        std::fs::read_to_string(s.dir.join("openapi.yaml")).unwrap(),
        "mine"
    );
}

#[tokio::test]
async fn a_bad_spec_is_refused_and_leaves_no_file() {
    let s = start_blank_in(new_dir()).await;
    for (spec, why) in [
        ("   ", "empty"),
        ("not: [an openapi", "invalid YAML"),
        (
            "openapi: 3.0.0\ninfo: { title: x, version: '1' }\npaths: {}\n",
            "no paths",
        ),
    ] {
        let (code, v) = import(&s, json!({ "spec": spec, "name": "bad.yaml" })).await;
        assert!(code == 400 || code == 422, "{why}: {code} {v}");
        assert!(v["error"].is_string(), "{why}: {v}");
        assert!(!s.dir.join("bad.yaml").exists(), "{why}: file left behind");
    }
}

#[tokio::test]
async fn unsafe_names_are_refused() {
    let s = start_blank_in(new_dir()).await;
    for name in [
        "../x.yaml",
        "a/b.yaml",
        ".hidden.yaml",
        "kaanal.yaml",
        "spec.txt",
        "",
        "sp ec.yaml",
    ] {
        let (code, v) = import(&s, json!({ "spec": SPEC, "name": name })).await;
        assert_eq!(code, 400, "{name:?}: {v}");
    }
    assert_eq!(std::fs::read_dir(&s.dir).unwrap().count(), 0);
}

#[tokio::test]
async fn it_needs_the_token() {
    let s = start_blank_in(new_dir()).await;
    let r = s
        .client
        .post(format!("{}{URL}", s.base))
        .json(&json!({ "spec": SPEC }))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);
}
