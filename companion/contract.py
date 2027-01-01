"""Shared contracts between the input layer, the brain, and the pet.

Every entry point (WorkBuddy dialog, wake word, hotkey, local ASR, another app)
is normalised into an Utterance before reaching the core. The core only emits
Reply. Nothing downstream knows or cares where an Utterance came from, so the
input source can be swapped without touching the brain, bridge or pet side.
"""
from __future__ import annotations

import json
import time
from dataclasses import asdict, dataclass, field
from typing import Any, Literal

SCHEMA_VERSION = 1

# Intent tags map to the pet's EXISTING CatAction set — no new rig, no appearance change.
Intent = Literal[
    "curious",  # head tilt / curious glance
    "cuddle",   # approach & rub
    "playful",  # small hop / tail wag
    "sleepy",   # lie down / doze
    "meow",     # meow
    "ignore",   # bubble only, no action
]


@dataclass(frozen=True)
class Utterance:
    """One normalised user input, regardless of which entry point produced it."""
    text: str
    source: str
    seq: int = 0
    ts: float = field(default_factory=time.time)
    lang: str = "zh"
    meta: dict[str, Any] = field(default_factory=dict)

    def to_json(self) -> str:
        return json.dumps({"v": SCHEMA_VERSION, **asdict(self)}, ensure_ascii=False)

    @classmethod
    def from_json(cls, raw: str) -> "Utterance":
        d = json.loads(raw)
        if d.get("v") != SCHEMA_VERSION:
            raise ValueError(f"unsupported contract version: {d.get('v')}")
        return cls(**{k: v for k, v in d.items() if k != "v"})


@dataclass(frozen=True)
class Reply:
    """One cat-persona response emitted by the brain, consumed by the pet."""
    text: str
    intent: Intent = "curious"
    seq: int = 0
    ts: float = field(default_factory=time.time)
    bond_delta: float = 0.0
    meta: dict[str, Any] = field(default_factory=dict)

    def to_json(self) -> str:
        return json.dumps({"v": SCHEMA_VERSION, **asdict(self)}, ensure_ascii=False)

    @classmethod
    def from_json(cls, raw: str) -> "Reply":
        d = json.loads(raw)
        if d.get("v") != SCHEMA_VERSION:
            raise ValueError(f"unsupported contract version: {d.get('v')}")
        return cls(**{k: v for k, v in d.items() if k != "v"})
