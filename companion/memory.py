"""What the cat remembers about its owner (memories.jsonl).

Append-only JSONL of small, self-contained facts ("主人喜欢喝冰美式",
"主人今天加班到很晚"). Recall is lexical — CJK bigrams + single characters +
Latin words, weighted by importance and recency — which is enough to surface
the right memory when the owner says "好累" without any model or index.

Usage:
  python3 companion/memory.py add "主人喜欢喝冰美式" --kind preference --tags 咖啡,饮品
  python3 companion/memory.py recall "今天好累"
  python3 companion/memory.py list
  python3 companion/memory.py forget m0003
  python3 companion/memory.py stats
"""
from __future__ import annotations

import argparse
import json
import os
import re
import sys
import time
from dataclasses import asdict, dataclass, field
from pathlib import Path

HERE = Path(__file__).resolve().parent
if str(HERE) not in sys.path:
    sys.path.insert(0, str(HERE))

from bridge import DEFAULT_ROOT

KINDS = ("fact", "preference", "event", "mood", "promise", "cat")
DEFAULT_IMPORTANCE = {
    "fact": 0.5,
    "preference": 0.7,
    "event": 0.5,
    "mood": 0.4,
    "promise": 0.8,
    "cat": 0.4,
}
MAX_ENTRIES = 400
HALF_LIFE_DAYS = 14.0

_LATIN = re.compile(r"[a-z0-9_]+")
_CJK = re.compile(r"[\u3400-\u9fff]+")


@dataclass
class Memory:
    id: str
    ts: float
    kind: str
    text: str
    tags: list[str] = field(default_factory=list)
    importance: float = 0.5
    pinned: bool = False

    @classmethod
    def from_dict(cls, d: dict) -> "Memory":
        kind = d.get("kind", "fact")
        return cls(
            id=str(d.get("id", "")),
            ts=float(d.get("ts", 0.0)),
            kind=kind if kind in KINDS else "fact",
            text=str(d.get("text", "")).strip(),
            tags=[str(t) for t in d.get("tags", []) if str(t).strip()],
            importance=max(0.0, min(1.0, float(d.get("importance", DEFAULT_IMPORTANCE.get(kind, 0.5))))),
            pinned=bool(d.get("pinned", False)),
        )

    def to_dict(self) -> dict:
        return asdict(self)


def _normalize(text: str) -> str:
    return " ".join(text.split()).strip()


def _dedupe_key(text: str) -> str:
    return re.sub(r"[\s。.!！?？~～]+", "", text).lower()


def _tokens(text: str) -> tuple[set[str], set[str], set[str]]:
    """(bigrams, single CJK chars, latin words) — lower-cased."""
    low = text.lower()
    words = set(_LATIN.findall(low))
    bigrams: set[str] = set()
    chars: set[str] = set()
    for run in _CJK.findall(low):
        chars.update(run)
        for i in range(len(run) - 1):
            bigrams.add(run[i : i + 2])
    return bigrams, chars, words


def _recency(ts: float, now: float) -> float:
    age_days = max(0.0, (now - ts) / 86400.0)
    return 0.5 ** (age_days / HALF_LIFE_DAYS)


def _score(mem: Memory, query_tokens: tuple[set[str], set[str], set[str]], now: float) -> float:
    q_bi, q_ch, q_w = query_tokens
    m_bi, m_ch, m_w = _tokens(mem.text + " " + " ".join(mem.tags))
    lexical = 0.0
    weight = 0.0
    if q_w:
        lexical += 0.50 * (len(q_w & m_w) / len(q_w))
        weight += 0.50
    if q_bi:
        lexical += 0.35 * (len(q_bi & m_bi) / len(q_bi))
        weight += 0.35
    if q_ch:
        lexical += 0.15 * (len(q_ch & m_ch) / len(q_ch))
        weight += 0.15
    lexical /= weight or 1.0
    if lexical <= 0.0:
        return 0.0
    return lexical * (0.55 + 0.45 * mem.importance) * (0.65 + 0.35 * _recency(mem.ts, now))


