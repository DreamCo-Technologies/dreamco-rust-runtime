# dreamco-rust-runtime

Rust runtime primitives for bounded, deterministic, and recoverable DreamCo background work.

## Working vertical slice

The crate includes an in-memory job queue with worker-owned leases, expiry-based reclaim, bounded retries, dead-letter state, and repository-bound HMAC-SHA256 BuddyEnvelope verification. It is a contract/runtime library, not a deployed distributed queue; Redis or another durable backend requires a separate adapter and integration evidence.

## Development

```bash
cargo fmt --all -- --check
cargo test --all-targets
```

The queue does not execute arbitrary code or invoke external tools. Production use requires a durable store, worker isolation, telemetry, and deployment tests.


## Durable SQLite queue

`SqliteJobQueue` persists jobs across process restarts, uses SQLite WAL mode and full synchronous commits, and claims work inside immediate transactions so concurrent local workers cannot claim the same eligible job. It enforces bounded job IDs/payloads, worker-owned leases, expiry reclaim, retry limits, and dead-letter state.

This is a single-host durable queue, not a distributed multi-host queue. Production use still requires deployment tests, backup/restore procedures, monitoring, and a reviewed Buddy dispatch adapter. The queue does not execute submitted code.

## Bounded specialist-task entrypoint

A bounded stdin/stdout entrypoint is available as `dreamco-rust-runtime`. It accepts a strict `dreamco.specialist_task.v1` JSON request and returns a `dreamco.specialist_result.v1` response. Supported operations are `healthcheck` and `queue_preflight`; the latter uses an ephemeral in-memory queue to verify enqueue, lease, and acknowledgement without touching the durable SQLite queue.

```bash
printf '%s' '{"capability_id":"runtime.rust.task_lifecycle","target_repository":"DreamCo-Technologies/dreamco-rust-runtime","task_id":"local-check-001","objective":"Verify the local runtime contract.","context":{"operation":"healthcheck"}}' | cargo run --quiet --bin dreamco-rust-runtime
```

The entrypoint rejects unknown fields, malformed requests, incorrect repository targets, invalid task IDs, unsupported operations, and requests larger than 64 KiB. It performs no network access, arbitrary code execution, model training, or external side effects. The durable SQLite queue remains a separate library API; central Buddy dispatch signing, sandbox integration, backup/restore, telemetry, and deployment verification remain pending.
