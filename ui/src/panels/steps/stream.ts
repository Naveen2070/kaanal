// A route's `stream:` (server-sent events) as the panel reads and patches it. The limits are the
// loader's (`kaanal-core/src/config/stream.rs`), said here so a bad value is refused in its box
// instead of leaving a draft the server cannot run.

import type { Doc, Op } from "../../data/api/types";

export const MAX_EVENTS = 1000;
export const MAX_SENT = 10_000;
const MAX_INTERVAL_MS = 3_600_000;
/** What a route cannot also set and stream. */
const CONFLICTS = ["override", "collection", "total"] as const;

export interface StreamEvent {
  event: string;
  id: string;
  data: unknown;
}

export interface Stream {
  events: StreamEvent[];
  interval: string;
  repeat: number | null;
}

const isObj = (v: unknown): v is Record<string, unknown> =>
  typeof v === "object" && v !== null && !Array.isArray(v);

const entryOf = (doc: Doc, key: string): Record<string, unknown> | undefined => {
  const eps = doc.endpoints;
  const entry = isObj(eps) ? eps[key] : undefined;
  return isObj(entry) ? entry : undefined;
};

const text = (v: unknown): string =>
  typeof v === "string" || typeof v === "number" || typeof v === "boolean" ? String(v) : "";

export const canStream = (key: string): boolean => key.startsWith("GET ");

/** The keys on the route that rule a stream out. */
export const conflicts = (doc: Doc, key: string): string[] =>
  CONFLICTS.filter((k) => entryOf(doc, key)?.[k] !== undefined);

/** `undefined` when the route does not stream, `null` when it is written in a form not read here. */
export function readStream(doc: Doc, key: string): Stream | null | undefined {
  const raw = entryOf(doc, key)?.stream;
  if (raw === undefined) return undefined;
  if (!isObj(raw) || !Array.isArray(raw.events) || !raw.events.every(isObj)) return null;
  return {
    events: raw.events.map((e) => ({ event: text(e.event), id: text(e.id), data: e.data })),
    interval: text(raw.interval),
    repeat: typeof raw.repeat === "number" ? raw.repeat : null,
  };
}

/** `data` as its box shows it: a string as written, anything else as JSON. */
export const dataText = (data: unknown): string =>
  typeof data === "string" ? data : JSON.stringify(data ?? null, null, 2);

/** An object or a list typed as JSON is kept as one; anything else is sent as the text typed. */
export function parseData(typed: string): unknown {
  if (/^\s*[[{]/.test(typed)) {
    try {
      return JSON.parse(typed) as unknown;
    } catch {
      return typed;
    }
  }
  return typed;
}

const UNIT_MS: Record<string, number> = { ms: 1, s: 1000, m: 60_000, h: 3_600_000 };

/** Why `typed` cannot be the gap between events, or `null` when it can. */
export function intervalProblem(typed: string): string | null {
  const parts = typed.trim();
  if (parts === "" || parts === "0") return null;
  if (!/^(\d+\s*(ms|s|m|h)\s*)+$/.test(parts)) return "Write a time like 500ms, 2s or 1m.";
  let ms = 0;
  for (const [, n, unit] of parts.matchAll(/(\d+)\s*(ms|s|m|h)/g)) {
    ms += Number(n) * (UNIT_MS[unit ?? ""] ?? 0);
  }
  return ms > MAX_INTERVAL_MS ? "At most 1h between events." : null;
}

/** The most times a list of `events` events may be sent. */
export const maxRepeat = (events: number): number => Math.floor(MAX_SENT / Math.max(events, 1));

const sample = () => ({ data: { message: "hello" } });

/** The patch that makes a route stream, creating the route's entry if need be. */
export function startOps(doc: Doc, key: string): Op[] {
  const value = { events: [sample()] };
  if (!isObj(doc.endpoints)) {
    return [{ op: "insert", path: ["endpoints"], value: { [key]: { stream: value } } }];
  }
  return entryOf(doc, key)
    ? [{ op: "insert", path: ["endpoints", key, "stream"], value }]
    : [{ op: "insert", path: ["endpoints", key], value: { stream: value } }];
}

export const stopOps = (key: string): Op[] => [
  { op: "remove", path: ["endpoints", key, "stream"] },
];

export const addEventOps = (key: string): Op[] => [
  { op: "append", path: ["endpoints", key, "stream", "events"], value: sample() },
];

export const removeEventOps = (key: string, i: number): Op[] => [
  { op: "remove", path: ["endpoints", key, "stream", "events", i] },
];

/** The patch that sets one key at `under` the stream; `undefined` takes it out. */
export function setOps(
  doc: Doc,
  key: string,
  under: readonly (string | number)[],
  value: unknown,
): Op[] {
  let at: unknown = entryOf(doc, key)?.stream;
  for (const step of under) {
    at = (at as Record<string | number, unknown> | undefined)?.[step];
  }
  const path = ["endpoints", key, "stream", ...under];
  if (value === undefined) return at === undefined ? [] : [{ op: "remove", path }];
  return [{ op: at === undefined ? "insert" : "set", path, value }];
}
