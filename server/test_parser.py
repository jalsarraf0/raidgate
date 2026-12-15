import os
import unittest
from pathlib import Path

from server.parser import parse_combat_log

_SAMPLE = Path(__file__).parent / "testdata" / "sample.txt"


def _line(stamp: str, csv: str) -> str:
    return f"11/15 {stamp}  {csv}"


def _spell(source_name: str, source_flags: str, dest_name: str, dest_flags: str, spell: str, amount: int, over: int = 0, event: str = "SPELL_DAMAGE", source_guid: str = "Player-1", dest_guid: str = "Creature-1") -> str:
    return (
        f"{event},{source_guid},{source_name},{source_flags},0x0,"
        f"{dest_guid},{dest_name},{dest_flags},0x0,1,{spell},4,{amount},{over},4,0,0,0,0,0,0,0"
    )


class ParserTests(unittest.TestCase):
    def test_sample_log(self):
        text = _SAMPLE.read_text(encoding="utf-8")
        result = parse_combat_log(text)
        self.assertEqual(len(result["fights"]), 1)
        fight = result["fights"][0]
        self.assertEqual(fight["zone"], "Magmadar")
        self.assertIsInstance(fight["seconds"], float)
        self.assertEqual(fight["seconds"], 60.0)
        by_name = {player["name"]: player for player in fight["players"]}
        self.assertEqual(set(by_name), {"Aludra", "Cyndus", "Tanky"})
        aludra = by_name["Aludra"]
        cyndus = by_name["Cyndus"]
        tanky = by_name["Tanky"]
        self.assertEqual(aludra["realm"], "Vashai")
        self.assertEqual(aludra["damage"], 500)
        self.assertEqual(aludra["healing"], 0)
        self.assertEqual(aludra["class"], "")
        self.assertEqual(aludra["role"], "")
        self.assertIsNone(aludra["gear_score"])
        self.assertEqual(aludra["spells"], [{"name": "Fireball", "amount": 500, "kind": "damage"}])
        self.assertEqual(cyndus["healing"], 800)
        self.assertEqual(cyndus["overheal"], 150)
        self.assertEqual(cyndus["spells"], [{"name": "Flash Heal", "amount": 800, "kind": "heal"}])
        self.assertEqual(tanky["damage_taken"], 1200)
        self.assertEqual(tanky["deaths"], 1)
        self.assertEqual(tanky["damage"], 0)
        self.assertEqual(tanky["spells"], [])
        self.assertNotIn("Magmadar", by_name)

    def test_pet_and_guardian_go_to_owner(self):
        text = "\n".join(
            [
                _line(
                    "21:00:00.000",
                    'SPELL_SUMMON,Player-1,"Aludra-Vashai",0x511,0x0,Pet-1,"Wolf",0x1114,0x0,123,"Call Pet",1',
                ),
                _line(
                    "21:00:01.000",
                    'SPELL_DAMAGE,Pet-1,"Wolf",0x1114,0x0,Creature-1,"Imp",0xa48,0x0,99,"Bite",1,250,0,1,0,0,0,0,0,0,0',
                ),
                _line(
                    "21:00:01.500",
                    'SPELL_SUMMON,Player-2,"Cyndus-Vashai",0x511,0x0,Guardian-1,"Totem",0x2114,0x0,77,"Totem",8',
                ),
                _line(
                    "21:00:02.000",
                    'SPELL_PERIODIC_HEAL,Guardian-1,"Totem",0x2114,0x0,Player-2,"Cyndus-Vashai",0x511,0x0,88,"Healing Stream",8,40,5,0,0',
                ),
                _line(
                    "21:00:03.000",
                    'SPELL_DAMAGE,Pet-9,"Stray",0x1114,0x0,Creature-1,"Imp",0xa48,0x0,1,"Claw",1,999,0,1,0,0,0,0,0,0,0',
                ),
            ]
        )
        fight = parse_combat_log(text)["fights"][0]
        self.assertEqual(fight["zone"], "")
        self.assertEqual(fight["seconds"], 3.0)
        by_name = {player["name"]: player for player in fight["players"]}
        self.assertEqual(set(by_name), {"Aludra", "Cyndus"})
        self.assertEqual(by_name["Aludra"]["damage"], 250)
        self.assertEqual(by_name["Aludra"]["spells"], [{"name": "Bite", "amount": 250, "kind": "damage"}])
        self.assertEqual(by_name["Cyndus"]["healing"], 40)
        self.assertEqual(by_name["Cyndus"]["overheal"], 5)

    def test_advanced_forever_line_uses_the_later_amount(self):
        fields = [""] * 36
        fields[0] = "SPELL_DAMAGE"
        fields[1] = "Player-1"
        fields[2] = "Aludra-Vashai-PvP-US"
        fields[3] = "0x511"
        fields[4] = "0x0"
        fields[5] = "Creature-1"
        fields[6] = "Ravasaur"
        fields[7] = "0xa48"
        fields[8] = "0x0"
        fields[9] = "11567"
        fields[10] = "Heroic Strike"
        fields[11] = "0x1"
        fields[31] = "371"
        fields[32] = "0"
        text = _line("15:30:32.901", ",".join(fields))
        player = parse_combat_log(text)["fights"][0]["players"][0]
        self.assertEqual(player["name"], "Aludra")
        self.assertEqual(player["realm"], "Vashai-PvP-US")
        self.assertEqual(player["damage"], 371)
        self.assertEqual(player["spells"][0]["name"], "Heroic Strike")

    def test_events_outside_encounter_are_ignored(self):
        text = "\n".join(
            [
                _line("21:00:00.000", _spell('"Aludra-Vashai"', "0x511", '"Imp"', "0xa48", '"Fireball"', 9999)),
                _line("21:00:01.000", 'ENCOUNTER_START,1,"Magmadar",1,40,409'),
                _line("21:00:02.000", _spell('"Aludra-Vashai"', "0x511", '"Magmadar"', "0xa48", '"Fireball"', 10)),
                _line("21:00:03.000", 'ENCOUNTER_END,1,"Magmadar",1,40,1'),
                _line("21:00:04.000", _spell('"Aludra-Vashai"', "0x511", '"Imp"', "0xa48", '"Fireball"', 8888)),
            ]
        )
        result = parse_combat_log(text)
        mag = next(fight for fight in result["fights"] if fight["zone"] == "Magmadar")
        self.assertEqual(mag["seconds"], 2.0)
        self.assertEqual(mag["players"][0]["damage"], 10)
        outside = [fight for fight in result["fights"] if fight["zone"] != "Magmadar"]
        self.assertEqual(sum(player["damage"] for fight in outside for player in fight["players"]), 9999 + 8888)

    def test_two_encounters_are_two_fights(self):
        text = "\n".join(
            [
                _line("21:00:00.000", 'ENCOUNTER_START,1,"Magmadar",1,40,409'),
                _line("21:00:10.000", _spell('"Aludra-Vashai"', "0x511", '"Magmadar"', "0xa48", '"Fireball"', 100)),
                _line("21:00:20.000", 'ENCOUNTER_END,1,"Magmadar",1,40,1'),
                _line("21:05:00.000", 'ENCOUNTER_START,2,"Gehennas",1,40,409'),
                _line("21:05:05.000", _spell('"Cyndus-Vashai"', "0x511", '"Gehennas"', "0xa48", '"Smite"', 50, event="SPELL_DAMAGE")),
                _line("21:05:15.000", 'ENCOUNTER_END,2,"Gehennas",1,40,1'),
            ]
        )
        fights = parse_combat_log(text)["fights"]
        self.assertEqual([fight["zone"] for fight in fights], ["Magmadar", "Gehennas"])
        self.assertEqual(fights[0]["players"][0]["name"], "Aludra")
        self.assertEqual(fights[0]["players"][0]["damage"], 100)
        self.assertEqual(fights[1]["players"][0]["name"], "Cyndus")
        self.assertEqual(fights[1]["players"][0]["damage"], 50)
        self.assertEqual(fights[0]["seconds"], 20.0)
        self.assertEqual(fights[1]["seconds"], 15.0)

    def test_nil_and_empty_names_are_ignored(self):
        text = "\n".join(
            [
                _line("21:00:00.000", _spell("nil", "0x511", '"Imp"', "0xa48", '"Fireball"', 999)),
                _line("21:00:01.000", _spell('""', "0x511", '"Imp"', "0xa48", '"Fireball"', 999)),
                _line("21:00:02.000", _spell('"Imp"', "0xa48", '""', "0x511", '"Smack"', 10, source_guid="Creature-1", dest_guid="Player-2")),
                _line("21:00:03.000", 'UNIT_DIED,0000000000000000,nil,0x80000000,0x0,Creature-1,"Imp",0xa48,0x0'),
            ]
        )
        fight = parse_combat_log(text)["fights"][0]
        self.assertEqual(fight["players"], [])

    def test_seconds_floor_and_midnight(self):
        one = parse_combat_log(
            _line("21:00:00.000", _spell('"Aludra-Vashai"', "0x511", '"Imp"', "0xa48", '"Fireball"', 1))
            + "\n"
            + _line("21:00:00.500", _spell('"Aludra-Vashai"', "0x511", '"Imp"', "0xa48", '"Fireball"', 1))
        )
        self.assertEqual(one["fights"][0]["seconds"], 1.0)
        held = parse_combat_log(
            _line("21:00:00.000", _spell('"Aludra-Vashai"', "0x511", '"Imp"', "0xa48", '"Fireball"', 1))
            + "\n"
            + _line("21:00:01.500", _spell('"Aludra-Vashai"', "0x511", '"Imp"', "0xa48", '"Fireball"', 1))
        )
        self.assertEqual(held["fights"][0]["seconds"], 1.5)
        wrapped = parse_combat_log(
            _line("23:59:59.000", _spell('"Aludra-Vashai"', "0x511", '"Imp"', "0xa48", '"Fireball"', 1))
            + "\n"
            + _line("00:00:01.000", _spell('"Aludra-Vashai"', "0x511", '"Imp"', "0xa48", '"Fireball"', 1))
        )
        self.assertEqual(wrapped["fights"][0]["seconds"], 2.0)

    def test_spell_totals_keep_top_eight(self):
        lines = [
            _line("21:00:00.000", _spell('"Aludra-Vashai"', "0x511", '"Imp"', "0xa48", '"Fireball"', 100)),
            _line("21:00:01.000", _spell('"Aludra-Vashai"', "0x511", '"Imp"', "0xa48", '"Fireball"', 50)),
            _line("21:00:02.000", _spell('"Aludra-Vashai"', "0x511", '"Imp"', "0xa48", '"Foo, Bar"', 7)),
        ]
        for index in range(1, 9):
            lines.append(
                _line(
                    f"21:00:{index + 2:02d}.000",
                    _spell('"Aludra-Vashai"', "0x511", '"Imp"', "0xa48", f'"Spell {index}"', index),
                )
            )
        player = parse_combat_log("\n".join(lines))["fights"][0]["players"][0]
        self.assertEqual(player["damage"], 100 + 50 + 7 + sum(range(1, 9)))
        names = [spell["name"] for spell in player["spells"]]
        self.assertEqual(len(player["spells"]), 8)
        self.assertEqual(names[0], "Fireball")
        self.assertEqual(player["spells"][0]["amount"], 150)
        self.assertEqual(player["spells"][0]["kind"], "damage")
        self.assertIn("Foo, Bar", names)
        self.assertNotIn("Spell 1", names)

    def test_player_source_is_not_damage_taken(self):
        text = "\n".join(
            [
                _line(
                    "21:00:00.000",
                    'SWING_DAMAGE,Player-1,"Aludra-Vashai",0x511,0x0,Player-2,"Tanky-Vashai",0x511,0x0,100,0,1,0,0,0,nil,nil,nil,nil',
                ),
                _line(
                    "21:00:01.000",
                    'RANGE_DAMAGE,Player-1,"Aludra-Vashai",0x511,0x0,Creature-1,"Imp",0xa48,0x0,1,"Shoot",1,25,0,1,0,0,0,0,0,0,0',
                ),
            ]
        )
        by_name = {player["name"]: player for player in parse_combat_log(text)["fights"][0]["players"]}
        self.assertEqual(set(by_name), {"Aludra"})
        self.assertEqual(by_name["Aludra"]["damage"], 125)
        self.assertEqual(by_name["Aludra"]["damage_taken"], 0)
        self.assertEqual(by_name["Aludra"]["spells"], [{"name": "Shoot", "amount": 25, "kind": "damage"}])

    def test_empty_text(self):
        self.assertEqual(parse_combat_log(""), {"fights": []})
        self.assertEqual(parse_combat_log("COMBAT_LOG_VERSION,9,ADVANCED_LOG_ENABLED,0\n"), {"fights": []})


