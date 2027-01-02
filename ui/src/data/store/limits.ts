// The limits the active scenarios set (GET /scenarios/active), so a node card says what the node is
// held to now and not only what the file writes. Polled, because a lease can end, and the CLI or a
// test can switch a scenario, without a click here.

import { useEffect, useMemo } from "react";
import { create } from "zustand";
import { api } from "../api/client";
import type { Doc, LimitRow, NodeDoc } from "../api/types";

const POLL_MS = 3000;

interface LimitsState {
  byNode: Record<string, LimitRow>;
  refresh: () => Promise<void>;
}

export const useLimits = create<LimitsState>((set, get) => ({
  byNode: {},
  refresh: async () => {
    // no system applied yet, or the server went away: nothing is in force
    const rows = await api.getActive().then(
      (a) => a?.limits ?? [],
      () => [],
    );
    const byNode = Object.fromEntries(rows.map((r) => [r.node, r]));
    // the same answer must not redraw every card
    if (JSON.stringify(byNode) !== JSON.stringify(get().byNode)) set({ byNode });
  },
}));

export function useLimitsPoll(): void {
  useEffect(() => {
    const look = () => void useLimits.getState().refresh();
    look();
    const t = setInterval(look, POLL_MS);
    return () => clearInterval(t);
  }, []);
}

/** The node as it runs under `l`: a limit replaces the whole setting, and pool and concurrency are
 * two spellings of the slots. */
export function withLimit(config: NodeDoc, l: LimitRow): NodeDoc {
  const out: Record<string, unknown> = { ...config };
  if (l.pool || l.concurrency !== undefined) {
    delete out.pool;
    delete out.concurrency;
  }
  if (l.pool) out.pool = l.pool;
  if (l.concurrency !== undefined) out.concurrency = l.concurrency;
  if (l.rate_limit) out.rate_limit = l.rate_limit;
  return out as NodeDoc;
}

/** What a node is limited to, in words: `pool 5, queue 0; 100 requests a second, bursts of 20`. */
export function describeLimit(l: LimitRow): string {
  const out: string[] = [];
  const queue = (n?: number) => (n === undefined ? "" : `, queue ${n}`);
  if (typeof l.concurrency === "number") out.push(`concurrency ${l.concurrency}`);
  else if (l.concurrency) {
    out.push(`concurrency ${l.concurrency.limit}${queue(l.concurrency.queue)}`);
  }
  if (l.pool) out.push(`pool ${l.pool.size}${queue(l.pool.queue)}`);
  if (l.rate_limit) {
    const { rps, burst } = l.rate_limit;
    out.push(`${rps} ${rps === 1 ? "request" : "requests"} a second, bursts of ${burst}`);
  }
  return out.join("; ");
}

/** The draft as it runs: every limited node with its limits on. The live figures (slots, how full)
 * are worked out from this, as the server works them out. */
export function useLimitedDoc(doc: Doc | null): Doc | null {
  const byNode = useLimits((s) => s.byNode);
  return useMemo(() => {
    if (!doc?.nodes || Object.keys(byNode).length === 0) return doc;
    const nodes = Object.fromEntries(
      Object.entries(doc.nodes).map(([name, n]) => {
        const l = byNode[name];
        return [name, l && n ? withLimit(n, l) : n];
      }),
    );
    return { ...doc, nodes } as Doc;
  }, [doc, byNode]);
}
