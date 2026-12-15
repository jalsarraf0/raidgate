"""Fill pending coach notes with the grok.com login, then copy rows to a peer.

The grok CLI is the one already logged in on this machine. API keys are stripped
by coach.analyze. This process does not read auth files.
"""

from __future__ import annotations

import json
import os
import sys
import time

import psycopg
from psycopg.types.json import Json

from coach.analyze import analyze_player


def _connect(url: str):
    return psycopg.connect(url, connect_timeout=5, row_factory=psycopg.rows.dict_row)


def _player_from_row(row: dict) -> dict:
    rubric = row.get("rubric")
    reasons = rubric if isinstance(rubric, list) else []
    return {
        "name": row.get("name") or "",
        "class": row.get("class") or "",
        "role": row.get("role") or "dps",
        "gear_score": row.get("gear_score"),
        "gear_tier": row.get("gear_tier") or "",
        "dps": float(row["dps"] or 0),
        "hps": float(row["hps"] or 0),
        "dtps": float(row["dtps"] or 0),
        "deaths": int(row["deaths"] or 0),
        "dps_tier": row.get("dps_tier") or "",
        "heal_tier": row.get("heal_tier") or "",
        "tank_tier": row.get("tank_tier") or "",
        "invite": row.get("invite") or "no",
        "rubric_reasons": reasons,
        "spells": [],
    }


def coach_pending(url: str, limit: int = 3) -> int:
    done = 0
    with _connect(url) as conn:
        rows = conn.execute(
            """
            SELECT ps.id, ps.name, ps.class, ps.role, ps.gear_score, ps.gear_tier,
                   ps.dps, ps.hps, ps.dtps, ps.deaths, ps.dps_tier, ps.heal_tier,
                   ps.tank_tier, ps.invite, ps.rubric, u.next_raid
            FROM player_score ps
            JOIN upload u ON u.id = ps.upload_id
            WHERE ps.coach_status = 'pending'
            ORDER BY ps.id
            LIMIT %s
            """,
            (limit,),
        ).fetchall()
        for row in rows:
            note = analyze_player(_player_from_row(row), row.get("next_raid") or "deeps")
            status = "ok" if note.get("status") == "ok" else "error"
            conn.execute(
                """
                UPDATE player_score
                SET coach = %s, coach_status = %s
                WHERE id = %s AND coach_status = 'pending'
                """,
                (Json(note), status, row["id"]),
            )
            done += 1
        conn.commit()
    return done


def sync_peer(source_url: str, peer_url: str) -> int:
    copied = 0
    with _connect(source_url) as source, _connect(peer_url) as peer:
        uploads = source.execute(
            """
            SELECT id, source, zone, realm, sha256, next_raid, note, received_at
            FROM upload
            ORDER BY id
            """
        ).fetchall()
        for upload in uploads:
            if not upload["sha256"]:
                continue
            exists = peer.execute(
                "SELECT id FROM upload WHERE sha256 = %s",
                (upload["sha256"],),
            ).fetchone()
            if exists:
                continue
            inserted = peer.execute(
                """
                INSERT INTO upload (source, zone, realm, sha256, next_raid, note, received_at)
                VALUES (%s, %s, %s, %s, %s, %s, %s)
                RETURNING id
                """,
                (
                    upload["source"],
                    upload["zone"],
                    upload["realm"],
                    upload["sha256"],
                    upload["next_raid"],
                    upload["note"],
                    upload["received_at"],
                ),
            ).fetchone()
            players = source.execute(
                """
                SELECT name, realm, class, role, gear_score, gear_tier, damage, healing,
                       overheal, damage_taken, deaths, dps, hps, dtps, dps_score,
                       heal_score, tank_score, dps_tier, heal_tier, tank_tier, invite,
                       rubric, coach, coach_status
                FROM player_score
                WHERE upload_id = %s
                ORDER BY id
                """,
                (upload["id"],),
            ).fetchall()
            for player in players:
                peer.execute(
                    """
                    INSERT INTO player_score (
                        upload_id, name, realm, class, role, gear_score, gear_tier,
                        damage, healing, overheal, damage_taken, deaths,
                        dps, hps, dtps, dps_score, heal_score, tank_score,
                        dps_tier, heal_tier, tank_tier, invite, rubric, coach, coach_status
                    ) VALUES (
                        %s, %s, %s, %s, %s, %s, %s,
                        %s, %s, %s, %s, %s,
                        %s, %s, %s, %s, %s, %s,
                        %s, %s, %s, %s, %s, %s, %s
                    )
                    """,
                    (
                        inserted["id"],
                        player["name"],
                        player["realm"],
                        player["class"],
                        player["role"],
                        player["gear_score"],
                        player["gear_tier"],
                        player["damage"],
                        player["healing"],
                        player["overheal"],
                        player["damage_taken"],
                        player["deaths"],
                        player["dps"],
                        player["hps"],
                        player["dtps"],
                        player["dps_score"],
                        player["heal_score"],
                        player["tank_score"],
                        player["dps_tier"],
                        player["heal_tier"],
                        player["tank_tier"],
                        player["invite"],
                        Json(player["rubric"]) if player["rubric"] is not None else None,
                        Json(player["coach"]) if player["coach"] is not None else None,
                        player["coach_status"],
                    ),
                )
            copied += 1
        peer.commit()
    return copied


def main() -> int:
    url = os.environ.get("DATABASE_URL") or ""
    if not url:
        print("DATABASE_URL is not set", file=sys.stderr)
        return 1
    peer = os.environ.get("PEER_DATABASE_URL") or ""
    once = "--once" in sys.argv
    while True:
        try:
            done = coach_pending(url)
            if done:
                print(f"coach {done}")
        except Exception as exc:
            print(f"coach failed: {exc.__class__.__name__}", file=sys.stderr)
        if peer:
            try:
                copied = sync_peer(url, peer)
                if copied:
                    print(f"synced {copied}")
            except Exception as exc:
                print(f"sync failed: {exc.__class__.__name__}", file=sys.stderr)
        if once:
            return 0
        time.sleep(15)


if __name__ == "__main__":
    sys.exit(main())
