// The run picker: two finished runs side by side, with the guards for too few runs, one run picked
// twice and a server error.

import { act, cleanup, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, expect, test, vi } from "vite-plus/test";
import { useRun } from "../../data/store/run";
import { expectNoViolations } from "../../test/axe";
import { mockFetch } from "../../test/fetch";
import { runRecord, runSummary } from "../../test/run";
import { RunCompare } from "./RunCompare";

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  useRun.setState({ latest: null });
});

const slower = runSummary({
  latency: { p50_ms: 40, p95_ms: 60, p99_ms: 90, max_ms: 120, buckets: [] },
});

test("two_runs_are_compared_newest_against_the_one_before", async () => {
  const sent = mockFetch([
    { json: { runs: [runRecord("r1"), runRecord("r2", { summary: undefined })] } },
    { json: runRecord("r1") },
    { json: runRecord("r2", { summary: slower }) },
  ]);
  const { container } = render(<RunCompare />);
  await waitFor(() => expect(screen.getAllByText(/p99/).length).toBeGreaterThan(0));
  const urls = sent.map((s) => s.url);
  expect(urls.some((u) => u.endsWith("/sim/runs/r1"))).toBe(true);
  expect(urls.some((u) => u.endsWith("/sim/runs/r2"))).toBe(true);
  await expectNoViolations(container);
});

test("fewer_than_two_runs_says_so", async () => {
  mockFetch([{ json: { runs: [runRecord("only")] } }]);
  render(<RunCompare />);
  expect(await screen.findByText(/Two finished runs are needed/)).toBeTruthy();
});

test("picking_the_same_run_twice_compares_nothing", async () => {
  mockFetch([
    { json: { runs: [runRecord("r1"), runRecord("r2")] } },
    { json: runRecord("r1") },
    { json: runRecord("r2") },
  ]);
  render(<RunCompare />);
  const second = await screen.findByLabelText("Second");
  const first = screen.getByLabelText("First");
  await userEvent.selectOptions(first, (second as HTMLSelectElement).value);
  expect(screen.queryByText(/p99/)).toBeNull();
});

test("a_server_error_is_shown", async () => {
  mockFetch([{ status: 500, json: { error: "boom" } }]);
  render(<RunCompare />);
  await waitFor(() => expect(screen.getByRole("alert")).toBeTruthy());
});

test("a_run_that_finishes_while_it_is_open_is_picked_up", async () => {
  mockFetch([
    { json: { runs: [runRecord("r1")] } },
    { json: { runs: [runRecord("r1"), runRecord("r2")] } },
    { json: runRecord("r1") },
    { json: runRecord("r2", { summary: slower }) },
  ]);
  render(<RunCompare />);
  await screen.findByText(/Two finished runs are needed/);
  act(() => useRun.setState({ latest: runRecord("r2") }));
  await waitFor(() => expect(screen.getAllByText(/p99/).length).toBeGreaterThan(0));
});