class AppTests(unittest.TestCase):
    def setUp(self):
        self._database_url = os.environ.pop("DATABASE_URL", None)
        self._token = os.environ.get("RAIDGATE_TOKEN")
        os.environ["RAIDGATE_TOKEN"] = "test-token-value"

    def tearDown(self):
        if self._database_url is None:
            os.environ.pop("DATABASE_URL", None)
        else:
            os.environ["DATABASE_URL"] = self._database_url
        if self._token is None:
            os.environ.pop("RAIDGATE_TOKEN", None)
        else:
            os.environ["RAIDGATE_TOKEN"] = self._token

    def _client(self):
        try:
            from fastapi.testclient import TestClient
            from server.app import app
        except ImportError as exc:
            self.skipTest(f"app dependencies not importable: {exc}")
        return TestClient(app)

    def test_token_required(self):
        with self._client() as client:
            missing = client.post("/api/v1/reports", json={"players": []})
            wrong = client.post(
                "/api/v1/reports",
                json={"players": []},
                headers={"Authorization": "Bearer nope"},
            )
            latest = client.get("/api/v1/reports/latest")
            people = client.get("/api/v1/players")
            one = client.get("/api/v1/reports/1")
        for response in (missing, wrong):
            self.assertEqual(response.status_code, 401)
            self.assertNotIn("test-token-value", response.text)
        for response in (latest, people, one):
            self.assertNotEqual(response.status_code, 401)
            self.assertNotIn("test-token-value", response.text)

    def test_invalid_json_and_empty_log(self):
        with self._client() as client:
            bad = client.post(
                "/api/v1/reports",
                content=b"{",
                headers={
                    "Authorization": "Bearer test-token-value",
                    "Content-Type": "application/json",
                },
            )
            empty = client.post(
                "/api/v1/logs",
                files={"log": ("sample.txt", b"   \n", "text/plain")},
                data={"nextRaid": "mc", "note": "night"},
                headers={"Authorization": "Bearer test-token-value"},
            )
            down = client.post(
                "/api/v1/reports",
                json={"source": "manual", "zone": "Magmadar", "players": [], "fightSeconds": 30, "nextRaid": "mc"},
                headers={"Authorization": "Bearer test-token-value"},
            )
        self.assertEqual(bad.status_code, 400)
        self.assertEqual(empty.status_code, 400)
        self.assertEqual(down.status_code, 503)
        self.assertNotIn("test-token-value", bad.text + empty.text + down.text)

    def test_score_report_reasons_stay_pending(self):
        try:
            import rating.scores as scores
        except ImportError:
            self.skipTest("rating package not importable")
        try:
            from server.app import normalize_player, score_players
        except ImportError as exc:
            self.skipTest(f"app dependencies not importable: {exc}")
        original = scores.score_report

        def fake(players, fight_seconds, next_raid):
            self.assertEqual(fight_seconds, 60.0)
            self.assertEqual(next_raid, "mc")
            scored = []
            for player in reversed(players):
                scored.append(
                    {
                        "name": player["name"],
                        "dps": 8.5,
                        "reasons": ["kept the tank up"],
                        "coach": {"summary": "do not keep"},
                        "coach_status": "done",
                    }
                )
            return scored

        scores.score_report = fake
        try:
            merged = score_players(
                [
                    {
                        "name": "Aludra",
                        "realm": "Vashai",
                        "class": "",
                        "role": "",
                        "damage": 500,
                        "healing": 0,
                    }
                ],
                60.0,
                "mc",
            )
        finally:
            scores.score_report = original
        self.assertEqual(len(merged), 1)
        normal = normalize_player(merged[0])
        self.assertEqual(normal["name"], "Aludra")
        self.assertEqual(normal["damage"], 500)
        self.assertEqual(normal["dps"], 8.5)
        self.assertEqual(normal["reasons"], ["kept the tank up"])
        from server.app import row_for_insert

        stored = row_for_insert(merged[0])
        self.assertIsNone(stored["coach"])
        self.assertEqual(stored["coach_status"], "pending")
        self.assertEqual(stored["reasons"], ["kept the tank up"])

    def test_short_fights_are_at_least_one_second(self):
        try:
            from server.app import _fight_seconds
        except ImportError as exc:
            self.skipTest(f"app dependencies not importable: {exc}")
        self.assertEqual(_fight_seconds(None), 1.0)
        self.assertEqual(_fight_seconds(0), 1.0)
        self.assertEqual(_fight_seconds(1.5), 1.5)
        self.assertEqual(_fight_seconds(90), 90.0)

    def test_uploader_multipart_preserves_the_log(self):
        try:
            from server.app import _parse_multipart
            from uploader.raidgate_upload import _multipart
        except ImportError as exc:
            self.skipTest(f"app dependencies not importable: {exc}")
        raw = _SAMPLE.read_bytes()
        content_type, body = _multipart(
            [("nextRaid", "mc"), ("note", "night")],
            "WoWCombatLog.txt",
            raw,
        )
        parts = _parse_multipart(content_type, body)
        self.assertEqual(parts["log"]["data"], raw)
        self.assertEqual(parts["log"]["filename"], "WoWCombatLog.txt")
        self.assertEqual(parts["nextRaid"]["data"], b"mc")
        self.assertEqual(parts["note"]["data"], b"night")
        fight = parse_combat_log(raw.decode("utf-8"))["fights"][0]
        self.assertEqual(fight["zone"], "Magmadar")
        self.assertEqual(fight["players"][0]["damage"], 500)

    def test_sample_scores_through_rating(self):
        try:
            import rating.scores  # noqa: F401
            from server.app import row_for_insert, score_players
        except ImportError as exc:
            self.skipTest(f"rating or app dependencies not importable: {exc}")
        fight = parse_combat_log(_SAMPLE.read_text(encoding="utf-8"))["fights"][0]
        stored = [
            row_for_insert(row)
            for row in score_players(fight["players"], fight["seconds"], "mc")
        ]
        by_name = {row["name"]: row for row in stored}
        self.assertEqual(set(by_name), {"Aludra", "Cyndus", "Tanky"})
        aludra = by_name["Aludra"]
        self.assertEqual(aludra["realm"], "Vashai")
        self.assertEqual(aludra["damage"], 500)
        self.assertEqual(aludra["role"], "dps")
        self.assertTrue(aludra["reasons"])
        self.assertIsNone(aludra["coach"])
        self.assertEqual(aludra["coach_status"], "pending")
        self.assertEqual(by_name["Cyndus"]["healing"], 800)
        self.assertEqual(by_name["Cyndus"]["role"], "healer")
        self.assertEqual(by_name["Tanky"]["damage_taken"], 1200)
        self.assertEqual(by_name["Tanky"]["deaths"], 1)
        self.assertEqual(by_name["Tanky"]["role"], "tank")

    def test_insert_row_drops_client_coach(self):
        try:
            from server.app import row_for_insert
        except ImportError as exc:
            self.skipTest(f"app dependencies not importable: {exc}")
        stored = row_for_insert(
            {
                "name": "Aludra",
                "realm": "Vashai",
                "damage": 500,
                "reasons": ["kept the tank up"],
                "coach": {"summary": "do not keep"},
                "coach_status": "done",
            }
        )
        self.assertEqual(stored["damage"], 500)
        self.assertEqual(stored["reasons"], ["kept the tank up"])
        self.assertIsNone(stored["coach"])
        self.assertEqual(stored["coach_status"], "pending")


if __name__ == "__main__":
    unittest.main()
