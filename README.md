# dreamco-rust-runtime

Rust runtime primitives for bounded, deterministic, and recoverable DreamCo background work.

## Working vertical slice

The crate includes an in-memory job queue with worker-owned leases, expiry-based reclaim, bounded retries, dead-letter state, and repository-bound HMAC-SHA256 BuddyEnvelope verification.

A bounded stdin/stdout entrypoint is available as `dreamco-rust-runtime`. It accepts a strict `dreamco.specialist_task.v1` JSON request and returns a `dreamco.specialist_result.v1` response. The only supported operations are:

- `healthcheck` — report local runtime health and explicitly identify the in-memory queue boundary.
- `queue_preflight` — exercise enqueue, lease, and acknowledgement in an ephemeral in-memory queue.

Example:

```bash
printf '%s' '{"capability_id":"runtime.rust.task_lifecycle","target_repository":"DreamCo-Technologies/dreamco-rust-runtime","task_id":"local-check-001","objective":"Verify the local runtime contract.","context":{"operation":"healthcheck"}}' | cargo run --quiet --bin dreamco-rust-runtime
```

The process rejects unknown fields, malformed requests, wrong repository targets, invalid task IDs, unsupported operations, and requests larger than 64 KiB. It does not access the network, execute submitted code, persist jobs, train models, or perform external side effects.

## Development

```bash
cargo fmt --all -- --check
cargo test --all-targets
```

This is a local contract-tested runtime foundation, not a deployed distributed queue or production integration. Buddy remains the sole orchestrator. Production use requires the central authenticated dispatch adapter, a durable store, worker isolation, telemetry, and deployment tests.
