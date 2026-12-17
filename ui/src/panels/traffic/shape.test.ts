import { expect, test } from "vite-plus/test";
import type { Doc } from "../../data/api/types";
import {
  parseSpan,
  shapeFrom,
  shapeHint,
  shapeOps,
  shapeProblems,
  shapeValue,
  STEADY,
  type ShapeForm,
} from "./shape";

const doc = (shape?: unknown): Doc => ({
  traffic: { peak: { rps: 100, journeys: [{ endpoint: "GET /" }], ...(shape ? { shape } : {}) } },
});
const form = (over: Partial<ShapeForm>): ShapeForm => ({ ...STEADY, ...over });

test("spans_read_in_the_configs_notation", () => {
  expect(parseSpan("500ms")).toBe(500);
  expect(parseSpan("30s")).toBe(30_000);
  expect(parseSpan("2m")).toBe(120_000);
  expect(parseSpan("1m 30s")).toBe(90_000);
  expect(parseSpan("1.5s")).toBe(1500);
  expect(parseSpan("soon")).toBeNull();
  expect(parseSpan("")).toBeNull();
  expect(parseSpan("5")).toBeNull();
});

test("a_profile_without_a_shape_is_steady", () => {
  expect(shapeFrom(doc(), "peak").kind).toBe("steady");
  expect(shapeFrom(null, "peak").kind).toBe("steady");
});

test("a_written_shape_is_read_into_the_form", () => {
  const f = shapeFrom(doc({ type: "spike", at: "20s", hold: "3s", factor: 8 }), "peak");
  expect(f).toMatchObject({ kind: "spike", at: "20s", hold: "3s", factor: "8", foreign: false });
});

test("a_shape_the_form_cannot_show_is_left_alone", () => {
  const f = shapeFrom(doc({ type: "sawtooth" }), "peak");
  expect(f.foreign).toBe(true);
  expect(shapeOps(doc({ type: "sawtooth" }), "peak", f)).toEqual([]);
  expect(shapeProblems(f)).toEqual([]);
});

test("each_kind_makes_its_own_value", () => {
  expect(shapeValue(form({ kind: "steady" }))).toBeNull();
  expect(shapeValue(form({ kind: "ramp", from: "1", to: "3" }))).toEqual({
    type: "ramp",
    from: 1,
    to: 3,
  });
  expect(shapeValue(form({ kind: "spike" }))).toEqual({
    type: "spike",
    at: "10s",
    hold: "5s",
    factor: 5,
  });
  expect(shapeValue(form({ kind: "bursty" }))).toEqual({
    type: "bursty",
    factor: 5,
    high: "2s",
    low: "8s",
  });
});

test("ranges_match_the_configs", () => {
  expect(shapeProblems(form({ kind: "ramp" }))).toEqual([]);
  expect(shapeProblems(form({ kind: "ramp", from: "0", to: "0" }))).toEqual([
    "Shape: the start and end cannot both be 0.",
  ]);
  expect(shapeProblems(form({ kind: "ramp", to: "101" }))).toHaveLength(1);
  expect(shapeProblems(form({ kind: "ramp", from: "" }))).toHaveLength(1);
  expect(shapeProblems(form({ kind: "spike", factor: "0.5" }))).toHaveLength(1);
  expect(shapeProblems(form({ kind: "spike", hold: "2h" }))).toHaveLength(1);
  expect(shapeProblems(form({ kind: "spike", at: "later" }))).toHaveLength(1);
  expect(shapeProblems(form({ kind: "bursty", high: "0ms" }))).toHaveLength(1);
  expect(shapeProblems(form({ kind: "bursty", low: "x" }))).toHaveLength(1);
  expect(shapeProblems(form({ kind: "steady", factor: "nonsense" }))).toEqual([]);
});

test("the_patch_inserts_sets_and_removes", () => {
  const ramp = form({ kind: "ramp" });
  expect(shapeOps(doc(), "peak", ramp)).toEqual([
    { op: "insert", path: ["traffic", "peak", "shape"], value: { type: "ramp", from: 0.5, to: 2 } },
  ]);
  expect(
    shapeOps(doc({ type: "bursty", factor: 2, high: "1s", low: "1s" }), "peak", ramp)[0],
  ).toMatchObject({
    op: "set",
  });
  expect(shapeOps(doc({ type: "ramp", from: 1, to: 2 }), "peak", form({}))).toEqual([
    { op: "remove", path: ["traffic", "peak", "shape"] },
  ]);
  expect(shapeOps(doc(), "peak", form({}))).toEqual([]);
  expect(shapeOps(doc(), "other", ramp)).toEqual([]);
});

test("the_hint_says_what_the_shape_does", () => {
  expect(shapeHint(form({ kind: "steady" }))).toMatch(/stays the same/);
  expect(shapeHint(form({ kind: "ramp" }))).toBe("The rate goes from 0.5× to 2× over the run.");
  expect(shapeHint(form({ kind: "bursty" }))).toMatch(/average rate stays the same/);
});
