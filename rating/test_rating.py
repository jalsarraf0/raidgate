"""Unit tests for vanilla GearScore and raid-log ratings."""

from __future__ import annotations

import copy
import unittest

from rating import character_gear_score, gear_tier, item_score, score_report

_MC_LAYOUT = [
    (1, "INVTYPE_HEAD"),
    (2, "INVTYPE_NECK"),
    (3, "INVTYPE_SHOULDER"),
    (5, "INVTYPE_CHEST"),
    (6, "INVTYPE_WAIST"),
    (7, "INVTYPE_LEGS"),
    (8, "INVTYPE_FEET"),
    (9, "INVTYPE_WRIST"),
    (10, "INVTYPE_HAND"),
    (11, "INVTYPE_FINGER"),
    (12, "INVTYPE_FINGER"),
    (13, "INVTYPE_TRINKET"),
    (14, "INVTYPE_TRINKET"),
    (15, "INVTYPE_CLOAK"),
    (16, "INVTYPE_WEAPONMAINHAND"),
    (17, "INVTYPE_WEAPONOFFHAND"),
    (18, "INVTYPE_RANGED"),
]

_REPORT_FIELDS = {
    "name",
    "class",
    "role",
    "gear_score",
    "gear_tier",
    "damage",
    "healing",
    "overheal",
    "damage_taken",
    "deaths",
    "dps",
    "hps",
    "dtps",
    "dps_score",
    "heal_score",
    "tank_score",
    "tank_score_letter",
    "dps_tier",
    "heal_tier",
    "tank_tier",
    "invite",
    "rubric_reasons",
    "spells",
}


def _player(name, role, gear, *, class_name="Warrior", damage=0, healing=0,
            overheal=0, damage_taken=0, deaths=0, spells=None):
    return {
        "name": name,
        "class": class_name,
        "role": role,
        "gear_score": gear,
        "damage": damage,
        "healing": healing,
        "overheal": overheal,
        "damage_taken": damage_taken,
        "deaths": deaths,
        "spells": [] if spells is None else spells,
    }


class GearScoreTests(unittest.TestCase):
    def test_item_score_vectors(self):
        self.assertEqual(item_score(66, 4, 1), 75)
        self.assertEqual(item_score(76, 4, 1), 86)
        self.assertEqual(item_score(60, 3, 1), 61)
        self.assertEqual(item_score(52, 2, 1), 40)
        self.assertEqual(item_score(66, 4, 0.3164), 23)
        self.assertEqual(item_score(76, 4, 2), 173)
        self.assertIsInstance(item_score(66, 4, 1), int)

    def test_item_score_quality_and_bands(self):
        self.assertEqual(item_score(66, 5, 1), 97)
        self.assertEqual(item_score(60, 7, 1), 242)
        self.assertEqual(item_score(300, 7, 1), 242)
        self.assertEqual(item_score(66, 0, 1), 0)
        self.assertEqual(item_score(1, 2, 1), 0)
        self.assertEqual(item_score(66, 4, 0), 0)
        self.assertEqual(item_score(100, 4, 1), 114)
        self.assertEqual(item_score(120, 4, 1), 145)
        self.assertEqual(item_score(121, 4, 1), 84)

    def test_full_epic_set_is_916(self):
        items = [
            {"slot": slot, "equip_loc": loc, "ilvl": 66, "quality": 4}
            for slot, loc in _MC_LAYOUT
        ]
        items.append({"slot": 4, "equip_loc": "INVTYPE_BODY", "ilvl": 1, "quality": 1})
        items.append({"slot": 19, "equip_loc": "INVTYPE_TABARD", "ilvl": 60, "quality": 4})
        self.assertEqual(character_gear_score(items), (916, 66))
        self.assertEqual(character_gear_score(items, "Mage"), (916, 66))

    def test_gear_tiers(self):
        self.assertEqual(gear_tier(None), "")
        self.assertEqual(gear_tier(499), "F")
        self.assertEqual(gear_tier(500), "D")
        self.assertEqual(gear_tier(741), "D")
        self.assertEqual(gear_tier(742), "C")
        self.assertEqual(gear_tier(783), "C")
        self.assertEqual(gear_tier(784), "B")
        self.assertEqual(gear_tier(915), "B")
        self.assertEqual(gear_tier(916), "A")
        self.assertEqual(gear_tier(1048), "A")
        self.assertEqual(gear_tier(1049), "S")
        self.assertEqual(gear_tier(1121), "S")
        self.assertEqual(gear_tier(1122), "S+")

    def test_weapons_hunter_and_average(self):
        two_hand = {"ilvl": 76, "quality": 4, "equip_loc": "INVTYPE_2HWEAPON", "slot": 16}
        offhand = {"ilvl": 66, "quality": 4, "equip_loc": "INVTYPE_WEAPONOFFHAND", "slot": 17}
        self.assertEqual(character_gear_score([two_hand]), (173, 76))
        self.assertEqual(character_gear_score([two_hand, offhand]), (124, 71))
        self.assertEqual(character_gear_score([two_hand, offhand], "hunter"), (39, 71))

        main = {"ilvl": 66, "quality": 4, "equip_loc": "INVTYPE_WEAPONMAINHAND", "slot": 16}
        shield = {"ilvl": 66, "quality": 4, "equip_loc": "INVTYPE_SHIELD", "slot": 17}
        ranged = {"ilvl": 66, "quality": 4, "equip_loc": "INVTYPE_RANGED", "slot": 18}
        self.assertEqual(character_gear_score([main, shield]), (150, 66))
        self.assertEqual(character_gear_score([shield], "Hunter"), (23, 66))
        self.assertEqual(character_gear_score([main, ranged], "HUNTER"), (146, 66))

        self.assertEqual(
            character_gear_score([{"ilvl": 66, "quality": 4, "equip_loc": "NOT_A_SLOT"}]),
            (0, 66),
        )
        self.assertEqual(character_gear_score([]), (0, 0))
        mixed = [
            {"ilvl": 66, "quality": 4, "equip_loc": "INVTYPE_HEAD"},
            {"ilvl": 67, "quality": 4, "equip_loc": "INVTYPE_NECK"},
        ]
        self.assertEqual(character_gear_score(mixed)[1], 67)


