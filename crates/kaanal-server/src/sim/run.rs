//! Running the simulator for the control API. [`execute_run`], [`price_design`] and [`execute_sweep`] are the only
//! places the server calls `kaanal_sim` to run: moving the simulator into its own process later
//! (see `internal/docs/suggestions/2026-10-28-process-isolation.md`) replaces their bodies and
//! nothing else.

use std::collections::BTreeMap;
use std::sync::Arc;

use kaanal_core::cost::{CostReport, egress_flows, estimate_with_egress};
use kaanal_core::{Config, EffectiveChaos, Endpoints, LimitLayer, Topology};
use kaanal_sim::sweep::{Options, Point, SweepResult, sweep};
use kaanal_sim::{Limits, SimConfig, Summary, run_with_limits, summarize};

use super::log::{LogSample, sample};
use crate::generation::Generation;
use crate::state::AppState;

/// Everything one run needs, owned so it can move to a blocking thread.
pub(crate) struct Job {
    /// The system to simulate.
    pub g: Arc<Generation>,
    /// The chaos in force when the run started (live, or one named scenario).
    pub chaos: EffectiveChaos,
    /// The capacity overrides of the scenarios in force.
    pub limits: LimitLayer,
    /// The streams, duration, warmup and seed.
    pub cfg: SimConfig,
}

/// Checks `job` against the server caps without running it, so a request that is too big is a
/// 400 and not a failed run.
///
/// # Errors
/// The simulator's message (rate range, unknown endpoint, workload too large, ...).
pub(crate) fn check(job: &Job) -> Result<(), String> {
    let topo = job.g.topo.with_limits(&job.limits);
    kaanal_sim::check_with_limits(&topo, &job.g.endpoints, &job.cfg, &Limits::server())
}

/// Runs the simulation and folds the report into a summary and a log sample; the other hop
/// records are dropped here.
///
/// # Errors
/// The simulator's message.
pub(crate) fn execute_run(job: &Job) -> Result<(Summary, LogSample, CostReport), String> {
    let topo = job.g.topo.with_limits(&job.limits);
    let report = run_with_limits(
        &topo,
        &job.g.endpoints,
        &job.chaos,
        &job.cfg,
        &Limits::server(),
    )?;
    let log = sample(&report, &topo, &job.g.endpoints, &job.cfg);
    let summary = summarize(&topo, &job.g.endpoints, &job.cfg, &report);
    let cost = cost_of(&job.g.config, &topo, &job.g.endpoints, &job.cfg, &summary);
    Ok((summary, log, cost))
}

/// What design `config` costs an hour with per-use prices at the visits of one run under `cfg`
/// (Step 9c-2: a provider section is priced as the main plan's re-check is). No log, no summary kept.
///
/// # Errors
/// The design does not build, or the simulator's message.
pub(crate) fn price_design(
    config: &Config,
    endpoints: &Endpoints,
    chaos: &EffectiveChaos,
    cfg: &SimConfig,
) -> Result<CostReport, String> {
    let topo = Topology::build(config).map_err(|e| e.to_string())?;
    let report = run_with_limits(&topo, endpoints, chaos, cfg, &Limits::server())?;
    let summary = summarize(&topo, endpoints, cfg, &report);
    Ok(cost_of(config, &topo, endpoints, cfg, &summary))
}

/// **Private.** The cost of `config` at the visits `summary` measured.
fn cost_of(
    config: &Config,
    topo: &Topology,
    endpoints: &Endpoints,
    cfg: &SimConfig,
    summary: &Summary,
) -> CostReport {
    // an object store's requests are priced at what this run sent it
    let visits: BTreeMap<String, f64> = summary
        .nodes
        .iter()
        .map(|n| (n.name.clone(), n.visits_per_s))
        .collect();
    // and what its streams send out to the internet: rate x response size, by the cloud of the entry node
    let flows = egress_flows(
        config,
        topo,
        endpoints,
        cfg.streams.iter().map(|s| {
            #[allow(clippy::cast_precision_loss)]
            (s.endpoint_key.as_str(), s.rate_per_s * s.resp_bytes as f64)
        }),
    );
    estimate_with_egress(config, &visits, &flows)
}

/// Sweeps `job` under the server caps; `job.cfg`'s duration and warmup are ignored (each point
/// sizes its own). `on_point` sees each point as it finishes.
///
/// # Errors
/// The sweep's message (bad options, a lowest point too large, a run error).
pub(crate) fn execute_sweep(
    job: &Job,
    opts: &Options,
    on_point: &mut dyn FnMut(&Point),
) -> Result<SweepResult, String> {
    sweep(
        &job.g.topo,
        &job.g.endpoints,
        &job.chaos,
        &job.cfg,
        opts,
        &Limits::server(),
        on_point,
    )
}

/// Frees the run slot with a failure if the run never reported: a panic in the simulator, or a
/// closure the blocking pool dropped without running (it owns the state, so `Drop` still runs).
pub(crate) struct Slot {
    st: Arc<AppState>,
    id: String,
    done: bool,
}

impl Slot {
    /// Guards run `id`.
    pub(crate) fn new(st: Arc<AppState>, id: String) -> Self {
        Slot {
            st,
            id,
            done: false,
        }
    }

    /// Records the result and releases the slot.
    pub(crate) fn finish(mut self, result: Result<(Summary, LogSample, CostReport), String>) {
        self.done = true;
        self.st.sims.finish(&self.id, result);
    }

    /// Records the sweep's finding and releases the slot.
    pub(crate) fn finish_sweep(mut self, result: Result<SweepResult, String>) {
        self.done = true;
        self.st.sims.finish_sweep(&self.id, result);
    }

    /// Records the plan and its proposed draft, and releases the slot.
    pub(crate) fn finish_plan(
        mut self,
        result: Result<(super::plan_draft::PlanDoc, String), String>,
    ) {
        self.done = true;
        self.st.sims.finish_plan(&self.id, result);
    }
}

impl Drop for Slot {
    fn drop(&mut self) {
        if !self.done {
            self.st.sims.finish(
                &self.id,
                Err("the run, sweep or plan stopped unexpectedly".into()),
            );
        }
    }
}
