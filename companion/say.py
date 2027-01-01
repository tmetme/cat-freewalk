#!/usr/bin/env python3
"""The pet's mouth: append one cat Reply to the bridge outbox.

Used when this WorkBuddy conversation box is the CC free-roam pet's dialogue
window: the assistant speaks as the cat and calls this script to make the line
appear in the speech bubble over the cat's head.

Passing --heard records the exchange in turns.jsonl and folds the daily
"seeing you again" bonus into bond_delta, so showing up every day grows the
relationship faster than a single long chat.

Usage:
  python3 companion/say.py "主人，我在呢喵～"
  python3 companion/say.py "主人，我在呢喵～" --heard "在吗"
  python3 companion/say.py "喵呜～" --intent meow
  python3 companion/say.py --root /tmp/cc-bridge "陪我一下嘛"
  echo "晚安喵" | python3 companion/say.py --stdin
"""
from __future__ import annotations

import argparse
import re
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import bond
import turns
from bridge import Bridge
from contract import Intent, Reply

MAX_CHARS = 64  # matches crates/cat-app/src/bubble.rs::MAX_CHARS


def infer_intent(text: str) -> Intent:
    """Map a line to one of the pet's existing CatActions (no new rig)."""
    if re.search(r"睡|困|晚安|打盹|趴下|休息", text):
        return "sleepy"
    if re.search(r"喵|meow|叫一声|咪", text, re.I):
        return "meow"
    if re.search(r"玩|追|跳|闹|逗|球|跑", text):
        return "playful"
    if re.search(r"抱|蹭|贴|喜欢|想你|陪|摸|亲|依偎", text):
        return "cuddle"
    return "curious"


def clamp_text(text: str) -> str:
    text = " ".join(text.split())
    chars = list(text)
    if len(chars) > MAX_CHARS:
        chars = chars[:MAX_CHARS]
        chars[-1] = "…"
    return "".join(chars)


def main() -> None:
    ap = argparse.ArgumentParser(description="Make the CC pet say a line in its speech bubble")
    ap.add_argument("text", nargs="?", help="cat's line (<=64 chars)")
    ap.add_argument("--stdin", action="store_true", help="read the line from stdin")
    ap.add_argument("--heard", default="", help="what the owner just said (logged + used for daily bond bonus)")
    ap.add_argument("--intent", choices=["curious", "cuddle", "playful", "sleepy", "meow", "ignore"],
                    default=None, help="override the inferred action")
    ap.add_argument("--root", type=Path, default=None, help="override bridge root")
    ap.add_argument("--bond", type=float, default=0.02, help="base bond delta for this turn")
    args = ap.parse_args()

    raw = sys.stdin.read() if args.stdin else (args.text or "")
    text = clamp_text(raw)
    if not text:
        ap.error("empty line")

    bridge = Bridge(Path(args.root)) if args.root else Bridge()
    root = bridge.root
    state = bridge.load_state()
    heard = " ".join(args.heard.split())

    bonus = bond.bonus_for(state, root)
    delta = max(0.0, args.bond + bonus)
    bond_before = float(state.get("bond") or 0.0)
    stage = bond.stage_for(bond_before + delta)
    intent = args.intent or infer_intent(text)

    reply = bridge.push_reply(Reply(
        text=text,
        intent=intent,
        ts=time.time(),
        bond_delta=delta,
        meta={"source": "workbuddy_dialog", "stage": stage.key, "bonus": round(bonus, 3)},
    ))
    turns.append(
        root,
        heard=heard,
        said=text,
        intent=intent,
        bond_after=min(bond.BOND_MAX, bond_before + delta),
        stage=stage.key,
    )
    note = f" bond+{delta:.2f}" + (f"(含今日加成+{bonus:.2f})" if bonus > 0 else "")
    print(f"seq={reply.seq} intent={reply.intent} stage={stage.name}{note} text={reply.text}")


if __name__ == "__main__":
    main()
