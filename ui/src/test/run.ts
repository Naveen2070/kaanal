// Finished runs for tests: a RunRecord with a summary, and the figures a test changes.

import type { RunRecord, Summary } from "../data/api/types";
import { nodeSummary } from "./summary";

/** A summary of a 30 s run with an `app` node; `over` replaces any top-level field. */
export function runSummary(over: Partial<Summary> = {}): Summary {
  return {
    label: "relative what-if, not a prediction",
    window_s: 30,
    requests: 3000,
    failed: 0,
    errors: {},
    warnings: [],
    latency: { p50_ms: 20, p95_ms: 30, p99_ms: 40, max_ms: 60, buckets: [] },
    series: { window_s: 1, done: [], failed: [], p99_ms: [] },
    streams: [],
    nodes: [nodeSummary({ name: "app", utilization: 0.25, mean_wait_ms: 0.5 })],
    links: [],
    bottlenecks: [],
    ...over,
  };
}

/** A finished run record. */
export function runRecord(id: string, over: Partial<RunRecord> = {}): RunRecord {
  return {
    id,
    kind: "run",
    state: "done",
    generation: 1,
    profile: "peak",
    scenario: null,
    source: "applied",
    draft_rev: null,
    started_ms: 0,
    finished_ms: 1,
    summary: runSummary(),
    ...over,
  };
}
