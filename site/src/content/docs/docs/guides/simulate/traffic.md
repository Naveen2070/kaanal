---
title: "Traffic profiles"
sidebar:
  order: 2
---

A traffic profile describes the load you want the simulator to run: a total rate and a weighted mix of endpoints. It goes in `kaanal.yaml` under `traffic:`, one named profile per entry.

```yaml
traffic:
  peak:
    rps: 200
    duration: 2m
    journeys:
      - { endpoint: "GET /products", weight: 70 }
      - { endpoint: "GET /cart", weight: 20 }
      - { endpoint: "POST /orders", weight: 10, req_bytes: 2048, resp_bytes: 512 }
```

| Field      | Meaning                                                                                                   |
| ---------- | --------------------------------------------------------------------------------------------------------- |
| `rps`      | Total requests per second, 0.000001 to 1000000.                                                           |
| `journeys` | The mix: 1 to 64 entries. Each gets `rps × weight ÷ sum of weights`.                                      |
| `duration` | Simulated time of a run (default 60s). A run request may override it.                                     |
| `warmup`   | Simulated time before results count (default a tenth of the duration).                                    |
| `shape`    | How the rate moves during the run: `ramp`, `spike` or `bursty` (see below). Left out, the load is steady. |

## Journeys & payload sizes

Each journey specifies:

| Field                     | Meaning                                       |
| ------------------------- | --------------------------------------------- |
| `endpoint`                | `"METHOD /path"`, appearing once per profile. |
| `weight`                  | `weight > 0` (default `1`).                   |
| `req_bytes`, `resp_bytes` | Optional payload sizes, up to `1 GiB` each.   |

- **Size units:** whole bytes (`2048`) or text with units (`2KB`, `1.5 MB`, `512B`, `KiB`/`MiB`/`GiB`; **KB = 1024 bytes**, fractional values round to nearest byte). No `/s` suffix; negative, missing, or unknown units fail load.
- **When bytes matter:** only when an edge/node has `bandwidth`, a node has `per_kb`, or a storage node has `throughput`.
- **Binary routes & headers:** routes taking/returning files (`multipart/*`, octet-stream, images, PDFs, zips, `format: binary`) have no OpenAPI size, so `validate` and `init` warn you to set `req_bytes` / `resp_bytes` (response `example` sets default `resp_bytes`). Wire bodies also include [`header_bytes`](/docs/reference/resources/#payload-cost), and edges/steps can override sizes via `sends` / `returns`.

## How journeys execute

- **Poisson arrivals:** each journey runs as an independent open stream with exponentially spaced arrivals (a `shape:` changes the rate over time; it stays Poisson at each instant, or bursty for `bursty`). There are no user sessions, think time, or cart state — just the request mix.
- **Interpreting results:** simulations are relative what-ifs, not predictions. Real traffic is burstier than Poisson, so production tails will be worse than a smooth stream shows; try a `bursty` shape to see by how much.

## Load shapes

A steady stream is the gentlest load there is. A `shape:` moves the rate during a run so you can see what a climb, a flash sale or bursty clients do to your queues. `rps` is the rate at multiplier 1, and the shape is a multiplier on it over the simulated time. Arrivals stay random (Poisson) at every instant, and the same `seed` repeats a run exactly.

In Studio you do not need to write this by hand: **Build traffic** has a **Load shape** picker (steady, ramp, spike, bursty) with the numbers for each, checked as you type and written together with the endpoints.

```yaml
traffic:
  climb:
    rps: 100
    duration: 5m
    shape: { type: ramp, from: 0.2, to: 2 }
    journeys: [{ endpoint: "GET /products" }]
  sale:
    rps: 100
    duration: 5m
    shape: { type: spike, at: 2m, hold: 30s, factor: 5 }
    journeys: [{ endpoint: "GET /products" }]
  clients:
    rps: 100
    duration: 5m
    shape: { type: bursty, factor: 6, high: 1s, low: 5s }
    journeys: [{ endpoint: "GET /products" }]
```

| Shape    | Fields                  | What it does                                                                                                                                                                                                                     |
| -------- | ----------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ramp`   | `from`, `to`            | The rate changes in a straight line from `from × rps` at the start of the run to `to × rps` at its end. Each is 0 to 100, and not both 0. The warm-up is part of the run, so a ramp up spends its first stretch below `rps`.     |
| `spike`  | `at`, `hold`, `factor`  | The rate is `rps`, except for `hold` (1ms to 1h) from `at`, when it is `factor × rps` (1 to 100).                                                                                                                                |
| `bursty` | `factor`, `high`, `low` | The stream alternates between bursts and lulls whose lengths are random with means `high` and `low` (each 1ms to 1h). A burst is `factor` times faster than a lull, and both are scaled so **the long-run average stays `rps`**. |

`bursty` is a two-state Markov-modulated Poisson process (MMPP): the same average load as a steady stream, but it arrives in clumps, so queues fill and the tail latency (p95 and p99) is worse than a steady stream of the same size would show. It is the quickest way to see how much headroom your system really needs. Expect a short run to land away from the average, because a few bursts decide it; use a duration of several `high + low` cycles or more.

- **Reports:** the figures that compare the measured rate with the planned one (expected visits a second, the rate at which a node saturates) use the mean rate over the reported window, so a ramp up reports above `rps`.
- **Runs apply it; sweeps and plans do not, unless asked:** `kaanal sim run` and `POST /__kaanal/sim/run` apply the shape. A sweep and the sizing planner (`sim plan`) test steady rates by default, to find where the system gives way, and ignore it. Add `--keep-shape` (`"keep_shape": true` in the API) and every point of the sweep, or every check of the plan, runs the profile's shape at its load factor. Live mode runs a steady stream.
- **Size limits:** a run is checked at the shape's peak rate, so a `factor: 100` spike over a long run can be refused as too large even though its average is small.

## Generated profiles & missing profiles

`kaanal init` and `kaanal demo --eject` write a starter `peak` profile (`rps: 100`, `duration: 30s`, up to 64 routes with weight 3 for `GET` and 1 for writes) as estimates you should edit. Existing files are never overwritten; specs with no matching routes omit `traffic:`.

The CLI has no built-in profile. Without `traffic:`, `kaanal sim run` fails unless you pass `-f profile.yaml` (Studio sends its own profile):

| You ran                                                  | Message                                                                                                                                |
| -------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------- |
| `kaanal sim run`, the file defines no profile            | `no traffic profile is defined: add a traffic: section to kaanal.yaml (a named profile with rps and journeys) or pass -f profile.yaml` |
| `kaanal sim run`, the file defines profiles              | `no traffic profile named; name one with -p: peak, other`                                                                              |
| `kaanal sim run -p x`, the file has no profile named `x` | `no traffic profile named 'x'; defined: peak` (with none defined: `...; none is defined: add a traffic: section to kaanal.yaml ...`)   |

Missing `-p` is exit `64` (usage); an unknown profile name is exit `1` (runtime). Same messages return as `404` on `POST /__kaanal/sim/run` (names sorted, capped at 10 + `...`).

## Validation rules

- **Profile names:** 1–64 chars of `a-z`, `0-9`, `_`, `-`, starting with a letter or digit.
- **Load-time checks:** endpoint keys are case-insensitive and unique per profile, `duration` is `> 0` and `<= 1h`, a `shape` has a known `type` and numbers in range (each error names its key), and `warmup < duration` (shortening `duration` via a run request resets an oversized `warmup` to `duration / 10`).
- **Route warnings:** unknown endpoints warn on `validate`, `up`, and Apply; running a profile with zero valid routes is refused.
