"""Relationship stages: how closeness changes the cat's voice.

The pet's Rust side owns the raw counters in state.json (turns / bond /
last_seen). This module turns them into a stage the dialogue layer can act on,
and decides the small "seeing you again" bonus that makes showing up every day
matter.

Usage:
  python3 companion/bond.py                 # human summary for the default bridge
  python3 companion/bond.py --json
  python3 companion/bond.py --root /tmp/cc-bridge
"""
from __future__ import annotations

import argparse
import json
import sys
from dataclasses import asdict, dataclass
from datetime import date, datetime
from pathlib import Path

HERE = Path(__file__).resolve().parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))

import turns
from bridge import DEFAULT_ROOT, Bridge

BOND_MAX = 10.0


@dataclass(frozen=True)
class Stage:
    key: str
    name: str
    at: float           # bond needed to enter this stage
    max_chars: int      # bubble budget for one line at this stage
    address: str        # how the cat calls the owner
    hint: str           # tone guidance for the dialogue layer
    initiative: float   # 0..1 — how eagerly the cat speaks up on its own


STAGES: tuple[Stage, ...] = (
    Stage(
        "wary", "初识", 0.0, 24, "主人",
        "刚认识，客气又有点警觉；话短，不主动撒娇，多数时候只是安静看着你。",
        0.1,
    ),
    Stage(
        "curious", "好奇", 0.15, 32, "主人",
        "开始对主人好奇：会轻轻问一句、歪头打量；偶尔带一个「喵～」。",
        0.25,
    ),
    Stage(
        "familiar", "熟络", 0.60, 44, "主人",
        "已经熟了：黏人、爱蹭、会撒娇，偶尔耍点小脾气，会主动凑过来。",
        0.45,
    ),
    Stage(
        "attached", "亲近", 1.50, 56, "主人",
        "很亲近：会主动关心主人累不累，自然提起以前聊过的事，带点小傲娇。",
        0.7,
    ),
    Stage(
        "devoted", "黏人", 3.00, 64, "主人",
        "彻底黏上了：惦记主人、会说想你，记得很多小细节，偶尔小小占有欲。",
        0.9,
    ),
)

# Bond points granted on the first exchange of a new day (on top of the base
# delta). Showing up daily is what actually grows the relationship.
BONUS_FIRST_MEET = 0.05   # very first exchange ever
BONUS_NEW_DAY = 0.04      # consecutive-day return
BONUS_AFTER_GAP = 0.06    # back after 2..6 days away
BONUS_REUNION = 0.08      # back after a week or more


def stage_for(bond: float) -> Stage:
    current = STAGES[0]
    for stage in STAGES:
        if bond >= stage.at:
            current = stage
    return current


def next_stage(bond: float) -> Stage | None:
    for stage in STAGES:
        if stage.at > bond:
            return stage
    return None


def progress(bond: float) -> float:
    """0..1 progress within the current stage (1.0 once at the last stage)."""
    cur = stage_for(bond)
    nxt = next_stage(bond)
    if nxt is None:
        return 1.0
    span = nxt.at - cur.at
    if span <= 0:
        return 1.0
    return max(0.0, min(1.0, (bond - cur.at) / span))


def daily_bonus(last: date | None, today: date | None = None) -> float:
    """Extra bond for the first exchange of a new day, given the last one."""
    today = today or date.today()
    if last is None:
        return BONUS_FIRST_MEET
    days = (today - last).days
    if days <= 0:
        return 0.0
    if days == 1:
        return BONUS_NEW_DAY
    if days < 7:
        return BONUS_AFTER_GAP
    return BONUS_REUNION


def bonus_for(state: dict, root: Path | None = None, today: date | None = None) -> float:
    """Daily bonus for the next exchange, from the turn log (preferred) or state."""
    last: date | None = None
    if root is not None:
        last = turns.last_turn_date(Path(root))
    if last is None:
        seen = float(state.get("last_seen") or 0.0)
        if seen > 0:
            last = datetime.fromtimestamp(seen).date()
    return daily_bonus(last, today)


def summarize(state: dict, root: Path | None = None, today: date | None = None) -> dict:
    bond = float(state.get("bond") or 0.0)
    stage = stage_for(bond)
    nxt = next_stage(bond)
    today = today or date.today()
    days = turns.days_together(Path(root), today) if root is not None else 0
    times = turns.count_today(Path(root), today) if root is not None else 0
    seen = float(state.get("last_seen") or 0.0)
    return {
        "bond": round(bond, 4),
        "bond_max": BOND_MAX,
        "turns": int(state.get("turns") or 0),
        "stage": stage.key,
        "stage_name": stage.name,
        "max_chars": stage.max_chars,
        "address": stage.address,
        "hint": stage.hint,
        "initiative": stage.initiative,
        "progress": round(progress(bond), 4),
        "next_stage": nxt.key if nxt else None,
        "next_name": nxt.name if nxt else None,
        "to_next": round(nxt.at - bond, 4) if nxt else 0.0,
        "days_together": days,
        "times_today": times,
        "last_seen": seen,
    }


def main() -> None:
    ap = argparse.ArgumentParser(description="Show the cat's relationship stage")
    ap.add_argument("--root", type=Path, default=None)
    ap.add_argument("--json", action="store_true")
    args = ap.parse_args()

    root = args.root or DEFAULT_ROOT
    state = Bridge(root).load_state()
    info = summarize(state, root)
    if args.json:
        print(json.dumps(info, ensure_ascii=False, indent=2))
        return
    stage = asdict(stage_for(info["bond"]))
    print(f"关系：{info['stage_name']}（亲密度 {info['bond']:.2f} / {BOND_MAX:.0f}）")
    if info["next_name"]:
        print(f"下一阶段：{info['next_name']}，还差 {info['to_next']:.2f}")
    else:
        print("下一阶段：已经是最高阶段啦")
    print(f"气泡字数上限：{info['max_chars']} 字 · 主动度 {info['initiative']:.0%}")
    print(f"语气：{stage['hint']}")
    print(f"相处：第 {max(1, info['days_together'])} 天 · 今天聊了 {info['times_today']} 次 · 累计 {info['turns']} 轮")


if __name__ == "__main__":
    main()
