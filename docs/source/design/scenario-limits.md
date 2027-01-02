# Design: scenario `limits:`

Status: proposed, not implemented.

## Goal

A scenario can shrink or grow a node's capacity while it is active, for example a smaller database pool
or a stricter rate limit. Today `limits:` is rejected with "not supported yet".

## Shape

A list like `chaos:`. Each entry names a node and at least one limit, written as on the node itself:

```yaml
scenarios:
  small-pool:
    limits:
      - { node: db, pool: { size: 5, queue: 0 } }
      - { node: api, rate_limit: { rps: 100, burst: 20 } }
      - { node: worker, concurrency: 2 }
```

## Rules

- First version: `concurrency`, `pool` and `rate_limit` only.
- A field replaces the node's whole value; it is not merged key by key.
- The same checks apply as on a node, such as which kinds may have a `pool`.
- No `endpoint`, `replica`, `edge` or `from_ms`. A limit belongs to every copy of a node.
- With several active scenarios, the later one wins for each node and field.
- A `limits:` entry can add a limit to a node that has none, but cannot remove one.
- A scenario needs `chaos`, `pins` or `limits`.

## How it applies

Limits change the topology, not the chaos. The topology in force is the base one with the active
overrides applied, before a memory limit is folded into the slot count.

- **Mocks:** on activate, deactivate or expiry, call `Engine::reconfigure`. Queued and running work is
  kept. A lower limit never preempts running work.
- **Apply and Studio live edits:** the overrides are re-applied on top of the new topology, so an edit
  does not silently drop an active scenario.
- **Simulation:** `sim run --scenario` applies that scenario's limits before the run.
- **Scoped requests** (`x-kaanal-scope`): queues and rate limits are shared between scopes, so a scoped
  scenario's limits cannot apply to one request. Proposed: ignore them and say so in a warning.
- **Sweep and plan:** they change capacity themselves. Proposed: refuse a scenario that has limits, with
  an error that says why.

## Work, in order

1. Parse and check `limits:` (core, JSON Schema).
2. Fold the overrides along the scenario stack and apply them to a topology (core).
3. Simulation runs.
4. Live mocks: reconfigure on every publish, Apply and live edit.
5. CLI (`scenario load`, `status`), control API, Studio display, docs.

## Open questions

1. Are the three fields enough, or should `replicas` be in the first version?
2. Scoped requests: warn and ignore (proposed), or reject the request?
3. Sweep and plan: refuse (proposed), or treat the limits as the starting point?
