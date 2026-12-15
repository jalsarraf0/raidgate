"""WoW combat-log parser. Two spaces separate the timestamp from the CSV event."""

from __future__ import annotations

import csv
import re
from datetime import datetime, timedelta
from datetime import date

_PLAYER = 0x400
_PET = 0x1000
_GUARDIAN = 0x2000

_DAMAGE_EVENTS = {
    "SWING_DAMAGE",
    "SPELL_DAMAGE",
    "SPELL_PERIODIC_DAMAGE",
    "RANGE_DAMAGE",
}
_HEAL_EVENTS = {"SPELL_HEAL", "SPELL_PERIODIC_HEAL"}

# M/D[ /YYYY] HH:MM:SS.mmm, then an optional UTC hour offset, then two spaces.
_LINE_RE = re.compile(
    r"^(?P<stamp>\d{1,2}/\d{1,2}(?:/\d{4})? \d{1,2}:\d{2}:\d{2}\.\d{3})"
    r"(?P<offset>[+-]?\d+)?  (?P<csv>.+)$"
)


def parse_combat_log(text: str) -> dict:
    if text.startswith("\ufeff"):
        text = text[1:]
    events = []
    for line in text.splitlines():
        parsed = _parse_line(line)
        if parsed is not None:
            events.append(parsed)
    if not events:
        return {"fights": []}

    has_encounter = any(event["event"] == "ENCOUNTER_START" for event in events)
    fights = []
    current = None if has_encounter else _new_fight("")
    pets: dict[str, str] = {}

    for event in events:
        if event["event"] == "SPELL_SUMMON":
            _remember_summon(pets, event)
        if has_encounter:
            if event["event"] == "ENCOUNTER_START":
                if current is not None:
                    fights.append(current)
                current = _new_fight(_encounter_name(event["fields"]))
                current["times"].append(event["time"])
                continue
            if event["event"] == "ENCOUNTER_END":
                if current is not None:
                    current["times"].append(event["time"])
                    fights.append(current)
                    current = None
                continue
            if current is None:
                # Damage between bosses still belongs in the log.
                current = _new_fight("")
        current["times"].append(event["time"])
        _apply_event(current, event, pets)

    if current is not None:
        fights.append(current)
    return {"fights": [_finalize(fight) for fight in fights]}


def _parse_line(line: str) -> dict | None:
    match = _LINE_RE.match(line)
    if match is None:
        return None
    try:
        when = _parse_stamp(match.group("stamp"))
    except ValueError:
        return None
    try:
        fields = next(csv.reader([match.group("csv")]))
    except csv.Error:
        return None
    if not fields or not fields[0].strip():
        return None
    fields[0] = fields[0].strip()
    return {"time": when, "event": fields[0], "fields": fields}


def _parse_stamp(stamp: str) -> datetime:
    date_part, time_part = stamp.split(" ")
    pieces = date_part.split("/")
    month = int(pieces[0])
    day = int(pieces[1])
    year = int(pieces[2]) if len(pieces) > 2 else date.today().year
    hour_s, minute_s, second_s = time_part.split(":")
    second, millis = second_s.split(".")
    return datetime(year, month, day, int(hour_s), int(minute_s), int(second), int(millis) * 1000)


def _new_fight(zone: str) -> dict:
    return {"zone": zone, "times": [], "players": {}}


def _encounter_name(fields: list[str]) -> str:
    # Suffix after the event name: encounter id, then the quoted name.
    if len(fields) >= 3 and fields[2].strip():
        return fields[2].strip()
    return ""


def _parse_flags(value: str) -> int:
    text = (value or "").strip().lower()
    if not text or text == "nil":
        return 0
    try:
        if text.startswith("0x"):
            return int(text, 16)
        return int(text, 10)
    except ValueError:
        return 0


def _usable_name(name: str | None) -> bool:
    if name is None:
        return False
    text = name.strip()
    return bool(text) and text.lower() != "nil"


def _is_player(flags: int) -> bool:
    return (flags & _PLAYER) != 0


def _is_pet_or_guardian(flags: int) -> bool:
    return (flags & (_PET | _GUARDIAN)) != 0


def _split_name(token: str) -> tuple[str, str]:
    # Forever names look like Aludra-Vashai-PvP-US. The character is the first piece.
    if "-" not in token:
        return token, ""
    name, realm = token.split("-", 1)
    if _name_token(name, allow_space=False) and realm:
        return name, realm
    return token, ""


def _name_token(text: str, allow_space: bool) -> bool:
    if not text or not any(char.isalpha() for char in text):
        return False
    for char in text:
        if char.isalpha() or char == "'":
            continue
        if allow_space and char == " ":
            continue
        return False
    return True


def _parse_int(token: str | None) -> int | None:
    if token is None:
        return None
    text = token.strip()
    if not text or text.lower() == "nil":
        return None
    try:
        return int(text, 10)
    except ValueError:
        try:
            number = float(text)
        except ValueError:
            return None
        return int(number)


