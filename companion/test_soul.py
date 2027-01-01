"""Tests for the cat's soul layer: bond stages, memory, turns and context.

Run: python3 -m unittest discover -s companion -p "test_*.py"
"""
from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import time
import unittest
from datetime import date, datetime, timedelta
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))

import bond  # noqa: E402
import care  # noqa: E402
import context  # noqa: E402
import memory  # noqa: E402
import turns  # noqa: E402
from bridge import Bridge  # noqa: E402
from say import infer_intent  # noqa: E402


class BondTests(unittest.TestCase):
    def test_stage_thresholds(self):
        self.assertEqual(bond.stage_for(0.0).key, "wary")
        self.assertEqual(bond.stage_for(0.15).key, "curious")
        self.assertEqual(bond.stage_for(0.59).key, "curious")
        self.assertEqual(bond.stage_for(0.60).key, "familiar")
        self.assertEqual(bond.stage_for(1.50).key, "attached")
        self.assertEqual(bond.stage_for(3.0).key, "devoted")
        self.assertEqual(bond.stage_for(9.9).key, "devoted")
        # Stages never go backwards as bond grows.
        keys = [s.key for s in bond.STAGES]
        self.assertEqual(keys, ["wary", "curious", "familiar", "attached", "devoted"])
        ats = [s.at for s in bond.STAGES]
        self.assertEqual(ats, sorted(ats))

    def test_progress_and_next_stage(self):
        self.assertEqual(bond.next_stage(0.28).key, "familiar")
        self.assertAlmostEqual(bond.next_stage(0.28).at - 0.28, 0.32, places=6)
        # Midway through the curious stage (0.15..0.60).
        self.assertAlmostEqual(bond.progress(0.375), 0.5, places=3)
        self.assertEqual(bond.progress(0.0), 0.0)
        self.assertEqual(bond.progress(5.0), 1.0)
        self.assertIsNone(bond.next_stage(3.0))

    def test_daily_bonus_schedule(self):
        today = date(2027, 1, 1)
        self.assertEqual(bond.daily_bonus(None, today), bond.BONUS_FIRST_MEET)
        self.assertEqual(bond.daily_bonus(today, today), 0.0)
        self.assertEqual(bond.daily_bonus(today - timedelta(days=1), today), bond.BONUS_NEW_DAY)
        self.assertEqual(bond.daily_bonus(today - timedelta(days=3), today), bond.BONUS_AFTER_GAP)
        self.assertEqual(bond.daily_bonus(today - timedelta(days=30), today), bond.BONUS_REUNION)
        # A bonus must never shrink as the absence grows.
        self.assertLessEqual(bond.BONUS_NEW_DAY, bond.BONUS_AFTER_GAP)
        self.assertLessEqual(bond.BONUS_AFTER_GAP, bond.BONUS_REUNION)

    def test_stage_budget_grows_with_closeness(self):
        caps = [s.max_chars for s in bond.STAGES]
        self.assertEqual(caps, sorted(caps))
        self.assertLessEqual(caps[-1], 64, "bubble hard cap is 64")
        self.assertIn("主人", {s.address for s in bond.STAGES})


class MemoryTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)
        self.store = memory.MemoryStore(self.root)

    def tearDown(self):
        self.tmp.cleanup()

    def test_add_dedupe_and_recall(self):
        mem, created = self.store.add("主人喜欢喝冰美式", kind="preference", tags=["咖啡"])
        self.assertTrue(created)
        self.assertEqual(mem.id, "m0001")

        # Same text with punctuation / spacing → update, not a duplicate.
        again, created2 = self.store.add("主人喜欢喝冰美式。", kind="preference", tags=["饮品"], importance=0.9)
        self.assertFalse(created2)
        self.assertEqual(again.id, mem.id)
        self.assertEqual(len(self.store.all()), 1)
        self.assertEqual(set(again.tags), {"咖啡", "饮品"})
        self.assertAlmostEqual(again.importance, 0.9)

        self.store.add("主人今天加班到很晚，说好累", kind="event")
        hits = self.store.recall("今天好累")
        self.assertTrue(hits)
        self.assertIn("加班", hits[0].text)
        coffee = self.store.recall("想喝咖啡")
        self.assertTrue(coffee)
        self.assertIn("冰美式", coffee[0].text)
        self.assertEqual(self.store.recall("量子力学"), [])

    def test_blank_query_prefers_pinned_and_important(self):
        self.store.add("普通的小事", kind="event", importance=0.3)
        self.store.add("主人的生日是 3 月 14 日", kind="fact", pinned=True, importance=0.5)
        top = self.store.recall("")
        self.assertIn("生日", top[0].text)

    def test_prune_keeps_pinned(self):
        old_cap = memory.MAX_ENTRIES
        try:
            memory.MAX_ENTRIES = 3
            self.store.add("一定要记住的事", kind="promise", pinned=True, importance=0.1)
            for i in range(5):
                self.store.add(f"琐事 {i}", kind="event", importance=0.2 + i * 0.1)
            left = self.store.all()
            self.assertEqual(len(left), 3)
            self.assertTrue(any(m.pinned for m in left))
            self.assertTrue(any("一定要记住" in m.text for m in left))
        finally:
            memory.MAX_ENTRIES = old_cap

    def test_forget(self):
        mem, _ = self.store.add("临时记忆")
        self.assertTrue(self.store.forget(mem.id))
        self.assertFalse(self.store.forget(mem.id))
        self.assertEqual(self.store.all(), [])

    def test_invalid_kind_rejected(self):
        with self.assertRaises(ValueError):
            self.store.add("x", kind="nonsense")
        with self.assertRaises(ValueError):
            self.store.add("   ")


