#!/usr/bin/env python3
"""Point raidgate.appnest.cc at this host through the existing tunnel.

Uses ~/.cloudflared/cert.pem in memory. Never prints credentials or other
people's hostnames. Without --apply, this only reports the proposed change.
--list prints tunnel name, id, and status.
"""

from __future__ import annotations

import argparse
import base64
import copy
import datetime
import json
import os
from pathlib import Path
import urllib.error
import urllib.parse
import urllib.request
import uuid

HOST = "raidgate.appnest.cc"
SERVICE = "http://100.107.121.5:8791"


def load_cert() -> dict:
    pem = (Path.home() / ".cloudflared/cert.pem").read_text()
    body = "".join(line for line in pem.splitlines() if not line.startswith("---"))
    return json.loads(base64.b64decode(body))


def api(cert: dict, path: str, method: str = "GET", body: dict | None = None):
    request = urllib.request.Request(
        "https://api.cloudflare.com/client/v4/" + path,
        data=json.dumps(body).encode() if body is not None else None,
        headers={
            "Authorization": "Bearer " + cert["apiToken"],
            "Content-Type": "application/json",
        },
        method=method,
    )
    try:
        with urllib.request.urlopen(request, timeout=30) as response:
            result = json.load(response)
    except urllib.error.HTTPError as exc:
        raise SystemExit(f"Cloudflare {method} failed: HTTP {exc.code}") from None
    if not result.get("success"):
        raise SystemExit("Cloudflare rejected the request; no credentials were logged.")
    return result["result"]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("tunnel_id", nargs="?", type=uuid.UUID)
    parser.add_argument("--apply", action="store_true")
    parser.add_argument("--list", action="store_true")
    args = parser.parse_args()
    cert = load_cert()
    account = cert["accountID"]
    if args.list:
        for tunnel in api(cert, f"accounts/{account}/cfd_tunnel?is_deleted=false"):
            conns = tunnel.get("connections") or []
            print(f"{tunnel.get('name')} {tunnel.get('id')} {tunnel.get('status')} connections={len(conns)}")
        return
    if args.tunnel_id is None:
        raise SystemExit("Pass a tunnel id, or --list.")

    zones = api(cert, "zones?name=appnest.cc")
    if len(zones) != 1 or zones[0]["account"]["id"] != account:
        raise SystemExit("Expected appnest.cc in the tunnel certificate's account.")
    zone = zones[0]["id"]
    path = f"accounts/{account}/cfd_tunnel/{args.tunnel_id}/configurations"
    original = api(cert, path)
    config = copy.deepcopy(original["config"])
    ingress = config["ingress"]
    matches = [i for i, rule in enumerate(ingress) if rule.get("hostname") == HOST]
    desired = {"hostname": HOST, "service": SERVICE, "originRequest": {}}
    if len(matches) > 1:
        raise SystemExit("Multiple routes for this hostname need manual review.")
    if matches:
        ingress[matches[0]]["service"] = SERVICE
    else:
        if ingress[-1].get("hostname"):
            raise SystemExit("Expected a final catch-all ingress rule.")
        ingress.insert(len(ingress) - 1, desired)
    dns_path = f"zones/{zone}/dns_records"
    records = api(cert, dns_path + "?" + urllib.parse.urlencode({"name": HOST}))
    if len(records) > 1:
        raise SystemExit("Multiple DNS records for this hostname need manual review.")
    record = {
        "type": "CNAME",
        "name": HOST,
        "content": f"{args.tunnel_id}.cfargotunnel.com",
        "proxied": True,
        "ttl": 1,
    }
    print(f"{'Publishing' if args.apply else 'Proposed'}: https://{HOST} → {SERVICE}")
    print(f"Preserving {len(original['config']['ingress']) - len(matches)} existing tunnel rules.")
    if not args.apply:
        return

    backup_dir = Path.home() / "cf-backup"
    backup_dir.mkdir(exist_ok=True, mode=0o700)
    stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    backup = backup_dir / f"raidgate-before-{stamp}.json"
    with os.fdopen(os.open(backup, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600), "w") as output:
        json.dump({"tunnel": original, "dns": records}, output)
    if api(cert, path) != original:
        raise SystemExit("Tunnel configuration changed during preparation; rerun to preserve it.")
    if config != original["config"]:
        api(cert, path, "PUT", {"config": config})
    if records:
        if any(records[0].get(key) != value for key, value in record.items()):
            api(cert, dns_path + "/" + records[0]["id"], "PATCH", record)
    else:
        api(cert, dns_path, "POST", record)
    current = api(cert, path)["config"]
    other_before = [rule for rule in original["config"]["ingress"] if rule.get("hostname") != HOST]
    other_after = [rule for rule in current["ingress"] if rule.get("hostname") != HOST]
    if other_after != other_before:
        raise SystemExit("Unexpected change in other tunnel routes; inspect the private snapshot.")
    print("DNS and tunnel route published; other hostnames unchanged.")


if __name__ == "__main__":
    main()
