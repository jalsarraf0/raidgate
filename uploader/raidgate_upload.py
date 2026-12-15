#!/usr/bin/python3
"""Upload a RaidGate combat log, saved variables, or both.

A guild member runs this after the raid. The token goes in the Authorization
header only. It is never printed.

  python3 uploader/raidgate_upload.py COMBAT_LOG --server URL --token TOKEN --next-raid deeps
  python3 uploader/raidgate_upload.py --saved PATH/RaidGate.lua --server URL --token TOKEN

--next-raid is deeps, hyjal, or onyxia. It defaults to deeps. --note is optional.
"""

import argparse
import json
import os
import sys
import urllib.error
import urllib.request
import uuid

RAIDS = ("deeps", "hyjal", "onyxia", "mc", "bwl", "aq", "naxx")
_RENAME = {"damageTaken": "damage_taken", "gearScore": "gear_score"}
_GEAR_LOCK = ("class", "role", "realm", "gear_score")
_PLAYER_FIELDS = (
    "damage",
    "healing",
    "overheal",
    "damage_taken",
    "deaths",
)


class UploadError(Exception):
    """A failed upload whose message is safe to print."""


def extract_saved_json(text):
    """Return the object stored on RAIDGATE_DB.json.

    The saved-variables line looks like: RAIDGATE_DB = { json = "...escaped...", }
    Only \\" and \\\\ are unescaped. The result is parsed as JSON.
    """
    marker = _find_json_marker(text)
    if marker < 0:
        raise ValueError("saved variables have no json string")
    raw, closed = _read_lua_string(text, marker)
    if not closed:
        raise ValueError("saved variables json string is cut off")
    try:
        parsed = json.loads(raw)
    except json.JSONDecodeError as err:
        raise ValueError("saved variables json is not valid") from err
    if not isinstance(parsed, dict):
        raise ValueError("saved variables json is not an object")
    return parsed


def merge_players(data):
    """Merge gear players with fight.players by character name."""
    if not isinstance(data, dict):
        raise ValueError("saved json is not an object")
    fight = data.get("fight") if isinstance(data.get("fight"), dict) else {}
    default_realm = data.get("realm") or fight.get("realm") or ""
    gear_rows = data.get("players") if isinstance(data.get("players"), list) else []
    fight_rows = fight.get("players") if isinstance(fight.get("players"), list) else []
    order = []
    by_name = {}

    def slot(name):
        if name not in by_name:
            by_name[name] = {"name": name}
            order.append(name)
        return by_name[name]

    for raw in gear_rows:
        if not isinstance(raw, dict) or not raw.get("name"):
            continue
        row = slot(str(raw["name"]))
        for key, value in raw.items():
            row[_RENAME.get(key, key)] = value

    for raw in fight_rows:
        if not isinstance(raw, dict) or not raw.get("name"):
            continue
        row = slot(str(raw["name"]))
        for key, value in raw.items():
            dest = _RENAME.get(key, key)
            if dest == "name":
                continue
            if dest in _GEAR_LOCK and row.get(dest) not in (None, ""):
                continue
            row[dest] = value

    return [_public_player(by_name[name], default_realm) for name in order]


def build_report(data, next_raid, source):
    """Build the JSON body for /api/v1/reports."""
    fight = data.get("fight") if isinstance(data.get("fight"), dict) else {}
    return {
        "source": source,
        "zone": data.get("zone") or fight.get("zone") or "",
        "realm": data.get("realm") or fight.get("realm") or "",
        "nextRaid": next_raid,
        "fightSeconds": _fight_seconds(data, fight),
        "players": merge_players(data),
    }


def has_gear_scores(players):
    return any(player.get("gear_score") is not None for player in players)


def main(argv=None):
    parser = argparse.ArgumentParser(
        description="Upload a RaidGate combat log or SavedVariables file."
    )
    parser.add_argument("log", nargs="?", help="Path to Logs/WoWCombatLog.txt")
    parser.add_argument("--saved", help="Path to WTF SavedVariables/RaidGate.lua")
    parser.add_argument("--server", required=True, help="Site address")
    parser.add_argument("--token", required=True, help="Token from the raid leader")
    parser.add_argument("--next-raid", default="deeps", choices=RAIDS)
    parser.add_argument("--note", default="", help="Optional note sent with the log")
    args = parser.parse_args(argv)
    if not args.log and not args.saved:
        print("Give a combat log path, --saved, or both.", file=sys.stderr)
        return 1
    try:
        return _upload(
            args.log,
            args.saved,
            args.server.rstrip("/"),
            args.token,
            args.next_raid,
            args.note,
        )
    except (OSError, UploadError, ValueError) as err:
        print(f"upload failed: {_safe(err)}", file=sys.stderr)
        return 1


