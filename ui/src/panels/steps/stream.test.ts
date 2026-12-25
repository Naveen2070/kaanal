import { expect, test } from "vite-plus/test";
import type { Doc } from "../../data/api/types";
import {
  conflicts,
  dataText,
  intervalProblem,
  maxRepeat,
  parseData,
  readStream,
  setOps,
  startOps,
} from "./stream";

const doc = (endpoints?: unknown): Doc => ({ endpoints }) as Doc;

test("starting_a_stream_creates_only_what_is_missing", () => {
  expect(startOps(doc(), "GET /a")[0]).toMatchObject({ path: ["endpoints"] });
  expect(startOps(doc({}), "GET /a")[0]).toMatchObject({ path: ["endpoints", "GET /a"] });
  expect(startOps(doc({ "GET /a": {} }), "GET /a")[0]).toMatchObject({
    path: ["endpoints", "GET /a", "stream"],
  });
});

test("a_stream_is_read_and_an_unknown_shape_is_left_alone", () => {
  const d = doc({ "GET /a": { stream: { events: [{ event: "p", data: 1 }], repeat: 2 } } });
  expect(readStream(d, "GET /a")).toEqual({
    events: [{ event: "p", id: "", data: 1 }],
    interval: "",
    repeat: 2,
  });
  expect(readStream(doc({ "GET /a": {} }), "GET /a")).toBeUndefined();
  expect(readStream(doc({ "GET /a": { stream: { events: "x" } } }), "GET /a")).toBeNull();
});

test("data_is_json_only_for_an_object_or_a_list", () => {
  expect(parseData('{"a":1}')).toEqual({ a: 1 });
  expect(parseData("[1,2]")).toEqual([1, 2]);
  expect(parseData("42")).toBe("42");
  expect(parseData("{not json")).toBe("{not json");
  expect(parseData(dataText({ a: [1] }))).toEqual({ a: [1] });
});

test("the_limits_are_the_loaders", () => {
  expect(intervalProblem("")).toBeNull();
  expect(intervalProblem("500ms")).toBeNull();
  expect(intervalProblem("1m 30s")).toBeNull();
  expect(intervalProblem("1h")).toBeNull();
  expect(intervalProblem("61m")).toContain("1h");
  expect(intervalProblem("soon")).toContain("500ms");
  expect(maxRepeat(3)).toBe(3333);
});

test("a_field_is_inserted_set_or_removed_by_whether_it_is_there", () => {
  const d = doc({ "GET /a": { stream: { events: [{ data: "x" }], interval: "1s" } } });
  expect(setOps(d, "GET /a", ["interval"], "2s")[0]).toMatchObject({ op: "set" });
  expect(setOps(d, "GET /a", ["events", 0, "id"], "7")[0]).toMatchObject({ op: "insert" });
  expect(setOps(d, "GET /a", ["interval"], undefined)[0]).toMatchObject({ op: "remove" });
  expect(setOps(d, "GET /a", ["repeat"], undefined)).toEqual([]);
});

test("an_override_rules_a_stream_out", () => {
  expect(conflicts(doc({ "GET /a": { override: {}, total: 3 } }), "GET /a")).toEqual([
    "override",
    "total",
  ]);
});