def _remember_summon(pets: dict[str, str], event: dict) -> None:
    fields = event["fields"]
    if len(fields) < 9:
        return
    source_name = fields[2]
    source_flags = _parse_flags(fields[3])
    dest_guid = (fields[5] or "").strip()
    if not _is_player(source_flags) or not _usable_name(source_name):
        return
    if not dest_guid or dest_guid.lower() == "nil":
        return
    pets[dest_guid] = source_name


def _credit_name(guid: str, name: str, flags: int, pets: dict[str, str]) -> str | None:
    if _is_pet_or_guardian(flags):
        owner = pets.get(guid)
        if owner and _usable_name(owner):
            return owner
        return None
    if _is_player(flags) and _usable_name(name):
        return name
    return None


def _player_for(fight: dict, token: str) -> dict:
    players = fight["players"]
    existing = players.get(token)
    if existing is not None:
        return existing
    name, realm = _split_name(token)
    row = {
        "name": name,
        "realm": realm,
        "damage": 0,
        "healing": 0,
        "overheal": 0,
        "damage_taken": 0,
        "deaths": 0,
        "_spells": {},
    }
    players[token] = row
    return row


def _apply_event(fight: dict, event: dict, pets: dict[str, str]) -> None:
    name = event["event"]
    fields = event["fields"]
    if name == "UNIT_DIED":
        if len(fields) < 9:
            return
        dest_name = fields[6]
        dest_flags = _parse_flags(fields[7])
        if _is_player(dest_flags) and _usable_name(dest_name):
            _player_for(fight, dest_name)["deaths"] += 1
        return
    if name not in _DAMAGE_EVENTS and name not in _HEAL_EVENTS:
        return
    if len(fields) < 9:
        return
    source_guid = fields[1]
    source_name = fields[2]
    source_flags = _parse_flags(fields[3])
    dest_name = fields[6]
    dest_flags = _parse_flags(fields[7])
    suffix = fields[9:]
    spell_name = None
    overheal = None
    advanced_spell = name != "SWING_DAMAGE" and len(fields) >= 36
    advanced_swing = name == "SWING_DAMAGE" and len(fields) >= 35
    if advanced_swing:
        # Advanced lines put unit health and coordinates before the hit amount.
        amount = _parse_int(fields[28])
        overheal = _parse_int(fields[29]) if len(fields) > 29 else None
    elif advanced_spell:
        spell_name = fields[10]
        amount = _parse_int(fields[31])
        overheal = _parse_int(fields[32]) if len(fields) > 32 else None
    elif name == "SWING_DAMAGE":
        if not suffix:
            return
        amount = _parse_int(suffix[0])
    else:
        if len(suffix) < 4:
            return
        spell_name = suffix[1]
        amount = _parse_int(suffix[3])
        if len(suffix) > 4:
            overheal = _parse_int(suffix[4])
    if amount is None:
        return

    kind = "heal" if name in _HEAL_EVENTS else "damage"
    actor = _credit_name(source_guid, source_name, source_flags, pets)
    if actor:
        player = _player_for(fight, actor)
        if kind == "damage":
            player["damage"] += amount
        else:
            player["healing"] += amount
            if overheal is not None and overheal > 0:
                player["overheal"] += overheal
        if spell_name and _usable_name(spell_name):
            key = (spell_name, kind)
            spells = player["_spells"]
            spells[key] = spells.get(key, 0) + amount

    if (
        kind == "damage"
        and _is_player(dest_flags)
        and not _is_player(source_flags)
        and _usable_name(dest_name)
    ):
        _player_for(fight, dest_name)["damage_taken"] += amount


def _span_seconds(times: list[datetime]) -> float:
    if len(times) < 2:
        return 1.0
    total = 0.0
    previous = times[0]
    for nxt in times[1:]:
        cursor = nxt
        while cursor < previous:
            cursor += timedelta(days=1)
        total += (cursor - previous).total_seconds()
        previous = cursor
    if total < 1:
        return 1.0
    return float(total)


def _finalize(fight: dict) -> dict:
    players = []
    for row in fight["players"].values():
        ranked = sorted(
            row["_spells"].items(),
            key=lambda item: (-item[1], item[0][0], item[0][1]),
        )[:8]
        players.append(
            {
                "name": row["name"],
                "realm": row["realm"],
                "class": "",
                "role": "",
                "gear_score": None,
                "damage": row["damage"],
                "healing": row["healing"],
                "overheal": row["overheal"],
                "damage_taken": row["damage_taken"],
                "deaths": row["deaths"],
                "spells": [
                    {"name": spell_name, "amount": amount, "kind": kind}
                    for (spell_name, kind), amount in ranked
                ],
            }
        )
    return {
        "zone": fight["zone"],
        "seconds": _span_seconds(fight["times"]),
        "players": players,
    }
