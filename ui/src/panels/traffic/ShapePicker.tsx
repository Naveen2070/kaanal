// The load shape of the profile, in the traffic builder: steady, a ramp, a spike or bursts. The
// rate itself is the Offered load slider; the shape is how it moves during a run. See shape.ts.

import { useId } from "react";
import { SHAPE_KINDS, shapeHint, type ShapeForm, type ShapeKind } from "./shape";

const LABEL: Record<ShapeKind, string> = {
  steady: "Steady",
  ramp: "Ramp",
  spike: "Spike",
  bursty: "Bursty",
};

const field =
  "h-8 w-20 rounded-md border border-control bg-sheet px-2 text-sm text-text tabular-nums focus-visible:outline-2 focus-visible:outline-accent";

/** The boxes each kind needs: its key in the form, the words next to it, and how it is typed. */
const FIELDS: Record<ShapeKind, { key: keyof ShapeForm; label: string }[]> = {
  steady: [],
  ramp: [
    { key: "from", label: "Start at (× the rate)" },
    { key: "to", label: "End at (× the rate)" },
  ],
  spike: [
    { key: "at", label: "Starts at" },
    { key: "hold", label: "Lasts" },
    { key: "factor", label: "Times the rate" },
  ],
  bursty: [
    { key: "factor", label: "Burst vs lull" },
    { key: "high", label: "Burst lasts" },
    { key: "low", label: "Lull lasts" },
  ],
};

export function ShapePicker({
  value,
  onChange,
}: {
  value: ShapeForm;
  onChange: (next: ShapeForm) => void;
}) {
  const id = useId();
  if (value.foreign) {
    return (
      <p className="m-0 mb-3 text-xs text-muted">
        This profile has a load shape written by hand. It is kept as it is.
      </p>
    );
  }
  return (
    <fieldset className="m-0 mb-3 min-w-0 rounded-xl border border-border p-3">
      <legend className="px-1 text-xs text-muted">Load shape</legend>
      <div className="flex flex-wrap items-center gap-x-4 gap-y-2">
        <select
          name="shape"
          aria-label="Load shape"
          value={value.kind}
          onChange={(e) => onChange({ ...value, kind: e.currentTarget.value as ShapeKind })}
          className="h-8 rounded-md border border-control bg-sheet px-2 text-sm text-text focus-visible:outline-2 focus-visible:outline-accent"
        >
          {SHAPE_KINDS.map((k) => (
            <option key={k} value={k}>
              {LABEL[k]}
            </option>
          ))}
        </select>
        {FIELDS[value.kind].map((f) => (
          <label key={f.key} className="flex items-center gap-1.5 text-xs text-muted">
            {f.label}
            <input
              name={`${id}-${f.key}`}
              value={String(value[f.key])}
              inputMode="decimal"
              spellCheck={false}
              onChange={(e) => onChange({ ...value, [f.key]: e.currentTarget.value })}
              className={field}
            />
          </label>
        ))}
      </div>
      <p className="m-0 mt-2 text-xs text-muted">{shapeHint(value)}</p>
    </fieldset>
  );
}
