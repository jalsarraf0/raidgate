"""RaidGate ingest API. Scoring comes from the rating package; this process does not call Grok."""

from __future__ import annotations

import hashlib
import hmac
import json
import os
from contextlib import asynccontextmanager
from decimal import Decimal
from email import message_from_bytes
from email.policy import default as email_policy
from pathlib import Path
from typing import Any

import psycopg
from fastapi import APIRouter, Depends, FastAPI, Header, HTTPException, Request
from fastapi.staticfiles import StaticFiles
from psycopg.errors import UniqueViolation
from psycopg.rows import dict_row
from psycopg.types.json import Json
from typing import Annotated

from server.parser import parse_combat_log

_SCHEMA_PATH = Path(__file__).with_name("schema.sql")
_WEB_DIR = Path("/app/web")
_MISSING = object()


def _const_eq(left: str, right: str) -> bool:
    left_b = left.encode("utf-8")
    right_b = right.encode("utf-8")
    if len(left_b) != len(right_b):
        return False
    return hmac.compare_digest(left_b, right_b)


def require_token(
    request: Request,
    authorization: Annotated[str | None, Header()] = None,
) -> None:
    if request.method in ("GET", "HEAD", "OPTIONS"):
        return
    expected = os.environ.get("RAIDGATE_TOKEN") or ""
    supplied = ""
    if authorization:
        scheme, _, rest = authorization.partition(" ")
        if scheme.lower() == "bearer":
            supplied = rest.strip()
    if not expected or not supplied or not _const_eq(supplied, expected):
        raise HTTPException(
            status_code=401,
            detail="unauthorized",
            headers={"WWW-Authenticate": "Bearer"},
        )


def init_db() -> None:
    url = os.environ.get("DATABASE_URL")
    if not url:
        return
    script = _SCHEMA_PATH.read_text(encoding="utf-8")
    with psycopg.connect(url, connect_timeout=5) as conn:
        for statement in script.split(";"):
            if statement.strip():
                conn.execute(statement)


@asynccontextmanager
async def _lifespan(_app: FastAPI):
    try:
        init_db()
    except Exception:
        # A down database must not stop the process from importing or serving.
        pass
    yield


app = FastAPI(
    title="RaidGate",
    lifespan=_lifespan,
    docs_url=None,
    redoc_url=None,
    openapi_url=None,
)
api = APIRouter(prefix="/api/v1", dependencies=[Depends(require_token)])


def _connect():
    url = os.environ.get("DATABASE_URL")
    if not url:
        raise HTTPException(status_code=503, detail="database unavailable")
    try:
        return psycopg.connect(url, connect_timeout=5, row_factory=dict_row)
    except psycopg.OperationalError:
        raise HTTPException(status_code=503, detail="database unavailable") from None


def _iso(value: Any) -> str | None:
    if value is None:
        return None
    isoformat = getattr(value, "isoformat", None)
    if callable(isoformat):
        return isoformat()
    return str(value)


def _num(value: Any) -> Any:
    if isinstance(value, Decimal):
        if value == value.to_integral_value():
            return int(value)
        return float(value)
    return value


def _as_number(value: Any, default: Any = None) -> Any:
    if value is None or value is _MISSING:
        return default
    if isinstance(value, bool):
        return default
    if isinstance(value, Decimal):
        number = float(value)
    elif isinstance(value, (int, float)):
        number = value
    elif isinstance(value, str):
        text = value.strip()
        if not text:
            return default
        try:
            number = float(text) if "." in text else int(text)
        except ValueError:
            return default
    else:
        return default
    if isinstance(number, float) and not _finite(number):
        return default
    return number


def _finite(number: float) -> bool:
    return number == number and number not in (float("inf"), float("-inf"))


def _as_int(value: Any, default: Any = None) -> Any:
    number = _as_number(value, default=None)
    if number is None:
        return default
    return int(round(float(number)))


def _as_text(value: Any, default: str | None = None) -> str | None:
    if value is None or value is _MISSING:
        return default
    if isinstance(value, str):
        return value
    return str(value)


def _pick(row: dict, *keys: str) -> Any:
    for key in keys:
        if key in row:
            return row[key]
    return _MISSING


def _reasons_of(row: dict) -> list | None:
    if isinstance(row.get("reasons"), list):
        return row["reasons"]
    for key in ("rubricReasons", "rubric_reasons"):
        if isinstance(row.get(key), list):
            return row[key]
    rubric = row.get("rubric")
    if isinstance(rubric, list):
        return rubric
    if isinstance(rubric, dict) and isinstance(rubric.get("reasons"), list):
        return rubric["reasons"]
    return None


