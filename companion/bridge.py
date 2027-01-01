"""Local file bridge: the only channel between entry points, brain and pet.

JSONL with a monotonic seq so each side resumes from its own byte offset without
coupling to the others' process lifecycle. The pet side only reads outbox.jsonl
and writes state.json; it never needs to know which input adapter is active.
"""
from __future__ import annotations

import json
import os
from dataclasses import replace
from pathlib import Path
from typing import Iterator

from contract import Reply, Utterance

DEFAULT_ROOT = Path.home() / ".workbuddy-ai" / "cat-freewalk"


def _atomic_append(path: Path, obj: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    line = json.dumps(obj, ensure_ascii=False) + "\n"
    with path.open("a", encoding="utf-8") as f:
        f.write(line)
        f.flush()
        os.fsync(f.fileno())


def iter_jsonl(path: Path, after_offset: int = 0) -> Iterator[tuple[int, dict]]:
    """Yield (new_offset, record) for each complete line after byte offset."""
    if not path.exists():
        return
    with path.open("rb") as f:
        if after_offset:
            f.seek(after_offset)
        while True:
            start = f.tell()
            raw = f.readline()
            if not raw:
                break
            if not raw.endswith(b"\n"):
                f.seek(start)  # ignore a half-written tail
                break
            try:
                yield f.tell(), json.loads(raw.decode("utf-8"))
            except (UnicodeDecodeError, json.JSONDecodeError):
                continue


class Bridge:
    def __init__(self, root: Path = DEFAULT_ROOT):
        self.root = Path(root)
        self.root.mkdir(parents=True, exist_ok=True)
        self.inbox = self.root / "inbox.jsonl"    # entry -> core (Utterance)
        self.outbox = self.root / "outbox.jsonl"  # core -> pet (Reply)
        self.state = self.root / "state.json"     # bond / memory (slow state)

    # --- input side ---
    def push_utterance(self, u: Utterance) -> Utterance:
        u = replace(u, seq=self._next_seq(self.inbox))
        _atomic_append(self.inbox, {"v": 1, **u.__dict__})
        return u

    def read_utterances(self, after_offset: int = 0) -> tuple[int, list[Utterance]]:
        out: list[Utterance] = []
        off = after_offset
        for off, rec in iter_jsonl(self.inbox, after_offset):
            out.append(Utterance.from_json(json.dumps({"v": 1, **rec}, ensure_ascii=False)))
        return off, out

    # --- output side ---
    def push_reply(self, r: Reply) -> Reply:
        r = replace(r, seq=self._next_seq(self.outbox))
        _atomic_append(self.outbox, {"v": 1, **r.__dict__})
        return r

    def read_replies(self, after_offset: int = 0) -> tuple[int, list[Reply]]:
        out: list[Reply] = []
        off = after_offset
        for off, rec in iter_jsonl(self.outbox, after_offset):
            out.append(Reply.from_json(json.dumps({"v": 1, **rec}, ensure_ascii=False)))
        return off, out

    # --- slow state ---
    def load_state(self) -> dict:
        if not self.state.exists():
            return {"bond": 0.0, "turns": 0, "last_seen": 0.0}
        try:
            return json.loads(self.state.read_text(encoding="utf-8"))
        except (OSError, json.JSONDecodeError):
            return {"bond": 0.0, "turns": 0, "last_seen": 0.0}

    def save_state(self, state: dict) -> None:
        tmp = self.state.with_suffix(".json.tmp")
        tmp.write_text(json.dumps(state, ensure_ascii=False, indent=2), encoding="utf-8")
        os.replace(tmp, self.state)

    @staticmethod
    def _next_seq(path: Path) -> int:
        last = 0
        for _, rec in iter_jsonl(path):
            last = max(last, int(rec.get("seq", 0)))
        return last + 1
