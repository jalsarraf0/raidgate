"""Raid-log performance scores and the next-raid invite rubric."""

from __future__ import annotations

from .gearscore import gear_tier

_LETTERS = ("F", "D", "C", "B", "A", "S", "S+")

# Top X% means a weak percentile of at least 100-X (higher is better).
_PERCENT_BANDS = (
    (60, "A"),
    (40, "B"),
    (20, "C"),
    (10, "D"),
)

_RAIDS = {
    "deeps": {
        "name": "Barrow Deeps",
        "gear": "C",
        "dps": "C",
        "healer": "C",
        "tank": "B",
        "deaths": {"dps": 6, "healer": 4, "tank": 2},
    },
    "hyjal": {
        "name": "Hyjal Summit",
        "gear": "B",
        "dps": "B",
        "healer": "B",
        "tank": "A",
        "deaths": {"dps": 8, "healer": 6, "tank": 3},
    },
    "onyxia": {
        "name": "Onyxia's Lair",
        "gear": "B",
        "dps": "B",
        "healer": "B",
        "tank": "A",
        "deaths": {"dps": 4, "healer": 3, "tank": 2},
    },
    "mc": {
        "name": "Molten Core",
        "gear": "C",
        "dps": "C",
        "healer": "C",
        "tank": "B",
        "deaths": {"dps": 8, "healer": 6, "tank": 3},
    },
    "bwl": {
        "name": "Blackwing Lair",
        "gear": "A",
        "dps": "B",
        "healer": "B",
        "tank": "A",
        "deaths": {"dps": 6, "healer": 4, "tank": 2},
    },
    "aq": {
        "name": "Ahn'Qiraj",
        "gear": "S",
        "dps": "B",
        "healer": "B",
        "tank": "A",
        "deaths": {"dps": 6, "healer": 4, "tank": 2},
    },
    "naxx": {
        "name": "Naxxramas",
        "gear": "S",
        "dps": "A",
        "healer": "A",
        "tank": "S",
        "deaths": {"dps": 4, "healer": 3, "tank": 1},
    },
}

_METRIC = {"dps": "Damage", "healer": "Healing", "tank": "Tank"}


def _drop_letter(letter: str, steps: int) -> str:
    return _LETTERS[max(0, _LETTERS.index(letter) - steps)]


def _shortfall(have: str, need: str) -> int:
    return max(0, _LETTERS.index(need) - _LETTERS.index(have))


def _percentile(value: float, population: list[float]) -> float:
    """Weak percentile in 0-100. Zero output is 0. One person with output is 100."""
    if value <= 0 or not population:
        return 0.0
    at_or_below = sum(1 for sample in population if sample <= value)
    return 100.0 * at_or_below / len(population)


def _performance_letter(value: float, population: list[float], deaths: float) -> str:
    """Letter for one output stat inside a role group.

    Fewer than 4 people: best is A, next B, then C, and zero is F. Three or
    more deaths drop that letter two steps. S and S+ exist only at 8 or more,
    and S+ also requires zero deaths.
    """
    if value <= 0:
        return "F"
    size = len(population)
    if size < 4:
        higher = len({sample for sample in population if sample > value})
        letter = ("A", "B", "C")[higher] if higher < 3 else "F"
        if deaths >= 3:
            letter = _drop_letter(letter, 2)
        return letter
    percentile = _percentile(value, population)
    if size >= 8 and percentile >= 90 and deaths == 0:
        return "S+"
    if size >= 8 and percentile >= 75:
        return "S"
    for floor, letter in _PERCENT_BANDS:
        if percentile >= floor:
            return letter
    return "F"


def _overheal_penalty(healing: float, overheal: float) -> float:
    healing = max(healing, 0)
    overheal = max(overheal, 0)
    return min(30.0, overheal / max(healing + overheal, 1) * 30.0)


def _tank_points(damage: float, healing: float, taken: float, deaths: float, top_taken: float) -> float:
    survival = max(0.0, 100.0 - 15.0 * deaths)
    soak = 100.0 * taken / max(top_taken, 1)
    uptime = 100.0 if (taken > 0 or damage > 0 or healing > 0) else 0.0
    score = 0.45 * survival + 0.35 * soak + 0.20 * uptime
    return min(100.0, max(0.0, score))


def _tank_score_letter(score: float) -> str:
    if score >= 92:
        return "S+"
    if score >= 84:
        return "S"
    if score >= 74:
        return "A"
    if score >= 64:
        return "B"
    if score >= 52:
        return "C"
    if score >= 40:
        return "D"
    return "F"


def _number(player: dict, key: str) -> float:
    value = player.get(key, 0)
    if value is None:
        return 0
    return value


def _snapshot(player: dict) -> dict:
    spells = []
    for spell in player.get("spells") or []:
        amount = spell.get("amount", 0)
        if amount is None:
            amount = 0
        spells.append({
            "name": spell.get("name"),
            "amount": amount,
            "kind": spell.get("kind"),
        })
    return {
        "name": player.get("name", ""),
        "class": player.get("class", ""),
        "role_hint": player.get("role") or "",
        "gear_score": player.get("gear_score"),
        "damage": _number(player, "damage"),
        "healing": _number(player, "healing"),
        "overheal": _number(player, "overheal"),
        "damage_taken": _number(player, "damage_taken"),
        "deaths": _number(player, "deaths"),
        "spells": spells,
    }


