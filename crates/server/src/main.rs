use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::{Arc, Mutex as StdMutex};

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::Router;
use raidgate_model::{Combatant, Gear, Summary};
use serde::Serialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::sync::Mutex as TokioMutex;
use tokio_postgres::types::ToSql;
use tokio_postgres::Client;
use tower_http::services::ServeDir;

const BODY_LIMIT: usize = 8 * 1024 * 1024;
const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS rg_fight (
    id bigserial PRIMARY KEY,
    received_at timestamptz DEFAULT now(),
    zone text,
    next_raid text,
    seconds double precision,
    body_sha256 text UNIQUE
);
CREATE TABLE IF NOT EXISTS rg_row (
    id bigserial PRIMARY KEY,
    fight_id bigint REFERENCES rg_fight (id) ON DELETE CASCADE,
    name text,
    realm text,
    class_name text,
    role text,
    gear_score int,
    gear_tier text,
    damage bigint,
    healing bigint,
    overheal bigint,
    damage_taken bigint,
    deaths int,
    dps double precision,
    hps double precision,
    dtps double precision,
    dps_score double precision,
    heal_score double precision,
    tank_score double precision,
    dps_tier text,
    heal_tier text,
    tank_tier text,
    invite text,
    reasons jsonb,
    analysis jsonb,
    spells jsonb
);
ALTER TABLE rg_row ADD COLUMN IF NOT EXISTS analysis jsonb;
ALTER TABLE rg_row ADD COLUMN IF NOT EXISTS spells jsonb;
";

const INSERT_ROW: &str = "
INSERT INTO rg_row (
    fight_id, name, realm, class_name, role, gear_score, gear_tier,
    damage, healing, overheal, damage_taken, deaths,
    dps, hps, dtps, dps_score, heal_score, tank_score,
    dps_tier, heal_tier, tank_tier, invite, reasons, analysis, spells
) VALUES (
    $1, $2, $3, $4, $5, $6, $7,
    $8, $9, $10, $11, $12,
    $13, $14, $15, $16, $17, $18,
    $19, $20, $21, $22, $23, $24, $25
)";

const PLAYER_COLUMNS: &str = "
name, realm, class_name, role, gear_score, gear_tier,
damage, healing, overheal, damage_taken, deaths,
dps, hps, dtps, dps_score, heal_score, tank_score,
dps_tier, heal_tier, tank_tier, invite, reasons, analysis, spells";

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct PlayerOut {
    name: String,
    realm: String,
    class: String,
    role: String,
    gear_score: Option<i32>,
    gear_tier: String,
    damage: i64,
    healing: i64,
    overheal: i64,
    damage_taken: i64,
    deaths: i32,
    dps: f64,
    hps: f64,
    dtps: f64,
    dps_score: f64,
    heal_score: f64,
    tank_score: f64,
    dps_tier: String,
    heal_tier: String,
    tank_tier: String,
    invite: String,
    rubric_reasons: Vec<String>,
    analysis: Vec<String>,
    spells: Vec<SpellOut>,
}

#[derive(Clone, Debug, Serialize)]
struct SpellOut {
    name: String,
    amount: i64,
    kind: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct FightOut {
    id: i64,
    zone: String,
    next_raid: String,
    seconds: f64,
    duplicate: bool,
    players: Vec<PlayerOut>,
    /// Batch digest. Not part of the public JSON.
    #[serde(skip)]
    body_sha256: String,
}

#[derive(Clone, Debug)]
struct DraftFight {
    zone: String,
    next_raid: String,
    seconds: f64,
    players: Vec<PlayerOut>,
}

#[derive(Serialize)]
struct PlayersOut {
    players: Vec<PlayerOut>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RunOut {
    next_raid: String,
    fights: Vec<FightOut>,
}

#[derive(Serialize)]
struct DuplicateOut {
    duplicate: bool,
    id: i64,
}

#[derive(Clone)]
struct FightHead {
    id: i64,
    zone: String,
    next_raid: String,
    seconds: f64,
    sha: String,
}

enum Outcome {
    Created(FightOut),
    Duplicate(i64),
}

enum StoreError {
    Postgres(tokio_postgres::Error),
    Unique,
    Missing,
}

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Postgres(err) => write!(f, "{err}"),
            StoreError::Unique => write!(f, "duplicate body"),
            StoreError::Missing => write!(f, "missing fight"),
        }
    }
}

#[derive(Clone)]
enum Store {
    Memory(Arc<StdMutex<Memory>>),
    Postgres(Arc<TokioMutex<Client>>),
}

struct Memory {
    next_id: i64,
    by_hash: HashMap<String, i64>,
    fights: Vec<FightOut>,
}

impl Memory {
    fn insert(&mut self, hash: &str, fights: &[DraftFight]) -> Outcome {
        if let Some(id) = self.by_hash.get(hash).copied() {
            return Outcome::Duplicate(id);
        }
        let mut last_id = 0;
        let mut last = None;
        let count = fights.len();
        for (index, fight) in fights.iter().enumerate() {
            let id = self.next_id;
            self.next_id += 1;
            last_id = id;
            let stored = FightOut {
                id,
                zone: fight.zone.clone(),
                next_raid: fight.next_raid.clone(),
                seconds: fight.seconds,
                duplicate: false,
                players: fight.players.clone(),
                body_sha256: fight_sha(hash, index, count),
            };
            last = Some(stored.clone());
            self.fights.push(stored);
        }
        self.by_hash.insert(hash.to_string(), last_id);
        Outcome::Created(last.expect("at least one fight"))
    }

    fn heads(&self) -> Vec<FightHead> {
        self.fights
            .iter()
            .map(|fight| FightHead {
                id: fight.id,
                zone: fight.zone.clone(),
                next_raid: fight.next_raid.clone(),
                seconds: fight.seconds,
                sha: fight.body_sha256.clone(),
            })
            .collect()
    }

    fn latest(&self) -> Option<FightOut> {
        let id = choose_latest(&instance_fights(&self.heads()))?.id;
        self.fights.iter().find(|fight| fight.id == id).cloned()
    }

    fn run(&self) -> Option<RunOut> {
        let heads = self.heads();
        let batch = named_run(&heads);
        if batch.is_empty() {
            return None;
        }
        let mut fights = Vec::new();
        for head in batch {
            if let Some(fight) = self.fights.iter().find(|fight| fight.id == head.id) {
                fights.push(fight.clone());
            }
        }
        Some(run_from(fights))
    }

