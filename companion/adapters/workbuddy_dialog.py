"""Current entry point: WorkBuddy's fixed dialog.

A WorkBuddy Skill/MCP tool writes the user's words into the bridge inbox; this
adapter simply normalises those records into Utterances. If the entry point
changes later (wake word, local ASR, hotkey), only a new adapter file is added.
"""
from __future__ import annotations

from typing import Iterable

from bridge import Bridge
from contract import Utterance
from ports import InputAdapter, register


@register
class WorkbuddyDialogAdapter(InputAdapter):
    name = "workbuddy_dialog"

    def __init__(self, bridge: Bridge):
        self.bridge = bridge
        self._offset = 0

    def poll(self) -> Iterable[Utterance]:
        self._offset, items = self.bridge.read_utterances(self._offset)
        return items
