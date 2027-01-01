"""Template for a future entry point (wake word / local ASR / hotkey / other app).

Copy this file, give it a unique `name`, implement `poll()` to yield Utterance
objects, and select that name in settings.toml. The brain, bridge and pet side
stay untouched.
"""
from __future__ import annotations

from typing import Iterable

from contract import Utterance
from ports import InputAdapter, register


@register
class TemplateAdapter(InputAdapter):
    name = "template"  # rename, e.g. "wake_word"

    def poll(self) -> Iterable[Utterance]:
        # 1. capture raw input from your source (mic / hotkey / IPC / ...)
        # 2. normalise into the shared Utterance contract
        # return [Utterance(text="...", source=self.name)]
        return []
