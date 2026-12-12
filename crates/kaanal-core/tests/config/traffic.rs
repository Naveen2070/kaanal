//! `traffic:`: named load profiles for the simulator (weighted journeys over endpoints).

use kaanal_core::{Config, config_schema};
use std::time::Duration;

fn load(traffic: &str) -> Result<Config, String> {
    Config::from_yaml(&format!(
        "version: 1\nnodes:\n  app: {{ type: service }}\ntraffic:\n{traffic}"
    ))
    .map_err(|e| e.to_string())
}

const OK: &str = "  peak:\n    rps: 200\n    journeys:\n      - { endpoint: 'GET /products', weight: 70 }\n      - { endpoint: 'POST /orders', weight: 30, req_bytes: 2048, resp_bytes: 512 }\n";

#[test]
fn a_valid_profile_loads() {
    let c = load(&format!("{OK}    duration: 2m\n    warmup: 10s\n")).unwrap();
    let p = &c.traffic["peak"];
    assert!((p.rps - 200.0).abs() < f64::EPSILON);
    assert_eq!(p.journeys.len(), 2);
    assert_eq!(p.journeys[1].req_bytes, Some(2048));
    assert_eq!(p.journeys[0].resp_bytes, None);
    assert_eq!(p.duration, Some(Duration::from_secs(120)));
    assert_eq!(p.warmup, Some(Duration::from_secs(10)));
}

#[test]
fn a_journey_weight_defaults_to_one() {
    let c = load("  p:\n    rps: 1\n    journeys: [ { endpoint: 'GET /a' } ]\n").unwrap();
    assert!((c.traffic["p"].journeys[0].weight - 1.0).abs() < f64::EPSILON);
}

#[test]
fn weight_zero_nan_or_negative_is_rejected() {
    for bad in ["0", "-1", ".nan", ".inf"] {
        let err = load(&format!(
            "  p:\n    rps: 1\n    journeys:\n      - {{ endpoint: 'GET /a', weight: {bad} }}\n"
        ))
        .unwrap_err();
        assert!(err.contains("weight must be above 0"), "{bad}: {err}");
        assert!(err.starts_with("8:"), "{bad} is positioned: {err}");
    }
}

#[test]
fn rps_outside_the_range_is_rejected() {
    for bad in ["0", "-5", "0.0000001", "2000000", ".nan"] {
        let err = load(&format!(
            "  p:\n    rps: {bad}\n    journeys: [ {{ endpoint: 'GET /a' }} ]\n"
        ))
        .unwrap_err();
        assert!(err.contains("rps must be between"), "{bad}: {err}");
        assert!(err.starts_with("6:"), "{bad} is positioned: {err}");
    }
}

#[test]
fn a_duplicate_endpoint_in_one_profile_is_rejected() {
    let err = load("  p:\n    rps: 1\n    journeys:\n      - { endpoint: 'GET /a' }\n      - { endpoint: 'GET /a', weight: 2 }\n").unwrap_err();
    assert!(err.contains("'GET /a' appears twice"), "{err}");
    assert!(err.starts_with("9:"), "{err}");
}

#[test]
fn an_empty_or_huge_journey_list_is_rejected() {
    let err = load("  p:\n    rps: 1\n    journeys: []\n").unwrap_err();
    assert!(err.contains("at least one journey"), "{err}");
    let many = "      - { endpoint: 'GET /a' }
"
    .repeat(65);
    let err = load(&format!("  p:\n    rps: 1\n    journeys:\n{many}")).unwrap_err();
    assert!(err.contains("at most 64"), "{err}");
}

#[test]
fn bytes_are_bounded_and_names_are_checked() {
    let err = load(
        "  p:\n    rps: 1\n    journeys: [ { endpoint: 'GET /a', resp_bytes: 2000000000 } ]\n",
    )
    .unwrap_err();
    assert!(err.contains("resp_bytes must be at most"), "{err}");
    let err =
        load("  Bad Name:\n    rps: 1\n    journeys: [ { endpoint: 'GET /a' } ]\n").unwrap_err();
    assert!(err.contains("invalid") && err.contains("name"), "{err}");
}

#[test]
fn unknown_fields_are_rejected() {
    let err = load("  p:\n    rps: 1\n    users: 5\n    journeys: [ { endpoint: 'GET /a' } ]\n")
        .unwrap_err();
    assert!(err.contains("users"), "{err}");
}