    fn players(&self) -> Vec<PlayerOut> {
        let mut by_name = HashMap::<String, PlayerOut>::new();
        for fight in &self.fights {
            // Blank zones are outdoor, battleground, or the walk between bosses.
            if !zone_present(&fight.zone) {
                continue;
            }
            for player in &fight.players {
                by_name.insert(player.name.clone(), player.clone());
            }
        }
        let mut rows: Vec<_> = by_name.into_values().collect();
        rows.sort_by(|left, right| {
            left.name
                .cmp(&right.name)
                .then(left.realm.cmp(&right.realm))
        });
        rows
    }
}

impl Store {
    fn memory() -> Self {
        Store::Memory(Arc::new(StdMutex::new(Memory {
            next_id: 1,
            by_hash: HashMap::new(),
            fights: Vec::new(),
        })))
    }

    async fn postgres(url: &str) -> Self {
        let (client, connection) = match tokio_postgres::connect(url, tokio_postgres::NoTls).await {
            Ok(pair) => pair,
            Err(err) => {
                eprintln!("raidgate-server: postgres connect failed: {err}");
                std::process::exit(1);
            }
        };
        tokio::spawn(async move {
            if let Err(err) = connection.await {
                eprintln!("raidgate-server: postgres connection closed: {err}");
            }
        });
        if let Err(err) = client.batch_execute(SCHEMA).await {
            eprintln!("raidgate-server: schema failed: {err}");
            std::process::exit(1);
        }
        Store::Postgres(Arc::new(TokioMutex::new(client)))
    }

    async fn insert(&self, hash: &str, fights: &[DraftFight]) -> Result<Outcome, StoreError> {
        match self {
            Store::Memory(memory) => {
                let mut memory = memory.lock().unwrap_or_else(|err| err.into_inner());
                Ok(memory.insert(hash, fights))
            }
            Store::Postgres(client) => {
                let mut client = client.lock().await;
                match insert_tx(&mut client, hash, fights).await {
                    Err(StoreError::Unique) => duplicate_of(&client, hash).await,
                    other => other,
                }
            }
        }
    }

    async fn latest(&self) -> Result<Option<FightOut>, StoreError> {
        match self {
            Store::Memory(memory) => {
                let memory = memory.lock().unwrap_or_else(|err| err.into_inner());
                Ok(memory.latest())
            }
            Store::Postgres(client) => {
                let client = client.lock().await;
                pg_latest(&client).await
            }
        }
    }

    async fn players(&self) -> Result<Vec<PlayerOut>, StoreError> {
        match self {
            Store::Memory(memory) => {
                let memory = memory.lock().unwrap_or_else(|err| err.into_inner());
                Ok(memory.players())
            }
            Store::Postgres(client) => {
                let client = client.lock().await;
                pg_players(&client).await
            }
        }
    }

    async fn run(&self) -> Result<Option<RunOut>, StoreError> {
        match self {
            Store::Memory(memory) => {
                let memory = memory.lock().unwrap_or_else(|err| err.into_inner());
                Ok(memory.run())
            }
            Store::Postgres(client) => {
                let client = client.lock().await;
                pg_run(&client).await
            }
        }
    }
}

#[derive(Clone)]
struct AppState {
    token: String,
    store: Store,
}

#[tokio::main]
async fn main() {
    let addr = listen_addr();
    let store = match std::env::var("DATABASE_URL") {
        Ok(url) if !url.is_empty() => Store::postgres(&url).await,
        _ => Store::memory(),
    };
    let app = router(AppState {
        token: std::env::var("RAIDGATE_TOKEN").unwrap_or_default(),
        store,
    });
    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(err) => {
            eprintln!("raidgate-server: bind {addr} failed: {err}");
            std::process::exit(1);
        }
    };
    eprintln!("raidgate-server listening on {addr}");
    if let Err(err) = axum::serve(listener, app).await {
        eprintln!("raidgate-server: {err}");
        std::process::exit(1);
    }
}

fn listen_addr() -> SocketAddr {
    let bind = std::env::var("RAIDGATE_BIND").unwrap_or_else(|_| "127.0.0.1".to_string());
    let port = match std::env::var("RAIDGATE_PORT") {
        Ok(value) => match value.parse::<u16>() {
            Ok(port) => port,
            Err(_) => {
                eprintln!("raidgate-server: RAIDGATE_PORT is not a valid port");
                std::process::exit(1);
            }
        },
        Err(_) => 8791,
    };
    match format!("{bind}:{port}").parse() {
        Ok(addr) => addr,
        Err(_) => {
            eprintln!("raidgate-server: listen address {bind}:{port} is not valid");
            std::process::exit(1);
        }
    }
}