def _json_reasons(value: list | None) -> Json | None:
    if value is None:
        return None
    try:
        json.dumps(value)
    except TypeError:
        return None
    return Json(value)


def score_players(players: list[dict], fight_seconds: float, next_raid: str | None) -> list[dict]:
    """Call rating.scores.score_report. Gear math stays in rating.gearscore."""
    try:
        from rating import gearscore, scores
    except ImportError:
        raise HTTPException(status_code=500, detail="rating package unavailable") from None
    required = (
        gearscore.item_score,
        gearscore.character_gear_score,
        gearscore.gear_tier,
        scores.score_report,
    )
    if not all(callable(fn) for fn in required):
        raise HTTPException(status_code=500, detail="rating package unavailable")
    scored = scores.score_report(players, fight_seconds, next_raid)
    if not isinstance(scored, list):
        raise HTTPException(status_code=500, detail="score report invalid")
    by_name: dict[str, dict] = {}
    for player in players:
        name = player.get("name")
        if isinstance(name, str) and name not in by_name:
            by_name[name] = player
    merged = []
    for index, item in enumerate(scored):
        if not isinstance(item, dict):
            raise HTTPException(status_code=500, detail="score report invalid")
        name = item.get("name")
        if isinstance(name, str) and name in by_name:
            base = dict(by_name[name])
        elif index < len(players):
            base = dict(players[index])
        else:
            base = {}
        base.update(item)
        merged.append(base)
    return merged


def row_for_insert(player: dict) -> dict:
    """Normalize a scored player. Coach output stays empty until a later writer fills it."""
    normal = normalize_player(player)
    normal["coach"] = None
    normal["coach_status"] = "pending"
    return normal


def normalize_player(row: dict) -> dict:
    damage = _pick(row, "damage")
    healing = _pick(row, "healing")
    overheal = _pick(row, "overheal")
    taken = _pick(row, "damage_taken", "damageTaken")
    deaths = _pick(row, "deaths")
    return {
        "name": _as_text(_pick(row, "name"), "") or "",
        "realm": _as_text(_pick(row, "realm"), "") or "",
        "class": _as_text(_pick(row, "class"), "") or "",
        "role": _as_text(_pick(row, "role"), "") or "",
        "gear_score": _as_int(_pick(row, "gear_score", "gearScore")),
        "gear_tier": _blank_to_none(_as_text(_pick(row, "gear_tier", "gearTier", "tier"))),
        "damage": _as_int(damage, 0),
        "healing": _as_int(healing, 0),
        "overheal": _as_int(overheal, 0),
        "damage_taken": _as_int(taken, 0),
        "deaths": _as_int(deaths, 0),
        "dps": _as_number(_pick(row, "dps")),
        "hps": _as_number(_pick(row, "hps")),
        "dtps": _as_number(_pick(row, "dtps")),
        "dps_score": _as_number(_pick(row, "dps_score", "dpsScore", "damage_score", "damageScore")),
        "heal_score": _as_number(_pick(row, "heal_score", "healScore", "healing_score", "healingScore")),
        "tank_score": _as_number(_pick(row, "tank_score", "tankScore")),
        "dps_tier": _blank_to_none(_as_text(_pick(row, "dps_tier", "dpsTier", "damage_tier", "damageTier"))),
        "heal_tier": _blank_to_none(
            _as_text(_pick(row, "heal_tier", "healTier", "healing_tier", "healingTier", "hps_tier"))
        ),
        "tank_tier": _blank_to_none(_as_text(_pick(row, "tank_tier", "tankTier", "dtps_tier"))),
        "invite": _blank_to_none(_as_text(_pick(row, "invite"))),
        "reasons": _reasons_of(row),
    }


def _blank_to_none(value: str | None) -> str | None:
    if value is None:
        return None
    stripped = value.strip()
    return stripped or None