def _assign_roles(players: list[dict]) -> list[str]:
    """Keep an explicit role. Otherwise healer, then a standout tank, else dps."""
    roles: list[str | None] = []
    for player in players:
        hinted = str(player["role_hint"]).strip().lower()
        roles.append(hinted if hinted in {"dps", "healer", "tank"} else None)

    for index, player in enumerate(players):
        if roles[index] is not None:
            continue
        if player["healing"] > player["damage"] * 2 and player["healing"] > 0:
            roles[index] = "healer"

    total_taken = sum(player["damage_taken"] for player in players)
    open_indexes = [index for index, role in enumerate(roles) if role is None]
    # A qualifier soaked at least a quarter of the raid and more than they dealt.
    qualifiers = [
        index
        for index in open_indexes
        if players[index]["damage_taken"] >= 0.25 * total_taken
        and players[index]["damage_taken"] > players[index]["damage"]
    ]
    if qualifiers:
        for index in qualifiers:
            roles[index] = "tank"
    elif open_indexes:
        ranked = sorted(open_indexes, key=lambda index: players[index]["damage_taken"], reverse=True)
        top = ranked[0]
        top_taken = players[top]["damage_taken"]
        next_taken = players[ranked[1]]["damage_taken"] if len(ranked) > 1 else 0
        if top_taken > 0 and top_taken >= 2 * next_taken:
            roles[top] = "tank"

    return ["dps" if role is None else role for role in roles]


def _raid_table(next_raid: str) -> dict:
    key = (next_raid or "").strip().lower()
    return _RAIDS.get(key, _RAIDS["deeps"])


def _invite(gear_score, gear_letter: str, role: str, role_letter: str, deaths: float, raid: dict):
    """Yes only when gear, the role letter, and deaths all clear.

    Backup is exactly one miss: one letter in total, or deaths at most two
    over the cap. Missing gear is a backup when the role letter is at least
    C and deaths are still inside the cap.
    """
    cap = raid["deaths"][role]
    role_floor = raid[role]
    gear_floor = raid["gear"]
    if gear_score is None:
        gear_line = "Gear was not inspected."
    else:
        gear_line = f"Gear is {gear_letter} and {raid['name']} wants {gear_floor}."
    unit = "time" if deaths == 1 else "times"
    reasons = [
        gear_line,
        f"{_METRIC[role]} rank is {role_letter} and {raid['name']} wants {role_floor}.",
        f"Died {deaths} {unit}; the {role} cap is {cap}.",
    ]

    if gear_score is None:
        if _LETTERS.index(role_letter) >= _LETTERS.index("C") and deaths <= cap:
            return "backup", reasons
        return "no", reasons

    gear_short = _shortfall(gear_letter, gear_floor)
    role_short = _shortfall(role_letter, role_floor)
    over = deaths - cap
    if gear_short == 0 and role_short == 0 and over <= 0:
        return "yes", reasons
    if gear_short + role_short == 1 and over <= 0:
        return "backup", reasons
    if gear_short == 0 and role_short == 0 and over <= 2:
        return "backup", reasons
    return "no", reasons


def _top_spells(spells: list[dict]) -> list[dict]:
    ranked = sorted(spells, key=lambda spell: (-(spell["amount"] or 0), spell["name"] or ""))
    return [dict(spell) for spell in ranked[:5]]


def _stat_columns(value: float, population: list[float], deaths: float, in_group: bool):
    group = population if in_group else [value]
    return _percentile(value, group), _performance_letter(value, group, deaths)


def score_report(players: list[dict], fight_seconds: float, next_raid: str) -> list[dict]:
    """Score one fight. Input dicts are not modified.

    ``next_raid`` is deeps, hyjal, or onyxia. Anything else is treated as Barrow Deeps.
    ``fight_seconds`` is treated as at least 1.
    """
    snapshots = [_snapshot(player) for player in players]
    roles = _assign_roles(snapshots)
    seconds = float(fight_seconds)
    if seconds < 1:
        seconds = 1.0
    raid = _raid_table(next_raid)

    dps_values = [player["damage"] for player, role in zip(snapshots, roles) if role == "dps"]
    heal_values = [player["healing"] for player, role in zip(snapshots, roles) if role == "healer"]
    tank_values = [player["damage_taken"] for player, role in zip(snapshots, roles) if role == "tank"]
    top_taken = max((player["damage_taken"] for player in snapshots), default=0)

    report = []
    for player, role in zip(snapshots, roles):
        damage = player["damage"]
        healing = player["healing"]
        taken = player["damage_taken"]
        deaths = player["deaths"]
        dps_score, dps_letter = _stat_columns(damage, dps_values, deaths, role == "dps")
        heal_raw, heal_letter = _stat_columns(healing, heal_values, deaths, role == "healer")
        _, tank_letter = _stat_columns(taken, tank_values, deaths, role == "tank")
        heal_score = min(100.0, max(0.0, heal_raw - _overheal_penalty(healing, player["overheal"])))
        tank_score = _tank_points(damage, healing, taken, deaths, top_taken)
        gear_score = player["gear_score"]
        gear_letter = gear_tier(gear_score)
        role_letter = {"dps": dps_letter, "healer": heal_letter, "tank": tank_letter}[role]
        invite, reasons = _invite(gear_score, gear_letter, role, role_letter, deaths, raid)
        report.append({
            "name": player["name"],
            "class": player["class"],
            "role": role,
            "gear_score": gear_score,
            "gear_tier": gear_letter,
            "damage": damage,
            "healing": healing,
            "overheal": player["overheal"],
            "damage_taken": taken,
            "deaths": deaths,
            "dps": damage / seconds,
            "hps": healing / seconds,
            "dtps": taken / seconds,
            "dps_score": dps_score,
            "heal_score": heal_score,
            "tank_score": tank_score,
            "tank_score_letter": _tank_score_letter(tank_score),
            "dps_tier": dps_letter,
            "heal_tier": heal_letter,
            "tank_tier": tank_letter,
            "invite": invite,
            "rubric_reasons": reasons,
            "spells": _top_spells(player["spells"]),
        })
    return report
