import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import type { NodeProps } from "@xyflow/react";
import { afterEach, expect, test, vi } from "vite-plus/test";
import { expectNoViolations } from "../test/axe";
import { nodeSummary } from "../test/summary";
import { useLimits } from "../data/store/limits";
import { FeedContext, type StatsFeed } from "./feed";
import { NodeCard } from "./NodeCard";

vi.mock("@xyflow/react", () => ({
  Handle: () => null,
  Position: { Left: "left", Right: "right" },
}));

const config = { type: "service", concurrency: 12, proc: "98ms" };

function card(feed: StatsFeed, cfg: Record<string, unknown> = config) {
  const props = { data: { name: "app", kind: cfg.type, config: cfg }, selected: false };
  render(
    <FeedContext.Provider value={feed}>
      <NodeCard {...(props as unknown as NodeProps)} />
    </FeedContext.Provider>,
  );
}

const feedOf = (n: ReturnType<typeof nodeSummary> | undefined, dimmed = false): StatsFeed => ({
  node: (name) => (name === "app" ? n : undefined),
  nodes: n ? [n] : [],
  dimmed,
  peakVisits: n?.visits_per_s ?? 0,
});

afterEach(cleanup);

test("a_card_with_no_run_says_no_run_yet", () => {
  card(feedOf(undefined));
  expect(screen.getByText("No run yet")).toBeTruthy();
  expect(screen.queryByRole("meter")).toBeNull();
  expect(screen.getByText("Arriving").nextElementSibling?.textContent).toBe("–");
  expect(screen.getByText("Slowest work under").nextElementSibling?.textContent).toBe("–");
});

test("card_shows_config_line_and_up_to_n_waiting", () => {
  card(feedOf(nodeSummary({ utilization: 0.78, max_queue: 12, visits_per_s: 1000, p99_ms: 120 })));
  expect(screen.getByTitle("Service · 1 copy × 12 slots · 98 ms")).toBeTruthy();
  expect(screen.getByText("78% busy · up to 12 waiting")).toBeTruthy();
  expect(screen.getByText("Arriving").nextElementSibling?.textContent).toBe("1,000/s");
  expect(screen.getByText("Slowest work under").nextElementSibling?.textContent).toBe("120 ms");
  expect(screen.getByRole("meter").getAttribute("value")).toBe("78");
});

test("card_group_label_includes_state", () => {
  card(feedOf(nodeSummary({ utilization: 0.78 })));
  expect(screen.getByRole("group", { name: "app, Service, 78 percent busy" })).toBeTruthy();
});

test("the_group_label_says_saturated_idle_and_no_run_in_words", () => {
  for (const [feed, words] of [
    [feedOf(nodeSummary({ saturated: true, utilization: 1 })), "saturated"],
    [feedOf(nodeSummary({ utilization: 0, visits_per_s: 0 })), "idle"],
    [feedOf(undefined), "no run yet"],
  ] as const) {
    card(feed);
    expect(screen.getByRole("group").getAttribute("aria-label")).toBe(`app, Service, ${words}`);
    cleanup();
  }
});

test("card_without_slots_says_not_set_never_saturates", () => {
  card(feedOf(nodeSummary({ utilization: null, saturates_at_req_s: null })), { type: "gateway" });
  expect(screen.getByText("No slot limit · never saturates")).toBeTruthy();
  expect(screen.getByTitle("Gateway · 1 copy · no slot limit")).toBeTruthy();
});

test("the_header_is_a_button_for_selection_and_the_card_itself_is_not", () => {
  card(feedOf(undefined));
  const header = screen.getByRole("button", { name: /app/ });
  expect(header.closest("fieldset")).not.toBeNull();
  expect(screen.getByRole("group").tagName).toBe("FIELDSET");
});

test("a_saturated_node_is_red_and_says_why_in_text_not_only_colour", () => {
  card(feedOf(nodeSummary({ saturated: true, utilization: 1, max_queue: 40 })));
  expect(screen.getByText("Saturated · up to 40 waiting")).toBeTruthy();
  expect(document.querySelector(".border-negative")).not.toBeNull();
});

test("copies_show_in_the_config_line_and_a_stale_feed_marks_the_figures", () => {
  card(feedOf(nodeSummary(), true), { ...config, replicas: 3 });
  expect(screen.getByTitle("Service · 3 copies × 12 slots · 98 ms")).toBeTruthy();
  expect(screen.getByText("updating")).toBeTruthy(); // stale_marker_shows_while_a_run_is_pending
  expect(document.querySelector(".opacity-60")).not.toBeNull();
});

test("the_card_has_no_axe_violations_idle_busy_or_saturated", async () => {
  for (const n of [
    undefined,
    nodeSummary({ utilization: 0.5 }),
    nodeSummary({ saturated: true, utilization: 1 }),
  ]) {
    card(feedOf(n));
    await expectNoViolations(document.body);
    cleanup();
  }
  card(feedOf(undefined), { type: "storage", first_byte: "20ms" });
  await expectNoViolations(document.body);
});

