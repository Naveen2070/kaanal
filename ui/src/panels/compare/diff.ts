// What changed between two finished runs, worked out in the browser from their summaries: a table
// of rows, each with the figure in both runs, the change, and whether it is better or worse. No
// server call: the two RunRecords carry everything. A relative what-if, like every figure here.

import { fmtMs, twoSignificant } from "../../canvas/metrics";
import type { RunRecord, Summary } from "../../data/api/types";

export type Verdict = "better" | "worse" | "same";

export interface Row {
  label: string;
  /** The figure in the first run, as text; "-" when that run has none. */
  a: string;
  b: string;
  /** "+12%", "-3.2 ms" or "no change". */
  change: string;
  verdict: Verdict;
}

export interface NodeRows {
  name: string;
  /** "only in the first run" or "only in the second run", else null. */
  note: string | null;
  rows: Row[];
}

export interface RunDiff {
  /** What differed in how the two were run, in words: the profile, the scenario, the source. */
  setup: string[];
  headline: Row[];
  nodes: NodeRows[];
  /** The run's own first limit, for each. */
  firstLimit: { a: string; b: string; same: boolean };
}

/** A change smaller than this share of the first figure reads as no change (a few percent is noise). */
const NOISE = 0.05;

const num = (n: number, digits = 0) => n.toLocaleString("en-US", { maximumFractionDigits: digits });
const pct = (n: number) => `${num(n * 100, n < 0.1 ? 1 : 0)}%`;

/** A figure that may be missing: null, NaN and infinity all mean "none". */
function finite(n: number | null | undefined): number | null {
  return typeof n === "number" && Number.isFinite(n) ? n : null;
}

interface Spec {
  label: string;
  a: number | null;
  b: number | null;
  /** Text of one figure. */
  show: (n: number) => string;
  /** Text of the change in absolute terms, for a figure whose relative change is not the point. */
  delta?: (d: number) => string;
  /** Whether a bigger figure is the better one: true, false, or null when neither is (volume). */
  higherIsBetter: boolean | null;
  /** The smallest absolute difference that counts, beside the relative noise floor. */
  floor?: number;
}

/** One row from a spec. */
function rowOf(s: Spec): Row {
  const { a, b } = s;
  const shown = (n: number | null) => (n === null ? "-" : s.show(n));
  if (a === null || b === null) {
    return { label: s.label, a: shown(a), b: shown(b), change: "-", verdict: "same" };
  }
  const d = b - a;
  const small = Math.abs(d) <= Math.max(NOISE * Math.abs(a), s.floor ?? 0);
  if (small) {
    return { label: s.label, a: shown(a), b: shown(b), change: "no change", verdict: "same" };
  }
  const sign = d > 0 ? "+" : "-";
  const change =
    s.delta !== undefined
      ? `${sign}${s.delta(Math.abs(d))}`
      : a === 0
        ? `${sign}${s.show(Math.abs(d))}`
        : `${sign}${num((Math.abs(d) / Math.abs(a)) * 100, Math.abs(d / a) < 0.1 ? 1 : 0)}%`;
  const verdict: Verdict =
    s.higherIsBetter === null ? "same" : d > 0 === s.higherIsBetter ? "better" : "worse";
  return { label: s.label, a: shown(a), b: shown(b), change, verdict };
}

const goodput = (s: Summary) => (s.window_s > 0 ? (s.requests - s.failed) / s.window_s : null);
const failShare = (s: Summary) => (s.requests > 0 ? s.failed / s.requests : null);

/** The load a node can take before it saturates, or null; the smallest across nodes and wires. */
function firstLimit(s: Summary): string {
  let best: { at: number; name: string } | null = null;
  const see = (at: number | null | undefined, name: string) => {
    if (typeof at === "number" && at > 0 && (best === null || at < best.at)) best = { at, name };
  };
  for (const n of s.nodes) see(n.saturates_at_req_s, n.name);
  for (const l of s.links) see(l.saturates_at_req_s, `${l.from} → ${l.to}`);
  const b = best as { at: number; name: string } | null;
  return b ? `${b.name} at ${twoSignificant(b.at)} req/s` : "nothing";
}

