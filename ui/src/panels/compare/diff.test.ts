import { expect, test } from "vite-plus/test";
import { runRecord, runSummary } from "../../test/run";
import { nodeSummary } from "../../test/summary";
import { diffRuns, moved } from "./diff";

const row = (d: ReturnType<typeof diffRuns>, label: string) =>
  d?.headline.find((r) => r.label === label);

test("a_run_without_a_summary_has_nothing_to_compare", () => {
  expect(diffRuns(runRecord("s1", { summary: null }), runRecord("s2"))).toBeNull();
  expect(diffRuns(runRecord("s1"), runRecord("s2", { summary: undefined }))).toBeNull();
});

test("the_same_run_twice_changes_nothing", () => {
  const d = diffRuns(runRecord("s1"), runRecord("s2"));
  expect(d?.setup).toEqual([]);
  expect(d?.headline.every((r) => r.verdict === "same" && r.change === "no change")).toBe(true);
  expect(d?.nodes.some(moved)).toBe(false);
  expect(d?.firstLimit.same).toBe(true);
});

test("a_slower_tail_is_worse_and_says_by_how_much", () => {
  const slow = runSummary({
    latency: { p50_ms: 20, p95_ms: 90, p99_ms: 400, max_ms: 900, buckets: [] },
  });
  const d = diffRuns(runRecord("s1"), runRecord("s2", { summary: slow }));
  expect(row(d, "p99")).toMatchObject({
    a: "40 ms",
    b: "400 ms",
    change: "+360 ms",
    verdict: "worse",
  });
  expect(row(d, "p95")?.verdict).toBe("worse");
  expect(row(d, "p50")).toMatchObject({ change: "no change", verdict: "same" });
});

test("a_faster_tail_is_better", () => {
  const fast = runSummary({
    latency: { p50_ms: 10, p95_ms: 15, p99_ms: 20, max_ms: 30, buckets: [] },
  });
  const d = diffRuns(runRecord("s1"), runRecord("s2", { summary: fast }));
  expect(row(d, "p99")).toMatchObject({ change: "-20 ms", verdict: "better" });
});

test("a_change_inside_the_noise_floor_reads_as_no_change", () => {
  const near = runSummary({
    latency: { p50_ms: 20, p95_ms: 30, p99_ms: 41, max_ms: 60, buckets: [] },
  });
  expect(row(diffRuns(runRecord("s1"), runRecord("s2", { summary: near })), "p99")).toMatchObject({
    change: "no change",
    verdict: "same",
  });
});

test("failures_are_a_share_and_more_of_them_is_worse", () => {
  const bad = runSummary({ failed: 300 });
  const d = diffRuns(runRecord("s1"), runRecord("s2", { summary: bad }));
  expect(row(d, "Failed")).toMatchObject({
    a: "0%",
    b: "10%",
    change: "+10 points",
    verdict: "worse",
  });
  expect(row(d, "Goodput a second")?.verdict).toBe("worse");
  // volume itself is neither good nor bad
  const more = diffRuns(
    runRecord("s1"),
    runRecord("s2", { summary: runSummary({ requests: 6000 }) }),
  );
  expect(row(more, "Requests")).toMatchObject({ change: "+100%", verdict: "same" });
  expect(row(more, "Goodput a second")?.verdict).toBe("better");
});

test("a_node_that_got_busier_and_waits_longer_is_worse", () => {
  const busy = runSummary({
    nodes: [nodeSummary({ name: "app", utilization: 0.9, mean_wait_ms: 12 })],
  });
  const d = diffRuns(runRecord("s1"), runRecord("s2", { summary: busy }));
  const app = d?.nodes.find((n) => n.name === "app");
  expect(app?.rows.find((r) => r.label === "Busy")).toMatchObject({
    a: "25%",
    b: "90%",
    change: "+65 points",
    verdict: "worse",
  });
  expect(app?.rows.find((r) => r.label === "Mean wait")?.verdict).toBe("worse");
  expect(moved(app!)).toBe(true);
});

test("a_node_in_only_one_run_is_named_and_its_rows_have_no_change_to_show", () => {
  const more = runSummary({
    nodes: [nodeSummary({ name: "app" }), nodeSummary({ name: "cache" })],
  });
  const d = diffRuns(runRecord("s1"), runRecord("s2", { summary: more }));
  const cache = d?.nodes.find((n) => n.name === "cache");
  expect(cache?.note).toBe("only in the second run");
  expect(cache?.rows[0]).toMatchObject({ a: "-", change: "-" });
  expect(moved(cache!)).toBe(true);
  const gone = diffRuns(runRecord("s2", { summary: more }), runRecord("s1"));
  expect(gone?.nodes.find((n) => n.name === "cache")?.note).toBe("only in the first run");
});

test("the_first_limit_is_named_for_each_run", () => {
  const tight = runSummary({
    nodes: [nodeSummary({ name: "app", saturates_at_req_s: 120 })],
  });
  const d = diffRuns(runRecord("s1"), runRecord("s2", { summary: tight }));
  expect(d?.firstLimit).toEqual({ a: "app at 200 req/s", b: "app at 120 req/s", same: false });
  const none = runSummary({ nodes: [nodeSummary({ name: "app", saturates_at_req_s: null })] });
  expect(diffRuns(runRecord("s1", { summary: none }), runRecord("s2"))?.firstLimit.a).toBe(
    "nothing",
  );
});

test("how_the_runs_differed_is_in_words_and_only_what_differs", () => {
  const d = diffRuns(
    runRecord("s1", { profile: "steady" }),
    runRecord("s2", { profile: "bursty", scenario: "db-down", generation: 3 }),
  );
  expect(d?.setup).toEqual([
    "profile steady → bursty",
    "chaos live chaos → db-down",
    "system applied 1 times → 3",
  ]);
  const draft = diffRuns(runRecord("s1"), runRecord("s2", { source: "draft", draft_rev: 4 }));
  expect(draft?.setup).toEqual(["applied system → draft system"]);
  const window = diffRuns(
    runRecord("s1"),
    runRecord("s2", { summary: runSummary({ window_s: 120 }) }),
  );
  expect(window?.setup).toEqual(["window 30 s → 120 s"]);
});

test("a_figure_that_is_not_finite_counts_as_missing", () => {
  const nan = runSummary({
    latency: { p50_ms: NaN, p95_ms: 30, p99_ms: 40, max_ms: 60, buckets: [] },
  });
  expect(row(diffRuns(runRecord("s1", { summary: nan }), runRecord("s2")), "p50")).toMatchObject({
    a: "-",
    change: "-",
    verdict: "same",
  });
});
