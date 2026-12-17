//! The runs Studio started: one at a time, the last eight kept, summaries and a log sample. A
//! load sweep is a record of kind `sweep` under the same slot, its points kept as they finish, and a
//! sizing plan one of kind `plan`, its steps kept as they are taken.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use kaanal_core::cost::CostReport;
use kaanal_sim::Summary;
use kaanal_sim::plan::Step;
use kaanal_sim::sweep::{Point, SweepResult};
use serde::Serialize;

use super::log::LogSample;
use super::plan_draft::PlanDoc;

/// Runs kept, oldest dropped first.
const KEEP: usize = 8;

/// One run, as `GET /sim/runs/{id}` answers it.
#[derive(Debug, Clone, Serialize)]
pub struct RunRecord {
    /// `s1`, `s2`, ...; never reused.
    pub id: String,
    /// `run` (`POST /sim/run`), `sweep` (`POST /sim/sweep`) or `plan` (`POST /sim/plan`).
    pub kind: &'static str,
    /// `running`, `done` or `failed`.
    pub state: &'static str,
    /// The generation the run used: an Apply later does not change what this report describes.
    pub generation: u64,
    /// The profile's name, or `inline`.
    pub profile: String,
    /// The scenario that supplied the chaos; `None` means the live chaos at the start.
    pub scenario: Option<String>,
    /// `applied` (the system in force) or `draft` (the draft text, simulated without Apply).
    pub source: &'static str,
    /// For a `draft` run, the draft's `rev` it was built from; `None` for `applied`.
    pub draft_rev: Option<u64>,
    /// Milliseconds since the Unix epoch.
    pub started_ms: u64,
    /// Same, once the run ended.
    pub finished_ms: Option<u64>,
    /// The report, when `done`.
    pub summary: Option<Summary>,
    /// What the system costs an hour, estimated (RULES 126): the same sums as Studio's cost card,
    /// with an object store's requests priced at this run's visits. When `done`.
    pub cost: Option<CostReport>,
    /// Why it failed, when `failed`.
    pub error: Option<String>,
    /// A sweep's points in run order, growing while it runs; kept when it fails. Empty for a run.
    pub sweep_points: Vec<Point>,
    /// A sweep's finding, when `done`.
    pub sweep: Option<SweepResult>,
    /// A plan's steps as they are taken, growing while it runs; kept when it fails and once it is
    /// done (`plan.steps` is the answer: it differs when the plan branches off an earlier menu).
    /// Absent for a run and a sweep.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub plan_steps: Vec<Step>,
    /// A plan's answer, when `done`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan: Option<PlanDoc>,
    /// A plan's proposed draft, when `done`: the applied text with the plan's steps patched in.
    /// Heavy, so `list()` strips it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proposed_draft: Option<String>,
    /// A sweep's or a plan's seed: the body's, else the config's. `None` for a run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seed: Option<u64>,
    /// A sweep's highest load factor, as checked. `None` for a run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_factor: Option<f64>,
    /// A sweep ran under the profile's load shape and window (`keep_shape`). Not serialised when off.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub keep_shape: bool,
    /// A sweep's design fingerprint: the system it swept (see `crate::fingerprint`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fingerprint: Option<String>,
    /// The profile a sweep was posted with, when it was written out in the body (not a name from `traffic:`); kept so a report can
    /// say what was swept. Heavy, so `list()` strips it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inline_profile: Option<serde_json::Value>,
    /// A sweep without a scenario: the live chaos it ran under. The fingerprint covers the design
    /// files only, so the chaos in force is recorded beside it (RULES 140). `None` for a run, and
    /// for a sweep under a named `scenario` (that name is the chaos).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live_chaos: Option<LiveChaos>,
    /// A sweep's chaos digest: 12 hex digits over the compiled chaos it ran under, whatever it came
    /// from (RULES 140). With the fingerprint and the seed it says whether two sweeps match.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chaos_digest: Option<String>,
    /// A sweep's scenarios in force that were defined through the control API: no file holds them,
    /// so the re-run command alone cannot repeat them. Empty (absent) for none and for a run.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub runtime_scenarios: Vec<String>,
    /// The log sample, when `done`: served by `/log`, not part of the record's JSON. Shared,
    /// so reading a record does not copy it.
    #[serde(skip)]
    pub(crate) log: Arc<LogSample>,
}

