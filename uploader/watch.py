"""Send Forever logs on this computer without anyone typing a command.

Watches WoWCombatLog.txt and RaidGate.lua. After a file stops growing, uploads
it once. The token comes from RAIDGATE_TOKEN. The server comes from
RAIDGATE_SERVER, or http://127.0.0.1:8791 on this machine.
"""

from __future__ import annotations

import hashlib
import os
import sys
import time

from uploader.raidgate_upload import RAIDS, _upload, extract_saved_json

QUIET_SECONDS = 20
POLL_SECONDS = 5
DEFAULT_ROOT = (
    "/mnt/nvmer0/Games/battlenet/drive_c/Program Files (x86)/"
    "World of Warcraft/_forever_"
)


def file_quiet(state, path, now, quiet_seconds=QUIET_SECONDS):
    """True once when a file has kept the same size and has not been sent."""
    try:
        size = os.path.getsize(path)
    except OSError:
        return False
    seen = state.get(path)
    if seen is None or seen.get("size") != size:
        state[path] = {
            "size": size,
            "since": now,
            "sent": None if seen is None else seen.get("sent"),
        }
        return False
    if now - seen["since"] < quiet_seconds:
        return False
    return True


def mark_sent(state, path, digest):
    seen = state.setdefault(path, {"size": 0, "since": 0, "sent": None})
    seen["sent"] = digest


def already_sent(state, path, digest):
    seen = state.get(path) or {}
    return seen.get("sent") == digest


def sha256_file(path):
    digest = hashlib.sha256()
    with open(path, "rb") as handle:
        while True:
            block = handle.read(1024 * 1024)
            if not block:
                break
            digest.update(block)
    return digest.hexdigest()


def find_files(root):
    logs = os.path.join(root, "Logs")
    found = []
    if os.path.isdir(logs):
        for name in os.listdir(logs):
            if name == "WoWCombatLog.txt" or (name.startswith("WoWCombatLog-") and name.endswith(".txt")):
                found.append(os.path.join(logs, name))
    found.sort(key=lambda item: os.path.getmtime(item), reverse=True)
    log_path = found[0] if found else None
    saved = []
    wtf = os.path.join(root, "WTF")
    if os.path.isdir(wtf):
        for dirpath, _dirs, files in os.walk(wtf):
            if os.path.basename(dirpath) == "SavedVariables" and "RaidGate.lua" in files:
                saved.append(os.path.join(dirpath, "RaidGate.lua"))
    saved.sort(key=lambda item: os.path.getmtime(item), reverse=True)
    return log_path, (saved[0] if saved else None)


def next_raid(saved_path):
    if not saved_path or not os.path.isfile(saved_path):
        return "deeps"
    try:
        with open(saved_path, encoding="utf-8") as handle:
            data = extract_saved_json(handle.read())
    except (OSError, ValueError):
        return "deeps"
    raid = str((data or {}).get("nextRaid") or "").strip().lower()
    if raid in RAIDS:
        return raid
    return "deeps"


def send_ready(root, server, token, state, now):
    log_path, saved_path = find_files(root)
    ready_log = log_path and file_quiet(state, log_path, now) and os.path.getsize(log_path) > 0
    ready_saved = saved_path and file_quiet(state, saved_path, now) and os.path.getsize(saved_path) > 0
    if not ready_log and not ready_saved:
        return 0
    log_hash = sha256_file(log_path) if ready_log else None
    saved_hash = sha256_file(saved_path) if ready_saved else None
    if ready_log and already_sent(state, log_path, log_hash):
        ready_log = False
    if ready_saved and already_sent(state, saved_path, saved_hash):
        ready_saved = False
    if not ready_log and not ready_saved:
        return 0
    code = _upload(
        log_path if ready_log else None,
        saved_path if ready_saved else None,
        server.rstrip("/"),
        token,
        next_raid(saved_path),
        "",
    )
    if code != 0:
        return code
    if ready_log:
        mark_sent(state, log_path, log_hash)
    if ready_saved:
        mark_sent(state, saved_path, saved_hash)
    print("uploaded")
    return 0


def main():
    token = os.environ.get("RAIDGATE_TOKEN") or ""
    server = os.environ.get("RAIDGATE_SERVER") or "http://127.0.0.1:8791"
    root = os.environ.get("RAIDGATE_WOW") or DEFAULT_ROOT
    if not token:
        print("RAIDGATE_TOKEN is not set", file=sys.stderr)
        return 1
    state = {}
    while True:
        try:
            send_ready(root, server, token, state, time.time())
        except Exception as err:
            print(f"watch failed: {err.__class__.__name__}", file=sys.stderr)
        time.sleep(POLL_SECONDS)


if __name__ == "__main__":
    sys.exit(main())
