# Agent Engineering Contract — Rust Runtime

## Required workflow
- Read `README.md`, `OPERATIONS.md`, `Cargo.toml`, and relevant tests/contracts before changing behavior.
- Preserve the crate's public API, queue durability, lease/retry semantics, cryptographic envelope validation, and deterministic behavior.
- Make focused changes and add regression tests for repaired defects.
- Never commit, promote, or claim readiness until build, lint, tests, and required inspection checks pass on the exact proposed commit.

## Standard commands
- Build: `make build`
- Tests: `make test`
- Lint/static analysis: `make lint`
- Reverse engineering: `make re`
- Clean generated output: `make clean`

## Reverse-engineering and safety
- `make re` emits compiler LLVM IR and demangled symbol output under `target/re/`.
- Use `cargo-asm`/MIR inspection only when installed and applicable; the required baseline is LLVM IR plus symbol demangling.
- Inspect repository-built artifacts or binaries explicitly authorized for analysis. Never execute unknown binaries.
- Missing tools, failed commands, and missing artifacts are failures; do not use `|| true`, suppress diagnostics, or create empty success artifacts.

## Rust conventions
- Keep `cargo fmt` clean and Clippy warning-free.
- Prefer safe Rust; document and tightly bound any required `unsafe` blocks.
- Do not weaken tests, cryptographic checks, or error handling to obtain a green build.
