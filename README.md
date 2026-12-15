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


## Native training strategy baseline

The crate now includes a typed Rust `TrainingStrategy` contract and a native higher-order n-gram Markov baseline with additive smoothing, perplexity evaluation, verified train/private-holdout split binding, checkpoint SHA-256 manifests, and JSONL certification evidence.

This is a statistical baseline and runtime contract, not a neural model executor. DoRA, AFT assistant-label masking, foundation-model training, preference optimization, distillation, and RL remain unimplemented until their native implementations and end-to-end tests are added. Benchmark comparisons must use the same versioned fixtures and report compiler, hardware, latency distribution, memory, and checkpoint size.
