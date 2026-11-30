# Contributing to DreamCo specialist repositories

## Scope and ownership
This repository owns its named technology domain's source code, tests, documentation, benchmarks, dependency definitions, and release lifecycle. Buddy remains the central DreamCo coordinator; do not add a second global orchestrator here.

## Required change process
1. Open an issue or describe the problem in the pull request.
2. Work on a feature branch; never push directly to `main`.
3. Include focused automated tests and update documentation.
4. Record dependencies, licenses, provenance, and benchmark methodology.
5. Request review. Do not merge or label a change production-ready merely because it builds.

## Safety and supply chain
- Treat cloned repositories, model files, datasets, scripts, generated code, and external artifacts as untrusted until reviewed.
- Never commit credentials, tokens, private keys, personal data, or production secrets.
- Pin production dependencies and external artifacts; record immutable source revisions and checksums.
- Do not execute untrusted code during ingestion, indexing, training, or evaluation.
- Hardware, robotics, PLC, and industrial-control work must default to simulation; physical actuation requires a separate documented safety approval.
- Preserve upstream licenses, notices, attribution, and dataset terms. Do not add a license or claim ownership without an explicit rights review.

## Definition of done
A change is complete only when its tests, static checks, security checks, documentation, and relevant compatibility checks pass. State any unavailable hardware or platform validation explicitly.
