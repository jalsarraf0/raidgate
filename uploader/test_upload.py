"""Uploader tests. They mock urlopen and do not touch the network."""

import io
import json
import os
import tempfile
import unittest
import urllib.error
from email.message import Message
from unittest import mock

from uploader.raidgate_upload import (
    build_report,
    extract_saved_json,
    has_gear_scores,
    main,
    merge_players,
)

HERE = os.path.dirname(os.path.abspath(__file__))
SAVED = os.path.join(HERE, "testdata", "saved.lua")


class Response:
    def __init__(self, code=200):
        self.status = code
        self._code = code

    def getcode(self):
        return self._code

    def read(self):
        return b"{}"

    def close(self):
        return None


def http_error(url, code):
    return urllib.error.HTTPError(url, code, "fail", Message(), io.BytesIO(b"no"))


class SavedTests(unittest.TestCase):
    def test_mage_gear_score_and_fight_damage(self):
        with open(SAVED, encoding="utf-8") as handle:
            data = extract_saved_json(handle.read())
        players = merge_players(data)
        self.assertEqual(len(players), 1)
        mage = players[0]
        self.assertEqual(mage["name"], "Pyra")
        self.assertEqual(mage["class"], "MAGE")
        self.assertEqual(mage["role"], "damage")
        self.assertEqual(mage["realm"], "Nightslayer")
        self.assertEqual(mage["gear_score"], 812)
        self.assertEqual(mage["damage"], 24000)
        self.assertEqual(mage["healing"], 150)
        self.assertEqual(mage["overheal"], 20)
        self.assertEqual(mage["damage_taken"], 350)
        self.assertEqual(mage["deaths"], 1)
        self.assertEqual(mage["spells"][0]["name"], "Fireball")
        self.assertNotIn("gearScore", mage)
        self.assertNotIn("damageTaken", mage)
        report = build_report(data, "mc", "addon")
        self.assertEqual(report["source"], "addon")
        self.assertEqual(report["zone"], "Molten Core")
        self.assertEqual(report["realm"], "Nightslayer")
        self.assertEqual(report["nextRaid"], "mc")
        self.assertEqual(report["fightSeconds"], 120)
        self.assertTrue(has_gear_scores(report["players"]))

    def test_backslash_unescape(self):
        text = (
            'RAIDGATE_DB = { json = "'
            '{\\"players\\":[{\\"name\\":\\"Ann\\",\\"class\\":\\"WARRIOR\\",'
            '\\"gearScore\\":10}],\\"fight\\":{\\"players\\":[{\\"name\\":\\"Ann\\",'
            '\\"damage\\":3,\\"damageTaken\\":1,\\"spells\\":[{\\"name\\":\\"a\\\\\\\\b\\"}]}]}}'
            '", }'
        )
        players = merge_players(extract_saved_json(text))
        self.assertEqual(players[0]["name"], "Ann")
        self.assertEqual(players[0]["gear_score"], 10)
        self.assertEqual(players[0]["damage"], 3)
        self.assertEqual(players[0]["damage_taken"], 1)
        self.assertEqual(players[0]["spells"][0]["name"], "a\\b")


class UploadTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.log_path = os.path.join(self.tmp.name, "WoWCombatLog.txt")
        with open(self.log_path, "w", encoding="utf-8") as handle:
            handle.write("1/1 12:00:00.000  SPELL_DAMAGE,Pyra\n")

    def tearDown(self):
        self.tmp.cleanup()

    def test_log_ok_posts_addon_gear(self):
        calls = []

        def urlopen(req, timeout=180):
            calls.append(req)
            return Response()

        with mock.patch("urllib.request.urlopen", urlopen):
            code = main([
                self.log_path,
                "--saved", SAVED,
                "--server", "https://example.test",
                "--token", "secret-token",
                "--next-raid", "bwl",
                "--note", "friday",
            ])
        self.assertEqual(code, 0)
        self.assertEqual(len(calls), 2)
        self.assertEqual(calls[0].full_url, "https://example.test/api/v1/logs")
        self.assertEqual(calls[0].get_method(), "POST")
        self.assertEqual(calls[0].get_header("Authorization"), "Bearer secret-token")
        self.assertEqual(calls[0].get_header("User-agent"), "RaidGate/1.0")
        body = calls[0].data
        self.assertIn(b'name="log"', body)
        self.assertIn(b'name="nextRaid"', body)
        self.assertIn(b'name="note"', body)
        self.assertIn(b"bwl", body)
        self.assertIn(b"friday", body)
        self.assertIn(b"SPELL_DAMAGE,Pyra", body)
        self.assertNotIn(b"secret-token", body)
        self.assertEqual(calls[1].full_url, "https://example.test/api/v1/reports")
        self.assertEqual(calls[1].get_header("Authorization"), "Bearer secret-token")
        payload = json.loads(calls[1].data.decode())
        self.assertEqual(payload["source"], "addon-gear")
        self.assertEqual(payload["nextRaid"], "bwl")
        self.assertEqual(payload["players"][0]["gear_score"], 812)
        self.assertEqual(payload["players"][0]["damage"], 24000)
        self.assertEqual(payload["players"][0]["damage_taken"], 350)
        self.assertNotIn("secret-token", calls[1].data.decode())

    def test_log_failure_posts_addon_report(self):
        calls = []

        def urlopen(req, timeout=180):
            calls.append(req)
            if req.full_url.endswith("/api/v1/logs"):
                raise http_error(req.full_url, 500)
            return Response()

        with mock.patch("urllib.request.urlopen", urlopen):
            code = main([
                self.log_path,
                "--saved", SAVED,
                "--server", "https://example.test",
                "--token", "secret-token",
            ])
        self.assertEqual(code, 0)
        self.assertEqual(len(calls), 2)
        payload = json.loads(calls[1].data.decode())
        self.assertEqual(payload["source"], "addon")
        self.assertEqual(payload["players"][0]["damage"], 24000)
        self.assertEqual(payload["players"][0]["gear_score"], 812)

    def test_saved_only_posts_addon(self):
        calls = []

        def urlopen(req, timeout=180):
            calls.append(req)
            return Response()

        with mock.patch("urllib.request.urlopen", urlopen):
            code = main([
                "--saved", SAVED,
                "--server", "https://example.test/",
                "--token", "secret-token",
            ])
        self.assertEqual(code, 0)
        self.assertEqual(len(calls), 1)
        self.assertEqual(calls[0].full_url, "https://example.test/api/v1/reports")
        payload = json.loads(calls[0].data.decode())
        self.assertEqual(payload["source"], "addon")
        self.assertEqual(payload["nextRaid"], "deeps")

    def test_log_ok_without_gear_skips_report(self):
        saved = os.path.join(self.tmp.name, "RaidGate.lua")
        with open(saved, "w", encoding="utf-8") as handle:
            handle.write(
                'RAIDGATE_DB = { json = "'
                '{\\"players\\":[{\\"name\\":\\"Pyra\\",\\"class\\":\\"MAGE\\"}],'
                '\\"fight\\":{\\"players\\":[{\\"name\\":\\"Pyra\\",\\"damage\\":5}]}}'
                '", }'
            )
        calls = []

        def urlopen(req, timeout=180):
            calls.append(req)
            return Response()

        with mock.patch("urllib.request.urlopen", urlopen):
            code = main([
                self.log_path,
                "--saved", saved,
                "--server", "https://example.test",
                "--token", "secret-token",
            ])
        self.assertEqual(code, 0)
        self.assertEqual(len(calls), 1)
        self.assertTrue(calls[0].full_url.endswith("/api/v1/logs"))

    def test_failure_does_not_print_token(self):
        def urlopen(req, timeout=180):
            raise http_error(req.full_url, 401)

        err = io.StringIO()
        with mock.patch("urllib.request.urlopen", urlopen):
            with mock.patch("sys.stderr", err):
                code = main([
                    self.log_path,
                    "--server", "https://example.test",
                    "--token", "secret-token",
                ])
        self.assertEqual(code, 1)
        text = err.getvalue()
        self.assertNotIn("secret-token", text)
        self.assertIn("401", text)

    def test_gear_report_failure_exits_1(self):
        def urlopen(req, timeout=180):
            if req.full_url.endswith("/api/v1/reports"):
                raise http_error(req.full_url, 503)
            return Response()

        err = io.StringIO()
        with mock.patch("urllib.request.urlopen", urlopen):
            with mock.patch("sys.stderr", err):
                code = main([
                    self.log_path,
                    "--saved", SAVED,
                    "--server", "https://example.test",
                    "--token", "secret-token",
                ])
        self.assertEqual(code, 1)
        self.assertIn("503", err.getvalue())
        self.assertNotIn("secret-token", err.getvalue())


if __name__ == "__main__":
    unittest.main()
