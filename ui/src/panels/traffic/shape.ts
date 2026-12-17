// The traffic builder's load shape: how a profile's rate moves during a run (`shape:` under
// `traffic.NAME`). The form keeps what was typed as text, so a half-typed number is never lost,
// and `shapeOps` writes it back. Pure, so it is tested without a dialog.

import type { Doc, Op } from "../../data/api/types";

export const SHAPE_KINDS = ["steady", "ramp", "spike", "bursty"] as const;
export type ShapeKind = (typeof SHAPE_KINDS)[number];

/** The most a ramp end, a spike or a burst may multiply the rate by (the config's own limit). */
export const MAX_FACTOR = 100;
const MIN_SPAN_MS = 1;
const MAX_SPAN_MS = 3_600_000;

export interface ShapeForm {
  kind: ShapeKind;
  /** The fields a kind uses, as typed. */
  from: string;
  to: string;
  at: string;
  hold: string;
  factor: string;
  high: string;
  low: string;
  /** The file holds a shape this form cannot show; it is left as written. */
  foreign: boolean;
}

export const STEADY: ShapeForm = {
  kind: "steady",
  from: "0.5",
  to: "2",
  at: "10s",
  hold: "5s",
  factor: "5",
  high: "2s",
  low: "8s",
  foreign: false,
};

type Obj = Record<string, unknown>;
const isObj = (x: unknown): x is Obj => x !== null && typeof x === "object" && !Array.isArray(x);

const UNIT_MS: Record<string, number> = {
  ms: 1,
  s: 1000,
  sec: 1000,
  m: 60_000,
  min: 60_000,
  h: 3_600_000,
  hr: 3_600_000,
};

/** A span as the config writes it (`500ms`, `30s`, `2m`, `1m 30s`) in milliseconds; null if unreadable. */
export function parseSpan(text: string): number | null {
  const t = text.trim().toLowerCase();
  if (!/^(\d+(\.\d+)?\s*[a-z]+\s*)+$/.test(t)) return null;
  let total = 0;
  for (const [, n, u] of t.matchAll(/(\d+(?:\.\d+)?)\s*([a-z]+)/g)) {
    const per = UNIT_MS[u as string];
    if (per === undefined) return null;
    total += Number(n) * per;
  }
  return Number.isFinite(total) ? total : null;
}

const text = (v: unknown, fallback: string): string =>
  typeof v === "number" || typeof v === "string" ? String(v) : fallback;

/** The shape `profile` has now; steady when it has none. */
export function shapeFrom(doc: Doc | null | undefined, profile: string): ShapeForm {
  const t = doc?.traffic;
  const p = isObj(t) && isObj(t[profile]) ? (t[profile] as Obj) : null;
  const s = p?.shape;
  if (s === undefined || s === null) return { ...STEADY };
  if (
    !isObj(s) ||
    !(SHAPE_KINDS as readonly string[]).includes(String(s.type)) ||
    s.type === "steady"
  ) {
    return { ...STEADY, foreign: true };
  }
  return {
    ...STEADY,
    kind: s.type as ShapeKind,
    from: text(s.from, STEADY.from),
    to: text(s.to, STEADY.to),
    at: text(s.at, STEADY.at),
    hold: text(s.hold, STEADY.hold),
    factor: text(s.factor, STEADY.factor),
    high: text(s.high, STEADY.high),
    low: text(s.low, STEADY.low),
  };
}

const num = (t: string): number => (t.trim() === "" ? NaN : Number(t));

/** What is wrong with the form, in words, one line per problem; empty when it can be applied. */
export function shapeProblems(f: ShapeForm): string[] {
  if (f.foreign || f.kind === "steady") return [];
  const out: string[] = [];
  const factor = (label: string, t: string, lo: number) => {
    const n = num(t);
    if (!(n >= lo && n <= MAX_FACTOR)) out.push(`Shape: ${label} is ${lo} to ${MAX_FACTOR}.`);
  };
  const span = (label: string, t: string, min: number) => {
    const ms = parseSpan(t);
    if (ms === null || ms < min || ms > MAX_SPAN_MS) {
      out.push(`Shape: ${label} is a time such as 500ms or 30s, up to 1h.`);
    }
  };
  if (f.kind === "ramp") {
    factor("the start", f.from, 0);
    factor("the end", f.to, 0);
    if (num(f.from) === 0 && num(f.to) === 0)
      out.push("Shape: the start and end cannot both be 0.");
  } else if (f.kind === "spike") {
    const at = parseSpan(f.at);
    if (at === null) out.push("Shape: the start is a time such as 10s.");
    span("the hold", f.hold, MIN_SPAN_MS);
    factor("the factor", f.factor, 1);
  } else {
    factor("the factor", f.factor, 1);
    span("a burst", f.high, MIN_SPAN_MS);
    span("a lull", f.low, MIN_SPAN_MS);
  }
  return out;
}

/** The `shape:` value the form means; null for steady (no key at all). */
export function shapeValue(f: ShapeForm): Obj | null {
  switch (f.kind) {
    case "steady":
      return null;
    case "ramp":
      return { type: "ramp", from: num(f.from), to: num(f.to) };
    case "spike":
      return { type: "spike", at: f.at.trim(), hold: f.hold.trim(), factor: num(f.factor) };
    case "bursty":
      return { type: "bursty", factor: num(f.factor), high: f.high.trim(), low: f.low.trim() };
  }
}

/** One line on what the shape does to the rate, shown under the picker. */
export function shapeHint(f: ShapeForm): string {
  switch (f.kind) {
    case "steady":
      return "The rate stays the same all run.";
    case "ramp":
      return `The rate goes from ${f.from}× to ${f.to}× over the run.`;
    case "spike":
      return `The rate is ${f.factor}× for ${f.hold}, starting ${f.at} in.`;
    case "bursty":
      return `Bursts ${f.factor}× the lull rate, about ${f.high} long, with lulls of about ${f.low}. The average rate stays the same.`;
  }
}

/**
 * The patch that gives `profile` the form's shape, for a profile that already exists in `doc`:
 * set, insert or remove `shape`. Nothing when the file holds a shape the form cannot show, or when
 * steady meets no shape. A profile that does not exist yet takes the value in its creation instead.
 */
export function shapeOps(doc: Doc, profile: string, f: ShapeForm): Op[] {
  if (f.foreign) return [];
  const t = doc.traffic;
  const p = isObj(t) && isObj(t[profile]) ? (t[profile] as Obj) : null;
  if (p === null) return [];
  const value = shapeValue(f);
  const path = ["traffic", profile, "shape"];
  if (value === null) return "shape" in p ? [{ op: "remove", path }] : [];
  return [{ op: "shape" in p ? "set" : "insert", path, value }];
}