/// The live chaos in force when a sweep started without a scenario.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LiveChaos {
    /// The active scenarios, bottom to top.
    pub scenarios: Vec<String>,
    /// How many live chaos entries (`PUT /chaos`, `kaanal chaos`) were set.
    pub entries: usize,
    /// The first 12 hex digits of SHA-256 over the live entries by name (`control::sweep`).
    pub digest: String,
}

/// What a sweep or plan record keeps besides the run's own fields.
pub struct SweepMeta {
    /// The seed the draws used.
    pub seed: u64,
    /// A sweep's highest load factor on the ladder; `None` for a plan.
    pub max_factor: Option<f64>,
    /// A sweep kept the profile's load shape and window.
    pub keep_shape: bool,
    /// The design fingerprint of the system in force.
    pub fingerprint: String,
    /// The posted profile when it was written out (label `inline`).
    pub inline_profile: Option<serde_json::Value>,
    /// The live chaos, when no scenario was named.
    pub live_chaos: Option<LiveChaos>,
    /// The digest of the compiled chaos.
    pub chaos_digest: String,
    /// The runtime-defined scenarios in force.
    pub runtime_scenarios: Vec<String>,
}

#[derive(Default)]
struct Inner {
    next: u64,
    running: Option<String>,
    runs: VecDeque<RunRecord>,
}

/// The runs, behind one lock held only for bookkeeping, never across a run.
#[derive(Default)]
pub struct SimStore {
    inner: Mutex<Inner>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

impl SimStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts a run record and takes the single run slot.
    ///
    /// # Errors
    /// The id of the run that already holds the slot.
    pub fn begin(
        &self,
        generation: u64,
        profile: &str,
        scenario: Option<&str>,
        source: &'static str,
        draft_rev: Option<u64>,
    ) -> Result<String, String> {
        self.begin_kind(
            generation, profile, scenario, source, draft_rev, "run", None,
        )
    }

    /// Starts a sweep record (always on the system in force) and takes the same single slot.
    ///
    /// # Errors
    /// The id of the run that already holds the slot.
    pub fn begin_sweep(
        &self,
        generation: u64,
        profile: &str,
        scenario: Option<&str>,
        meta: SweepMeta,
    ) -> Result<String, String> {
        self.begin_kind(
            generation,
            profile,
            scenario,
            "applied",
            None,
            "sweep",
            Some(meta),
        )
    }

    /// Starts a plan record (always on the system in force) and takes the same single slot.
    ///
    /// # Errors
    /// The id of the run that already holds the slot.
    pub fn begin_plan(
        &self,
        generation: u64,
        profile: &str,
        scenario: Option<&str>,
        meta: SweepMeta,
    ) -> Result<String, String> {
        self.begin_kind(
            generation,
            profile,
            scenario,
            "applied",
            None,
            "plan",
            Some(meta),
        )
    }