test("a_distribution_and_a_database_have_their_own_config_words", () => {
  card(feedOf(undefined), { type: "service", concurrency: 4, proc: { p50: "4ms", p99: "20ms" } });
  expect(screen.getByTitle("Service · 1 copy × 4 slots · varies")).toBeTruthy();
  cleanup();
  card(feedOf(undefined), { type: "database", pool: { size: 10 } });
  expect(screen.getByTitle("Database · 1 copy × 10 slots")).toBeTruthy(); // no Time row for a database
});

// the card reads a feed; if it imported the run store a later live stream would have to rewrite it
const sources = import.meta.glob("./*.{ts,tsx}", {
  query: "?raw",
  import: "default",
  eager: true,
}) as Record<string, string>;

test("the_card_does_not_import_the_run_store", () => {
  for (const f of ["./NodeCard.tsx", "./ControlBar.tsx", "./Meter.tsx", "./metrics.ts"]) {
    expect(sources[f], f).toBeDefined();
    expect(sources[f], f).not.toMatch(/store\/run|useRun/);
  }
});

test("the_kind_and_the_settings_sit_on_two_lines_with_the_whole_text_kept", () => {
  card(feedOf(undefined), { type: "load-balancer", concurrency: 512, proc: {} });
  const part = document.querySelector('[data-part="config"]') as HTMLElement;
  const lines = [...part.querySelectorAll(".block")].map((l) => l.textContent);
  expect(lines).toEqual(["Load balancer", "1 copy × 512 slots · varies"]);
  // read aloud (and as a tooltip) it is still the one sentence
  expect(part.textContent).toBe("Load balancer · 1 copy × 512 slots · varies");
  expect(part.title).toBe("Load balancer · 1 copy × 512 slots · varies");
});

test("a_storage_card_names_the_kind_and_reads_its_first_byte_without_nan", () => {
  card(feedOf(undefined), {
    type: "storage",
    flavor: "s3",
    first_byte: { p50: "25ms", p99: "100ms" },
    throughput: "80MB/s",
  });
  expect(screen.getByRole("group").getAttribute("aria-label")).toBe("app, Storage, no run yet");
  const part = document.querySelector('[data-part="config"]') as HTMLElement;
  const lines = [...part.querySelectorAll(".block")].map((l) => l.textContent);
  expect(lines).toEqual(["Storage", "1 copy · no slot limit · first byte p50 25 ms"]);
  expect(document.body.textContent).not.toMatch(/NaN|undefined/);
  cleanup();
  card(feedOf(undefined), { type: "storage", first_byte: "20ms" });
  expect(screen.getByTitle("Storage · 1 copy · no slot limit · first byte 20 ms")).toBeTruthy();
  cleanup();
  card(feedOf(undefined), { type: "storage", first_byte: { mean: "30ms" } });
  expect(screen.getByTitle("Storage · 1 copy · no slot limit · first byte varies")).toBeTruthy();
});

test("the_figures_have_help_buttons_that_cannot_start_a_drag_or_select_the_card", () => {
  card(feedOf(nodeSummary({ utilization: 0.9, overflowed: 40, visits_per_s: 100, p99_ms: 20 })));
  for (const name of ["Arriving", "Turned away", "Slowest work under"]) {
    const button = screen.getByRole("button", { name: `About ${name}` });
    // React Flow's classes: no drag and no pan starts from a press on it
    expect(button.classList.contains("nodrag") && button.classList.contains("nopan"), name).toBe(
      true,
    );
  }
});

test("a_help_card_opens_on_the_page_not_inside_the_card_that_would_clip_and_scale_it", async () => {
  // React Flow selects a card from a React click on its wrapper: stand one in
  const selected = vi.fn();
  const props = { data: { name: "app", kind: "service", config }, selected: false };
  render(
    <FeedContext.Provider
      value={feedOf(nodeSummary({ utilization: 0.5, visits_per_s: 100, p99_ms: 20 }))}
    >
      {/* eslint-disable-next-line jsx-a11y/click-events-have-key-events, jsx-a11y/no-static-element-interactions */}
      <div onClick={selected}>
        <NodeCard {...(props as unknown as NodeProps)} />
      </div>
    </FeedContext.Provider>,
  );
  const group = screen.getByRole("group", { name: /app, Service/ });
  fireEvent.click(screen.getByRole("button", { name: "About Arriving" }));
  const dialog = await screen.findByRole("dialog", { name: "Arriving" });
  expect(group.contains(dialog)).toBe(false);
  expect(dialog.parentElement).toBe(document.body);
  expect(dialog.textContent).toContain("Requests a second that got in");
  // the press did not reach the wrapper's click (which selects the component)
  expect(selected).not.toHaveBeenCalled();
});

test("a_scenarios_limit_shows_on_the_card_in_place_of_the_files_setting", () => {
  useLimits.setState({ byNode: { app: { node: "app", concurrency: 2 } } });
  card(feedOf(undefined));
  expect(screen.getByText(/limited by a scenario/)).toBeTruthy();
  expect(
    screen.getByTitle("Service · 1 copy × 2 slots · 98 ms. From a scenario: concurrency 2"),
  ).toBeTruthy();
  useLimits.setState({ byNode: {} });
});