#[test]
fn the_schema_lists_traffic() {
    let schema = config_schema().to_string();
    assert!(schema.contains("\"traffic\""));
    assert!(schema.contains("resp_bytes"));
}

#[test]
fn endpoints_are_compared_normalized_and_must_be_keys() {
    let err = load("  p:\n    rps: 1\n    journeys:\n      - { endpoint: 'GET /a' }\n      - { endpoint: 'get /a' }\n").unwrap_err();
    assert!(err.contains("appears twice"), "{err}");
    let err = load("  p:\n    rps: 1\n    journeys: [ { endpoint: 'nonsense' } ]\n").unwrap_err();
    assert!(err.contains("expected 'METHOD /path'"), "{err}");
}

#[test]
fn duration_and_warmup_are_checked_at_load() {
    for (extra, want) in [
        ("duration: 2h", "at most 1h"),
        ("duration: 0s", "above 0"),
        ("duration: 10s\n    warmup: 10s", "warmup must be shorter"),
    ] {
        let err = load(&format!(
            "  p:\n    rps: 1\n    {extra}\n    journeys: [ {{ endpoint: 'GET /a' }} ]\n"
        ))
        .unwrap_err();
        assert!(err.contains(want), "{extra}: {err}");
    }
    load("  p:\n    rps: 1\n    duration: 1h\n    warmup: 59m\n    journeys: [ { endpoint: 'GET /a' } ]\n").unwrap();
}

fn shaped(shape: &str) -> Result<Config, String> {
    load(&format!("{OK}    shape: {shape}\n"))
}

#[test]
fn a_profile_without_a_shape_is_steady() {
    assert!(load(OK).unwrap().traffic["peak"].shape.is_none());
}

#[test]
fn the_three_shapes_load() {
    use kaanal_core::ShapeConfig::{Bursty, Ramp, Spike};
    let s = |t: &str| shaped(t).unwrap().traffic["peak"].shape.unwrap();
    assert_eq!(
        s("{ kind: ramp, from: 0.1, to: 2 }"),
        Ramp { from: 0.1, to: 2.0 }
    );
    assert_eq!(
        s("{ kind: spike, at: 20s, hold: 5s, factor: 4 }"),
        Spike {
            at: Duration::from_secs(20),
            hold: Duration::from_secs(5),
            factor: 4.0
        }
    );
    assert_eq!(
        s("{ kind: bursty, factor: 5, high: 2s, low: 8s }"),
        Bursty {
            factor: 5.0,
            high: Duration::from_secs(2),
            low: Duration::from_secs(8)
        }
    );
}

#[test]
fn a_bad_shape_is_refused_with_a_reason() {
    for (shape, text) in [
        ("{ kind: ramp, from: -1, to: 1 }", "between 0 and 100"),
        ("{ kind: ramp, from: 0, to: 0 }", "cannot both be 0"),
        ("{ kind: ramp, from: 1, to: 101 }", "between 0 and 100"),
        ("{ kind: spike, at: 1s, hold: 0s, factor: 2 }", "1ms and 1h"),
        (
            "{ kind: spike, at: 1s, hold: 1s, factor: 0.5 }",
            "between 1 and 100",
        ),
        (
            "{ kind: bursty, factor: 2, high: 1us, low: 1s }",
            "1ms and 1h",
        ),
        (
            "{ kind: bursty, factor: 2, high: 1s, low: 2h }",
            "1ms and 1h",
        ),
        (
            "{ kind: bursty, factor: .nan, high: 1s, low: 1s }",
            "between 1 and 100",
        ),
    ] {
        let e = shaped(shape).unwrap_err();
        assert!(e.contains(text), "{shape}: {e}");
    }
}

#[test]
fn an_unknown_kind_or_key_is_refused() {
    assert!(shaped("{ kind: sine }").is_err());
    assert!(shaped("{ kind: ramp, from: 1, to: 2, extra: 1 }").is_err());
    assert!(shaped("{ from: 1, to: 2 }").is_err());
}

#[test]
fn the_schema_describes_the_shape() {
    let s = config_schema().to_string();
    assert!(
        s.contains("ramp") && s.contains("spike") && s.contains("bursty"),
        "no shape in schema"
    );
}
