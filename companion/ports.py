"""Ports (interfaces) that isolate the volatile input layer from the core."""
from __future__ import annotations

from abc import ABC, abstractmethod
from typing import Iterable

from contract import Reply, Utterance


class InputAdapter(ABC):
    """A pluggable entry point. Implement `poll()` to return fresh Utterances.

    To add a new entry point (wake word, hotkey, local ASR, another app):
    subclass this, register a unique `name`, and set `input_adapter` in
    settings.toml. The brain, bridge and pet side do not change.
    """
    name: str = ""

    @abstractmethod
    def poll(self) -> Iterable[Utterance]:
        """Return Utterances produced since the last poll, in order."""
        raise NotImplementedError


class Brain(ABC):
    """Produces the cat's in-character reply for one Utterance."""

    @abstractmethod
    def respond(self, utterance: Utterance, state: dict) -> Reply:
        raise NotImplementedError


REGISTRY: dict[str, type[InputAdapter]] = {}


def register(cls: type[InputAdapter]) -> type[InputAdapter]:
    if not cls.name:
        raise ValueError(f"{cls.__name__} must declare a name")
    REGISTRY[cls.name] = cls
    return cls


def build_adapter(name: str, **kwargs) -> InputAdapter:
    if name not in REGISTRY:
        raise KeyError(f"unknown adapter {name!r}; available: {sorted(REGISTRY)}")
    return REGISTRY[name](**kwargs)