/** How the two were run, in words: only what differs. */
function setupOf(a: RunRecord, b: RunRecord): string[] {
  const out: string[] = [];
  if (a.profile !== b.profile) out.push(`profile ${a.profile} → ${b.profile}`);
  if ((a.scenario ?? "live chaos") !== (b.scenario ?? "live chaos")) {
    out.push(`chaos ${a.scenario ?? "live chaos"} → ${b.scenario ?? "live chaos"}`);
  }
  if (a.source !== b.source) out.push(`${a.source} system → ${b.source} system`);
  if (a.generation !== b.generation && a.source === "applied" && b.source === "applied") {
    out.push(`system applied ${a.generation} times → ${b.generation}`);
  }
  if (a.summary && b.summary && Math.abs(a.summary.window_s - b.summary.window_s) > 0.5) {
    out.push(`window ${num(a.summary.window_s)} s → ${num(b.summary.window_s)} s`);
  }
  return out;
}

function nodeRows(
  a: Summary["nodes"][number] | undefined,
  b: Summary["nodes"][number] | undefined,
) {
  const f = (pick: (n: Summary["nodes"][number]) => number | null | undefined) => ({
    a: a ? finite(pick(a)) : null,
    b: b ? finite(pick(b)) : null,
  });
  return [
    rowOf({
      label: "Busy",
      ...f((n) => n.utilization),
      show: pct,
      delta: (d) => `${num(d * 100, 1)} points`,
      higherIsBetter: false,
      floor: 0.02,
    }),
    rowOf({
      label: "Mean wait",
      ...f((n) => n.mean_wait_ms),
      show: (n) => fmtMs(n, 1),
      delta: (d) => fmtMs(d, 1),
      higherIsBetter: false,
      floor: 0.1,
    }),
    rowOf({
      label: "Visits a second",
      ...f((n) => n.visits_per_s),
      show: (n) => num(n, 1),
      higherIsBetter: null,
    }),
    rowOf({
      label: "Saturates at",
      ...f((n) => n.saturates_at_req_s),
      show: (n) => `${twoSignificant(n)} req/s`,
      higherIsBetter: true,
    }),
  ];
}

/**
 * The changes from run `a` to run `b`. Both must have finished with a summary (the caller checks);
 * "better" and "worse" are the direction a person reading the row would call it, and a row inside
 * the noise floor reads "no change".
 */
export function diffRuns(a: RunRecord, b: RunRecord): RunDiff | null {
  const sa = a.summary;
  const sb = b.summary;
  if (!sa || !sb) return null;
  const headline = [
    rowOf({
      label: "Requests",
      a: sa.requests,
      b: sb.requests,
      show: (n) => num(n),
      higherIsBetter: null,
    }),
    rowOf({
      label: "Goodput a second",
      a: goodput(sa),
      b: goodput(sb),
      show: (n) => num(n, 1),
      higherIsBetter: true,
    }),
    rowOf({
      label: "Failed",
      a: failShare(sa),
      b: failShare(sb),
      show: pct,
      delta: (d) => `${num(d * 100, 1)} points`,
      higherIsBetter: false,
      floor: 0.005,
    }),
    ...(
      [
        ["p50", (s: Summary) => s.latency.p50_ms],
        ["p95", (s: Summary) => s.latency.p95_ms],
        ["p99", (s: Summary) => s.latency.p99_ms],
        ["Slowest", (s: Summary) => s.latency.max_ms],
      ] as const
    ).map(([label, pick]) =>
      rowOf({
        label,
        a: finite(pick(sa)),
        b: finite(pick(sb)),
        show: (n) => fmtMs(n, 1),
        delta: (d) => fmtMs(d, 1),
        higherIsBetter: false,
        floor: 0.5,
      }),
    ),
  ];
  const names = [...new Set([...sa.nodes, ...sb.nodes].map((n) => n.name))];
  const nodes: NodeRows[] = names.map((name) => {
    const na = sa.nodes.find((n) => n.name === name);
    const nb = sb.nodes.find((n) => n.name === name);
    return {
      name,
      note: !na ? "only in the second run" : !nb ? "only in the first run" : null,
      rows: nodeRows(na, nb),
    };
  });
  const [la, lb] = [firstLimit(sa), firstLimit(sb)];
  return { setup: setupOf(a, b), headline, nodes, firstLimit: { a: la, b: lb, same: la === lb } };
}

/** A node worth showing first: one whose rows moved. A node with no movement is folded away. */
export function moved(n: NodeRows): boolean {
  return n.note !== null || n.rows.some((r) => r.verdict !== "same" || r.change !== "no change");
}