class ScoreReportTests(unittest.TestCase):
    def test_three_player_roles_and_invites(self):
        spells = [
            {"name": "Frostbolt", "amount": 100, "kind": "damage"},
            {"name": "Fireball", "amount": 900, "kind": "damage"},
            {"name": "Scorch", "amount": 400, "kind": "damage"},
            {"name": "Pyroblast", "amount": 800, "kind": "damage"},
            {"name": "Fire Blast", "amount": 300, "kind": "damage"},
            {"name": "Arcane Explosion", "amount": 200, "kind": "damage"},
            {"name": "Wand", "amount": 50, "kind": "damage"},
        ]
        players = [
            _player("Mage", "", 916, class_name="Mage", damage=5000, spells=spells),
            _player(
                "Priest", "", 600, class_name="Priest",
                damage=200, healing=7000, overheal=3000,
            ),
            _player("Warrior", "", 400, class_name="Warrior", damage=800, damage_taken=9000, deaths=4),
        ]
        before = copy.deepcopy(players)
        report = score_report(players, 100, "mc")
        self.assertEqual(players, before)
        self.assertEqual([row["role"] for row in report], ["dps", "healer", "tank"])

        mage, priest, warrior = report
        self.assertEqual(set(mage), _REPORT_FIELDS)
        self.assertEqual(mage["gear_tier"], "A")
        self.assertEqual(mage["dps"], 50)
        self.assertEqual(mage["hps"], 0)
        self.assertEqual(mage["dtps"], 0)
        self.assertEqual(mage["dps_score"], 100)
        self.assertEqual(mage["heal_score"], 0)
        self.assertEqual(mage["tank_score"], 65)
        self.assertEqual(mage["tank_score_letter"], "B")
        self.assertEqual((mage["dps_tier"], mage["heal_tier"], mage["tank_tier"]), ("A", "F", "F"))
        self.assertEqual(mage["invite"], "yes")
        self.assertEqual(mage["rubric_reasons"], [
            "Gear is A and Molten Core wants C.",
            "Damage rank is A and Molten Core wants C.",
            "Died 0 times; the dps cap is 8.",
        ])
        self.assertEqual(
            [spell["name"] for spell in mage["spells"]],
            ["Fireball", "Pyroblast", "Scorch", "Fire Blast", "Arcane Explosion"],
        )
        self.assertEqual(mage["spells"][0]["kind"], "damage")

        self.assertEqual(priest["gear_tier"], "D")
        self.assertEqual(priest["dps"], 2)
        self.assertEqual(priest["hps"], 70)
        self.assertEqual(priest["dps_score"], 100)
        self.assertEqual(priest["heal_score"], 91)
        self.assertEqual(priest["tank_score"], 65)
        self.assertEqual((priest["dps_tier"], priest["heal_tier"], priest["tank_tier"]), ("A", "A", "F"))
        self.assertEqual(priest["invite"], "backup")
        self.assertEqual(priest["rubric_reasons"], [
            "Gear is D and Molten Core wants C.",
            "Healing rank is A and Molten Core wants C.",
            "Died 0 times; the healer cap is 6.",
        ])
        self.assertEqual(priest["spells"], [])

        self.assertEqual(warrior["gear_tier"], "F")
        self.assertEqual(warrior["dps"], 8)
        self.assertEqual(warrior["dtps"], 90)
        self.assertEqual(warrior["dps_score"], 100)
        self.assertEqual(warrior["heal_score"], 0)
        self.assertEqual(warrior["tank_score"], 73)
        self.assertEqual(warrior["tank_score_letter"], "B")
        self.assertEqual((warrior["dps_tier"], warrior["heal_tier"], warrior["tank_tier"]), ("C", "F", "C"))
        self.assertEqual(warrior["invite"], "no")
        self.assertEqual(warrior["rubric_reasons"], [
            "Gear is F and Molten Core wants C.",
            "Tank rank is C and Molten Core wants B.",
            "Died 4 times; the tank cap is 3.",
        ])

    def test_missing_gear_score(self):
        row = score_report(
            [_player("Rogue", "dps", None, class_name="Rogue", damage=1000, deaths=2)],
            50,
            "onyxia",
        )[0]
        self.assertIsNone(row["gear_score"])
        self.assertEqual(row["gear_tier"], "")
        self.assertEqual(row["dps_tier"], "A")
        self.assertEqual(row["invite"], "backup")
        self.assertEqual(row["rubric_reasons"], [
            "Gear was not inspected.",
            "Damage rank is A and Onyxia's Lair wants B.",
            "Died 2 times; the dps cap is 4.",
        ])

        quiet = score_report([_player("Rogue", "dps", None, damage=0)], 50, "mc")[0]
        self.assertEqual(quiet["dps_tier"], "F")
        self.assertEqual(quiet["invite"], "no")

        over = score_report([_player("Rogue", "dps", None, damage=1000, deaths=9)], 50, "mc")[0]
        self.assertEqual(over["invite"], "no")

        ranked = [
            _player(f"P{index}", "dps", None, damage=damage)
            for index, damage in enumerate([80, 70, 60, 50, 40, 30, 20, 10])
        ]
        report = score_report(ranked, 10, "naxx")
        self.assertEqual(report[0]["dps_tier"], "S+")
        self.assertEqual(report[0]["invite"], "backup")
        self.assertEqual(report[-1]["dps_tier"], "D")
        self.assertEqual(report[-1]["invite"], "no")

        ranked[0]["deaths"] = 4
        capped = score_report(ranked, 10, "naxx")[0]
        self.assertEqual(capped["dps_tier"], "S")
        self.assertEqual(capped["invite"], "backup")
        ranked[0]["deaths"] = 5
        self.assertEqual(score_report(ranked, 10, "naxx")[0]["invite"], "no")

    def test_large_group_percentiles(self):
        damages = [80, 70, 60, 50, 40, 30, 20, 10]
        players = [
            _player(f"P{index}", "dps", 1049, class_name="Mage", damage=damage)
            for index, damage in enumerate(damages)
        ]
        report = score_report(players, 100, "naxx")
        self.assertEqual(
            [row["dps_tier"] for row in report],
            ["S+", "S", "S", "A", "B", "C", "C", "D"],
        )
        self.assertEqual(
            [row["dps_score"] for row in report],
            [100, 87.5, 75, 62.5, 50, 37.5, 25, 12.5],
        )
        self.assertEqual(
            [row["invite"] for row in report],
            ["yes", "yes", "yes", "yes", "backup", "no", "no", "no"],
        )
        self.assertEqual(report[4]["rubric_reasons"], [
            "Gear is S and Naxxramas wants S.",
            "Damage rank is B and Naxxramas wants A.",
            "Died 0 times; the dps cap is 4.",
        ])

        players[0]["deaths"] = 1
        top = score_report(players, 100, "naxx")[0]
        self.assertEqual(top["dps_tier"], "S")
        self.assertEqual(top["invite"], "yes")
        self.assertIn("Died 1 time; the dps cap is 4.", top["rubric_reasons"])

        tied = [_player(f"P{index}", "dps", 1049, damage=100) for index in range(8)]
        tied_report = score_report(tied, 10, "naxx")
        self.assertTrue(all(row["dps_tier"] == "S+" and row["dps_score"] == 100 for row in tied_report))

        zeros = [_player(f"P{index}", "dps", 1049, damage=0) for index in range(8)]
        zero_report = score_report(zeros, 10, "naxx")
        self.assertTrue(all(row["dps_tier"] == "F" and row["dps_score"] == 0 for row in zero_report))
        self.assertTrue(all(row["invite"] == "no" for row in zero_report))

    def test_percentile_edges_and_small_groups(self):
        band = [
            _player(str(index), "dps", 916, damage=damage, deaths=5 if index == 0 else 0)
            for index, damage in enumerate([50, 40, 30, 20, 10])
        ]
        report = score_report(band, 10, "mc")
        self.assertEqual([row["dps_score"] for row in report], [100, 80, 60, 40, 20])
        self.assertEqual([row["dps_tier"] for row in report], ["A", "A", "A", "B", "C"])
        self.assertEqual(report[0]["invite"], "yes")

        wide = [_player(str(index), "dps", 1049, damage=damage) for index, damage in enumerate(range(20, 0, -1))]
        wide_report = score_report(wide, 10, "naxx")
        self.assertEqual(wide_report[0]["dps_tier"], "S+")
        self.assertEqual(wide_report[-1]["dps_score"], 5)
        self.assertEqual(wide_report[-1]["dps_tier"], "F")
        self.assertEqual(wide_report[-2]["dps_score"], 10)
        self.assertEqual(wide_report[-2]["dps_tier"], "D")

        small = [
            _player("A", "dps", 916, damage=300, deaths=3),
            _player("B", "dps", 916, damage=200, deaths=0),
            _player("C", "dps", 916, damage=40, deaths=3),
        ]
        letters = [row["dps_tier"] for row in score_report(small, 10, "mc")]
        self.assertEqual(letters, ["C", "B", "F"])

        tied = [
            _player("A", "dps", 916, damage=100, deaths=3),
            _player("B", "dps", 916, damage=100, deaths=0),
            _player("C", "dps", 916, damage=50, deaths=0),
        ]
        tied_report = score_report(tied, 10, "mc")
        self.assertEqual([row["dps_tier"] for row in tied_report], ["C", "A", "B"])
        self.assertEqual(tied_report[0]["dps_score"], 100)
        self.assertEqual(tied_report[1]["dps_score"], 100)
        self.assertAlmostEqual(tied_report[2]["dps_score"], 100 / 3)

    def test_role_detection(self):
        explicit = [
            _player("Healer", "dps", 916, damage=100, healing=50000),
            _player("Auto", "", 916, damage=100, healing=5000),
            _player("Boss", "Tank", 916, damage_taken=0),
        ]
        self.assertEqual(
            [row["role"] for row in score_report(explicit, 10, "mc")],
            ["dps", "healer", "tank"],
        )

        pair = [
            _player("MT", "", 916, damage=100, damage_taken=5000),
            _player("OT", "", 916, damage=100, damage_taken=4000),
            _player("Mage", "", 916, class_name="Mage", damage=8000, damage_taken=100),
        ]
        self.assertEqual(
            [row["role"] for row in score_report(pair, 10, "mc")],
            ["tank", "tank", "dps"],
        )

        fallback = [
            _player("Bear", "", 916, damage=5000, damage_taken=3000),
            _player("Cat", "", 916, damage=4000, damage_taken=500),
        ]
        self.assertEqual(
            [row["role"] for row in score_report(fallback, 10, "mc")],
            ["tank", "dps"],
        )
        close = [
            _player("Bear", "", 916, damage=5000, damage_taken=3000),
            _player("Cat", "", 916, damage=4000, damage_taken=2000),
        ]
        self.assertEqual(
            [row["role"] for row in score_report(close, 10, "mc")],
            ["dps", "dps"],
        )

    def test_off_role_letters_and_overheal(self):
        row = score_report(
            [_player("Mage", "dps", 916, class_name="Mage", damage=100, healing=40, damage_taken=25)],
            10,
            "mc",
        )[0]
        self.assertEqual((row["dps_tier"], row["heal_tier"], row["tank_tier"]), ("A", "A", "A"))
        self.assertEqual(row["heal_score"], 100)

        punished = score_report(
            [_player("Mage", "dps", 916, damage=10, healing=50, overheal=50)],
            10,
            "mc",
        )[0]
        self.assertEqual(punished["heal_score"], 85)
        self.assertEqual(punished["heal_tier"], "A")

        dead = score_report(
            [_player("Mage", "dps", 916, damage=100, healing=40, damage_taken=25, deaths=3)],
            10,
            "mc",
        )[0]
        self.assertEqual((dead["dps_tier"], dead["heal_tier"], dead["tank_tier"]), ("C", "C", "C"))

    def test_raid_floors_and_one_miss_backup(self):
        def invite(gear, deaths, raid, role="dps", **stats):
            player = _player("Mage", role, gear, class_name="Mage", deaths=deaths, **stats)
            if role == "dps" and "damage" not in stats:
                player["damage"] = 100
            if role == "healer" and "healing" not in stats:
                player["healing"] = 1000
            if role == "tank" and "damage_taken" not in stats:
                player["damage_taken"] = 1000
            return score_report([player], 10, raid)[0]["invite"]

        def top_invite(role, gear, deaths, raid):
            stat = {"dps": "damage", "healer": "healing", "tank": "damage_taken"}[role]
            players = []
            for index, amount in enumerate([80, 70, 60, 50, 40, 30, 20, 10]):
                players.append(_player(
                    f"P{index}",
                    role,
                    gear,
                    deaths=deaths if index == 0 else 0,
                    **{stat: amount},
                ))
            return score_report(players, 10, raid)[0]

        self.assertEqual(invite(742, 0, "deeps"), "yes")
        self.assertEqual(invite(741, 0, "deeps"), "backup")
        self.assertEqual(invite(784, 0, "hyjal"), "yes")
        self.assertEqual(invite(742, 0, "onyxia"), "backup")
        self.assertEqual(invite(916, 0, "mc"), "yes")
        self.assertEqual(invite(916, 0, "BWL"), "yes")
        self.assertEqual(invite(784, 0, "bwl"), "backup")
        self.assertEqual(invite(916, 0, "aq"), "backup")
        self.assertEqual(invite(1049, 0, "aq"), "yes")
        self.assertEqual(invite(1049, 0, "naxx"), "yes")
        self.assertEqual(invite(916, 0, "naxx"), "backup")
        # Eight people so three deaths do not drop the letter. Naxx dps cap is 4.
        self.assertEqual(top_invite("dps", 1049, 6, "naxx")["dps_tier"], "S")
        self.assertEqual(top_invite("dps", 1049, 6, "naxx")["invite"], "backup")
        self.assertEqual(top_invite("dps", 1049, 7, "naxx")["invite"], "no")
        self.assertEqual(top_invite("healer", 916, 4, "bwl")["invite"], "yes")
        self.assertEqual(top_invite("healer", 916, 6, "bwl")["invite"], "backup")
        self.assertEqual(top_invite("healer", 916, 7, "bwl")["invite"], "no")
        self.assertEqual(invite(1122, 0, "naxx", role="tank"), "backup")
        self.assertEqual(invite(1122, 0, "mc", role="tank"), "yes")
        self.assertEqual(invite(1122, 2, "naxx", role="tank"), "no")

        self.assertEqual(invite(600, 0, "mc"), "backup")
        self.assertEqual(invite(916, 10, "mc"), "backup")
        self.assertEqual(invite(916, 11, "mc"), "no")
        self.assertEqual(invite(600, 10, "mc"), "no")
        self.assertEqual(invite(499, 0, "mc"), "no")

        row = score_report([_player("Mage", "dps", 784, damage=100)], 10, "BWL")[0]
        self.assertIn("Blackwing Lair", row["rubric_reasons"][0])

    def test_report_does_not_mutate_input(self):
        spells = [{"name": "Fireball", "amount": 5, "kind": "damage"}]
        player = _player("Mage", "dps", 916, class_name="Mage", damage=10, spells=spells)
        player["note"] = "keep"
        before = copy.deepcopy(player)
        report = score_report([player], 0.2, "karazhan")
        self.assertEqual(player, before)
        self.assertEqual(report[0]["dps"], 10)
        self.assertEqual(report[0]["invite"], "yes")
        report[0]["name"] = "Changed"
        report[0]["spells"][0]["amount"] = 999
        self.assertEqual(player, before)
        self.assertEqual(spells[0]["amount"], 5)


if __name__ == "__main__":
    unittest.main()