class TurnsTests(unittest.TestCase):
    def test_days_and_recent(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            today = date.today()
            y_ts = time.mktime((today - timedelta(days=1)).timetuple()) + 12 * 3600
            turns.append(root, heard="在吗", said="主人，我在呢喵～", intent="meow",
                         bond_after=0.02, stage="wary", ts=y_ts)
            turns.append(root, heard="今天好累", said="那先歇会儿喵", intent="cuddle",
                         bond_after=0.06, stage="curious")
            self.assertEqual(turns.days_together(root), 2)
            self.assertEqual(turns.count_today(root), 1)
            self.assertEqual(turns.last_turn_date(root), today)
            rec = turns.recent(root, 5)
            self.assertEqual([r["heard"] for r in rec], ["在吗", "今天好累"])
            self.assertEqual(turns.recent(root, 1)[0]["said"], "那先歇会儿喵")


class EndToEndTests(unittest.TestCase):
    def test_say_with_heard_logs_turn_and_daily_bonus(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            bridge = Bridge(root)
            now = time.time()
            bridge.save_state({"bond": 0.5, "turns": 2, "last_seen": now})

            def say(line: str, heard: str) -> dict:
                out = subprocess.run(
                    [sys.executable, str(HERE / "say.py"), "--root", str(root), line, "--heard", heard],
                    check=True, capture_output=True, text=True,
                ).stdout
                self.assertIn("stage=", out)
                return bridge.read_replies()[1][-1]

            first = say("主人，我在呢喵～", "在吗")
            self.assertEqual(first.text, "主人，我在呢喵～")
            self.assertEqual(first.intent, "meow")
            # Same day as last_seen, no turn log yet → base delta only.
            self.assertAlmostEqual(first.bond_delta, 0.02, places=3)
            self.assertEqual(first.meta["stage"], "curious")

            log = turns.recent(root, 5)
            self.assertEqual(len(log), 1)
            self.assertEqual(log[0]["heard"], "在吗")
            self.assertEqual(log[0]["said"], "主人，我在呢喵～")

            # Second exchange the same day gets no extra bonus.
            second = say("主人，我一直都在喵", "陪我一下")
            self.assertAlmostEqual(second.bond_delta, 0.02, places=3)

            # Pretend the last exchange was yesterday: first line today earns the bonus.
            lines = (root / "turns.jsonl").read_text(encoding="utf-8").splitlines()
            shifted = []
            for raw in lines:
                rec = json.loads(raw)
                rec["ts"] -= 86400
                shifted.append(json.dumps(rec, ensure_ascii=False))
            (root / "turns.jsonl").write_text("\n".join(shifted) + "\n", encoding="utf-8")
            state = bridge.load_state()
            state["last_seen"] -= 86400
            bridge.save_state(state)

            third = say("主人早呀喵～", "早")
            self.assertAlmostEqual(third.bond_delta, 0.02 + bond.BONUS_NEW_DAY, places=3)

    def test_context_briefing(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            bridge = Bridge(root)
            bridge.save_state({"bond": 0.28, "turns": 14, "last_seen": time.time() - 3600})
            store = memory.MemoryStore(root)
            store.add("主人的名字叫 Kevin", kind="fact", pinned=True)
            store.add("主人今天加班到很晚，说好累", kind="event")
            turns.append(root, heard="在吗", said="主人，我在呢喵～", intent="meow",
                         bond_after=0.26, stage="curious", ts=time.time() - 7200)

            text = context.build(root, "今天好累")
            self.assertIn("好奇", text)
            self.assertIn("32 字", text)
            self.assertIn("【一直记得】", text)
            self.assertIn("Kevin", text)
            self.assertIn("【相关回忆】", text)
            self.assertIn("加班", text)
            self.assertIn("【最近聊过】", text)
            self.assertIn("在吗", text)
            self.assertIn("【主人刚说】今天好累", text)
            # A pinned memory must not be repeated in the recalled section.
            self.assertEqual(text.count("Kevin"), 1)

    def test_context_on_fresh_bridge(self):
        with tempfile.TemporaryDirectory() as d:
            text = context.build(Path(d), "你好")
            self.assertIn("初识", text)
            self.assertIn("24 字", text)
            self.assertIn("还没正式见过面", text)

    def test_intent_inference(self):
        self.assertEqual(infer_intent("主人晚安喵"), "sleepy")
        self.assertEqual(infer_intent("抱抱主人"), "cuddle")
        self.assertEqual(infer_intent("陪我去玩球"), "playful")
        self.assertEqual(infer_intent("主人，我在呢喵～"), "meow")
        self.assertEqual(infer_intent("主人在忙呀"), "curious")


class CareTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    @staticmethod
    def _ts(y, m, d, hh, mm=0):
        return datetime(y, m, d, hh, mm).timestamp()

    def _state(self, bond, last_seen, turns_count=5):
        return {"bond": bond, "turns": turns_count, "last_seen": last_seen}

    def test_quiet_hours_never_speak_first(self):
        now = self._ts(2027, 1, 5, 3, 0)
        state = self._state(0.28, now - 5 * 3600)
        self.assertIsNone(care.evaluate(state, self.root, now=now))

    def test_wary_cat_does_not_nag_at_night(self):
        now = self._ts(2027, 1, 5, 23, 30)
        state = self._state(0.05, now - 2 * 3600)
        self.assertIsNone(care.evaluate(state, self.root, now=now))

    def test_curious_cat_checks_in_late_at_night(self):
        now = self._ts(2027, 1, 5, 23, 30)
        state = self._state(0.28, now - 3600)
        cue = care.evaluate(state, self.root, now=now)
        self.assertIsNotNone(cue)
        self.assertEqual(cue["kind"], "late_night")
        self.assertEqual(cue["max_chars"], 32)

    def test_morning_greeting_when_no_turn_today(self):
        now = self._ts(2027, 1, 5, 8, 30)
        state = self._state(0.28, self._ts(2027, 1, 4, 22, 0))
        cue = care.evaluate(state, self.root, now=now)
        self.assertEqual(cue["kind"], "morning")

    def test_meal_reminder_only_for_familiar_cats(self):
        now = self._ts(2027, 1, 5, 12, 30)
        curious = self._state(0.28, now - 90 * 60)
        self.assertIsNone(care.evaluate(curious, self.root, now=now))
        familiar = self._state(0.8, now - 90 * 60)
        cue = care.evaluate(familiar, self.root, now=now)
        self.assertIsNotNone(cue)
        self.assertEqual(cue["kind"], "meal")

    def test_miss_threshold_scales_with_closeness(self):
        now = self._ts(2027, 1, 5, 15, 0)
        # 2.5 h away: a curious cat (threshold ~3.4 h) does not come over yet.
        curious = self._state(0.28, now - 150 * 60)
        self.assertIsNone(care.evaluate(curious, self.root, now=now))
        # The same absence is enough for a familiar cat (threshold ~2.5 h).
        familiar = self._state(0.8, now - 160 * 60)
        cue = care.evaluate(familiar, self.root, now=now)
        self.assertIsNotNone(cue)
        self.assertEqual(cue["kind"], "miss")

    def test_cooldown_blocks_repeat_then_expires(self):
        now = self._ts(2027, 1, 5, 15, 0)
        state = self._state(0.28, now - 6 * 3600)
        self.assertIsNotNone(care.evaluate(state, self.root, now=now))
        care.mark_sent(self.root, "miss", now=now)
        # 1 hour later: still in cooldown (~3.5 h for a curious cat).
        self.assertIsNone(care.evaluate(state, self.root, now=now + 3600))
        # After the cooldown it may come over again.
        self.assertIsNotNone(care.evaluate(state, self.root, now=now + 4 * 3600))

    def test_force_bypasses_quiet_hours(self):
        now = self._ts(2027, 1, 5, 4, 0)
        state = self._state(0.28, now - 5 * 3600)
        self.assertIsNone(care.evaluate(state, self.root, now=now))
        self.assertIsNotNone(care.evaluate(state, self.root, now=now, force=True))


if __name__ == "__main__":
    unittest.main()
