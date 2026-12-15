import os
import tempfile
import time
import unittest

from uploader.watch import already_sent, file_quiet, find_files, mark_sent, next_raid


class WatchTests(unittest.TestCase):
    def test_quiet_file_uploads_once(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "WoWCombatLog.txt")
            with open(path, "w", encoding="utf-8") as handle:
                handle.write("line\n")
            state = {}
            now = time.time()
            self.assertFalse(file_quiet(state, path, now, quiet_seconds=10))
            self.assertFalse(file_quiet(state, path, now + 9, quiet_seconds=10))
            self.assertTrue(file_quiet(state, path, now + 10, quiet_seconds=10))
            mark_sent(state, path, "abc")
            self.assertTrue(already_sent(state, path, "abc"))
            self.assertFalse(already_sent(state, path, "def"))

    def test_growth_resets_the_wait(self):
        with tempfile.TemporaryDirectory() as tmp:
            path = os.path.join(tmp, "log.txt")
            with open(path, "w", encoding="utf-8") as handle:
                handle.write("a")
            state = {}
            now = time.time()
            file_quiet(state, path, now, quiet_seconds=5)
            with open(path, "a", encoding="utf-8") as handle:
                handle.write("b")
            self.assertFalse(file_quiet(state, path, now + 9, quiet_seconds=5))
            self.assertTrue(file_quiet(state, path, now + 15, quiet_seconds=5))

    def test_finds_forever_files_and_raid(self):
        with tempfile.TemporaryDirectory() as tmp:
            os.makedirs(os.path.join(tmp, "Logs"))
            saved_dir = os.path.join(tmp, "WTF", "Account", "x", "SavedVariables")
            os.makedirs(saved_dir)
            with open(os.path.join(tmp, "Logs", "WoWCombatLog.txt"), "w", encoding="utf-8") as handle:
                handle.write("log")
            saved = os.path.join(saved_dir, "RaidGate.lua")
            with open(saved, "w", encoding="utf-8") as handle:
                handle.write('RAIDGATE_DB = { json = "{\\"nextRaid\\":\\"hyjal\\"}", }')
            log_path, saved_path = find_files(tmp)
            self.assertTrue(log_path.endswith("WoWCombatLog.txt"))
            dated = os.path.join(tmp, "Logs", "WoWCombatLog-121526_152038.txt")
            with open(dated, "w", encoding="utf-8") as handle:
                handle.write("newer")
            newer, _saved_again = find_files(tmp)
            self.assertEqual(newer, dated)
            self.assertEqual(saved_path, saved)
            self.assertEqual(next_raid(saved), "hyjal")
            self.assertEqual(next_raid(None), "deeps")


if __name__ == "__main__":
    unittest.main()