fn resolve_web_dir() -> PathBuf {
    let mut candidates = Vec::new();
    if let Ok(dir) = std::env::var("RAIDGATE_WEB") {
        if !dir.is_empty() {
            candidates.push(PathBuf::from(dir));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            candidates.push(parent.join("web"));
        }
    }
    candidates.push(PathBuf::from("web"));
    candidates.push(PathBuf::from("/app/web"));
    candidates.push(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../web"));
    for candidate in &candidates {
        if candidate.is_dir() {
            return candidate.clone();
        }
    }
    PathBuf::from("web")
}

fn router(state: AppState) -> Router {
    let web = resolve_web_dir();
    let api = Router::new()
        .route("/fights", post(post_fights))
        .route("/fights/latest", get(get_latest))
        .route("/runs/latest", get(get_run))
        .route("/players", get(get_players))
        .fallback(api_not_found)
        .with_state(state);
    Router::new()
        .nest("/api/v1", api)
        .fallback_service(ServeDir::new(web).append_index_html_on_directories(true))
}

async fn api_not_found() -> Response {
    json_response(StatusCode::NOT_FOUND, json!({"error": "not found"}))
}

async fn post_fights(State(state): State<AppState>, request: Request) -> Response {
    if !authorized(&state.token, request.headers()) {
        return unauthorized();
    }
    let bytes = match axum::body::to_bytes(request.into_body(), BODY_LIMIT).await {
        Ok(bytes) => bytes,
        Err(_) => {
            return json_response(StatusCode::BAD_REQUEST, json!({"error": "body too large"}))
        }
    };
    let summary: Summary = match serde_json::from_slice(&bytes) {
        Ok(summary) => summary,
        Err(_) => return json_response(StatusCode::BAD_REQUEST, json!({"error": "bad summary"})),
    };
    let fights = drafts_from(&summary);
    if fights.is_empty() {
        return json_response(StatusCode::BAD_REQUEST, json!({"error": "empty summary"}));
    }
    let hash = sha256_hex(&bytes);
    match state.store.insert(&hash, &fights).await {
        Ok(Outcome::Created(fight)) => json_response(StatusCode::OK, fight),
        Ok(Outcome::Duplicate(id)) => json_response(
            StatusCode::OK,
            DuplicateOut {
                duplicate: true,
                id,
            },
        ),
        Err(err) => {
            eprintln!("raidgate-server: store error: {err}");
            json_response(
                StatusCode::INTERNAL_SERVER_ERROR,
                json!({"error": "store failed"}),
            )
        }
    }
}

async fn get_latest(State(state): State<AppState>) -> Response {
    match state.store.latest().await {
        Ok(Some(fight)) => json_response(StatusCode::OK, fight),
        Ok(None) => json_response(StatusCode::NOT_FOUND, json!({"error": "not found"})),
        Err(err) => store_failed(&err),
    }
}

async fn get_players(State(state): State<AppState>) -> Response {
    match state.store.players().await {
        Ok(players) => json_response(StatusCode::OK, PlayersOut { players }),
        Err(err) => store_failed(&err),
    }
}

async fn get_run(State(state): State<AppState>) -> Response {
    match state.store.run().await {
        Ok(Some(run)) => json_response(StatusCode::OK, run),
        Ok(None) => json_response(StatusCode::NOT_FOUND, json!({"error": "not found"})),
        Err(err) => store_failed(&err),
    }
}

fn store_failed(err: &StoreError) -> Response {
    eprintln!("raidgate-server: store error: {err}");
    json_response(
        StatusCode::INTERNAL_SERVER_ERROR,
        json!({"error": "store failed"}),
    )
}

fn unauthorized() -> Response {
    json_response(StatusCode::UNAUTHORIZED, json!({"error": "unauthorized"}))
}

fn json_response(status: StatusCode, body: impl Serialize) -> Response {
    let bytes = serde_json::to_vec(&body).unwrap_or_else(|_| b"{}".to_vec());
    let mut builder = Response::builder()
        .status(status)
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::CACHE_CONTROL, "no-store");
    if status == StatusCode::UNAUTHORIZED {
        builder = builder.header(header::WWW_AUTHENTICATE, "Bearer");
    }
    builder.body(Body::from(bytes)).expect("response")
}

fn authorized(expected: &str, headers: &HeaderMap) -> bool {
    if expected.is_empty() {
        return false;
    }
    let Some(value) = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
    else {
        return false;
    };
    let Some((scheme, rest)) = value.split_once(char::is_whitespace) else {
        return false;
    };
    if !scheme.eq_ignore_ascii_case("bearer") {
        return false;
    }
    token_eq(expected, rest.trim())
}

fn token_eq(expected: &str, supplied: &str) -> bool {
    let left = expected.as_bytes();
    let right = supplied.as_bytes();
    if left.is_empty() || left.len() != right.len() {
        return false;
    }
    let mut diff = 0u8;
    for (left_byte, right_byte) in left.iter().zip(right.iter()) {
        diff |= left_byte ^ right_byte;
    }
    diff == 0
}

/// Last fight keeps the bare digest so a repeated post still matches.
/// Earlier fights in that batch are `digest#index`.
fn fight_sha(hash: &str, index: usize, count: usize) -> String {
    if count == 0 || index + 1 == count {
        hash.to_string()
    } else {
        format!("{hash}#{index}")
    }
}

fn zone_present(zone: &str) -> bool {
    !zone.trim().is_empty()
}

/// 64 hex digits, optionally `base#<digits>`. Anything else is not a safe batch key.
fn hash_base(sha: &str) -> Option<&str> {
    let (base, suffix) = match sha.split_once('#') {
        Some((base, suffix)) => (base, Some(suffix)),
        None => (sha, None),
    };
    if let Some(suffix) = suffix {
        if suffix.is_empty() || !suffix.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
    }
    if base.len() == 64 && base.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Some(base)
    } else {
        None
    }
}

fn same_batch(sha: &str, base: &str) -> bool {
    sha == base
        || sha
            .strip_prefix(base)
            .is_some_and(|rest| rest.starts_with('#'))
}

/// Fights that arrived in the same upload as the newest row, oldest first.
/// A row without a batch digest stands alone.
fn batch_of(rows: &[FightHead]) -> Vec<&FightHead> {
    let Some(newest) = rows.iter().max_by_key(|row| row.id) else {
        return Vec::new();
    };
    if let Some(base) = hash_base(&newest.sha) {
        let mut batch: Vec<&FightHead> = rows
            .iter()
            .filter(|row| same_batch(&row.sha, base))
            .collect();
        batch.sort_by_key(|row| row.id);
        return batch;
    }
    vec![newest]
}

/// Newest upload that names a boss. World and battleground uploads are left out.
fn named_run(rows: &[FightHead]) -> Vec<&FightHead> {
    let mut order: Vec<&FightHead> = rows.iter().collect();
    order.sort_by_key(|row| std::cmp::Reverse(row.id));
    let mut seen = HashSet::<String>::new();
    for row in order {
        let key = match hash_base(&row.sha) {
            Some(base) => base.to_string(),
            None => format!("row:{}", row.id),
        };
        if !seen.insert(key) {
            continue;
        }
        let batch = match hash_base(&row.sha) {
            Some(base) => {
                let mut batch: Vec<&FightHead> =
                    rows.iter().filter(|item| same_batch(&item.sha, base)).collect();
                batch.sort_by_key(|item| item.id);
                batch
            }
            None => vec![row],
        };
        if batch.iter().any(|item| zone_present(&item.zone)) {
            return batch;
        }
    }
    // A world or battleground upload has no boss name. Leave it off the board.
    Vec::new()
}

/// Fights from uploads that named a boss. A world or battleground upload is omitted.
fn instance_fights(rows: &[FightHead]) -> Vec<FightHead> {
    let mut groups: HashMap<String, Vec<FightHead>> = HashMap::new();
    let mut order = Vec::new();
    for row in rows {
        let key = match hash_base(&row.sha) {
            Some(base) => base.to_string(),
            None => format!("row:{}", row.id),
        };
        if !groups.contains_key(&key) {
            order.push(key.clone());
        }
        groups.entry(key).or_default().push(row.clone());
    }
    let mut kept = Vec::new();
    for key in order {
        let Some(group) = groups.remove(&key) else {
            continue;
        };
        if group.iter().any(|row| zone_present(&row.zone)) {
            kept.extend(group);
        }
    }
    kept.sort_by_key(|row| row.id);
    kept
}

