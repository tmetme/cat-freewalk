"""Dialogue log: every exchange between the owner and the cat (turns.jsonl).

Kept separate from outbox.jsonl (the pet's playback queue) so the cat can still
recall what was said long after the bubble faded. Append-only, tolerant of
partial or malformed lines, and local-time aware for "how many days have we
known each other" style questions.
"""
from __future__ import annotations

import json
import os
import time
from datetime import date, datetime
from pathlib import Path

DEFAULT_ROOT = Path.home() / ".workbuddy-ai" / "cat-freewalk"


def _path(root: Path) -> Path:
    return Path(root) / "turns.jsonl"


def _read(root: Path) -> list[dict]:
    path = _path(root)
    if not path.exists():
        return []
    out: list[dict] = []
    try:
        raw = path.read_text(encoding="utf-8", errors="replace")
    except OSError:
        return []
    for line in raw.splitlines():
        line = line.strip()
        if not line:
            continue
        try:
            rec = json.loads(line)
        except json.JSONDecodeError:
            continue
        if isinstance(rec, dict) and rec.get("said"):
            out.append(rec)
    return out


def append(
    root: Path,
    *,
    heard: str,
    said: str,
    intent: str,
    bond_after: float,
    stage: str,
    ts: float | None = None,
) -> dict:
    """Record one exchange. `heard` may be empty for one-sided lines."""
    rec = {
        "ts": float(ts if ts is not None else time.time()),
        "heard": heard.strip(),
        "said": said.strip(),
        "intent": intent,
        "bond_after": round(float(bond_after), 4),
        "stage": stage,
    }
    path = _path(root)
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("a", encoding="utf-8") as f:
        f.write(json.dumps(rec, ensure_ascii=False) + "\n")
        f.flush()
        os.fsync(f.fileno())
    return rec


def recent(root: Path, n: int = 6) -> list[dict]:
    """The last `n` exchanges, oldest first."""
    if n <= 0:
        return []
    return _read(root)[-n:]


def _local_date(ts: float) -> date:
    return datetime.fromtimestamp(ts).date()


def last_turn_date(root: Path) -> date | None:
    turns = _read(root)
    if not turns:
        return None
    return _local_date(max(float(t.get("ts", 0)) for t in turns))


def days_together(root: Path, today: date | None = None) -> int:
    """Number of distinct days on which the two have talked (0 before the first)."""
    today = today or date.today()
    dates = {_local_date(float(t.get("ts", 0))) for t in _read(root)}
    dates = {d for d in dates if d <= today}
    return len(dates)


def count_today(root: Path, today: date | None = None) -> int:
    today = today or date.today()
    return sum(1 for t in _read(root) if _local_date(float(t.get("ts", 0))) == today)
