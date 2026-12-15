"""Coach tests. They do not execute grok."""

import json
import os
import subprocess
import tempfile
import unittest
from unittest import mock

from coach.analyze import analyze_player, build_command, clean_env


class CommandTests(unittest.TestCase):
    def test_build_command_flags(self):
        with tempfile.TemporaryDirectory() as tmp:
            prompt_path = os.path.join(tmp, "prompt.txt")
            schema_path = os.path.join(tmp, "schema.json")
            schema = '{"type":"object"}'
            with open(prompt_path, "w", encoding="utf-8") as handle:
                handle.write("look at this player\n")
            with open(schema_path, "w", encoding="utf-8") as handle:
                handle.write(schema)
            command = build_command(prompt_path, schema_path)
        self.assertEqual(command, [
            "grok",
            "--verbatim",
            "--no-memory",
            "--disable-web-search",
            "--max-turns",
            "1",
            "--output-format",
            "json",
            "--json-schema",
            schema,
            "--prompt-file",
            prompt_path,
        ])
        self.assertIn("--prompt-file", command)
        self.assertIn("--verbatim", command)
        self.assertNotIn("--single", command)
        self.assertNotIn("--oauth", command)
        blob = "\n".join(command)
        self.assertNotIn("XAI_API_KEY", blob)
        self.assertNotIn("api.x.ai", blob)
        self.assertNotIn("sk-", blob)

    def test_clean_env_strips_api_keys(self):
        base = {
            "XAI_API_KEY": "present",
            "OPENAI_API_KEY": "present",
            "ANTHROPIC_API_KEY": "present",
            "OTHER_API_KEY": "present",
            "PATH": "/usr/bin",
            "HOME": "/home/example",
        }
        cleaned = clean_env(base)
        self.assertNotIn("XAI_API_KEY", cleaned)
        self.assertNotIn("OPENAI_API_KEY", cleaned)
        self.assertNotIn("ANTHROPIC_API_KEY", cleaned)
        self.assertNotIn("OTHER_API_KEY", cleaned)
        self.assertEqual(cleaned["PATH"], "/usr/bin")
        self.assertEqual(cleaned["HOME"], "/home/example")
        self.assertEqual(base["XAI_API_KEY"], "present")


class AnalyzeTests(unittest.TestCase):
    def test_parses_wrapper_without_running_grok(self):
        player = {
            "name": "Pyra",
            "role": "damage",
            "class": "MAGE",
            "gear_score": 812,
            "gear_tier": "B",
            "dps": 200,
            "hps": 1,
            "dtps": 3,
            "deaths": 1,
            "tiers": {"damage": "A", "healing": "F", "tank": "D"},
            "invite": "backup",
            "reasons": ["one death"],
            "spells": [{"name": "Fireball", "amount": 10}] * 6,
        }
        seen = {}

        def fake_run(command, **kwargs):
            seen["command"] = command
            seen["env"] = kwargs.get("env")
            seen["cwd"] = kwargs.get("cwd")
            seen["timeout"] = kwargs.get("timeout")
            prompt_path = command[command.index("--prompt-file") + 1]
            with open(prompt_path, encoding="utf-8") as handle:
                seen["prompt"] = handle.read()
            stdout = json.dumps({
                "response": {
                    "invite": "yes",
                    "summary": "Solid mage.",
                    "better": ["Use more Fireball"],
                    "reasons": ["gear is fine"],
                }
            })
            return subprocess.CompletedProcess(command, 0, stdout=stdout, stderr="")

        with mock.patch("coach.analyze.subprocess.run", fake_run):
            result = analyze_player(player, "mc", timeout=180)

        self.assertEqual(result["status"], "ok")
        self.assertEqual(result["invite"], "yes")
        self.assertEqual(result["summary"], "Solid mage.")
        self.assertEqual(result["better"], ["Use more Fireball"])
        self.assertEqual(seen["timeout"], 180)
        self.assertTrue(os.path.isabs(seen["cwd"]))
        self.assertNotIn("XAI_API_KEY", seen["env"])
        self.assertNotIn("--oauth", seen["command"])
        prompt = seen["prompt"]
        self.assertIn("Pyra", prompt)
        self.assertIn("Molten Core", prompt)
        self.assertIn("Do not invent a fight.", prompt)
        self.assertEqual(prompt.count("Fireball"), 5)
        self.assertNotIn("XAI_API_KEY", prompt)
        self.assertNotIn("api.x.ai", prompt)
        self.assertNotIn("sk-", prompt)

    def test_failure_returns_pending(self):
        player = {"name": "Pyra", "invite": "no", "reasons": ["over the death cap"]}

        def fake_run(command, **kwargs):
            raise FileNotFoundError(command[0])

        with mock.patch("coach.analyze.subprocess.run", fake_run):
            result = analyze_player(player, "naxx")
        self.assertEqual(result["status"], "pending")
        self.assertEqual(result["invite"], "no")
        self.assertEqual(result["summary"], "")
        self.assertEqual(result["better"], [])
        self.assertEqual(result["reasons"], ["over the death cap"])
        self.assertTrue(result["error"])


if __name__ == "__main__":
    unittest.main()