fn choose_latest(rows: &[FightHead]) -> Option<&FightHead> {
    let batch = batch_of(rows);
    let newest = *batch.last()?;
    if hash_base(&newest.sha).is_some() {
        return batch
            .iter()
            .rev()
            .find(|row| zone_present(&row.zone))
            .copied()
            .or(Some(newest));
    }
    if zone_present(&newest.zone) {
        return Some(newest);
    }
    Some(
        rows.iter()
            .filter(|row| zone_present(&row.zone))
            .max_by_key(|row| row.id)
            .unwrap_or(newest),
    )
}

fn run_from(fights: Vec<FightOut>) -> RunOut {
    let next_raid = fights
        .iter()
        .rev()
        .find(|fight| zone_present(&fight.zone))
        .or_else(|| fights.last())
        .map(|fight| fight.next_raid.clone())
        .unwrap_or_default();
    RunOut { next_raid, fights }
}

fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(digest.len() * 2);
    for byte in digest {
        hex.push(HEX[(byte >> 4) as usize] as char);
        hex.push(HEX[(byte & 0x0f) as usize] as char);
    }
    hex
}

fn drafts_from(summary: &Summary) -> Vec<DraftFight> {
    let mut drafts = Vec::new();
    for fight in &summary.fights {
        if fight.players.is_empty() {
            continue;
        }
        let rated = raidgate_score::rate(fight, &summary.gear, &summary.next_raid);
        // rate() owns gear math. Keep the combatants when it returns nothing.
        let players = if rated.is_empty() {
            fight
                .players
                .iter()
                .map(|player| player_from_combatant(player, &summary.gear, fight.seconds))
                .collect()
        } else {
            rated.into_iter().map(player_from_rated).collect()
        };
        drafts.push(DraftFight {
            zone: fight.zone.clone(),
            next_raid: summary.next_raid.clone(),
            seconds: fight.seconds,
            players,
        });
    }
    drafts
}

fn player_from_rated(row: raidgate_score::Rated) -> PlayerOut {
    PlayerOut {
        name: row.name,
        realm: row.realm,
        class: row.class_name,
        role: row.role,
        gear_score: row.gear_score.and_then(|score| i32::try_from(score).ok()),
        gear_tier: row.gear_tier,
        damage: as_i64(row.damage),
        healing: as_i64(row.healing),
        overheal: as_i64(row.overheal),
        damage_taken: as_i64(row.damage_taken),
        deaths: i32::try_from(row.deaths).unwrap_or(i32::MAX),
        dps: row.dps,
        hps: row.hps,
        dtps: row.dtps,
        dps_score: row.dps_score,
        heal_score: row.heal_score,
        tank_score: row.tank_score,
        dps_tier: row.dps_tier,
        heal_tier: row.heal_tier,
        tank_tier: row.tank_tier,
        invite: row.invite,
        rubric_reasons: row.reasons,
        analysis: row.analysis,
        spells: spell_outs(&row.spells),
    }
}

fn player_from_combatant(player: &Combatant, gear: &[Gear], seconds: f64) -> PlayerOut {
    PlayerOut {
        name: player.name.clone(),
        realm: player.realm.clone(),
        class: class_for(gear, &player.name),
        role: String::new(),
        gear_score: None,
        gear_tier: String::new(),
        damage: as_i64(player.damage),
        healing: as_i64(player.healing),
        overheal: as_i64(player.overheal),
        damage_taken: as_i64(player.damage_taken),
        deaths: i32::try_from(player.deaths).unwrap_or(i32::MAX),
        dps: per_second(player.damage, seconds),
        hps: per_second(player.healing, seconds),
        dtps: per_second(player.damage_taken, seconds),
        dps_score: 0.0,
        heal_score: 0.0,
        tank_score: 0.0,
        dps_tier: String::new(),
        heal_tier: String::new(),
        tank_tier: String::new(),
        invite: String::new(),
        rubric_reasons: Vec::new(),
        analysis: Vec::new(),
        spells: spell_outs(&player.spells),
    }
}

fn class_for(gear: &[Gear], name: &str) -> String {
    gear.iter()
        .find(|item| item.name == name)
        .map(|item| item.class_name.clone())
        .unwrap_or_default()
}

