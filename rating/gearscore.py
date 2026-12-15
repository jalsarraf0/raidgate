"""Vanilla GearScoreLite item and character scores (Mirrikat45 / TacoTip)."""

from __future__ import annotations

import math

SCALE = 1.8618

# Equip-location multipliers from GearScoreLite. Unknown locations score 0.
SLOT_MOD = {
    "INVTYPE_HEAD": 1.0,
    "INVTYPE_CHEST": 1.0,
    "INVTYPE_ROBE": 1.0,
    "INVTYPE_WEAPONMAINHAND": 1.0,
    "INVTYPE_WEAPONOFFHAND": 1.0,
    "INVTYPE_WEAPON": 1.0,
    "INVTYPE_SHIELD": 1.0,
    "INVTYPE_HOLDABLE": 1.0,
    "INVTYPE_2HWEAPON": 2.0,
    "INVTYPE_SHOULDER": 0.75,
    "INVTYPE_WAIST": 0.75,
    "INVTYPE_FEET": 0.75,
    "INVTYPE_HAND": 0.75,
    "INVTYPE_LEGS": 1.0,
    "INVTYPE_NECK": 0.5625,
    "INVTYPE_WRIST": 0.5625,
    "INVTYPE_FINGER": 0.5625,
    "INVTYPE_TRINKET": 0.5625,
    "INVTYPE_CLOAK": 0.5625,
    "INVTYPE_RANGED": 0.3164,
    "INVTYPE_THROWN": 0.3164,
    "INVTYPE_RANGEDRIGHT": 0.3164,
    "INVTYPE_RELIC": 0.3164,
    "INVTYPE_BODY": 0.0,
    "INVTYPE_TABARD": 0.0,
}

_SKIP_SLOTS = frozenset({4, 19})
_OFFHAND_LOCS = frozenset({
    "INVTYPE_WEAPONOFFHAND",
    "INVTYPE_SHIELD",
    "INVTYPE_HOLDABLE",
})
_HUNTER_MELEE = frozenset({
    "INVTYPE_WEAPONMAINHAND",
    "INVTYPE_WEAPONOFFHAND",
    "INVTYPE_WEAPON",
    "INVTYPE_2HWEAPON",
    "INVTYPE_SHIELD",
    "INVTYPE_HOLDABLE",
})
_HUNTER_RANGED = frozenset({
    "INVTYPE_RANGED",
    "INVTYPE_THROWN",
    "INVTYPE_RANGEDRIGHT",
    "INVTYPE_RELIC",
})

# (A, B) by rarity after the quality remap, for the two item-level bands.
_MID_BAND = {4: (26.0, 1.2), 3: (0.75, 1.8), 2: (8.0, 2.0)}
_HIGH_BAND = {4: (91.45, 0.65), 3: (81.375, 0.8125), 2: (73.0, 1.0)}


def item_score(ilvl: int, rarity: int, slot_mod: float) -> int:
    """Score one item. The result is floored, and never negative.

    Legendary (5) is an epic with a 1.3 quality scale. Poor and common (0, 1)
    are uncommon items with a 0.005 scale. Heirloom (7) is scored as a rare of
    item level 187.05. Other rarities use the uncommon coefficients.
    """
    quality_scale = 1.0
    level = float(ilvl)
    rarity = int(rarity)
    if rarity == 5:
        quality_scale = 1.3
        rarity = 4
    elif rarity in (0, 1):
        quality_scale = 0.005
        rarity = 2
    elif rarity == 7:
        rarity = 3
        level = 187.05

    if level < 100 and rarity == 4:
        anchor, divisor = 0.25, 1.6275
    elif level <= 120:
        anchor, divisor = _MID_BAND.get(rarity, _MID_BAND[2])
    else:
        anchor, divisor = _HIGH_BAND.get(rarity, _HIGH_BAND[2])

    score = math.floor(((level - anchor) / divisor) * slot_mod * SCALE * quality_scale)
    if score < 0:
        score = 0
    return score


def gear_tier(score: int | None) -> str:
    """Letter for a character GearScore. None means gear was not inspected."""
    if score is None:
        return ""
    if score < 500:
        return "F"
    if score < 742:
        return "D"
    if score < 784:
        return "C"
    if score < 916:
        return "B"
    if score < 1049:
        return "A"
    if score < 1122:
        return "S"
    return "S+"


def _slot(item: dict) -> int | None:
    slot = item.get("slot")
    if slot is None or slot == "":
        return None
    return int(slot)


def _is_offhand(item: dict, loc: str) -> bool:
    if loc in _OFFHAND_LOCS:
        return True
    # A one-hand weapon sitting in the offhand slot.
    return _slot(item) == 17 and loc == "INVTYPE_WEAPON"


def _rounded_mean(levels: list[float]) -> int:
    if not levels:
        return 0
    return int(math.floor(sum(levels) / len(levels) + 0.5))


def character_gear_score(items, class_name: str = "") -> tuple[int, int]:
    """Return (total GearScore, average ilvl) for equipped items.

    Shirt (slot 4) and tabard (slot 19) are ignored. A two-hand weapon and an
    offhand equipped together each count half. Hunters score melee weapons at
    0.3164 and ranged weapons at 5.3224, applied after the item score.
    """
    if not items:
        return (0, 0)

    counted: list[tuple[dict, str]] = []
    for item in items:
        if _slot(item) in _SKIP_SLOTS:
            continue
        counted.append((item, str(item.get("equip_loc") or "").upper()))
    if not counted:
        return (0, 0)

    hunter = (class_name or "").strip().upper() == "HUNTER"
    has_two_hand = any(loc == "INVTYPE_2HWEAPON" for _, loc in counted)
    has_offhand = any(_is_offhand(item, loc) for item, loc in counted)
    halve_weapons = has_two_hand and has_offhand

    total = 0.0
    levels: list[float] = []
    for item, loc in counted:
        score = float(item_score(item["ilvl"], int(item["quality"]), SLOT_MOD.get(loc, 0.0)))
        if hunter and loc in _HUNTER_MELEE:
            score *= 0.3164
        elif hunter and loc in _HUNTER_RANGED:
            score *= 5.3224
        if halve_weapons and (loc == "INVTYPE_2HWEAPON" or _is_offhand(item, loc)):
            score *= 0.5
        total += score
        levels.append(float(item["ilvl"]))
    return int(math.floor(total + 1e-6)), _rounded_mean(levels)
