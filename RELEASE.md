Tag: v0.2.0

# Kaanal v0.2.0

Kaanal (கானல், "mirage") is a single binary that pretends to be your backend. Give it an OpenAPI 3.0 file and a small YAML topology, and it serves realistic mock data with the timing and failures of the system behind it. Studio, its graphical editor, lets you build that system, break it, run load against it and see where it gives way.

This release adds load shapes, server-sent event mocks, OpenAPI import and run comparison in Studio. Versions below 1.0 may change between releases.

## What's new since 0.1.1

- **Load shapes.** A traffic profile takes `shape:` (`ramp`, `spike` or `bursty`), so load rises, jumps or arrives in bursts instead of staying flat. Studio's traffic builder has a shape picker, and reports expect the rate a shape actually offers.
- **Shapes in sweeps and plans.** `--keep-shape` on `kaanal sim sweep` and `kaanal sim plan` (also in the control API and Studio) keeps a profile's shape and window instead of replacing it with a steady stream. Off by default, so existing runs and reports are unchanged.
- **Server-sent events.** A GET endpoint takes `stream:` with a list of events, an interval and `repeat`, and answers as `text/event-stream`.
- **OpenAPI import in Studio.** `kaanal init` with no spec starts an empty Studio, where **Import OpenAPI file** builds a starter draft from a spec.
- **Run compare.** Pick any two saved runs in Studio and see what changed.
- **Friendlier start-up.** Clearer errors when `kaanal up` cannot start, and a releases page on the docs site.

## Highlights

- **Mocks that feel real.** Coherent synthetic data in seven built-in locales (or your own pack), deterministic for a given seed, with a per-request latency trace in `X-Kaanal-Trace`.
- **A system, not just endpoints.** Gateways, services, databases, caches, load balancers, stores, auth and external APIs, with slots, queues, rate limits, CPUs, memory, retries, breakers and replicas.
- **Chaos on demand.** Latency, error rates, a node or a link down, from the CLI, the HTTP API or Studio. Named scenarios stack, can be saved from Studio (**Save live**), and reset in one call. Pins force an endpoint to answer as loading, empty, error or slow.
- **Studio.** `kaanal up` prints the link. Live mode runs traffic continuously and shows requests, queues and drops as you change settings; Batch mode gives a seeded, repeatable run; Admin mode puts your real frontend in the numbers and lets you rewrite a route's response. Canvas notes are saved in `kaanal.layout.json`.
- **Find where it breaks.** A load sweep finds the knee and the first node to saturate, and writes a shareable Markdown report with a fingerprint of the design. `kaanal sim plan` sizes the system for a target load, and `--cheapest` searches for the cheapest design that holds it, with a what-if across AWS, GCP and Azure prices (a relative estimate, not a quote).
- **Cost.** Per-node prices from a bundled catalogue of about 3,700 instance types, with managed database, cache and storage classes.
- **Scriptable.** A control API under `/__kaanal/`, `kaanal logs`, `trace`, `status`, `up -d` and `down` for CI, and a JSON output flag on read commands.
- **Local and private.** Binds to 127.0.0.1, token-protected control API, no real data, one instance per directory.

## Install

Download the archive for your system from this release (Linux x86_64, macOS arm64, Windows x86_64) and check it against `SHA256SUMS`. The Linux binary, also the one npm installs, needs glibc 2.39 or newer. With Rust 1.100 or newer you can also build from source: `cargo install --path crates/kaanal` after `cd ui && pnpm install && pnpm build`.

Then:

```bash
kaanal demo                       # a demo shop with a chaos bar in your browser
kaanal demo --eject shop          # the same shop as files you can edit; then: cd shop && kaanal up
```

The README has a short tour; the full documentation is at <https://kaanal.naveenr.in/docs/>.

## Known limits

- A simulation is a relative what-if on a model, not a prediction of production. Treat price and capacity figures as estimates.
- Studio needs a modern browser; the by-hand accessibility passes (screen reader, narrow window) are still in progress.
- No macOS x86_64 build yet.
