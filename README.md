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
