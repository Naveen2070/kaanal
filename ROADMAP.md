# Roadmap

Where Kaanal is going. Dates are not promised, and the order can change.

## Scope

Kaanal models backend behaviour: latency, capacity, failure and data. It does not emulate wire protocols or run SQL.

## 0.3.0

- **Scenario `limits:`** (on `dev`, not released): a scenario can change a node's `concurrency`, `pool` and `rate_limit` while it is active.
- **Already on `dev`, not released:** a pinned Rust toolchain (1.101.0, minimum 1.100), dependency updates and security fixes.

## Being considered

Not committed to a release.

- `replicas` in scenario `limits:`.
- A macOS x86_64 build.
- A manual keyboard and screen reader pass over Studio.
- A terminal UI, as another client of the `/__kaanal` control API.

## Not planned for now

Kafka, gRPC, plugins and containers. See [CONTRIBUTING.md](CONTRIBUTING.md).

## Proposing something

Open an issue first, so the approach is agreed before any code is written.
