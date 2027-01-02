import { afterEach, expect, test, vi } from "vite-plus/test";
import { useLimits, withLimit } from "./limits";

afterEach(() => {
  useLimits.setState({ byNode: {} });
  vi.unstubAllGlobals();
});

test("a_pool_limit_replaces_the_files_concurrency", () => {
  const shown = withLimit(
    { type: "database", concurrency: 10, proc: "1ms" },
    { node: "db", pool: { size: 5 } },
  );
  expect(shown).toEqual({ type: "database", pool: { size: 5 }, proc: "1ms" });
});

test("a_rate_limit_leaves_the_slots_alone", () => {
  const rate_limit = { rps: 1, burst: 1 };
  expect(withLimit({ type: "service", concurrency: 10 }, { node: "app", rate_limit })).toEqual({
    type: "service",
    concurrency: 10,
    rate_limit,
  });
});

test("refresh_keeps_the_rows_by_node_and_drops_them_when_the_server_goes", async () => {
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => new Response(JSON.stringify({ limits: [{ node: "db", concurrency: 2 }] }))),
  );
  await useLimits.getState().refresh();
  expect(useLimits.getState().byNode.db?.concurrency).toBe(2);
  vi.stubGlobal(
    "fetch",
    vi.fn(async () => Promise.reject(new Error("gone"))),
  );
  await useLimits.getState().refresh();
  expect(useLimits.getState().byNode).toEqual({});
});