def _upload(log_path, saved_path, server, token, next_raid, note):
    saved = _load_saved(saved_path) if saved_path else None
    if log_path:
        code, problem = _post_log(server, token, log_path, next_raid, note)
        if problem or code != 200:
            if saved is None:
                print(_log_problem(code, problem), file=sys.stderr)
                return 1
            report_code, report_problem = _post_report(
                server, token, build_report(saved, next_raid, "addon")
            )
            if report_problem or report_code != 200:
                print(_log_problem(code, problem), file=sys.stderr)
                return 1
            return 0
        if saved is not None:
            report = build_report(saved, next_raid, "addon-gear")
            if has_gear_scores(report["players"]):
                report_code, report_problem = _post_report(server, token, report)
                if report_problem or report_code != 200:
                    detail = report_problem or f"HTTP {report_code}"
                    print(f"gear upload failed: {detail}", file=sys.stderr)
                    return 1
        return 0

    code, problem = _post_report(server, token, build_report(saved, next_raid, "addon"))
    if problem or code != 200:
        detail = problem or f"HTTP {code}"
        print(f"report upload failed: {detail}", file=sys.stderr)
        return 1
    return 0


def _load_saved(path):
    if not os.path.isfile(path):
        raise UploadError("saved file not found")
    with open(path, encoding="utf-8") as handle:
        return extract_saved_json(handle.read())


def _post_log(server, token, path, next_raid, note):
    if not os.path.isfile(path):
        raise UploadError("log file not found")
    filename = os.path.basename(path).replace('"', "").replace("\n", "")
    with open(path, "rb") as handle:
        payload = handle.read()
    content_type, body = _multipart(
        [("nextRaid", next_raid), ("note", note or "")],
        filename or "WoWCombatLog.txt",
        payload,
    )
    return _open(
        f"{server}/api/v1/logs",
        token,
        body,
        {"Content-Type": content_type},
    )


def _post_report(server, token, report):
    body = json.dumps(report).encode("utf-8")
    return _open(
        f"{server}/api/v1/reports",
        token,
        body,
        {"Content-Type": "application/json; charset=utf-8"},
    )


def _open(url, token, body, headers):
    request = urllib.request.Request(url, data=body, method="POST")
    # Cloudflare rejects urllib's default agent with HTTP 403.
    request.add_header("User-Agent", "RaidGate/1.0")
    request.add_header("Authorization", f"Bearer {token}")
    for name, value in headers.items():
        request.add_header(name, value)
    try:
        response = urllib.request.urlopen(request, timeout=180)
    except urllib.error.HTTPError as err:
        code = err.code
        err.close()
        return code, None
    except urllib.error.URLError:
        return 0, "network"
    try:
        response.read()
        return int(response.getcode() or 0), None
    finally:
        response.close()


def _multipart(fields, filename, file_bytes):
    boundary = "----RaidGateBoundary"
    for _ in range(4):
        boundary = "----RaidGate" + uuid.uuid4().hex
        marker = boundary.encode("ascii")
        if marker not in file_bytes and all(marker not in value.encode("utf-8") for _, value in fields):
            break
    chunks = []
    for name, value in fields:
        safe = str(value).replace("\r", " ").replace("\n", " ")
        chunks.append(
            f"--{boundary}\r\n"
            f'Content-Disposition: form-data; name="{name}"\r\n'
            f"\r\n"
            f"{safe}\r\n"
        )
    head = (
        f"--{boundary}\r\n"
        f'Content-Disposition: form-data; name="log"; filename="{filename}"\r\n'
        f"Content-Type: text/plain\r\n"
        f"\r\n"
    )
    body = "".join(chunks).encode("utf-8")
    body += head.encode("utf-8")
    body += file_bytes
    body += f"\r\n--{boundary}--\r\n".encode("ascii")
    return f"multipart/form-data; boundary={boundary}", body


def _public_player(row, default_realm):
    spells = row.get("spells")
    player = {
        "name": row.get("name") or "",
        "class": row.get("class") or "",
        "role": row.get("role") or "",
        "realm": row.get("realm") or default_realm or "",
        "spells": spells if isinstance(spells, list) else [],
    }
    if row.get("gear_score") is not None:
        player["gear_score"] = row["gear_score"]
    for key in _PLAYER_FIELDS:
        if row.get(key) is not None:
            player[key] = row[key]
    return player


def _fight_seconds(data, fight):
    for source in (data, fight):
        if source.get("fightSeconds") is not None:
            return source["fightSeconds"]
    if fight.get("seconds") is not None:
        return fight["seconds"]
    return 0


def _find_json_marker(text):
    for needle in ('["json"]', "json"):
        start = 0
        while True:
            found = text.find(needle, start)
            if found < 0:
                break
            cursor = found + len(needle)
            while cursor < len(text) and text[cursor].isspace():
                cursor += 1
            if cursor < len(text) and text[cursor] == "=":
                cursor += 1
                while cursor < len(text) and text[cursor].isspace():
                    cursor += 1
                if cursor < len(text) and text[cursor] == '"':
                    return cursor + 1
            start = found + len(needle)
    return -1


def _read_lua_string(text, start):
    chars = []
    index = start
    while index < len(text):
        char = text[index]
        if char == "\\":
            if index + 1 >= len(text):
                return "", False
            nxt = text[index + 1]
            if nxt in ('"', "\\"):
                chars.append(nxt)
                index += 2
                continue
            chars.append(char)
            index += 1
            continue
        if char == '"':
            return "".join(chars), True
        chars.append(char)
        index += 1
    return "".join(chars), False


def _log_problem(code, problem):
    detail = problem or f"HTTP {code}"
    return f"log upload failed: {detail}"


def _safe(err):
    text = " ".join(str(err).split())
    return text[:160] or "upload failed"


if __name__ == "__main__":
    sys.exit(main())
