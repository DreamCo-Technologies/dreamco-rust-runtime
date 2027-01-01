# DreamCo starter model in Rust

This folder is this repository's own copy of DreamCo's native starter model, written in
Rust with no machine-learning library. It was copied from
[Dreamcobots `starter_models/rust/`](https://github.com/DreamCo-Technologies/Dreamcobots/tree/8d01c789f901c47c0ca53d3aa42e75987ae0395b/starter_models/rust)
at commit `8d01c789f901`, and it follows the shared contract in
[SPEC.md](https://github.com/DreamCo-Technologies/Dreamcobots/blob/main/starter_models/SPEC.md).

What Rust is here for: Safe concurrency: `#![forbid(unsafe_code)]` and scoped threads, standard library only.

## The two workflows

- **Starter model check** (every pull request that touches this folder): builds the model and
  proves it gets the same answer as the Python reference in Dreamcobots. It checks the same
  tokenizer, the same loss after 20 training steps (within 1e-3), and that each side reads the
  other's checkpoints (within 1e-4). It uses generated, rights-free practice text.
- **Starter model training** (every day, or by hand from the Actions tab): trains the `small` size
  (133,440 parameters) for 20 minutes on DreamCo's own writing and scores it on held-out text
  the model never trains on. It keeps a new checkpoint only if it beats the kept one on that
  day's held-out text. The checkpoint, tokenizer, score and history are uploaded as the
  `starter-model-rust` artifact.

Training runs only with the owner's approval. Each run first asks the rights registry in
Dreamcobots (`data/training/source_registry.json`, checked by `tools/starter_model/rights.py`).
If the approval is missing, pending or revoked, the run trains nothing and says so in its summary.

## Run it yourself

```bash
cargo build --release --offline --manifest-path starter_model/Cargo.toml --target-dir starter_model/bin/target && cp starter_model/bin/target/release/starter starter_model/bin/starter
git clone --depth 1 https://github.com/DreamCo-Technologies/Dreamcobots dreamcobots
pip install numpy
python3 starter_model/train_in_repo.py check --program starter_model/bin/starter --dreamcobots dreamcobots
python3 starter_model/train_in_repo.py train --language Rust --program starter_model/bin/starter --dreamcobots dreamcobots --minutes 20
```

The program also runs on its own: `starter_model/bin/starter <command> key=value ...`, with the
commands `bpe-train`, `encode`, `train`, `eval`, `generate`, `continual` and `bench`
(see SPEC.md). `bench preset=full` builds the full 54,342,144-parameter shape and times one step.

## Honest limits

- The daily run trains the `small` size. The full 54,342,144-parameter model builds and takes
  real training steps, but 20 free minutes a day is far too little to train it usefully.
- Scores here are this language's own. The cross-language comparison lives in Dreamcobots
  (`starter_models/judge.py` and the First-Model Race).
