// Compare any two of the runs the server still keeps: pick a first and a second, see each figure in
// both, the change, and whether it is better or worse. Opens from Results. The figures are worked
// out here from the two run summaries (diff.ts); a relative what-if, never a prediction.

import { useEffect, useId, useState } from "react";
import { api } from "../../data/api/client";
import type { RunRecord } from "../../data/api/types";
import { useRun } from "../../data/store/run";
import { diffRuns, moved, type Row, type Verdict } from "./diff";

const TONE: Record<Verdict, string> = {
  better: "text-ok",
  worse: "text-negative",
  same: "text-muted",
};

/** Words for a screen reader and a colour-blind reader: the colour alone must not carry it. */
const WORD: Record<Verdict, string> = { better: "better", worse: "worse", same: "" };

/** `Run 3 · bursty · live chaos`: what a person needs to tell the runs apart. */
function labelOf(r: RunRecord): string {
  return `Run ${r.id.replace(/^s/, "")} · ${r.profile} · ${r.scenario ?? "live chaos"}${r.source === "draft" ? " · draft" : ""}`;
}

function Table({ caption, rows }: { caption: string; rows: Row[] }) {
  return (
    <table className="mb-2 w-full text-xs">
      <caption className="sr-only">{caption}</caption>
      <thead>
        <tr className="text-left text-muted">
          <th scope="col" className="py-0.5 pr-2 font-normal">
            <span className="sr-only">Figure</span>
          </th>
          <th scope="col" className="py-0.5 pr-2 text-right font-normal">
            First
          </th>
          <th scope="col" className="py-0.5 pr-2 text-right font-normal">
            Second
          </th>
          <th scope="col" className="py-0.5 text-right font-normal">
            Change
          </th>
        </tr>
      </thead>
      <tbody>
        {rows.map((r) => (
          <tr key={r.label} className="border-t border-border">
            <th scope="row" className="py-0.5 pr-2 text-left font-normal">
              {r.label}
            </th>
            <td className="py-0.5 pr-2 text-right tabular-nums">{r.a}</td>
            <td className="py-0.5 pr-2 text-right tabular-nums">{r.b}</td>
            <td className={`py-0.5 text-right tabular-nums ${TONE[r.verdict]}`}>
              {r.change}
              {WORD[r.verdict] ? <span className="sr-only"> ({WORD[r.verdict]})</span> : null}
              {r.verdict !== "same" ? (
                <span aria-hidden> {r.verdict === "better" ? "▲" : "▼"}</span>
              ) : null}
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}

/** What was fetched for one pair of picks (`key`); a result for other picks is ignored. */
type Fetched = { key: string; a?: RunRecord; b?: RunRecord; error?: string };

export function RunCompare() {
  const firstId = useId();
  const secondId = useId();
  const [runs, setRuns] = useState<RunRecord[] | null>(null);
  const [{ first, second }, setPicks] = useState({ first: "", second: "" });
  const [fetched, setFetched] = useState<Fetched | null>(null);
  const [listError, setListError] = useState<string | null>(null);

  // the runs the server keeps: finished, plain runs (not sweeps or plans), newest first. Read again
  // when a run finishes while this is open; picks the server still keeps stay as they are
  const newest = useRun((s) => s.latest?.id);
  useEffect(() => {
    let live = true;
    api
      .listRuns()
      .then(({ runs: all }) => {
        if (!live) return;
        const done = all.filter((r) => (r.kind ?? "run") === "run" && r.state === "done").reverse();
        setRuns(done);
        const kept = (id: string) => done.some((r) => r.id === id);
        setPicks((p) =>
          kept(p.first) && kept(p.second)
            ? p
            : { first: done[1]?.id ?? "", second: done[0]?.id ?? "" },
        );
      })
      .catch((e: unknown) => live && setListError(e instanceof Error ? e.message : String(e)));
    return () => {
      live = false;
    };
  }, [newest]);

  // each pick is fetched whole: the list has no summaries
  const key = `${first}|${second}`;
  useEffect(() => {
    if (!first || !second || first === second) return;
    let live = true;
    Promise.all([api.getRun(first), api.getRun(second)])
      .then(([a, b]) => live && setFetched({ key: `${first}|${second}`, a, b }))
      .catch((e: unknown) => {
        if (live) {
          setFetched({
            key: `${first}|${second}`,
            error: e instanceof Error ? e.message : String(e),
          });
        }
      });
    return () => {
      live = false;
    };
  }, [first, second]);
  const current = fetched?.key === key ? fetched : null;
  const problem = listError ?? current?.error ?? null;

  if (runs === null && problem === null) {
    return <p className="text-xs text-muted">Reading the runs…</p>;
  }
  if (runs !== null && runs.length < 2) {
    return (
      <p className="text-xs text-muted">
        Two finished runs are needed to compare. The server keeps the last eight.
      </p>
    );
  }
  const diff = current?.a && current.b ? diffRuns(current.a, current.b) : null;
  const options = (runs ?? []).map((r) => (
    <option key={r.id} value={r.id}>
      {labelOf(r)}
    </option>
  ));
  const shown = diff?.nodes.filter(moved) ?? [];
  const still = (diff?.nodes.length ?? 0) - shown.length;
  return (
    <div className="text-xs">
      <div className="mb-2 grid grid-cols-[auto_1fr] items-center gap-x-2 gap-y-1">
        <label htmlFor={firstId}>First</label>
        <select
          id={firstId}
          value={first}
          onChange={(e) => setPicks((p) => ({ ...p, first: e.target.value }))}
          className="min-h-6 min-w-0 rounded-md border border-control bg-card px-1"
        >
          {options}
        </select>
        <label htmlFor={secondId}>Second</label>
        <select
          id={secondId}
          value={second}
          onChange={(e) => setPicks((p) => ({ ...p, second: e.target.value }))}
          className="min-h-6 min-w-0 rounded-md border border-control bg-card px-1"
        >
          {options}
        </select>
      </div>
      {problem ? (
        <p role="alert" className="text-negative">
          {problem}
        </p>
      ) : null}
      {first === second && first !== "" ? (
        <p className="text-muted">Pick two different runs.</p>
      ) : null}
      {current?.a && current.b && !diff ? (
        <p className="text-muted">One of these runs has no figures.</p>
      ) : null}
      {diff && first !== second ? (
        <>
          {diff.setup.length > 0 ? (
            <p className="mb-2 rounded-lg border border-border p-2">
              <span className="text-muted">What differed: </span>
              {diff.setup.join(" · ")}
            </p>
          ) : (
            <p className="mb-2 text-muted">Same profile, chaos and system.</p>
          )}
          <Table caption="The whole system, first run against second" rows={diff.headline} />
          <p className="mb-2">
            <span className="text-muted">Breaks first: </span>
            {diff.firstLimit.same
              ? `${diff.firstLimit.a} in both`
              : `${diff.firstLimit.a} → ${diff.firstLimit.b}`}
          </p>
          {shown.map((n) => (
            <details key={n.name} open className="mb-1">
              <summary className="cursor-pointer font-medium">
                {n.name}
                {n.note ? <span className="font-normal text-muted"> · {n.note}</span> : null}
              </summary>
              <Table caption={`${n.name}, first run against second`} rows={n.rows} />
            </details>
          ))}
          {still > 0 ? (
            <p className="text-muted">
              {still === 1 ? "1 component" : `${still} components`} did not move.
            </p>
          ) : null}
        </>
      ) : null}
    </div>
  );
}
