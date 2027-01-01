"""When should the cat speak first? — proactive care cues.

So far the cat only talks when spoken to. This module decides whether now is a
good moment for it to come over on its own: how long the owner has been away,
the time of day, and how close the two have become (a wary cat rarely
approaches; a devoted one checks in often). It never writes bubbles itself —
it prints a cue; the dialogue layer turns the cue into one short line, calls
say.py, then records the moment with `care.py --sent`.

Usage:
  python3 companion/care.py              # cue now, or "(现在不用主动开口)"
  python3 companion/care.py --json
  python3 companion/care.py --force      # ignore quiet hours + cooldown (demo)
  python3 companion/care.py --sent --kind miss
"""
from __future__ import annotations

import argparse
import json
import os
import sys
import time
from datetime import datetime
from pathlib import Path

HERE = Path(__file__).resolve().parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))

import bond as bond_mod
import turns
from bridge import DEFAULT_ROOT, Bridge

# Quiet hours (local time, fractional hours): the cat never speaks first.
QUIET_START = 0.5    # 00:30
QUIET_END = 7.5      # 07:30


def _state_path(root: Path) -> Path:
    return Path(root) / "care_state.json"


def _read_state(root: Path) -> dict:
    path = _state_path(root)
    if not path.exists():
        return {}
    try:
        data = json.loads(path.read_text(encoding="utf-8"))
        return data if isinstance(data, dict) else {}
    except (OSError, json.JSONDecodeError):
        return {}


def _write_state(root: Path, data: dict) -> None:
    path = _state_path(root)
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_suffix(".json.tmp")
    tmp.write_text(json.dumps(data, ensure_ascii=False, indent=2), encoding="utf-8")
    os.replace(tmp, path)


def mark_sent(root: Path, kind: str, now: float | None = None) -> None:
    """Remember that a proactive line just went out (starts the cooldown)."""
    data = _read_state(root)
    data["last_proactive"] = float(now if now is not None else time.time())
    data["last_kind"] = kind
    _write_state(root, data)


def _fmt_minutes(minutes: float) -> str:
    minutes = int(minutes)
    hours, mins = divmod(minutes, 60)
    if hours and mins:
        return f"{hours} 小时 {mins} 分钟"
    if hours:
        return f"{hours} 小时"
    return f"{mins} 分钟"


def _miss_threshold_min(initiative: float) -> float:
    """Minutes of absence before the cat comes looking. Closer → sooner."""
    return 180.0 / (0.5 + 1.5 * initiative)


def _cooldown_min(initiative: float) -> float:
    """Minimum gap between two proactive lines."""
    return 240.0 - 120.0 * initiative


def evaluate(state: dict, root: Path, now: float | None = None, force: bool = False) -> dict | None:
    """Return a cue dict if the cat should speak first now, else None."""
    now = time.time() if now is None else float(now)
    root = Path(root)
    dt = datetime.fromtimestamp(now)
    hour = dt.hour + dt.minute / 60.0
    today = dt.date()
    info = bond_mod.summarize(state, root, today=today)
    initiative = float(info["initiative"])
    max_chars = int(info["max_chars"])

    last_seen = float(state.get("last_seen") or 0.0)
    last_turn = turns.recent(root, 1)
    if last_turn:
        last_seen = max(last_seen, float(last_turn[0].get("ts", 0.0)))
    idle_min = (now - last_seen) / 60.0 if last_seen > 0 else None

    if not force:
        if QUIET_START <= hour < QUIET_END:
            return None
        data = _read_state(root)
        last_pro = float(data.get("last_proactive") or 0.0)
        if last_pro > 0 and (now - last_pro) / 60.0 < _cooldown_min(initiative):
            return None

    def cue(kind: str, reason: str, suggest: str) -> dict:
        return {
            "kind": kind,
            "reason": reason,
            "suggest": suggest,
            "max_chars": max_chars,
            "stage": info["stage"],
            "stage_name": info["stage_name"],
            "idle_minutes": None if idle_min is None else round(idle_min, 1),
        }

    # 1. Late night: owner is still up. Only once the cat cares enough.
    if (hour >= 22.5 or hour < QUIET_START) and initiative >= 0.2:
        if idle_min is None or idle_min >= 40 or force:
            why = "夜深了，主人还没睡" if idle_min is None else f"夜深了，主人已经 {_fmt_minutes(idle_min)} 没理我"
            return cue("late_night", why, "轻声催主人早点休息，别太吵、别命令")

    # 2. Morning: first sight of the day.
    if 7.5 <= hour < 11.0 and info["times_today"] == 0:
        return cue("morning", "今天还没见过主人", "轻轻打个招呼，像刚睡醒凑过来一样")

    # 3. Meal times: owner probably forgot to eat. Only for familiar+ cats.
    meal_window = (11.5 <= hour < 13.5) or (17.5 <= hour < 19.5)
    if meal_window and initiative >= 0.45 and (idle_min is None or idle_min >= 60 or force):
        return cue("meal", "到饭点了，主人可能还没吃饭", "提醒主人去吃饭，带点小猫的撒娇")

    # 4. Been away for a while: come over and check.
    if 8.0 <= hour < 22.5 and (idle_min is None or idle_min >= _miss_threshold_min(initiative) or force):
        if idle_min is None:
            return cue("hello", "还没跟主人说过话", "好奇地凑过来，轻轻问一句")
        return cue(
            "miss",
            f"主人已经 {_fmt_minutes(idle_min)} 没来了",
            "凑过去轻轻问一句，别太吵；可以提一句最近记得的事",
        )
    if force:
        return cue("miss", "（强制演示）主人好像好久没理我了", "凑过去轻轻问一句")
    return None


def main() -> None:
    ap = argparse.ArgumentParser(description="Should the cat speak first right now?")
    ap.add_argument("--root", type=Path, default=None)
    ap.add_argument("--json", action="store_true")
    ap.add_argument("--force", action="store_true", help="ignore quiet hours and cooldown")
    ap.add_argument("--sent", action="store_true", help="record that a proactive line was just sent")
    ap.add_argument("--kind", default="proactive")
    args = ap.parse_args()

    root = args.root or DEFAULT_ROOT
    if args.sent:
        mark_sent(root, args.kind)
        print(f"recorded proactive line ({args.kind})")
        return

    state = Bridge(root).load_state()
    cue = evaluate(state, root, force=args.force)
    if cue is None:
        print("(现在不用主动开口)")
        return
    if args.json:
        print(json.dumps(cue, ensure_ascii=False, indent=2))
        return
    print(f"时机：{cue['kind']}")
    print(f"原因：{cue['reason']}")
    print(f"建议：{cue['suggest']}")
    print(f"这一句不超过 {cue['max_chars']} 字（{cue['stage_name']}）")


if __name__ == "__main__":
    main()