fn as_i64(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

fn per_second(total: u64, seconds: f64) -> f64 {
    if seconds > 0.0 {
        total as f64 / seconds
    } else {
        0.0
    }
}

fn unique_violation(err: &tokio_postgres::Error) -> bool {
    err.code() == Some(&tokio_postgres::error::SqlState::UNIQUE_VIOLATION)
}

async fn insert_tx(
    client: &mut Client,
    hash: &str,
    fights: &[DraftFight],
) -> Result<Outcome, StoreError> {
    let tx = client.transaction().await.map_err(StoreError::Postgres)?;
    let existing = tx
        .query_opt("SELECT id FROM rg_fight WHERE body_sha256 = $1", &[&hash])
        .await
        .map_err(StoreError::Postgres)?;
    if let Some(row) = existing {
        return Ok(Outcome::Duplicate(row.get(0)));
    }
    let mut last = None;
    let count = fights.len();
    for (index, fight) in fights.iter().enumerate() {
        let sha = fight_sha(hash, index, count);
        let inserted = tx
            .query_one(
                "INSERT INTO rg_fight (zone, next_raid, seconds, body_sha256) VALUES ($1, $2, $3, $4) RETURNING id",
                &[&fight.zone, &fight.next_raid, &fight.seconds, &sha],
            )
            .await;
        let row = match inserted {
            Ok(row) => row,
            Err(err) if unique_violation(&err) => return Err(StoreError::Unique),
            Err(err) => return Err(StoreError::Postgres(err)),
        };
        let fight_id: i64 = row.get(0);
        for player in &fight.players {
            insert_row(&tx, fight_id, player).await?;
        }
        last = Some(FightOut {
            id: fight_id,
            zone: fight.zone.clone(),
            next_raid: fight.next_raid.clone(),
            seconds: fight.seconds,
            duplicate: false,
            players: fight.players.clone(),
            body_sha256: sha,
        });
    }
    let fight = last.expect("at least one fight");
    match tx.commit().await {
        Ok(()) => Ok(Outcome::Created(fight)),
        Err(err) if unique_violation(&err) => Err(StoreError::Unique),
        Err(err) => Err(StoreError::Postgres(err)),
    }
}

async fn insert_row(
    tx: &tokio_postgres::Transaction<'_>,
    fight_id: i64,
    player: &PlayerOut,
) -> Result<(), StoreError> {
    let reasons = Value::Array(
        player
            .rubric_reasons
            .iter()
            .cloned()
            .map(Value::String)
            .collect(),
    );
    let analysis = Value::Array(player.analysis.iter().cloned().map(Value::String).collect());
    let spells = spells_value(&player.spells);
    let params: [&(dyn ToSql + Sync); 25] = [
        &fight_id,
        &player.name,
        &player.realm,
        &player.class,
        &player.role,
        &player.gear_score,
        &player.gear_tier,
        &player.damage,
        &player.healing,
        &player.overheal,
        &player.damage_taken,
        &player.deaths,
        &player.dps,
        &player.hps,
        &player.dtps,
        &player.dps_score,
        &player.heal_score,
        &player.tank_score,
        &player.dps_tier,
        &player.heal_tier,
        &player.tank_tier,
        &player.invite,
        &reasons,
        &analysis,
        &spells,
    ];
    tx.execute(INSERT_ROW, &params)
        .await
        .map_err(StoreError::Postgres)?;
    Ok(())
}

async fn duplicate_of(client: &Client, hash: &str) -> Result<Outcome, StoreError> {
    let row = client
        .query_opt("SELECT id FROM rg_fight WHERE body_sha256 = $1", &[&hash])
        .await
        .map_err(StoreError::Postgres)?;
    match row {
        Some(row) => Ok(Outcome::Duplicate(row.get(0))),
        None => Err(StoreError::Missing),
    }
}

async fn pg_latest(client: &Client) -> Result<Option<FightOut>, StoreError> {
    let rows = client
        .query(
            "SELECT id, COALESCE(zone, ''), COALESCE(next_raid, ''), COALESCE(seconds, 0), COALESCE(body_sha256, '') FROM rg_fight",
            &[] as &[&(dyn ToSql + Sync)],
        )
        .await
        .map_err(StoreError::Postgres)?;
    let heads: Vec<FightHead> = rows
        .iter()
        .map(|row| FightHead {
            id: row.get(0),
            zone: row.get(1),
            next_raid: row.get(2),
            seconds: row.get(3),
            sha: row.get(4),
        })
        .collect();
    let heads = instance_fights(&heads);
    let Some(chosen) = choose_latest(&heads) else {
        return Ok(None);
    };
    let id = chosen.id;
    let zone = chosen.zone.clone();
    let next_raid = chosen.next_raid.clone();
    let seconds = chosen.seconds;
    let sha = chosen.sha.clone();
    let players = load_fight_rows(client, id).await?;
    Ok(Some(FightOut {
        id,
        zone,
        next_raid,
        seconds,
        duplicate: false,
        players,
        body_sha256: sha,
    }))
}

async fn pg_run(client: &Client) -> Result<Option<RunOut>, StoreError> {
    let rows = client
        .query(
            "SELECT id, COALESCE(zone, ''), COALESCE(next_raid, ''), COALESCE(seconds, 0), COALESCE(body_sha256, '') FROM rg_fight",
            &[] as &[&(dyn ToSql + Sync)],
        )
        .await
        .map_err(StoreError::Postgres)?;
    let heads: Vec<FightHead> = rows
        .iter()
        .map(|row| FightHead {
            id: row.get(0),
            zone: row.get(1),
            next_raid: row.get(2),
            seconds: row.get(3),
            sha: row.get(4),
        })
        .collect();
    let heads = instance_fights(&heads);
    let batch = named_run(&heads);
    if batch.is_empty() {
        return Ok(None);
    }
    let mut fights = Vec::with_capacity(batch.len());
    for head in batch {
        fights.push(FightOut {
            id: head.id,
            zone: head.zone.clone(),
            next_raid: head.next_raid.clone(),
            seconds: head.seconds,
            duplicate: false,
            players: load_fight_rows(client, head.id).await?,
            body_sha256: head.sha.clone(),
        });
    }
    Ok(Some(run_from(fights)))
}

async fn load_fight_rows(client: &Client, fight_id: i64) -> Result<Vec<PlayerOut>, StoreError> {
    let sql = format!("SELECT {PLAYER_COLUMNS} FROM rg_row WHERE fight_id = $1 ORDER BY id");
    let rows = client
        .query(&sql, &[&fight_id])
        .await
        .map_err(StoreError::Postgres)?;
    Ok(rows.iter().map(player_from_row).collect())
}

async fn pg_players(client: &Client) -> Result<Vec<PlayerOut>, StoreError> {
    let sql = format!(
        "SELECT DISTINCT ON (name) {PLAYER_COLUMNS} FROM rg_row \
         WHERE fight_id IN (SELECT id FROM rg_fight WHERE btrim(COALESCE(zone, '')) <> '') \
         ORDER BY name, id DESC"
    );
    let rows = client
        .query(&sql, &[] as &[&(dyn ToSql + Sync)])
        .await
        .map_err(StoreError::Postgres)?;
    Ok(rows.iter().map(player_from_row).collect())
}

fn player_from_row(row: &tokio_postgres::Row) -> PlayerOut {
    let reasons: Option<Value> = row.get("reasons");
    PlayerOut {
        name: text_col(row, "name"),
        realm: text_col(row, "realm"),
        class: text_col(row, "class_name"),
        role: text_col(row, "role"),
        gear_score: row.get("gear_score"),
        gear_tier: text_col(row, "gear_tier"),
        damage: i64_col(row, "damage"),
        healing: i64_col(row, "healing"),
        overheal: i64_col(row, "overheal"),
        damage_taken: i64_col(row, "damage_taken"),
        deaths: i32_col(row, "deaths"),
        dps: f64_col(row, "dps"),
        hps: f64_col(row, "hps"),
        dtps: f64_col(row, "dtps"),
        dps_score: f64_col(row, "dps_score"),
        heal_score: f64_col(row, "heal_score"),
        tank_score: f64_col(row, "tank_score"),
        dps_tier: text_col(row, "dps_tier"),
        heal_tier: text_col(row, "heal_tier"),
        tank_tier: text_col(row, "tank_tier"),
        invite: text_col(row, "invite"),
        rubric_reasons: reasons.map(reason_strings).unwrap_or_default(),
        analysis: row
            .try_get::<_, Option<Value>>("analysis")
            .ok()
            .flatten()
            .map(reason_strings)
            .unwrap_or_default(),
        spells: row
            .try_get::<_, Option<Value>>("spells")
            .ok()
            .flatten()
            .map(spells_from_value)
            .unwrap_or_default(),
    }
}

fn spell_outs(spells: &[raidgate_model::Spell]) -> Vec<SpellOut> {
    let mut rows: Vec<SpellOut> = spells
        .iter()
        .filter(|spell| spell.amount > 0 && !spell.name.is_empty())
        .map(|spell| SpellOut {
            name: spell.name.clone(),
            amount: as_i64(spell.amount),
            kind: match spell.kind {
                raidgate_model::SpellKind::Damage => "damage".to_string(),
                raidgate_model::SpellKind::Heal => "heal".to_string(),
            },
        })
        .collect();
    rows.sort_by(|left, right| {
        right
            .amount
            .cmp(&left.amount)
            .then(left.name.cmp(&right.name))
    });
    rows.truncate(16);
    rows
}

fn spells_value(spells: &[SpellOut]) -> Value {
    Value::Array(
        spells
            .iter()
            .map(|spell| {
                json!({
                    "name": spell.name,
                    "amount": spell.amount,
                    "kind": spell.kind,
                })
            })
            .collect(),
    )
}

fn spells_from_value(value: Value) -> Vec<SpellOut> {
    let Value::Array(items) = value else {
        return Vec::new();
    };
    items
        .into_iter()
        .filter_map(|item| {
            let name = item.get("name")?.as_str()?.to_string();
            let amount = item.get("amount")?.as_i64()?;
            let kind = item.get("kind")?.as_str()?.to_string();
            if name.is_empty() || amount <= 0 {
                return None;
            }
            Some(SpellOut { name, amount, kind })
        })
        .collect()
}

fn text_col(row: &tokio_postgres::Row, column: &str) -> String {
    row.get::<_, Option<String>>(column).unwrap_or_default()
}

fn i64_col(row: &tokio_postgres::Row, column: &str) -> i64 {
    row.get::<_, Option<i64>>(column).unwrap_or(0)
}

fn i32_col(row: &tokio_postgres::Row, column: &str) -> i32 {
    row.get::<_, Option<i32>>(column).unwrap_or(0)
}

fn f64_col(row: &tokio_postgres::Row, column: &str) -> f64 {
    row.get::<_, Option<f64>>(column).unwrap_or(0.0)
}

fn reason_strings(value: Value) -> Vec<String> {
    match value {
        Value::Array(items) => items
            .into_iter()
            .filter_map(|item| item.as_str().map(ToOwned::to_owned))
            .collect(),
        Value::String(text) => vec![text],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::Request as HttpRequest;
    use tower::Service;
    use tower::ServiceExt;

    fn test_app() -> Router {
        router(AppState {
            token: "secret".to_string(),
            store: Store::memory(),
        })
    }

    async fn send(app: Router, request: HttpRequest<Body>) -> Response {
        let mut make = app.into_make_service();
        let service = ServiceExt::<SocketAddr>::ready(&mut make)
            .await
            .expect("make service")
            .call(SocketAddr::from(([127, 0, 0, 1], 0)))
            .await
            .expect("service");
        service.oneshot(request).await.expect("response")
    }

    async fn body_json(response: Response) -> Value {
        let bytes = axum::body::to_bytes(response.into_body(), BODY_LIMIT)
            .await
            .expect("body");
        serde_json::from_slice(&bytes).expect("json")
    }

    fn post_summary(token: Option<&str>, body: &str) -> HttpRequest<Body> {
        let mut builder = HttpRequest::builder().method("POST").uri("/api/v1/fights");
        if let Some(token) = token {
            builder = builder.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        builder.body(Body::from(body.to_string())).unwrap()
    }

    fn get(uri: &str) -> HttpRequest<Body> {
        HttpRequest::builder().uri(uri).body(Body::empty()).unwrap()
    }

    fn tiny_summary() -> &'static str {
        r#"{"next_raid":"deeps","fights":[{"zone":"Barrow Deeps","seconds":20,"players":[{"name":"Alden","realm":"Doomhowl","damage":2000,"healing":100,"overheal":5,"damage_taken":50,"deaths":1,"spells":[]}]}],"gear":[{"name":"Alden","realm":"Doomhowl","class_name":"Mage","items":[]}]}"#
    }

    #[tokio::test]
    async fn post_without_token_is_unauthorized() {
        let response = send(test_app(), post_summary(None, tiny_summary())).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn post_with_wrong_token_is_unauthorized() {
        let response = send(test_app(), post_summary(Some("nope"), tiny_summary())).await;
        assert_eq!(response.status(), StatusCode::UNAUTHORIZED);
    }

    #[tokio::test]
    async fn post_empty_summary_is_bad_request() {
        let app = test_app();
        let empty = r#"{"next_raid":"deeps","fights":[],"gear":[]}"#;
        let response = send(app.clone(), post_summary(Some("secret"), empty)).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);

        let no_players = r#"{"next_raid":"deeps","fights":[{"zone":"Empty","seconds":1,"players":[]}],"gear":[]}"#;
        let response = send(app, post_summary(Some("secret"), no_players)).await;
        assert_eq!(response.status(), StatusCode::BAD_REQUEST);
    }

    #[tokio::test]
    async fn post_latest_and_duplicate() {
        let app = test_app();
        let posted = send(app.clone(), post_summary(Some("secret"), tiny_summary())).await;
        assert_eq!(posted.status(), StatusCode::OK);
        let posted = body_json(posted).await;
        assert_eq!(posted["duplicate"], false);
        assert_eq!(posted["nextRaid"], "deeps");
        assert_eq!(posted["zone"], "Barrow Deeps");
        assert_eq!(posted["players"][0]["name"], "Alden");
        assert_eq!(posted["players"][0]["class"], "Mage");
        assert!(posted["players"][0]["analysis"].is_array());
        assert!(posted["players"][0]["spells"].is_array());
        let id = posted["id"].clone();

        let latest = send(app.clone(), get("/api/v1/fights/latest")).await;
        assert_eq!(latest.status(), StatusCode::OK);
        let latest = body_json(latest).await;
        assert_eq!(latest["id"], id);
        assert_eq!(latest["players"][0]["name"], "Alden");
        assert_eq!(latest["players"][0]["realm"], "Doomhowl");

        let people = send(app.clone(), get("/api/v1/players")).await;
        assert_eq!(people.status(), StatusCode::OK);
        let people = body_json(people).await;
        assert_eq!(people["players"][0]["name"], "Alden");

        let again = send(app.clone(), post_summary(Some("secret"), tiny_summary())).await;
        assert_eq!(again.status(), StatusCode::OK);
        let again = body_json(again).await;
        assert_eq!(again["duplicate"], true);
        assert_eq!(again["id"], id);
        assert!(again.get("players").is_none());

        let latest = send(app, get("/api/v1/fights/latest")).await;
        let latest = body_json(latest).await;
        assert_eq!(latest["id"], id);
        assert_eq!(latest["players"].as_array().map(Vec::len), Some(1));
    }

    #[tokio::test]
    async fn index_and_script_load_without_a_token() {
        let app = test_app();
        let index = send(app.clone(), get("/")).await;
        assert_eq!(index.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(index.into_body(), BODY_LIMIT)
            .await
            .unwrap();
        let html = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(html.contains(
            "No fight has been sent yet. Zone in with the group and the log will arrive after combat stops."
        ));
        assert!(html.contains("RaidGate"));
        assert!(html.contains("WoW Forever · 1.2"));
        assert!(html.contains("This run"));

        let script = send(app.clone(), get("/app.js")).await;
        assert_eq!(script.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(script.into_body(), BODY_LIMIT)
            .await
            .unwrap();
        let script = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(script.contains("/api/v1/fights/latest"));
        assert!(script.contains("/api/v1/runs/latest"));
        assert!(script.contains("/api/v1/players"));
        assert!(script.contains("not a raid"));

        let charts = send(app, get("/charts.js")).await;
        assert_eq!(charts.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(charts.into_body(), BODY_LIMIT)
            .await
            .unwrap();
        let charts = String::from_utf8(bytes.to_vec()).unwrap();
        assert!(charts.contains("RaidGateCharts"));
    }

    fn digest(byte: u8) -> String {
        format!("{byte:02x}").repeat(32)
    }

    fn head(id: i64, zone: &str, sha: &str) -> FightHead {
        FightHead {
            id,
            zone: zone.to_string(),
            next_raid: "deeps".to_string(),
            seconds: 1.0,
            sha: sha.to_string(),
        }
    }

    #[test]
    fn latest_choice_uses_the_batch_hash_prefix() {
        let raid = digest(1);
        let other = digest(2);

        let trailing = vec![
            head(1, "Molten Core", &other),
            head(2, "Barrow Deeps", &format!("{raid}#0")),
            head(3, "", &raid),
        ];
        assert_eq!(choose_latest(&trailing).unwrap().id, 2);
        assert_eq!(choose_latest(&trailing).unwrap().zone, "Barrow Deeps");

        let named_newer = vec![
            head(1, "", &format!("{raid}#0")),
            head(2, "Barrow Deeps", &format!("{raid}#1")),
            head(3, "  ", &raid),
        ];
        assert_eq!(choose_latest(&named_newer).unwrap().id, 2);

        let all_empty = vec![head(1, "", &format!("{raid}#0")), head(2, "   ", &raid)];
        assert_eq!(choose_latest(&all_empty).unwrap().id, 2);

        let separate_world = vec![head(1, "Barrow Deeps", &raid), head(2, "", &other)];
        assert_eq!(choose_latest(&separate_world).unwrap().id, 2);

        let unsafe_hash = vec![head(1, "Barrow Deeps", "not-a-digest"), head(2, "", "")];
        assert_eq!(choose_latest(&unsafe_hash).unwrap().id, 1);

        let batch = batch_of(&trailing);
        assert_eq!(batch.len(), 2);
        assert_eq!(batch[0].id, 2);
        assert_eq!(batch[1].id, 3);
    }

    #[tokio::test]
    async fn run_returns_the_batch_in_order() {
        let app = test_app();
        let missing = send(app.clone(), get("/api/v1/runs/latest")).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND);

        let body = r#"{"next_raid":"deeps","fights":[{"zone":"Cinder","seconds":41,"players":[{"name":"Aludra","realm":"Vashai","damage":9000,"healing":0,"overheal":0,"damage_taken":4000,"deaths":0,"spells":[]}]},{"zone":"","seconds":30,"players":[{"name":"Aludra","realm":"Vashai","damage":100,"healing":0,"overheal":0,"damage_taken":0,"deaths":0,"spells":[]}]},{"zone":"Nanaya","seconds":51,"players":[{"name":"Storm","realm":"Shadowbane","damage":80,"healing":8000,"overheal":100,"damage_taken":200,"deaths":0,"spells":[]}]}],"gear":[]}"#;
        assert_eq!(
            send(app.clone(), post_summary(Some("secret"), body))
                .await
                .status(),
            StatusCode::OK
        );
        let run = body_json(send(app.clone(), get("/api/v1/runs/latest")).await).await;
        assert_eq!(run["nextRaid"], "deeps");
        let fights = run["fights"].as_array().unwrap();
        assert_eq!(fights.len(), 3);
        assert_eq!(fights[0]["zone"], "Cinder");
        assert_eq!(fights[1]["zone"], "");
        assert_eq!(fights[2]["zone"], "Nanaya");
        assert!(fights[2].get("bodySha256").is_none());
        let latest = body_json(send(app, get("/api/v1/fights/latest")).await).await;
        assert_eq!(latest["zone"], "Nanaya");
    }

    #[tokio::test]
    async fn run_keeps_the_last_named_batch() {
        let app = test_app();
        let raid = r#"{"next_raid":"deeps","fights":[{"zone":"Cinder","seconds":41,"players":[{"name":"Aludra","realm":"Vashai","damage":9000,"healing":0,"overheal":0,"damage_taken":4000,"deaths":0,"spells":[]}]}],"gear":[]}"#;
        let world = r#"{"next_raid":"deeps","fights":[{"zone":"","seconds":9,"players":[{"name":"Scout","realm":"Vashai","damage":40,"healing":0,"overheal":0,"damage_taken":0,"deaths":0,"spells":[]}]}],"gear":[]}"#;
        assert_eq!(
            send(app.clone(), post_summary(Some("secret"), raid))
                .await
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            send(app.clone(), post_summary(Some("secret"), world))
                .await
                .status(),
            StatusCode::OK
        );
        let run = body_json(send(app.clone(), get("/api/v1/runs/latest")).await).await;
        assert_eq!(run["fights"][0]["zone"], "Cinder");
        assert_eq!(run["fights"][0]["players"][0]["name"], "Aludra");
        let latest = body_json(send(app.clone(), get("/api/v1/fights/latest")).await).await;
        assert_eq!(latest["zone"], "Cinder");
        assert_eq!(latest["players"][0]["name"], "Aludra");
        let people = body_json(send(app, get("/api/v1/players")).await).await;
        let names: Vec<&str> = people["players"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|player| player["name"].as_str())
            .collect();
        assert!(names.contains(&"Aludra"));
        assert!(!names.contains(&"Scout"));
    }

    #[tokio::test]
    async fn latest_skips_empty_zone_scrap_in_the_same_batch() {
        let app = test_app();
        let body = r#"{"next_raid":"deeps","fights":[{"zone":"Barrow Deeps","seconds":20,"players":[{"name":"Alden","realm":"Doomhowl","damage":2000,"healing":100,"overheal":5,"damage_taken":50,"deaths":1,"spells":[]}]},{"zone":"","seconds":4,"players":[{"name":"Storm","realm":"Doomhowl","damage":50,"healing":0,"overheal":0,"damage_taken":0,"deaths":0,"spells":[]}]}],"gear":[]}"#;
        let posted = send(app.clone(), post_summary(Some("secret"), body)).await;
        assert_eq!(posted.status(), StatusCode::OK);
        let posted = body_json(posted).await;
        assert_eq!(posted["zone"], "");

        let latest = send(app.clone(), get("/api/v1/fights/latest")).await;
        assert_eq!(latest.status(), StatusCode::OK);
        let latest = body_json(latest).await;
        assert_eq!(latest["zone"], "Barrow Deeps");
        assert_eq!(latest["players"][0]["name"], "Alden");
        assert_ne!(latest["id"], posted["id"]);
        let people = body_json(send(app.clone(), get("/api/v1/players")).await).await;
        let names: Vec<&str> = people["players"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|player| player["name"].as_str())
            .collect();
        assert_eq!(names, vec!["Alden"]);

        let again = send(app.clone(), post_summary(Some("secret"), body)).await;
        assert_eq!(again.status(), StatusCode::OK);
        let again = body_json(again).await;
        assert_eq!(again["duplicate"], true);
        let latest = body_json(send(app, get("/api/v1/fights/latest")).await).await;
        assert_eq!(latest["zone"], "Barrow Deeps");
        assert_eq!(latest["players"][0]["name"], "Alden");

        let older_scrap = test_app();
        let body = r#"{"next_raid":"deeps","fights":[{"zone":"","seconds":4,"players":[{"name":"Storm","realm":"Doomhowl","damage":50,"healing":0,"overheal":0,"damage_taken":0,"deaths":0,"spells":[]}]},{"zone":"Molten Core","seconds":20,"players":[{"name":"Alden","realm":"Doomhowl","damage":2000,"healing":0,"overheal":0,"damage_taken":0,"deaths":0,"spells":[]}]}],"gear":[]}"#;
        let posted = send(older_scrap.clone(), post_summary(Some("secret"), body)).await;
        assert_eq!(posted.status(), StatusCode::OK);
        let latest = body_json(send(older_scrap, get("/api/v1/fights/latest")).await).await;
        assert_eq!(latest["zone"], "Molten Core");
        assert_eq!(latest["players"][0]["name"], "Alden");

        let world_only = test_app();
        let raid = r#"{"next_raid":"deeps","fights":[{"zone":"Barrow Deeps","seconds":20,"players":[{"name":"Alden","realm":"Doomhowl","damage":2000,"healing":0,"overheal":0,"damage_taken":0,"deaths":0,"spells":[]}]}],"gear":[]}"#;
        let world = r#"{"next_raid":"deeps","fights":[{"zone":"","seconds":3,"players":[{"name":"Older","realm":"Doomhowl","damage":10,"healing":0,"overheal":0,"damage_taken":0,"deaths":0,"spells":[]}]},{"zone":" ","seconds":4,"players":[{"name":"Newer","realm":"Doomhowl","damage":10,"healing":0,"overheal":0,"damage_taken":0,"deaths":0,"spells":[]}]}],"gear":[]}"#;
        assert_eq!(
            send(world_only.clone(), post_summary(Some("secret"), raid))
                .await
                .status(),
            StatusCode::OK
        );
        assert_eq!(
            send(world_only.clone(), post_summary(Some("secret"), world))
                .await
                .status(),
            StatusCode::OK
        );
        let latest = body_json(send(world_only.clone(), get("/api/v1/fights/latest")).await).await;
        assert_eq!(latest["zone"], "Barrow Deeps");
        assert_eq!(latest["players"][0]["name"], "Alden");
        let people = body_json(send(world_only, get("/api/v1/players")).await).await;
        let names: Vec<&str> = people["players"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|player| player["name"].as_str())
            .collect();
        assert_eq!(names, vec!["Alden"]);
    }

    #[tokio::test]
    async fn spell_breakdown_is_returned() {
        let app = test_app();
        let body = r#"{"next_raid":"deeps","fights":[{"zone":"Cinder","seconds":10,"players":[{"name":"Aludra","realm":"Vashai","damage":100,"healing":40,"overheal":10,"damage_taken":5,"deaths":0,"spells":[{"name":"Shield Slam","amount":70,"kind":"damage"},{"name":"Heroic Strike","amount":30,"kind":"damage"},{"name":"Flash of Light","amount":40,"kind":"heal"}]}]}],"gear":[]}"#;
        let posted = body_json(send(app, post_summary(Some("secret"), body)).await).await;
        let spells = posted["players"][0]["spells"].as_array().unwrap();
        assert_eq!(spells[0]["name"], "Shield Slam");
        assert_eq!(spells[0]["amount"], 70);
        assert_eq!(spells[0]["kind"], "damage");
        assert_eq!(spells.len(), 3);
    }

    #[tokio::test]
    async fn get_without_token_is_not_unauthorized() {
        let app = test_app();
        let latest = send(app.clone(), get("/api/v1/fights/latest")).await;
        assert_ne!(latest.status(), StatusCode::UNAUTHORIZED);
        let players = send(app, get("/api/v1/players")).await;
        assert_eq!(players.status(), StatusCode::OK);
    }
}