    /// Creates the record under one lock: a sweep or a plan (`meta` given) carries its fields from
    /// the first poll on.
    #[expect(
        clippy::too_many_arguments,
        reason = "one private constructor of three kinds"
    )]
    fn begin_kind(
        &self,
        generation: u64,
        profile: &str,
        scenario: Option<&str>,
        source: &'static str,
        draft_rev: Option<u64>,
        kind: &'static str,
        meta: Option<SweepMeta>,
    ) -> Result<String, String> {
        let mut i = self.lock();
        if let Some(id) = &i.running {
            return Err(id.clone());
        }
        i.next += 1;
        let id = format!("s{}", i.next);
        i.running = Some(id.clone());
        if i.runs.len() == KEEP {
            i.runs.pop_front();
        }
        i.runs.push_back(RunRecord {
            id: id.clone(),
            kind,
            state: "running",
            generation,
            profile: profile.to_string(),
            scenario: scenario.map(ToString::to_string),
            source,
            draft_rev,
            started_ms: now_ms(),
            finished_ms: None,
            summary: None,
            cost: None,
            error: None,
            sweep_points: Vec::new(),
            sweep: None,
            plan_steps: Vec::new(),
            plan: None,
            proposed_draft: None,
            seed: meta.as_ref().map(|m| m.seed),
            max_factor: meta.as_ref().and_then(|m| m.max_factor),
            keep_shape: meta.as_ref().is_some_and(|m| m.keep_shape),
            fingerprint: meta.as_ref().map(|m| m.fingerprint.clone()),
            live_chaos: meta.as_ref().and_then(|m| m.live_chaos.clone()),
            chaos_digest: meta.as_ref().map(|m| m.chaos_digest.clone()),
            runtime_scenarios: meta
                .as_ref()
                .map_or_else(Vec::new, |m| m.runtime_scenarios.clone()),
            inline_profile: meta.and_then(|m| m.inline_profile),
            log: Arc::default(),
        });
        Ok(id)
    }

    /// Ends run `id` with its result and frees the slot.
    pub fn finish(&self, id: &str, result: Result<(Summary, LogSample, CostReport), String>) {
        self.end(id, |r| match result {
            Ok((s, log, cost)) => {
                (r.state, r.summary) = ("done", Some(s));
                r.cost = Some(cost);
                r.log = Arc::new(log);
            }
            Err(e) => (r.state, r.error) = ("failed", Some(e)),
        });
    }

    /// Adds a finished point to sweep `id`.
    pub fn sweep_point(&self, id: &str, p: Point) {
        if let Some(r) = self.lock().runs.iter_mut().find(|r| r.id == id) {
            r.sweep_points.push(p);
        }
    }

    /// Ends sweep `id` with its finding and frees the slot.
    pub fn finish_sweep(&self, id: &str, result: Result<SweepResult, String>) {
        self.end(id, |r| match result {
            // the finding holds every point, sorted; the progress list is spent
            Ok(s) => {
                (r.state, r.sweep) = ("done", Some(s));
                r.sweep_points = Vec::new();
            }
            Err(e) => (r.state, r.error) = ("failed", Some(e)),
        });
    }

    /// The id of the run, sweep or plan that holds the slot, if one does (a cheap check before
    /// work a refused request should not pay for; `begin_*` still decides).
    pub fn running(&self) -> Option<String> {
        self.lock().running.clone()
    }

    /// Adds a step taken to plan `id`.
    pub fn plan_step(&self, id: &str, s: Step) {
        if let Some(r) = self.lock().runs.iter_mut().find(|r| r.id == id) {
            r.plan_steps.push(s);
        }
    }

    /// Ends plan `id` with its answer and proposed draft, and frees the slot.
    pub fn finish_plan(&self, id: &str, result: Result<(PlanDoc, String), String>) {
        self.end(id, |r| match result {
            // the progress is kept (the spec says only that it grows and survives a failure);
            // `plan.steps` is the answer, and differs when the plan branches off an earlier menu
            Ok((p, text)) => (r.state, r.plan, r.proposed_draft) = ("done", Some(p), Some(text)),
            Err(e) => (r.state, r.error) = ("failed", Some(e)),
        });
    }

    /// Frees the slot if `id` holds it, and stamps and fills its record if it is still kept.
    fn end(&self, id: &str, fill: impl FnOnce(&mut RunRecord)) {
        let mut i = self.lock();
        if i.running.as_deref() == Some(id) {
            i.running = None;
        }
        if let Some(r) = i.runs.iter_mut().find(|r| r.id == id) {
            r.finished_ms = Some(now_ms());
            fill(r);
        }
    }

    /// One run, if it is still kept.
    pub fn get(&self, id: &str) -> Option<RunRecord> {
        self.lock().runs.iter().find(|r| r.id == id).cloned()
    }

    /// The kept runs, oldest first, without their summaries, sweep points or plans.
    pub fn list(&self) -> Vec<RunRecord> {
        self.lock()
            .runs
            .iter()
            .map(|r| RunRecord {
                summary: None,
                cost: None,
                sweep_points: Vec::new(),
                sweep: None,
                inline_profile: None,
                plan_steps: Vec::new(),
                plan: None,
                proposed_draft: None,
                log: Arc::default(),
                ..r.clone()
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_slot_and_the_last_eight_are_kept() {
        let s = SimStore::default();
        let first = s.begin(1, "p", None, "applied", None).unwrap();
        assert_eq!(
            s.begin(1, "p", None, "applied", None),
            Err(first.clone()),
            "busy"
        );
        s.finish(&first, Err("boom".into()));
        assert_eq!(s.get(&first).unwrap().state, "failed");
        for _ in 0..8 {
            let id = s.begin(1, "p", None, "draft", Some(3)).unwrap();
            s.finish(&id, Err("x".into()));
        }
        assert!(
            s.get(&first).is_none(),
            "the ninth run pushed the first out"
        );
        assert_eq!(s.list().len(), 8);
    }

    fn meta() -> SweepMeta {
        SweepMeta {
            seed: 7,
            max_factor: Some(8.0),
            keep_shape: false,
            fingerprint: "0123456789ab".into(),
            inline_profile: Some(serde_json::json!({ "rps": 1 })),
            live_chaos: Some(LiveChaos {
                scenarios: vec!["slow".into()],
                entries: 2,
                digest: "abcdef012345".into(),
            }),
            chaos_digest: "c0ffee012345".into(),
            runtime_scenarios: vec!["rt".into()],
        }
    }

    #[test]
    fn a_sweep_record_carries_its_live_chaos_and_the_list_keeps_it() {
        let s = SimStore::default();
        let id = s.begin_sweep(1, "peak", None, meta()).unwrap();
        assert_eq!(s.get(&id).unwrap().live_chaos, meta().live_chaos);
        assert_eq!(
            s.get(&id).unwrap().chaos_digest.as_deref(),
            Some("c0ffee012345")
        );
        assert_eq!(s.get(&id).unwrap().runtime_scenarios, ["rt"]);
        assert_eq!(
            s.list()[0].live_chaos,
            meta().live_chaos,
            "small: the list keeps it"
        );
        // a run records none
        s.finish_sweep(&id, Err("x".into()));
        let run = s.begin(1, "peak", None, "applied", None).unwrap();
        assert!(s.get(&run).unwrap().live_chaos.is_none());
    }

    #[test]
    fn a_named_profile_sweep_has_no_inline_profile() {
        let s = SimStore::default();
        let id = s
            .begin_sweep(
                1,
                "peak",
                None,
                SweepMeta {
                    inline_profile: None,
                    ..meta()
                },
            )
            .unwrap();
        let r = s.get(&id).unwrap();
        assert_eq!(r.seed, Some(7));
        assert!(r.inline_profile.is_none());
    }

    #[test]
    fn a_plan_keeps_its_steps_when_it_fails_and_the_list_strips_them() {
        use kaanal_core::resize::{Move, MoveKind};
        use kaanal_sim::plan::Effect;
        let s = SimStore::default();
        let id = s
            .begin_plan(
                1,
                "peak",
                None,
                SweepMeta {
                    max_factor: None,
                    keep_shape: false,
                    ..meta()
                },
            )
            .unwrap();
        assert_eq!(
            s.begin(1, "p", None, "applied", None),
            Err(id.clone()),
            "one slot"
        );
        let e = Effect {
            p99_ms: 1.0,
            error_rate: 0.0,
            capacity_req_s: None,
        };
        s.plan_step(
            &id,
            Step {
                mv: Move {
                    node: "db".into(),
                    kind: MoveKind::Copies { from: 1, to: 2 },
                },
                price_micro_usd_hr: None,
                price_delta_micro_usd_hr: None,
                before: e.clone(),
                after: e,
                menu: Vec::new(),
                note: None,
            },
        );
        let r = s.get(&id).unwrap();
        assert_eq!(
            (r.kind, r.max_factor, r.plan_steps.len()),
            ("plan", None, 1)
        );
        assert!(s.list()[0].plan_steps.is_empty(), "the list strips them");
        s.finish_plan(&id, Err("boom".into()));
        let r = s.get(&id).unwrap();
        assert_eq!(
            (r.state, r.plan_steps.len()),
            ("failed", 1),
            "kept on failure"
        );
        assert!(r.plan.is_none() && r.proposed_draft.is_none());
    }

    fn point(k: f64) -> Point {
        Point {
            k,
            req_s: 100.0 * k,
            requests: 1000,
            goodput_req_s: 100.0 * k,
            error_rate: 0.0,
            p50_ms: 1.0,
            p95_ms: 2.0,
            p99_ms: 3.0,
            cause: None,
            nodes: Vec::new(),
            over: kaanal_sim::sweep::Over::default(),
        }
    }

    #[test]
    fn store_progress_grows_and_finish_keeps_eight() {
        let s = SimStore::default();
        let first = s.begin_sweep(1, "p", None, meta()).unwrap();
        assert_eq!(s.begin(1, "p", None, "applied", None), Err(first.clone()));
        assert_eq!(
            s.begin_sweep(1, "p", None, meta()),
            Err(first.clone()),
            "one slot"
        );
        let r = s.get(&first).unwrap();
        assert_eq!((r.kind, r.state, r.source), ("sweep", "running", "applied"));
        assert_eq!(r.sweep_points, []);
        assert!(r.sweep.is_none());
        assert_eq!((r.seed, r.max_factor), (Some(7), Some(8.0)));
        assert_eq!(r.fingerprint.as_deref(), Some("0123456789ab"));
        assert!(r.inline_profile.is_some());
        assert!(s.list()[0].inline_profile.is_none(), "the list strips it");
        s.sweep_point(&first, point(0.25));
        s.sweep_point(&first, point(0.5));
        let ks: Vec<f64> = s
            .get(&first)
            .unwrap()
            .sweep_points
            .iter()
            .map(|p| p.k)
            .collect();
        assert_eq!(ks, [0.25, 0.5], "the points grow in run order");
        s.finish_sweep(&first, Err("boom".into()));
        let r = s.get(&first).unwrap();
        assert_eq!(r.state, "failed");
        assert_eq!(r.sweep_points.len(), 2, "a failed sweep keeps what it ran");
        assert_eq!(s.list()[0].sweep_points, [], "the list strips the points");
        // a sweep that finishes OK hands its points to `sweep` and empties the progress list
        let second = s.begin_sweep(1, "p", None, meta()).unwrap();
        s.sweep_point(&second, point(0.25));
        s.finish_sweep(
            &second,
            Ok(SweepResult {
                label: "relative what-if",
                limit: kaanal_sim::sweep::Limit::default(),
                points: vec![point(0.25)],
                verdict: kaanal_sim::sweep::Verdict::HoldsTo {
                    k: 0.25,
                    req_s: 25.0,
                },
                recovers_at: None,
                stopped_at: None,
                first_to_saturate: None,
                dominant_cause: None,
                warnings: Vec::new(),
            }),
        );
        let r = s.get(&second).unwrap();
        assert_eq!(r.state, "done");
        assert_eq!(r.sweep_points, [], "the points moved into `sweep`");
        assert_eq!(r.sweep.unwrap().points.len(), 1);
        for _ in 0..8 {
            let id = s.begin(1, "p", None, "applied", None).unwrap();
            assert_eq!(s.get(&id).unwrap().kind, "run");
            s.finish(&id, Err("x".into()));
        }
        assert!(
            s.get(&first).is_none(),
            "the ninth record pushed the sweep out"
        );
        assert_eq!(s.list().len(), 8);
    }
}