def _player_json(row: dict, zone: str | None, received_at: Any) -> dict:
    rubric = row.get("rubric")
    if isinstance(rubric, list):
        reasons = rubric
    elif isinstance(rubric, dict) and isinstance(rubric.get("reasons"), list):
        reasons = rubric["reasons"]
    else:
        reasons = None
    payload = {
        "name": row.get("name"),
        "realm": row.get("realm"),
        "class": row.get("class"),
        "role": row.get("role"),
        "gearScore": row.get("gear_score"),
        "gearTier": row.get("gear_tier"),
        "damage": _num(row.get("damage")),
        "healing": _num(row.get("healing")),
        "overheal": _num(row.get("overheal")),
        "damageTaken": _num(row.get("damage_taken")),
        "deaths": row.get("deaths"),
        "dps": _num(row.get("dps")),
        "hps": _num(row.get("hps")),
        "dtps": _num(row.get("dtps")),
        "dpsScore": _num(row.get("dps_score")),
        "healScore": _num(row.get("heal_score")),
        "tankScore": _num(row.get("tank_score")),
        "dpsTier": row.get("dps_tier"),
        "healTier": row.get("heal_tier"),
        "tankTier": row.get("tank_tier"),
        "invite": row.get("invite"),
        "rubricReasons": reasons,
        "coach": row.get("coach"),
        "coachStatus": row.get("coach_status"),
    }
    if zone is not None:
        payload["zone"] = zone
    if received_at is not None:
        payload["receivedAt"] = _iso(received_at)
    return payload


def _report_json(upload: dict, players: list[dict], duplicate: bool | None = None) -> dict:
    payload = {
        "id": upload["id"],
        "source": upload.get("source"),
        "zone": upload.get("zone"),
        "realm": upload.get("realm"),
        "nextRaid": upload.get("next_raid"),
        "note": upload.get("note"),
        "receivedAt": _iso(upload.get("received_at")),
        "startedAt": _iso(upload.get("started_at")),
        "endedAt": _iso(upload.get("ended_at")),
        "sha256": upload.get("sha256"),
        "players": players,
    }
    if duplicate is not None:
        payload["duplicate"] = duplicate
    return payload


def _load_players(conn, upload_id: int, zone: str | None, received_at: Any) -> list[dict]:
    rows = conn.execute(
        """
        SELECT name, realm, class, role, gear_score, gear_tier,
               damage, healing, overheal, damage_taken, deaths,
               dps, hps, dtps, dps_score, heal_score, tank_score,
               dps_tier, heal_tier, tank_tier, invite, rubric, coach, coach_status
        FROM player_score
        WHERE upload_id = %s
        ORDER BY id
        """,
        (upload_id,),
    ).fetchall()
    return [_player_json(row, zone, received_at) for row in rows]


def _load_report(conn, upload_id: int, duplicate: bool | None = None) -> dict | None:
    upload = conn.execute("SELECT * FROM upload WHERE id = %s", (upload_id,)).fetchone()
    if upload is None:
        return None
    players = _load_players(conn, upload_id, upload.get("zone"), upload.get("received_at"))
    return _report_json(upload, players, duplicate)


def _find_ids(conn, digest: str) -> list[int]:
    rows = conn.execute(
        """
        SELECT id FROM upload
        WHERE sha256 = %s OR sha256 LIKE %s
        ORDER BY id
        """,
        (digest, digest + "#%"),
    ).fetchall()
    return [row["id"] for row in rows]


def _insert_upload(
    conn,
    *,
    digest: str,
    source: str | None,
    zone: str | None,
    realm: str | None,
    next_raid: str | None,
    note: str | None,
    players: list[dict],
) -> int:
    row = conn.execute(
        """
        INSERT INTO upload (source, zone, realm, sha256, next_raid, note)
        VALUES (%s, %s, %s, %s, %s, %s)
        RETURNING id
        """,
        (source, zone, realm, digest, next_raid, note),
    ).fetchone()
    upload_id = row["id"]
    for player in players:
        normal = row_for_insert(player)
        conn.execute(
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
                upload_id,
                normal["name"],
                normal["realm"],
                normal["class"],
                normal["role"],
                normal["gear_score"],
                normal["gear_tier"],
                normal["damage"],
                normal["healing"],
                normal["overheal"],
                normal["damage_taken"],
                normal["deaths"],
                normal["dps"],
                normal["hps"],
                normal["dtps"],
                normal["dps_score"],
                normal["heal_score"],
                normal["tank_score"],
                normal["dps_tier"],
                normal["heal_tier"],
                normal["tank_tier"],
                normal["invite"],
                _json_reasons(normal["reasons"]),
                normal["coach"],
                normal["coach_status"],
            ),
        )
    return upload_id


def _digest_for(base: str, index: int, count: int) -> str:
    if count == 1 or index == 0:
        return base
    return f"{base}#{index}"


def _realm_of(players: list[dict]) -> str | None:
    realms = []
    for player in players:
        realm = player.get("realm")
        if isinstance(realm, str) and realm.strip():
            realms.append(realm.strip())
    unique = set(realms)
    if len(unique) == 1:
        return realms[0]
    return None


