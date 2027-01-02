//! A scenario's `limits:`: the checks, the fold along the stack and the topology they give.

use kaanal_core::chain::{EndpointsInput, compile};
use kaanal_core::{
    ChaosStack, Config, Endpoints, Scenario, ScenarioConfig, ScenarioSet, Source, Topology,
    resolve_scenario,
};

const BASE: &str = r"
version: 1
nodes:
  app:   { type: service, concurrency: 8 }
  db:    { type: database, pool: { size: 20, queue: 5 }, ops: { read: 4ms, write: 8ms, scan: 30ms } }
  small: { type: service, memory: { limit: 100MB, base: 60MB, per_request: 10MB, on_limit: kill } }
edges:
  - { from: app, to: db }
  - { from: app, to: small }
";

fn fixture() -> (Topology, Endpoints) {
    let cfg = Config::from_yaml(BASE).unwrap();
    let t = Topology::build(&cfg).unwrap();
    let e = compile(&t, &[], EndpointsInput::inline(&cfg)).unwrap();
    (t, e)
}

fn resolve(name: &str, yaml: &str) -> Result<Scenario, String> {
    let (t, e) = fixture();
    let cfg: ScenarioConfig = serde_yaml_ng::from_str(yaml).map_err(|e| e.to_string())?;
    resolve_scenario(name, &cfg, &t, &e, &|_| true)
        .map(|(s, _)| s)
        .map_err(|e| e.message)
}

/// The topology in force with `scenarios` active, in that order.
fn with(scenarios: &[&str]) -> Topology {
    let (topo, _) = fixture();
    let mut set = ScenarioSet::default();
    let mut stack = ChaosStack::default();
    for (i, yaml) in scenarios.iter().enumerate() {
        let name = format!("s{i}");
        set.insert(resolve(&name, yaml).unwrap(), Source::Runtime)
            .unwrap();
        stack.activate(&set, &name).unwrap();
    }
    topo.with_limits(&stack.compile_limits(&set))
}

fn node(t: &Topology, name: &str) -> kaanal_core::Node {
    t.nodes[t.id(name).unwrap()].clone()
}

#[test]
fn bad_limits_are_refused() {
    for (yaml, want) in [
        ("limits: [ { node: db } ]", "sets nothing"),
        (
            "limits: [ { node: db, concurrency: 1, pool: { size: 1 } } ]",
            "use one",
        ),
        (
            "limits: [ { node: app, pool: { size: 1 } } ]",
            "cannot have a pool",
        ),
        (
            "limits: [ { node: x, concurrency: 1 } ]",
            "unknown node 'x'",
        ),
        (
            "limits: [ { node: db, concurrency: 1 }, { node: db, concurrency: 2 } ]",
            "same node as limits[0]",
        ),
        (
            "limits: [ { node: db, rate_limit: { rps: 0.000001, burst: 1000000 } } ]",
            "over 365 days",
        ),
        ("limits: [ { node: db, concurrency: 0 } ]", "at least 1"),
        ("limits: [ { node: db, replicas: 2 } ]", "unknown field"),
    ] {
        let e = resolve("x", yaml).unwrap_err();
        assert!(e.contains(want), "{yaml}: {e}");
    }
}

#[test]
fn an_override_replaces_the_whole_value_and_the_rest_stays() {
    let t = with(&["limits: [ { node: db, pool: { size: 2 } } ]"]);
    let db = node(&t, "db").admission.unwrap();
    assert_eq!((db.slots, db.queue), (2, Some(0)));
    assert_eq!(node(&t, "app").admission.unwrap().slots, 8);
}

#[test]
fn a_later_scenario_wins_per_field() {
    let t = with(&[
        "limits: [ { node: app, concurrency: 2, rate_limit: { rps: 10, burst: 3 } } ]",
        "limits: [ { node: app, concurrency: { limit: 4, queue: 1 } } ]",
    ]);
    let app = node(&t, "app");
    let a = app.admission.unwrap();
    assert_eq!((a.slots, a.queue), (4, Some(1)));
    assert_eq!(app.rate_limit.unwrap().burst, 3);
}

#[test]
fn memory_still_caps_the_slots() {
    let (base, _) = fixture();
    assert!(node(&base, "small").oom_restart.is_some());
    // 40 MB free at 10 MB a request: four, whatever the scenario asks for
    let t = with(&["limits: [ { node: small, concurrency: 50 } ]"]);
    assert_eq!(node(&t, "small").admission.unwrap().slots, 4);
    // below the memory cap, memory no longer binds, so nothing restarts
    let t = with(&["limits: [ { node: small, concurrency: 2 } ]"]);
    assert_eq!(node(&t, "small").admission.unwrap().slots, 2);
    assert!(node(&t, "small").oom_restart.is_none());
}
