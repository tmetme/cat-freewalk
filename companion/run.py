"""Assemble the pipeline from settings and run the entry -> core -> pet loop.

Usage:
  python3 companion/run.py                     # one pass, drain current inbox
  python3 companion/run.py --loop              # poll every 0.5s
  python3 companion/run.py --root /tmp/cc-bridge
  python3 companion/run.py --self-test         # verify entry points are decoupled
"""
from __future__ import annotations

import argparse
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import adapters  # noqa: F401  — populates the adapter registry
from bridge import Bridge
from contract import Reply, Utterance
from ports import Brain, build_adapter

try:
    import tomllib
except ImportError:  # pragma: no cover
    tomllib = None


class PlaceholderBrain(Brain):
    """Stand-in until the WorkBuddy keyless-model + soul card brain is wired in.

    Keeps the reply short and in-character; proves the contract end-to-end.
    """

    def respond(self, utterance: Utterance, state: dict) -> Reply:
        return Reply(
            text="主人，我在呢喵～",
            intent="curious",
            bond_delta=0.02,
            meta={"echo": utterance.text, "source": utterance.source},
        )


def load_settings() -> dict:
    path = HERE / "settings.toml"
    if tomllib is None or not path.exists():
        return {"input_adapter": "workbuddy_dialog"}
    return tomllib.loads(path.read_text(encoding="utf-8"))


def main() -> None:
    ap = argparse.ArgumentParser()
    ap.add_argument("--loop", action="store_true")
    ap.add_argument("--interval", type=float, default=0.5)
    ap.add_argument("--root", type=Path, default=None)
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()

    settings = load_settings()
    root = args.root or settings.get("bridge", {}).get("root")
    bridge = Bridge(Path(root)) if root else Bridge()
    adapter = build_adapter(settings["input_adapter"], bridge=bridge)
    brain = PlaceholderBrain()

    def once() -> int:
        n = 0
        for u in adapter.poll():
            state = bridge.load_state()
            reply = brain.respond(u, state)
            bridge.push_reply(reply)
            state["turns"] = int(state.get("turns", 0)) + 1
            state["bond"] = min(10.0, float(state.get("bond", 0.0)) + reply.bond_delta)
            state["last_seen"] = time.time()
            bridge.save_state(state)
            n += 1
        return n

    if args.self_test:
        # Swap the entry point mid-stream; the core and bridge are unchanged.
        before = bridge.load_state()
        u1 = bridge.push_utterance(Utterance(text="今天好累", source="workbuddy_dialog"))
        off1, _ = bridge.read_replies()
        assert once() == 1
        _, replies1 = bridge.read_replies(off1)
        assert len(replies1) == 1 and replies1[0].text == "主人，我在呢喵～"
        assert replies1[0].meta["source"] == u1.source
        assert bridge.load_state()["turns"] == int(before.get("turns", 0)) + 1

        u2 = bridge.push_utterance(Utterance(text="陪我一下", source="wake_word"))
        off2, _ = bridge.read_replies()
        assert once() == 1
        _, replies2 = bridge.read_replies(off2)
        assert len(replies2) == 1 and replies2[0].meta["source"] == u2.source
        print("self-test OK: entry point is decoupled from core")
        return

    if args.loop:
        while True:
            once()
            time.sleep(args.interval)
    else:
        once()


if __name__ == "__main__":
    main()