def _optional_text(value: Any, field: str) -> str | None:
    if value is None:
        return None
    if not isinstance(value, str):
        raise HTTPException(status_code=400, detail=f"{field} must be a string")
    stripped = value.strip()
    return stripped or None


def _fight_seconds(value: Any) -> float:
    if value is None:
        return 1.0
    if isinstance(value, bool) or not isinstance(value, (int, float)):
        raise HTTPException(status_code=400, detail="fightSeconds must be a number")
    if value < 0 or (isinstance(value, float) and not _finite(value)):
        raise HTTPException(status_code=400, detail="fightSeconds must be a number")
    if value < 1:
        return 1.0
    return float(value)


def _players_field(value: Any) -> list[dict]:
    if not isinstance(value, list) or not all(isinstance(item, dict) for item in value):
        raise HTTPException(status_code=400, detail="players must be a list of objects")
    return value


def _store_fights(
    conn,
    *,
    base: str,
    fights: list[dict],
    source: str | None,
    realm: str | None,
    next_raid: str | None,
    note: str | None,
    zone_override: str | None,
) -> list[int]:
    ids = []
    count = len(fights)
    for index, fight in enumerate(fights):
        players = fight["players"]
        seconds = fight.get("seconds", 1)
        try:
            seconds_value = float(seconds)
        except (TypeError, ValueError):
            seconds_value = 1.0
        if seconds_value < 1:
            seconds_value = 1.0
        scored = score_players(players, seconds_value, next_raid)
        fight_realm = realm if realm is not None else _realm_of(scored) or _realm_of(players)
        zone = zone_override if zone_override is not None else fight.get("zone") or ""
        ids.append(
            _insert_upload(
                conn,
                digest=_digest_for(base, index, count),
                source=source,
                zone=zone,
                realm=fight_realm,
                next_raid=next_raid,
                note=note,
                players=scored,
            )
        )
    return ids


def _duplicate_payload(conn, ids: list[int], *, many: bool) -> dict:
    reports = []
    for upload_id in ids:
        report = _load_report(conn, upload_id, duplicate=True)
        if report is not None:
            reports.append(report)
    if not many:
        if not reports:
            raise HTTPException(status_code=404, detail="not found")
        return reports[0]
    return {"duplicate": True, "uploads": reports}


@api.post("/reports")
async def post_reports(request: Request):
    raw = await request.body()
    digest = hashlib.sha256(raw).hexdigest()
    try:
        payload = json.loads(raw) if raw else None
    except json.JSONDecodeError:
        raise HTTPException(status_code=400, detail="invalid json") from None
    if not isinstance(payload, dict):
        raise HTTPException(status_code=400, detail="invalid json")
    players = _players_field(payload.get("players"))
    fight_seconds = _fight_seconds(payload.get("fightSeconds"))
    source = _optional_text(payload.get("source"), "source")
    zone = payload.get("zone")
    if zone is None:
        zone_text = ""
    elif isinstance(zone, str):
        zone_text = zone.strip()
    else:
        raise HTTPException(status_code=400, detail="zone must be a string")
    realm = _optional_text(payload.get("realm"), "realm")
    next_raid = _optional_text(payload.get("nextRaid"), "nextRaid")
    note = _optional_text(payload.get("note"), "note")
    conn = _connect()
    try:
        existing = _find_ids(conn, digest)
        if existing:
            body = _duplicate_payload(conn, existing[:1], many=False)
            conn.rollback()
            return body
        try:
            upload_id = _store_fights(
                conn,
                base=digest,
                fights=[{"players": players, "seconds": fight_seconds, "zone": zone_text}],
                source=source,
                realm=realm,
                next_raid=next_raid,
                note=note,
                zone_override=zone_text,
            )[0]
            report = _load_report(conn, upload_id, duplicate=False)
            conn.commit()
        except UniqueViolation:
            conn.rollback()
            existing = _find_ids(conn, digest)
            return _duplicate_payload(conn, existing[:1], many=False)
        except psycopg.OperationalError:
            conn.rollback()
            raise HTTPException(status_code=503, detail="database unavailable") from None
        return report
    finally:
        conn.close()