def _ago(ts: float, now: float) -> str:
    delta = max(0.0, now - ts)
    if delta < 3600:
        return "刚刚" if delta < 120 else f"{int(delta // 60)} 分钟前"
    if delta < 86400:
        return f"{int(delta // 3600)} 小时前"
    days = int(delta // 86400)
    if days == 1:
        return "昨天"
    if days < 30:
        return f"{days} 天前"
    return f"{days // 30} 个月前"


class MemoryStore:
    def __init__(self, root: Path = DEFAULT_ROOT):
        self.root = Path(root)
        self.path = self.root / "memories.jsonl"

    # --- persistence ---
    def _read(self) -> list[Memory]:
        if not self.path.exists():
            return []
        out: list[Memory] = []
        try:
            raw = self.path.read_text(encoding="utf-8", errors="replace")
        except OSError:
            return []
        for line in raw.splitlines():
            line = line.strip()
            if not line:
                continue
            try:
                d = json.loads(line)
            except json.JSONDecodeError:
                continue
            if isinstance(d, dict) and d.get("text"):
                out.append(Memory.from_dict(d))
        return out

    def _write(self, memories: list[Memory]) -> None:
        self.root.mkdir(parents=True, exist_ok=True)
        tmp = self.path.with_suffix(".jsonl.tmp")
        with tmp.open("w", encoding="utf-8") as f:
            for m in memories:
                f.write(json.dumps(m.to_dict(), ensure_ascii=False) + "\n")
            f.flush()
            os.fsync(f.fileno())
        os.replace(tmp, self.path)

    def _next_id(self, memories: list[Memory]) -> str:
        top = 0
        for m in memories:
            if m.id.startswith("m") and m.id[1:].isdigit():
                top = max(top, int(m.id[1:]))
        return f"m{top + 1:04d}"

    # --- api ---
    def add(
        self,
        text: str,
        *,
        kind: str = "fact",
        tags: list[str] | None = None,
        importance: float | None = None,
        pinned: bool = False,
        now: float | None = None,
    ) -> tuple[Memory, bool]:
        """Store one memory. Returns (memory, created) — identical text updates."""
        text = _normalize(text)
        if not text:
            raise ValueError("empty memory text")
        if kind not in KINDS:
            raise ValueError(f"unknown kind {kind!r}; expected one of {KINDS}")
        now = time.time() if now is None else float(now)
        imp = DEFAULT_IMPORTANCE.get(kind, 0.5) if importance is None else importance
        imp = max(0.0, min(1.0, float(imp)))
        tags = [t.strip() for t in (tags or []) if t.strip()]

        memories = self._read()
        key = _dedupe_key(text)
        for m in memories:
            if _dedupe_key(m.text) == key:
                m.ts = now
                m.importance = max(m.importance, imp)
                m.pinned = m.pinned or pinned
                for t in tags:
                    if t not in m.tags:
                        m.tags.append(t)
                self._write(memories)
                return m, False

        mem = Memory(
            id=self._next_id(memories),
            ts=now,
            kind=kind,
            text=text,
            tags=tags,
            importance=imp,
            pinned=pinned,
        )
        memories.append(mem)
        if len(memories) > MAX_ENTRIES:
            # Drop the least valuable unpinned memories, oldest first on ties.
            keep = sorted(
                memories,
                key=lambda m: (m.pinned, m.importance, m.ts),
                reverse=True,
            )[:MAX_ENTRIES]
            memories = [m for m in memories if m in keep]
        self._write(memories)
        return mem, True

    def all(self) -> list[Memory]:
        return self._read()

    def pinned(self, limit: int = 4) -> list[Memory]:
        items = [m for m in self._read() if m.pinned]
        items.sort(key=lambda m: (m.importance, m.ts), reverse=True)
        return items[:limit]

    def recall(self, query: str, k: int = 4, now: float | None = None) -> list[Memory]:
        """Memories most relevant to `query`, best first. Blank query → recent/important."""
        if k <= 0:
            return []
        now = time.time() if now is None else float(now)
        memories = self._read()
        if not memories:
            return []
        q_tokens = _tokens(query or "")
        if not any(q_tokens):
            ranked = sorted(
                memories,
                key=lambda m: (m.pinned, m.importance * _recency(m.ts, now), m.ts),
                reverse=True,
            )
            return ranked[:k]
        scored = [(m, _score(m, q_tokens, now)) for m in memories]
        scored = [(m, s) for m, s in scored if s >= 0.12]
        scored.sort(key=lambda pair: (pair[1], pair[0].importance, pair[0].ts), reverse=True)
        return [m for m, _ in scored[:k]]

    def forget(self, memory_id: str) -> bool:
        memories = self._read()
        kept = [m for m in memories if m.id != memory_id]
        if len(kept) == len(memories):
            return False
        self._write(kept)
        return True

    def stats(self, now: float | None = None) -> dict:
        now = time.time() if now is None else float(now)
        memories = self._read()
        by_kind: dict[str, int] = {}
        for m in memories:
            by_kind[m.kind] = by_kind.get(m.kind, 0) + 1
        return {
            "count": len(memories),
            "pinned": sum(1 for m in memories if m.pinned),
            "by_kind": by_kind,
            "path": str(self.path),
        }


def main() -> None:
    ap = argparse.ArgumentParser(description="The cat's long-term memory")
    ap.add_argument("--root", type=Path, default=None)
    sub = ap.add_subparsers(dest="cmd", required=True)

    p_add = sub.add_parser("add", help="remember one thing")
    p_add.add_argument("text")
    p_add.add_argument("--kind", choices=KINDS, default="fact")
    p_add.add_argument("--tags", default="", help="comma separated")
    p_add.add_argument("--importance", type=float, default=None)
    p_add.add_argument("--pin", action="store_true")

    p_recall = sub.add_parser("recall", help="search memories")
    p_recall.add_argument("query")
    p_recall.add_argument("-k", type=int, default=4)

    p_list = sub.add_parser("list", help="list recent memories")
    p_list.add_argument("-n", type=int, default=20)

    p_forget = sub.add_parser("forget", help="drop one memory by id")
    p_forget.add_argument("id")

    sub.add_parser("stats", help="counts")

    args = ap.parse_args()
    store = MemoryStore(args.root or DEFAULT_ROOT)
    now = time.time()

    if args.cmd == "add":
        tags = [t.strip() for t in args.tags.replace("，", ",").split(",") if t.strip()]
        mem, created = store.add(
            args.text,
            kind=args.kind,
            tags=tags,
            importance=args.importance,
            pinned=args.pin,
        )
        print(f"{'remembered' if created else 'updated'} {mem.id} [{mem.kind}] {mem.text}")
    elif args.cmd == "recall":
        hits = store.recall(args.query, k=args.k)
        if not hits:
            print("(没有相关的记忆)")
        for m in hits:
            print(f"- {m.id} [{m.kind}] {m.text}（{_ago(m.ts, now)}）")
    elif args.cmd == "list":
        for m in sorted(store.all(), key=lambda m: m.ts, reverse=True)[: args.n]:
            pin = " *" if m.pinned else ""
            print(f"{m.id}{pin} [{m.kind}] {m.text}（{_ago(m.ts, now)}）")
    elif args.cmd == "forget":
        print("forgotten" if store.forget(args.id) else f"no memory with id {args.id}")
    elif args.cmd == "stats":
        print(json.dumps(store.stats(now), ensure_ascii=False, indent=2))


if __name__ == "__main__":
    main()
