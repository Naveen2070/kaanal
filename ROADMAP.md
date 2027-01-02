# Roadmap

Where Kaanal is going. Dates are not promised, and the order can change.

## Scope

Kaanal models backend behaviour: latency, capacity, failure and data. It does not emulate wire protocols or run SQL.

## 0.3.0

- **Scenario `limits:`** (next feature, in design): let a scenario override runtime limits. The key is reserved today and rejected as "not supported yet".
- **Already on `dev`, not released:** a pinned Rust toolchain (1.101.0, minimum 1.100), dependency updates and security fixes.

## Being considered

Not committed to a release.

- A macOS x86_64 build.
- A manual keyboard and screen reader pass over Studio.
- A terminal UI, as another client of the `/__kaanal` control API.

## Not planned for now

Kafka, gRPC, plugins and containers. See [CONTRIBUTING.md](CONTRIBUTING.md).

## Proposing something

Open an issue first, so the approach is agreed before any code is written.
