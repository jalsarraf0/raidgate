"""Ask the local Grok login what a player can do better.

Uses the grok CLI that is already logged in with grok.com. No API key is
passed, and billed API keys are removed from the child environment.
"""

import json
import os
import subprocess
import tempfile

SCHEMA = {
    "type": "object",
    "additionalProperties": False,
    "required": ["invite", "summary", "better", "reasons"],
    "properties": {
        "invite": {"type": "string", "enum": ["yes", "backup", "no"]},
        "summary": {"type": "string"},
        "better": {"type": "array", "items": {"type": "string"}},
        "reasons": {"type": "array", "items": {"type": "string"}},
    },
}

_RAIDS = {
    "deeps": "Barrow Deeps",
    "hyjal": "Hyjal Summit",
    "onyxia": "Onyxia's Lair",
    "mc": "Molten Core",
    "bwl": "Blackwing Lair",
    "aq": "Ahn'Qiraj",
    "naxx": "Naxxramas",
}
_BANNED_ENV = {"XAI_API_KEY", "OPENAI_API_KEY", "ANTHROPIC_API_KEY"}


def build_command(prompt_path: str, schema_path: str) -> list[str]:
    with open(schema_path, encoding="utf-8") as handle:
        schema = handle.read()
    # --single and --prompt-file cannot be used together. --prompt-file is
    # already a one-shot prompt.
    return [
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
    ]


def clean_env(base: dict) -> dict:
    cleaned = {}
    for key, value in base.items():
        if key in _BANNED_ENV or key.endswith("_API_KEY"):
            continue
        cleaned[key] = value
    return cleaned


def analyze_player(player: dict, next_raid: str, timeout: int = 180) -> dict:
    try:
        if not isinstance(player, dict):
            return _pending({}, "bad player")
        return _analyze(player, next_raid, timeout)
    except Exception:
        return _pending(player if isinstance(player, dict) else {}, "coach failed")


def _analyze(player, next_raid, timeout):
    reasons = _rubric_reasons(player)
    try:
        with tempfile.TemporaryDirectory(prefix="raidgate-coach-") as tmp:
            prompt_path = os.path.join(tmp, "prompt.txt")
            schema_path = os.path.join(tmp, "schema.json")
            with open(prompt_path, "w", encoding="utf-8") as handle:
                handle.write(_prompt(player, next_raid))
            with open(schema_path, "w", encoding="utf-8") as handle:
                json.dump(SCHEMA, handle, separators=(",", ":"))
            command = build_command(prompt_path, schema_path)
            try:
                completed = subprocess.run(
                    command,
                    cwd=tmp,
                    env=clean_env(os.environ),
                    timeout=timeout,
                    capture_output=True,
                    text=True,
                    check=False,
                )
            except subprocess.TimeoutExpired:
                return _pending(player, "timed out", reasons)
            except FileNotFoundError:
                return _pending(player, "grok not found", reasons)
            if completed.returncode != 0:
                return _pending(player, f"grok exit {completed.returncode}", reasons)
            return _success(player, completed.stdout, reasons)
    except Exception:
        return _pending(player, "coach failed", reasons)


def _success(player, stdout, reasons):
    try:
        parsed = _parse_output(stdout or "")
    except Exception:
        return _pending(player, "bad output", reasons)
    if not isinstance(parsed, dict):
        return _pending(player, "bad output", reasons)
    invite = str(parsed.get("invite", "")).strip().lower()
    if invite not in ("yes", "backup", "no"):
        return _pending(player, "bad invite", reasons)
    summary = parsed.get("summary", "")
    if not isinstance(summary, str):
        summary = str(summary)
    return {
        "status": "ok",
        "invite": invite,
        "summary": summary,
        "better": _string_list(parsed.get("better")),
        "reasons": _string_list(parsed.get("reasons")),
    }


