#!/usr/bin/env python3
"""Check and train this repository's native DreamCo starter model.

The model code in this folder is a copy of one language package from the
Dreamcobots repository (starter_models/<language>/). It follows the shared
contract in Dreamcobots starter_models/SPEC.md, and the Python package there
is the reference every language must match.

  check  Same-answer check: this language and the Python reference build the
         same tokenizer, reach the same loss after 20 steps on the `conf` size,
         and read each other's checkpoints. Uses generated, rights-free text.

  train  Daily training on DreamCo's own writing. It first asks the rights
         registry in Dreamcobots (tools/starter_model/rights.py); if the owner's
         approval is missing, pending or revoked it trains nothing and says so.
         It then trains the `small` size for the time budget, scores the result
         on held-out text the model never trains on, and keeps a new checkpoint
         only when it beats the kept one on today's held-out text.

Everything here fails closed: a failed build, a wrong answer or a broken
checkpoint is an error, never a skipped step.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
import shlex
import subprocess
import sys
import time
from datetime import datetime, timezone
from pathlib import Path

HERE = Path(__file__).resolve().parent
PRESET = "small"
VOCAB = {"conf": 300, "small": 512}
EVAL_WINDOWS = 256
SAME_ANSWER_TOL = 1e-3
TRANSFER_TOL = 1e-4
NOT_APPROVED_EXIT = 3


def run(cmd: list[str], timeout: float = 7200) -> dict:
    """Run one starter command; it prints one JSON line on success."""
    proc = subprocess.run(
        cmd, capture_output=True, text=True, timeout=timeout, check=False
    )
    if proc.returncode != 0:
        raise SystemExit(
            f"command failed ({proc.returncode}): {shlex.join(cmd)}\n{proc.stderr[-2000:]}"
        )
    lines = [line for line in proc.stdout.splitlines() if line.strip()]
    try:
        return json.loads(lines[-1])
    except (IndexError, ValueError) as exc:
        raise SystemExit(f"no JSON result from: {shlex.join(cmd)}\n{proc.stdout[-500:]}") from exc


class Program:
    def __init__(self, command: str):
        self.cmd = shlex.split(command)
        if not self.cmd:
            raise SystemExit("--program is empty")

    def __call__(self, command: str, timeout: float = 7200, **keys) -> dict:
        args = [f"{k}={v}" for k, v in keys.items() if v is not None]
        return run(self.cmd + [command] + args, timeout)


def sha256(path: Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def summary(text: str) -> None:
    print(text)
    target = os.environ.get("GITHUB_STEP_SUMMARY")
    if target:
        with open(target, "a", encoding="utf-8") as out:
            out.write(text + "\n")


# ---------------------------------------------------------------- check


def check(program: Program, dreamcobots: Path, work: Path) -> int:
    reference = Program(
        f"{shlex.quote(sys.executable)} "
        f"{shlex.quote(str(dreamcobots / 'starter_models/python/starter.py'))}"
    )
    work.mkdir(parents=True, exist_ok=True)
    cur = work / "curriculum"
    subprocess.run(
        [sys.executable, str(dreamcobots / "starter_models/curriculum/synthetic.py"), str(cur)],
        check=True,
        capture_output=True,
    )
    train_txt = cur / "train.txt"
    holdout_txt = work / "holdout.txt"
    holdout_txt.write_text(
        "".join(p.read_text(encoding="utf-8") for p in sorted(cur.glob("*_holdout.txt"))),
        encoding="utf-8",
    )
    problems = []

    ours = program("bpe-train", text=train_txt, vocab=VOCAB["conf"], out=work / "ours.bpe")
    theirs = reference("bpe-train", text=train_txt, vocab=VOCAB["conf"], out=work / "ref.bpe")
    if ours["sha256"] != theirs["sha256"]:
        problems.append("tokenizer merges differ from the Python reference")

    bpe = work / "ref.bpe"
    for name, text in (("train", train_txt), ("holdout", holdout_txt)):
        a = program("encode", bpe=bpe, text=text, out=work / f"{name}.ours.tok")
        b = reference("encode", bpe=bpe, text=text, out=work / f"{name}.tok")
        if a["tokens"] != b["tokens"] or sha256(work / f"{name}.ours.tok") != sha256(
            work / f"{name}.tok"
        ):
            problems.append(f"encoding of {name} text differs from the Python reference")

    common = dict(preset="conf", data=work / "train.tok", eval=work / "holdout.tok", steps=20)
    mine = program("train", out=work / "ours.safetensors", **common)
    ref = reference("train", out=work / "ref.safetensors", **common)
    gap = abs(mine["loss_last"] - ref["loss_last"])
    if gap > SAME_ANSWER_TOL:
        problems.append(f"loss after 20 steps is {mine['loss_last']:.6f}, Python gets {ref['loss_last']:.6f}")
    if not mine["weight_delta_l2"] > 0:
        problems.append("training did not change the weights")

    cross = [
        (program, work / "ref.safetensors", reference, "Python's checkpoint read here"),
        (reference, work / "ours.safetensors", program, "this checkpoint read by Python"),
    ]
    transfer = {}
    for reader, ckpt, writer, label in cross:
        got = reader("eval", ckpt=ckpt, data=work / "holdout.tok")
        want = writer("eval", ckpt=ckpt, data=work / "holdout.tok")
        transfer[label] = abs(got["loss"] - want["loss"])
        if transfer[label] > TRANSFER_TOL:
            problems.append(f"{label}: loss differs by {transfer[label]:.2e}")

    report = {
        "tokenizer_matches": ours["sha256"] == theirs["sha256"],
        "loss_last": mine["loss_last"],
        "python_loss_last": ref["loss_last"],
        "loss_gap": gap,
        "transfer_gaps": transfer,
        "problems": problems,
    }
    print(json.dumps(report, indent=2))
    if problems:
        summary("## Starter model check: FAILED\n\n" + "\n".join(f"- {p}" for p in problems))
        return 1
    summary(
        "## Starter model check: passed\n\n"
        f"Same tokenizer as Python, loss gap after 20 steps {gap:.2e} (limit {SAME_ANSWER_TOL}), "
        f"checkpoints read both ways within {max(transfer.values()):.2e}."
    )
    return 0


# ---------------------------------------------------------------- train


def approved(dreamcobots: Path) -> tuple[bool, str]:
    proc = subprocess.run(
        [sys.executable, str(dreamcobots / "tools/starter_model/rights.py")],
        capture_output=True,
        text=True,
        check=False,
    )
    message = (proc.stdout + proc.stderr).strip()
    if proc.returncode == 0:
        return True, message
    if proc.returncode == NOT_APPROVED_EXIT:
        return False, message
    raise SystemExit(f"the rights check itself failed: {message}")


def build_corpus(dreamcobots: Path) -> tuple[Path, Path, dict]:
    subprocess.run(
        [sys.executable, str(dreamcobots / "tools/starter_model/build_corpus.py")],
        check=True,
    )
    out = dreamcobots / "data/buddy-authorized-corpora"
    manifest = json.loads((out / "starter-v1-manifest.json").read_text())
    return out / "starter-v1-train.txt", out / "starter-v1-holdout.txt", manifest


def train(
    program: Program,
    language: str,
    dreamcobots: Path,
    state: Path,
    work: Path,
    minutes: float,
) -> int:
    started = time.monotonic()
    ok, message = approved(dreamcobots)
    if not ok:
        summary(f"## {language} starter model\n\nSkipped: {message}")
        return 0
    state.mkdir(parents=True, exist_ok=True)
    work.mkdir(parents=True, exist_ok=True)
    train_txt, holdout_txt, manifest = build_corpus(dreamcobots)

    # The tokenizer is made once and kept: token ids in a checkpoint only mean
    # something with the tokenizer they were learned on.
    bpe = state / f"{PRESET}.bpe"
    if not bpe.exists():
        program("bpe-train", text=train_txt, vocab=VOCAB[PRESET], out=bpe)
    meta_path = state / "meta.json"
    meta = json.loads(meta_path.read_text()) if meta_path.exists() else {}
    bpe_sha = sha256(bpe)
    if meta.get("tokenizer_sha256", bpe_sha) != bpe_sha:
        raise SystemExit("the kept tokenizer changed; refusing to mix checkpoints")

    train_tok, holdout_tok = work / "train.tok", work / "holdout.tok"
    program("encode", bpe=bpe, text=train_txt, out=train_tok)
    program("encode", bpe=bpe, text=holdout_txt, out=holdout_tok)

    best = state / "best.safetensors"
    # Score the kept checkpoint on today's held-out text, so a changed held-out
    # set can never make an old number look better than it is.
    before = (
        program("eval", ckpt=best, data=holdout_tok, windows=EVAL_WINDOWS)
        if best.exists()
        else None
    )

    probe = program(
        "train",
        preset=PRESET,
        data=train_tok,
        eval=holdout_tok,
        steps=20,
        init=best if best.exists() else None,
        out=work / "probe.safetensors",
    )
    ms_per_step = probe["train_ms"] / 20
    left_ms = minutes * 60_000 - (time.monotonic() - started) * 1000
    steps = max(50, int(left_ms * 0.8 / ms_per_step))

    candidate = work / "candidate.safetensors"
    result = program(
        "train",
        preset=PRESET,
        data=train_tok,
        eval=holdout_tok,
        steps=steps,
        init=best if best.exists() else None,
        role="base",
        out=candidate,
    )
    after = program("eval", ckpt=candidate, data=holdout_tok, windows=EVAL_WINDOWS)
    kept = before is None or after["loss"] < before["loss"]
    if kept:
        candidate.replace(best)

    record = {
        "date": datetime.now(timezone.utc).isoformat(timespec="seconds"),
        "language": language,
        "preset": PRESET,
        "params": result["params"],
        "steps": steps,
        "ms_per_step": round(ms_per_step, 3),
        "tokens_per_s": result["tokens_per_s"],
        "holdout_loss_before": before["loss"] if before else None,
        "holdout_loss_after": after["loss"],
        "holdout_accuracy_after": after["accuracy"],
        "kept": kept,
        "corpus_train_sha256": manifest["corpora"][0]["sha256"],
        "corpus_holdout_sha256": manifest["holdout"][0]["sha256"],
        "tokenizer_sha256": bpe_sha,
        "best_sha256": sha256(best),
        "dreamcobots_commit": os.environ.get("DREAMCOBOTS_COMMIT", "unknown"),
    }
    with open(state / "history.jsonl", "a", encoding="utf-8") as out:
        out.write(json.dumps(record) + "\n")
    meta.update(tokenizer_sha256=bpe_sha, runs=meta.get("runs", 0) + 1, last=record)
    meta_path.write_text(json.dumps(meta, indent=2) + "\n")

    lines = [
        f"## {language} starter model, {record['date'][:10]}",
        "",
        f"- Size: `{PRESET}`, {result['params']:,} parameters",
        f"- Trained {steps:,} steps at {ms_per_step:.1f} ms a step ({result['tokens_per_s']:,.0f} tokens/s)",
        f"- Held-out loss: {after['loss']:.4f}"
        + (f" (kept checkpoint: {before['loss']:.4f})" if before else " (first checkpoint)"),
        f"- Held-out next-token accuracy: {after['accuracy'] * 100:.1f}%",
        f"- {'Kept this checkpoint.' if kept else 'Kept the earlier checkpoint: this session was not better on held-out text.'}",
    ]
    (state / "SCORE.md").write_text("\n".join(lines) + "\n")
    summary("\n".join(lines))
    return 0


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("mode", choices=["check", "train"])
    ap.add_argument("--program", required=True, help="command that runs this language's starter")
    ap.add_argument("--language", default="native")
    ap.add_argument("--dreamcobots", type=Path, required=True)
    ap.add_argument("--state", type=Path, default=HERE / "state")
    ap.add_argument("--work", type=Path, default=HERE / "work")
    ap.add_argument("--minutes", type=float, default=20)
    a = ap.parse_args()
    program = Program(a.program)
    if a.mode == "check":
        return check(program, a.dreamcobots, a.work)
    return train(program, a.language, a.dreamcobots, a.state, a.work, a.minutes)


if __name__ == "__main__":
    raise SystemExit(main())