def _parse_multipart(content_type: str, body: bytes) -> dict[str, dict]:
    if "multipart/form-data" not in content_type.lower():
        raise HTTPException(status_code=400, detail="expected multipart")
    header = f"Content-Type: {content_type}\r\nMIME-Version: 1.0\r\n\r\n".encode("utf-8")
    message = message_from_bytes(header + body, policy=email_policy)
    if not message.is_multipart():
        raise HTTPException(status_code=400, detail="expected multipart")
    found: dict[str, dict] = {}
    for part in message.iter_parts():
        name = part.get_param("name", header="content-disposition")
        if not name or name in found:
            continue
        payload = part.get_payload(decode=True)
        if isinstance(payload, str):
            payload = payload.encode("utf-8")
        if not isinstance(payload, (bytes, bytearray)):
            payload = b""
        found[name] = {"filename": part.get_filename(), "data": bytes(payload)}
    return found


@api.post("/logs")
async def post_logs(request: Request):
    raw = await request.body()
    parts = _parse_multipart(request.headers.get("content-type", ""), raw)
    log_part = parts.get("log")
    if log_part is None:
        raise HTTPException(status_code=400, detail="missing log")
    log_bytes = log_part["data"]
    if not log_bytes.strip():
        raise HTTPException(status_code=400, detail="empty log")
    text = log_bytes.decode("utf-8-sig", errors="replace")
    parsed = parse_combat_log(text)
    fights = [fight for fight in parsed["fights"] if fight.get("players")]
    if not fights:
        raise HTTPException(status_code=400, detail="empty log")
    # The multipart boundary changes on every upload, so the digest is the log file.
    digest = hashlib.sha256(log_bytes).hexdigest()
    filename = log_part.get("filename") or "combatlog"
    source = Path(filename).name or "combatlog"
    next_raid = _form_text(parts.get("nextRaid"))
    note = _form_text(parts.get("note"))
    conn = _connect()
    try:
        existing = _find_ids(conn, digest)
        if existing:
            body = _duplicate_payload(conn, existing, many=True)
            conn.rollback()
            return body
        try:
            ids = _store_fights(
                conn,
                base=digest,
                fights=fights,
                source=source,
                realm=None,
                next_raid=next_raid,
                note=note,
                zone_override=None,
            )
            reports = []
            for upload_id in ids:
                report = _load_report(conn, upload_id, duplicate=False)
                if report is not None:
                    reports.append(report)
            conn.commit()
        except UniqueViolation:
            conn.rollback()
            existing = _find_ids(conn, digest)
            return _duplicate_payload(conn, existing, many=True)
        except psycopg.OperationalError:
            conn.rollback()
            raise HTTPException(status_code=503, detail="database unavailable") from None
        return {"duplicate": False, "uploads": reports}
    finally:
        conn.close()


def _form_text(part: dict | None) -> str | None:
    if not part:
        return None
    text = part["data"].decode("utf-8", errors="replace").strip()
    return text or None


@api.get("/reports/latest")
def get_latest():
    conn = _connect()
    try:
        row = conn.execute(
            "SELECT id FROM upload ORDER BY received_at DESC, id DESC LIMIT 1"
        ).fetchone()
        if row is None:
            raise HTTPException(status_code=404, detail="not found")
        report = _load_report(conn, row["id"])
        conn.rollback()
        if report is None:
            raise HTTPException(status_code=404, detail="not found")
        return report
    finally:
        conn.close()


@api.get("/reports/{report_id}")
def get_report(report_id: int):
    conn = _connect()
    try:
        report = _load_report(conn, report_id)
        conn.rollback()
        if report is None:
            raise HTTPException(status_code=404, detail="not found")
        return report
    finally:
        conn.close()


@api.get("/players")
def get_players():
    conn = _connect()
    try:
        rows = conn.execute(
            """
            SELECT DISTINCT ON (ps.name)
                ps.name, ps.realm, ps.class, ps.role, ps.gear_score, ps.gear_tier,
                ps.damage, ps.healing, ps.overheal, ps.damage_taken, ps.deaths,
                ps.dps, ps.hps, ps.dtps, ps.dps_score, ps.heal_score, ps.tank_score,
                ps.dps_tier, ps.heal_tier, ps.tank_tier, ps.invite, ps.rubric,
                ps.coach, ps.coach_status, u.zone, u.received_at
            FROM player_score ps
            JOIN upload u ON u.id = ps.upload_id
            ORDER BY ps.name, u.received_at DESC, ps.id DESC
            """
        ).fetchall()
        conn.rollback()
        players = [
            _player_json(row, row.get("zone"), row.get("received_at")) for row in rows
        ]
        return {"players": players}
    finally:
        conn.close()


app.include_router(api)
if _WEB_DIR.is_dir():
    app.mount("/", StaticFiles(directory=str(_WEB_DIR), html=True), name="web")
