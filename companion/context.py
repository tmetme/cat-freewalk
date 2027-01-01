"""What the cat knows at this moment — a compact briefing for the dialogue layer.

Run it right before answering the owner:

    python3 companion/context.py --heard "今天好累啊"

It prints the relationship stage, what the cat remembers about the owner, the
last few exchanges, and the length/tone budget for this very line. The
dialogue layer (WorkBuddy dialog + companion/persona/SOUL.md) turns that into
one short sentence in the cat's voice. No model, no network, pure stdlib.
"""
from __future__ import annotations

import argparse
import json
import sys
import time
from datetime import date, datetime
from pathlib import Path

HERE = Path(__file__).resolve().parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))

import bond as bond_mod
import turns
from bridge import DEFAULT_ROOT, Bridge
from memory import MemoryStore


def _ago(now: float, ts: float) -> str:
    delta = max(0.0, now - ts)
    if delta < 60:
        return "刚刚"
    if delta < 3600:
        return f"{int(delta // 60)} 分钟前"
    if delta < 86400:
        return f"{int(delta // 3600)} 小时前"
    days = int(delta // 86400)
    if days == 1:
        return "昨天"
    if days < 30:
        return f"{days} 天前"
    return f"{days // 30} 个月前"


def build(
    root: Path = DEFAULT_ROOT,
    heard: str = "",
    *,
    turns_n: int = 4,
    memories_k: int = 4,
    now: float | None = None,
) -> str:
    now = time.time() if now is None else float(now)
    root = Path(root)
    state = Bridge(root).load_state()
    info = bond_mod.summarize(state, root, today=datetime.fromtimestamp(now).date())

    lines: list[str] = []
    head = f"【关系】{info['stage_name']}（亲密度 {info['bond']:.2f}/{info['bond_max']:.0f}"
    if info["next_name"]:
        head += f"，距「{info['next_name']}」还差 {info['to_next']:.2f}"
    lines.append(head + "）")

    if info["days_together"]:
        days = f"第 {info['days_together']} 天"
    elif info["turns"]:
        days = f"累计聊过 {info['turns']} 轮"
    else:
        days = "还没正式见过面"
    times = f"今天第 {info['times_today']} 次说话" if info["times_today"] else "今天还没聊过"
    seen = _ago(now, info["last_seen"]) if info["last_seen"] > 0 else "第一次见面"
    lines.append(f"【相处】{days} · {times} · 上次 {seen}")

    if heard.strip():
        lines.append(f"【主人刚说】{heard.strip()}")

    store = MemoryStore(root)
    pinned = store.pinned(limit=3)
    shown: set[str] = set()
    if pinned:
        lines.append("【一直记得】")
        for m in pinned:
            shown.add(m.id)
            lines.append(f"- [{m.kind}] {m.text}")

    recalled = [m for m in store.recall(heard, k=memories_k) if m.id not in shown]
    if recalled:
        lines.append("【相关回忆】")
        for m in recalled:
            lines.append(f"- [{m.kind}] {m.text}（{_ago(now, m.ts)}）")

    history = turns.recent(root, turns_n)
    if history:
        lines.append("【最近聊过】")
        for t in history:
            who = t.get("heard", "").strip()
            said = t.get("said", "").strip()
            if who:
                lines.append(f"- 主人：{who} → 我：{said}")
            else:
                lines.append(f"- 我：{said}")

    lines.append(
        f"【这一句】不超过 {info['max_chars']} 字，称呼「{info['address']}」；{info['hint']}"
    )
    return "\n".join(lines)


def main() -> None:
    ap = argparse.ArgumentParser(description="Briefing for the cat's next line")
    ap.add_argument("--heard", default="", help="what the owner just said")
    ap.add_argument("--root", type=Path, default=None)
    ap.add_argument("--turns", type=int, default=4)
    ap.add_argument("--memories", type=int, default=4)
    ap.add_argument("--json", action="store_true")
    args = ap.parse_args()

    root = args.root or DEFAULT_ROOT
    if args.json:
        state = Bridge(root).load_state()
        info = bond_mod.summarize(state, root, today=date.today())
        store = MemoryStore(root)
        print(json.dumps({
            "bond": info,
            "pinned": [m.to_dict() for m in store.pinned(3)],
            "recalled": [m.to_dict() for m in store.recall(args.heard, k=args.memories)],
            "recent": turns.recent(root, args.turns),
        }, ensure_ascii=False, indent=2))
        return
    print(build(root, args.heard, turns_n=args.turns, memories_k=args.memories))


if __name__ == "__main__":
    main()
