// The server-sent events of one GET route: the gap, how often the list is sent, and each event.
// A box commits when it is left (Enter leaves a one-line box), so one edit is one patch.

import { useState } from "react";
import type { Doc } from "../../data/api/types";
import { useDraft } from "../../data/store/draft";
import {
  MAX_EVENTS,
  addEventOps,
  canStream,
  conflicts,
  dataText,
  intervalProblem,
  maxRepeat,
  parseData,
  readStream,
  removeEventOps,
  setOps,
  startOps,
  stopOps,
} from "./stream";

const BOX =
  "mt-0.5 w-full rounded-md border border-control bg-sheet px-1.5 py-1 font-mono text-xs focus-visible:outline-2 focus-visible:outline-accent";
const BUTTON =
  "min-h-6 rounded-md border border-control px-2 py-0.5 text-xs hover:bg-raised focus-visible:outline-2 focus-visible:outline-accent disabled:opacity-50";

export function StreamFields({ doc, routeKey }: { doc: Doc; routeKey: string }) {
  const patch = useDraft((s) => s.patch);
  if (!canStream(routeKey)) return null;
  const stream = readStream(doc, routeKey);
  const set = (under: (string | number)[], value: unknown) =>
    void patch(setOps(doc, routeKey, under, value));
  const blocked = conflicts(doc, routeKey);
  return (
    <fieldset className="m-0 mt-3 min-w-0 border-0 border-t border-border p-0 pt-2">
      <legend className="pr-2 text-xs font-medium">Server-sent events</legend>
      {stream === undefined ? (
        blocked.length > 0 ? (
          <p className="m-0 text-xs text-muted">
            This route sets {blocked.join(" and ")}, so it cannot also stream.
          </p>
        ) : (
          <>
            <p className="mt-0 mb-2 text-xs text-muted">
              Answer with events sent one after another instead of one body.
            </p>
            <button
              type="button"
              className={BUTTON}
              onClick={() => void patch(startOps(doc, routeKey))}
            >
              Stream events
            </button>
          </>
        )
      ) : stream === null ? (
        <p className="m-0 text-xs text-muted">
          This stream is written in a form this panel does not read, so it is left as it is.
        </p>
      ) : (
        <>
          <Box
            label="Gap between events"
            name="interval"
            value={stream.interval}
            placeholder="1s"
            problem={intervalProblem}
            onCommit={(t) => set(["interval"], t.trim() || undefined)}
          />
          <Box
            label="Times the list is sent"
            name="repeat"
            value={stream.repeat === null ? "" : String(stream.repeat)}
            placeholder="1"
            problem={(t) => {
              const max = maxRepeat(stream.events.length);
              const n = Number(t);
              return t.trim() === "" || (Number.isInteger(n) && n >= 1 && n <= max)
                ? null
                : `A whole number from 1 to ${max}.`;
            }}
            onCommit={(t) => set(["repeat"], t.trim() === "" ? undefined : Number(t))}
          />
          <ol className="m-0 list-none p-0">
            {stream.events.map((e, i) => (
              <li key={`${routeKey} ${i}`} className="mb-2 rounded-md border border-border p-2">
                <div className="flex gap-2">
                  {(["event", "id"] as const).map((field) => (
                    <div key={field} className="min-w-0 flex-1">
                      <Box
                        label={field === "event" ? "Event name" : "Id"}
                        aria={`${field === "event" ? "Event name" : "Id"} of event ${i + 1}`}
                        name={`${field}-${i}`}
                        value={e[field]}
                        placeholder="None"
                        onCommit={(t) => set(["events", i, field], t || undefined)}
                      />
                    </div>
                  ))}
                </div>
                <label className="block text-xs">
                  Data
                  <textarea
                    key={dataText(e.data)}
                    name={`data-${i}`}
                    aria-label={`Data of event ${i + 1}`}
                    rows={3}
                    spellCheck={false}
                    defaultValue={dataText(e.data)}
                    onBlur={(ev) => {
                      if (ev.target.value !== dataText(e.data)) {
                        set(["events", i, "data"], parseData(ev.target.value));
                      }
                    }}
                    className={BOX}
                  />
                </label>
                <button
                  type="button"
                  className={`${BUTTON} mt-1`}
                  disabled={stream.events.length === 1}
                  onClick={() => void patch(removeEventOps(routeKey, i))}
                >
                  Remove event {i + 1}
                </button>
              </li>
            ))}
          </ol>
          <div className="flex flex-wrap gap-2">
            <button
              type="button"
              className={BUTTON}
              disabled={
                stream.events.length >= MAX_EVENTS ||
                (stream.repeat ?? 1) > maxRepeat(stream.events.length + 1)
              }
              onClick={() => void patch(addEventOps(routeKey))}
            >
              Add event
            </button>
            <button type="button" className={BUTTON} onClick={() => void patch(stopOps(routeKey))}>
              Stop streaming
            </button>
          </div>
        </>
      )}
    </fieldset>
  );
}

/** A one-line box that commits when left, unless what was typed cannot be written. */
function Box({
  label,
  aria,
  name,
  value,
  placeholder,
  problem,
  onCommit,
}: {
  label: string;
  aria?: string;
  name: string;
  value: string;
  placeholder: string;
  problem?: (typed: string) => string | null;
  onCommit: (typed: string) => void;
}) {
  const [bad, setBad] = useState<string | null>(null);
  return (
    <label className="mb-2 block text-xs">
      {label}
      <input
        key={value}
        name={name}
        aria-label={aria}
        aria-invalid={bad !== null || undefined}
        defaultValue={value}
        placeholder={placeholder}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
        }}
        onBlur={(e) => {
          const typed = e.target.value;
          const why = problem?.(typed) ?? null;
          setBad(why);
          if (why === null && typed !== value) onCommit(typed);
        }}
        className={BOX}
      />
      {bad ? (
        <span role="alert" className="text-negative">
          {bad}
        </span>
      ) : null}
    </label>
  );
}