def _prompt(player, next_raid):
    raid = _RAIDS.get(str(next_raid).lower(), str(next_raid))
    tiers = _three_tiers(player)
    role = _role_job(player.get("role"))
    spells = _spell_lines(player)
    reasons = _rubric_reasons(player)
    lines = [
        f"Name: {_show(player.get('name'))}",
        f"Role: {_show(player.get('role'))}",
        f"Class: {_show(player.get('class'))}",
        f"Gear score: {_show(_first(player, 'gear_score', 'gearScore'))}",
        f"Gear tier: {_show(_first(player, 'gear_tier', 'gearTier', 'tier'))}",
        f"DPS: {_show(_first(player, 'dps', 'DPS'))}",
        f"HPS: {_show(_first(player, 'hps', 'HPS'))}",
        f"DTPS: {_show(_first(player, 'dtps', 'DTPS'))}",
        f"Deaths: {_show(player.get('deaths'))}",
        f"Damage tier: {_show(tiers.get('damage'))}",
        f"Healing tier: {_show(tiers.get('healing'))}",
        f"Tank tier: {_show(tiers.get('tank'))}",
        f"Invite: {_show(player.get('invite'))}",
        "Rubric reasons:",
    ]
    if reasons:
        lines.extend(f"- {item}" for item in reasons)
    else:
        lines.append("- none")
    lines.append("Spells:")
    if spells:
        lines.extend(f"- {item}" for item in spells)
    else:
        lines.append("- none")
    lines.extend([
        "",
        f"Their role is {role}.",
        "Say what they can do better in their role (damage, healing, or tanking).",
        f"Say whether to invite them to {raid}.",
        "Use only these numbers. Do not invent a fight.",
    ])
    return "\n".join(lines) + "\n"


def _three_tiers(player):
    raw = player.get("tiers")
    if isinstance(raw, dict):
        return {
            "damage": _first(raw, "damage", "dps"),
            "healing": _first(raw, "healing", "heal", "hps"),
            "tank": _first(raw, "tank", "tanking", "dtps"),
        }
    if isinstance(raw, (list, tuple)) and len(raw) >= 3:
        return {"damage": raw[0], "healing": raw[1], "tank": raw[2]}
    return {
        "damage": _first(player, "damage_tier", "dps_tier"),
        "healing": _first(player, "heal_tier", "healing_tier", "hps_tier"),
        "tank": _first(player, "tank_tier", "dtps_tier"),
    }


def _spell_lines(player):
    spells = player.get("spells") or []
    if not isinstance(spells, list):
        return []
    lines = []
    for spell in spells[:5]:
        if isinstance(spell, str):
            lines.append(spell)
        elif isinstance(spell, dict):
            name = spell.get("name") or spell.get("spell") or "spell"
            amount = _first(spell, "amount", "damage", "total", "healing")
            lines.append(str(name) if amount is None else f"{name} {amount}")
        else:
            lines.append(str(spell))
    return lines


def _rubric_reasons(player):
    if not isinstance(player, dict):
        return []
    raw = None
    for key in ("reasons", "rubric_reasons", "rubricReasons", "rubric"):
        if key in player:
            raw = player[key]
            break
    if raw is None:
        return []
    if isinstance(raw, str):
        text = raw.strip()
        return [text] if text else []
    if isinstance(raw, list):
        return [str(item) for item in raw]
    return []


def _parse_output(text):
    raw = text.strip()
    if not raw:
        return None
    try:
        data = json.loads(raw)
    except json.JSONDecodeError:
        start = raw.find("{")
        end = raw.rfind("}")
        if start < 0 or end <= start:
            return None
        try:
            data = json.loads(raw[start:end + 1])
        except json.JSONDecodeError:
            return None
    if isinstance(data, str):
        try:
            data = json.loads(data)
        except json.JSONDecodeError:
            return None
    if not isinstance(data, dict):
        return None
    return _unwrap(data)


def _unwrap(data):
    if _is_answer(data):
        return data
    for key in ("result", "response", "text"):
        if key not in data:
            continue
        value = data[key]
        if isinstance(value, str):
            value = value.strip()
            if not value:
                continue
            try:
                value = json.loads(value)
            except json.JSONDecodeError:
                continue
        if isinstance(value, dict):
            found = _unwrap(value)
            if found:
                return found
    if "invite" in data:
        return data
    return None


def _is_answer(data):
    return isinstance(data, dict) and "invite" in data and (
        "summary" in data or "better" in data or "reasons" in data
    )


def _pending(player, error, reasons=None):
    if reasons is None:
        reasons = _rubric_reasons(player)
    return {
        "status": "pending",
        "error": _short(error),
        "invite": player.get("invite") if isinstance(player, dict) else None,
        "summary": "",
        "better": [],
        "reasons": reasons,
    }


def _string_list(value):
    if value is None:
        return []
    if isinstance(value, str):
        return [value]
    if not isinstance(value, list):
        return [str(value)]
    return [str(item) for item in value]


def _role_job(role):
    text = str(role or "").strip().lower()
    if text in ("heal", "healer", "healing"):
        return "healing"
    if text in ("tank", "tanking"):
        return "tanking"
    return "damage"


def _first(mapping, *keys):
    for key in keys:
        if isinstance(mapping, dict) and key in mapping and mapping[key] is not None:
            return mapping[key]
    return None


def _show(value):
    if value is None or value == "":
        return "n/a"
    return str(value)


def _short(text):
    cleaned = " ".join(str(text).split())
    return cleaned[:80] or "coach failed"
