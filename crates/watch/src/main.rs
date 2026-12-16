//! Tail the Forever combat log and post a summary. The raw log stays on disk.

use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use raidgate_model::{Fight, Gear, GearItem, Summary};
use raidgate_parse::Parser;
use sha2::{Digest, Sha256};

/// Cloudflare answers 403 when this header is missing or is a generic agent.
const USER_AGENT: &str = "RaidGate/1.0";
const DEFAULT_ROOT: &str =
    "/mnt/nvmer0/Games/battlenet/drive_c/Program Files (x86)/World of Warcraft/_forever_";
const DEFAULT_SERVER: &str = "https://raidgate.appnest.cc";
const BUSY_POLL: Duration = Duration::from_secs(5);
const IDLE_POLL: Duration = Duration::from_secs(20);
const RESCAN: Duration = Duration::from_secs(30);
const QUIET: Duration = Duration::from_secs(15);
const READ_CHUNK: u64 = 1024 * 1024;

struct HttpRequest {
    method: String,
    url: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

struct Watcher {
    root: PathBuf,
    server: String,
    token: String,
    agent: ureq::Agent,
    log_path: Option<PathBuf>,
    offset: u64,
    parser: Parser,
    fights: Vec<Fight>,
    carry: Vec<u8>,
    seen_size: Option<u64>,
    quiet_since: Option<Instant>,
    flushed: bool,
    last_hash: Option<String>,
    last_scan: Option<Instant>,
    busy: bool,
}

fn main() {
    let once = std::env::args().skip(1).any(|arg| arg == "--once");
    let token = match std::env::var("RAIDGATE_TOKEN") {
        Ok(token) if !token.is_empty() => token,
        _ => {
            eprintln!("RAIDGATE_TOKEN is not set");
            std::process::exit(1);
        }
    };
    let mut watcher = Watcher::new(game_root(), server_base(), token);
    if once {
        std::process::exit(watcher.poll(true));
    }
    loop {
        // Sleep 20s when the log is still. Sleep 5s only while new bytes arrive.
        let _ = watcher.poll(false);
        let wait = if watcher.busy { BUSY_POLL } else { IDLE_POLL };
        std::thread::sleep(wait);
    }
}

fn game_root() -> PathBuf {
    match std::env::var("RAIDGATE_WOW") {
        Ok(value) if !value.trim().is_empty() => PathBuf::from(value.trim()),
        _ => PathBuf::from(DEFAULT_ROOT),
    }
}

fn server_base() -> String {
    match std::env::var("RAIDGATE_SERVER") {
        Ok(value) if !value.trim().is_empty() => value.trim().to_string(),
        _ => DEFAULT_SERVER.to_string(),
    }
}

fn http_agent() -> ureq::Agent {
    ureq::AgentBuilder::new()
        .redirects(2)
        .timeout(Duration::from_secs(60))
        .timeout_connect(Duration::from_secs(15))
        .user_agent(USER_AGENT)
        .build()
}

impl Watcher {
    fn new(root: PathBuf, server: String, token: String) -> Self {
        Self {
            root,
            server,
            token,
            agent: http_agent(),
            log_path: None,
            offset: 0,
            parser: Parser::new(),
            fights: Vec::new(),
            carry: Vec::new(),
            seen_size: None,
            quiet_since: None,
            flushed: false,
            last_hash: None,
            last_scan: None,
            busy: false,
        }
    }

    fn reset_log(&mut self, path: Option<PathBuf>, start_at_end: bool) {
        self.log_path = path;
        self.offset = 0;
        self.parser = Parser::new();
        self.fights.clear();
        self.carry.clear();
        self.seen_size = None;
        self.quiet_since = None;
        self.flushed = false;
        if start_at_end {
            if let Some(path) = &self.log_path {
                if let Ok(meta) = fs::metadata(path) {
                    self.offset = meta.len();
                    self.seen_size = Some(self.offset);
                }
            }
        }
    }

    /// One poll. `force_quiet` is the `--once` path: the file is already quiet.
    /// Returns 0 when the post succeeded or there was nothing new.
    fn poll(&mut self, force_quiet: bool) -> i32 {
        self.busy = false;
        let due = self
            .last_scan
            .map(|start| start.elapsed() >= RESCAN)
            .unwrap_or(true);
        if due || self.log_path.is_none() {
            let path = newest_log(&self.root);
            self.last_scan = Some(Instant::now());
            if path != self.log_path {
                // The running watcher starts at the end. --once reads the file.
                self.reset_log(path, !force_quiet);
            }
        }
        let Some(path) = self.log_path.clone() else {
            return 0;
        };
        let len = match fs::metadata(&path) {
            Ok(meta) => meta.len(),
            Err(_) => return 0,
        };
        if self.seen_size != Some(len) {
            self.busy = true;
            self.quiet_since = Some(Instant::now());
            self.flushed = false;
            if let Err(err) = self.read_new(&path) {
                eprintln!("watch failed: {err}");
            }
            self.seen_size = Some(self.offset);
        }
        let quiet = force_quiet
            || self
                .quiet_since
                .map(|start| start.elapsed() >= QUIET)
                .unwrap_or(false);
        if !quiet {
            return 0;
        }
        if !self.flushed {
            // push already returned completed fights. finish flushes the tail once.
            self.flush_carry();
            let extra = self.parser.finish();
            self.fights.extend(extra);
            self.flushed = true;
        }
        if !self.fights.iter().any(post_fight) {
            return 0;
        }
        self.upload()
    }

    fn read_new(&mut self, path: &Path) -> std::io::Result<()> {
        let mut file = File::open(path)?;
        let len = file.metadata()?.len();
        if len < self.offset {
            self.offset = 0;
            self.parser = Parser::new();
            self.fights.clear();
            self.carry.clear();
            self.flushed = false;
        }
        if len == self.offset {
            return Ok(());
        }
        file.seek(SeekFrom::Start(self.offset))?;
        let mut remaining = len - self.offset;
        while remaining > 0 {
            let want = remaining.min(READ_CHUNK) as usize;
            let mut buf = vec![0u8; want];
            file.read_exact(&mut buf)?;
            self.offset += want as u64;
            remaining -= want as u64;
            let text = decode_chunk(&mut self.carry, &buf);
            if !text.is_empty() {
                self.fights.extend(self.parser.push(&text));
            }
        }
        Ok(())
    }

    fn flush_carry(&mut self) {
        if self.carry.is_empty() {
            return;
        }
        let text = String::from_utf8_lossy(&self.carry).into_owned();
        self.carry.clear();
        if !text.is_empty() {
            self.fights.extend(self.parser.push(&text));
        }
    }

    fn upload(&mut self) -> i32 {
        let (next_raid, gear) = load_gear(&self.root);
        // Named fights and world fights with two damagers go out in one summary.
        let summary = Summary {
            next_raid,
            fights: fights_with_players(&self.fights),
            gear,
        };
        if summary.fights.is_empty() {
            return 0;
        }
        let body = match serde_json::to_vec(&summary) {
            Ok(body) => body,
            Err(_) => {
                eprintln!("upload failed: bad summary");
                return 1;
            }
        };
        let hash = sha256_hex(&body);
        if self.last_hash.as_deref() == Some(hash.as_str()) {
            return 0;
        }
        let request = build_post(&self.server, &self.token, &body);
        match send_request(&self.agent, &request) {
            Ok(200) => {
                self.last_hash = Some(hash);
                // The next quiet period must not insert these pulls again.
                self.fights.clear();
                println!("uploaded");
                0
            }
            Ok(status) => {
                eprintln!("upload failed: HTTP {status}");
                1
            }
            Err(()) => {
                eprintln!("upload failed: network");
                1
            }
        }
    }
}

fn build_post(server: &str, token: &str, body: &[u8]) -> HttpRequest {
    let base = server.trim_end_matches('/');
    let token: String = token.chars().filter(|c| *c != '\r' && *c != '\n').collect();
    HttpRequest {
        method: "POST".to_string(),
        url: format!("{base}/api/v1/fights"),
        headers: vec![
            ("User-Agent".to_string(), USER_AGENT.to_string()),
            ("Authorization".to_string(), format!("Bearer {token}")),
            ("Content-Type".to_string(), "application/json".to_string()),
        ],
        body: body.to_vec(),
    }
}

fn send_request(agent: &ureq::Agent, request: &HttpRequest) -> Result<u16, ()> {
    let mut call = agent.request(&request.method, &request.url);
    for (name, value) in &request.headers {
        call = call.set(name, value);
    }
    match call.send_bytes(&request.body) {
        Ok(response) => {
            let status = response.status();
            discard_body(response);
            Ok(status)
        }
        Err(ureq::Error::Status(status, response)) => {
            discard_body(response);
            Ok(status)
        }
        Err(_) => Err(()),
    }
}

fn discard_body(response: ureq::Response) {
    let mut reader = response.into_reader().take(64 * 1024);
    let _ = std::io::copy(&mut reader, &mut std::io::sink());
}

fn sha256_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = Sha256::digest(bytes);
    let mut out = String::with_capacity(digest.len() * 2);
    for byte in digest {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

fn is_log_name(name: &str) -> bool {
    name == "WoWCombatLog.txt" || (name.starts_with("WoWCombatLog-") && name.ends_with(".txt"))
}

fn newest_log(root: &Path) -> Option<PathBuf> {
    let mut best: Option<(SystemTime, PathBuf)> = None;
    let entries = fs::read_dir(root.join("Logs")).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !is_log_name(name) {
            continue;
        }
        let path = entry.path();
        let mtime = entry
            .metadata()
            .and_then(|meta| meta.modified())
            .unwrap_or(SystemTime::UNIX_EPOCH);
        consider(&mut best, mtime, path);
    }
    best.map(|(_, path)| path)
}

fn newest_saved(root: &Path) -> Option<PathBuf> {
    let mut best: Option<(SystemTime, PathBuf)> = None;
    walk_saved(&root.join("WTF"), &mut best);
    best.map(|(_, path)| path)
}

fn walk_saved(dir: &Path, best: &mut Option<(SystemTime, PathBuf)>) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let file_type = match entry.file_type() {
            Ok(file_type) => file_type,
            Err(_) => continue,
        };
        if file_type.is_symlink() {
            continue;
        }
        if !file_type.is_dir() {
            continue;
        }
        let path = entry.path();
        if entry.file_name() == "SavedVariables" {
            consider_saved(&path.join("RaidGate.lua"), best);
        }
        walk_saved(&path, best);
    }
}

fn consider_saved(path: &Path, best: &mut Option<(SystemTime, PathBuf)>) {
    let meta = match fs::metadata(path) {
        Ok(meta) if meta.is_file() => meta,
        _ => return,
    };
    let mtime = meta.modified().unwrap_or(SystemTime::UNIX_EPOCH);
    consider(best, mtime, path.to_path_buf());
}

fn consider(best: &mut Option<(SystemTime, PathBuf)>, mtime: SystemTime, path: PathBuf) {
    let replace = match best {
        None => true,
        Some((best_mtime, best_path)) => {
            mtime > *best_mtime || (mtime == *best_mtime && path > *best_path)
        }
    };
    if replace {
        *best = Some((mtime, path));
    }
}

fn fights_with_players(fights: &[Fight]) -> Vec<Fight> {
    fights
        .iter()
        .filter(|fight| post_fight(fight))
        .cloned()
        .collect()
}

/// Drop a fight with an empty zone and fewer than two players who dealt damage.
/// A named fight stays when it has a player. A world fight stays at two damagers.
fn post_fight(fight: &Fight) -> bool {
    if fight.zone.is_empty() {
        fight
            .players
            .iter()
            .filter(|player| player.damage > 0)
            .count()
            >= 2
    } else {
        !fight.players.is_empty()
    }
}

fn load_gear(root: &Path) -> (String, Vec<Gear>) {
    let Some(path) = newest_saved(root) else {
        return ("deeps".to_string(), Vec::new());
    };
    let Ok(bytes) = fs::read(&path) else {
        return ("deeps".to_string(), Vec::new());
    };
    saved_state(&String::from_utf8_lossy(&bytes))
}

fn saved_state(text: &str) -> (String, Vec<Gear>) {
    let Some(json) = extract_saved_json(text) else {
        return ("deeps".to_string(), Vec::new());
    };
    let Ok(value) = serde_json::from_str::<serde_json::Value>(&json) else {
        return ("deeps".to_string(), Vec::new());
    };
    let next_raid = value
        .get("nextRaid")
        .or_else(|| value.get("next_raid"))
        .and_then(|item| item.as_str())
        .map(str::trim)
        .filter(|item| !item.is_empty())
        .unwrap_or("deeps")
        .to_string();
    let mut gear = Vec::new();
    if let Some(players) = value.get("players") {
        collect_players(players, &mut gear);
    }
    gear.sort_by(|left, right| {
        left.name
            .cmp(&right.name)
            .then(left.realm.cmp(&right.realm))
            .then(left.class_name.cmp(&right.class_name))
    });
    (next_raid, gear)
}

fn collect_players(players: &serde_json::Value, gear: &mut Vec<Gear>) {
    if let Some(map) = players.as_object() {
        for (key, player) in map {
            if let Some(row) = gear_from_player(key, player) {
                gear.push(row);
            }
        }
        return;
    }
    if let Some(list) = players.as_array() {
        for player in list {
            let key = player
                .get("name")
                .and_then(|item| item.as_str())
                .unwrap_or("");
            if let Some(row) = gear_from_player(key, player) {
                gear.push(row);
            }
        }
    }
}

fn gear_from_player(key: &str, player: &serde_json::Value) -> Option<Gear> {
    let obj = player.as_object()?;
    let named = obj
        .get("name")
        .and_then(|item| item.as_str())
        .map(str::trim)
        .filter(|item| !item.is_empty());
    let realm_field = obj.get("realm").and_then(|item| item.as_str());
    let (name, realm) = player_identity(key, named, realm_field)?;
    let class_name = obj
        .get("class")
        .and_then(|item| item.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let mut items = Vec::new();
    if let Some(list) = obj.get("items").and_then(|item| item.as_array()) {
        for item in list {
            let Some(row) = item.as_object() else {
                continue;
            };
            items.push(GearItem {
                slot: row.get("slot").and_then(json_u8).unwrap_or(0),
                ilvl: row.get("ilvl").and_then(json_u32).unwrap_or(0),
                quality: row.get("quality").and_then(json_u8).unwrap_or(0),
                equip_loc: row
                    .get("equipLoc")
                    .or_else(|| row.get("equip_loc"))
                    .and_then(|value| value.as_str())
                    .unwrap_or("")
                    .to_string(),
            });
        }
    }
    Some(Gear {
        name,
        realm,
        class_name,
        items,
    })
}

/// JSON name and realm, with no rewrite. Van on Gogh stays Van on Gogh.
fn player_identity(key: &str, name: Option<&str>, realm: Option<&str>) -> Option<(String, String)> {
    let name = name.unwrap_or(key).trim();
    if name.is_empty() {
        return None;
    }
    Some((name.to_string(), realm.unwrap_or("").trim().to_string()))
}

fn json_u32(value: &serde_json::Value) -> Option<u32> {
    if let Some(number) = value.as_u64() {
        return u32::try_from(number).ok();
    }
    if let Some(number) = value.as_i64() {
        return u32::try_from(number).ok();
    }
    if let Some(number) = value.as_f64() {
        if number.is_finite() && (0.0..u32::MAX as f64).contains(&number) {
            return Some(number.round() as u32);
        }
    }
    if let Some(text) = value.as_str() {
        if let Ok(number) = text.trim().parse::<u32>() {
            return Some(number);
        }
        if let Ok(number) = text.trim().parse::<f64>() {
            if number.is_finite() && number >= 0.0 && number <= u32::MAX as f64 {
                return Some(number.round() as u32);
            }
        }
    }
    None
}

fn json_u8(value: &serde_json::Value) -> Option<u8> {
    json_u32(value).and_then(|number| u8::try_from(number).ok())
}

fn extract_saved_json(text: &str) -> Option<String> {
    if let Some(raw) = lua_string_after(text, "[\"json\"]") {
        return Some(unescape_lua(&raw));
    }
    if let Some(raw) = lua_string_after(text, "['json']") {
        return Some(unescape_lua(&raw));
    }
    lua_string_after(text, "json").map(|raw| unescape_lua(&raw))
}

fn lua_string_after(text: &str, key: &str) -> Option<String> {
    let mut from = 0;
    while let Some(found) = text[from..].find(key) {
        let mut cursor = from + found + key.len();
        let bytes = text.as_bytes();
        while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
            cursor += 1;
        }
        if cursor < bytes.len() && bytes[cursor] == b'=' {
            cursor += 1;
            while cursor < bytes.len() && bytes[cursor].is_ascii_whitespace() {
                cursor += 1;
            }
            if cursor < bytes.len() && bytes[cursor] == b'"' {
                return read_lua_string(&text[cursor + 1..]);
            }
        }
        from += found + key.len();
    }
    None
}

fn read_lua_string(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut raw = String::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' {
            raw.push('\\');
            index += 1;
            if index >= bytes.len() {
                return None;
            }
            raw.push(bytes[index] as char);
            index += 1;
            continue;
        }
        if bytes[index] == b'"' {
            return Some(raw);
        }
        let ch = text[index..].chars().next()?;
        raw.push(ch);
        index += ch.len_utf8();
    }
    None
}

fn unescape_lua(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'\\' {
            let ch = raw[index..].chars().next().unwrap_or('\u{FFFD}');
            out.push(ch);
            index += ch.len_utf8();
            continue;
        }
        index += 1;
        if index >= bytes.len() {
            break;
        }
        match bytes[index] {
            b'\\' => {
                out.push('\\');
                index += 1;
            }
            b'"' => {
                out.push('"');
                index += 1;
            }
            b'\'' => {
                out.push('\'');
                index += 1;
            }
            b'n' => {
                out.push('\n');
                index += 1;
            }
            b'r' => {
                out.push('\r');
                index += 1;
            }
            b't' => {
                out.push('\t');
                index += 1;
            }
            b'a' => {
                out.push('\u{7}');
                index += 1;
            }
            b'b' => {
                out.push('\u{8}');
                index += 1;
            }
            b'f' => {
                out.push('\u{c}');
                index += 1;
            }
            b'v' => {
                out.push('\u{b}');
                index += 1;
            }
            b'\n' => index += 1,
            b'\r' => {
                index += 1;
                if index < bytes.len() && bytes[index] == b'\n' {
                    index += 1;
                }
            }
            b'0'..=b'9' => {
                let mut value: u32 = 0;
                let mut count = 0;
                while index < bytes.len() && count < 3 && bytes[index].is_ascii_digit() {
                    value = value * 10 + u32::from(bytes[index] - b'0');
                    index += 1;
                    count += 1;
                }
                out.push(char::from(value as u8));
            }
            other => {
                out.push(other as char);
                index += 1;
            }
        }
    }
    out
}

fn decode_chunk(carry: &mut Vec<u8>, chunk: &[u8]) -> String {
    carry.extend_from_slice(chunk);
    let mut out = String::new();
    loop {
        match std::str::from_utf8(carry) {
            Ok(text) => {
                out.push_str(text);
                carry.clear();
                break;
            }
            Err(err) => {
                let valid = err.valid_up_to();
                out.push_str(std::str::from_utf8(&carry[..valid]).unwrap_or(""));
                if let Some(bad) = err.error_len() {
                    out.push('\u{FFFD}');
                    let skip = valid + bad;
                    if skip > carry.len() {
                        carry.clear();
                        break;
                    }
                    carry.drain(..skip);
                } else {
                    carry.drain(..valid);
                    break;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let n = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "raidgate-watch-{}-{}-{}",
                std::process::id(),
                n,
                SystemTime::now()
                    .duration_since(SystemTime::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn write_at(path: &Path, body: &str, when: SystemTime) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, body).unwrap();
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(when)
            .unwrap();
    }

    #[test]
    fn newest_dated_log_wins_by_mtime() {
        let dir = TempDir::new();
        let logs = dir.0.join("Logs");
        let base = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        write_at(
            &logs.join("WoWCombatLog-121526_152038.txt"),
            "old dated\n",
            base,
        );
        write_at(
            &logs.join("WoWCombatLog.txt"),
            "plain\n",
            base + Duration::from_secs(10),
        );
        write_at(
            &logs.join("WoWCombatLog-010101_000000.txt"),
            "older name but newer mtime would lose\n",
            base + Duration::from_secs(20),
        );
        write_at(
            &logs.join("notes.txt"),
            "ignore\n",
            base + Duration::from_secs(90),
        );
        write_at(
            &logs.join("WoWCombatLog-999999_999999.txt.bak"),
            "ignore\n",
            base + Duration::from_secs(90),
        );
        let picked = newest_log(&dir.0).unwrap();
        assert_eq!(
            picked.file_name().and_then(|name| name.to_str()),
            Some("WoWCombatLog-010101_000000.txt")
        );

        write_at(
            &logs.join("WoWCombatLog-121526_152038.txt"),
            "newest dated\n",
            base + Duration::from_secs(40),
        );
        let picked = newest_log(&dir.0).unwrap();
        assert_eq!(
            picked.file_name().and_then(|name| name.to_str()),
            Some("WoWCombatLog-121526_152038.txt")
        );
    }

    #[test]
    fn saved_variables_json_string_yields_gear_and_next_raid() {
        let snippet = r#"
RAIDGATE_DB = {
["json"] = "{\"nextRaid\":\"hyjal\",\"players\":{\"Pyra-Nightslayer\":{\"name\":\"Pyra\",\"realm\":\"Nightslayer\",\"class\":\"MAGE\",\"gearScore\":812,\"items\":[{\"slot\":1,\"ilvl\":66,\"quality\":4,\"equipLoc\":\"INVTYPE_HEAD\"},{\"slot\":16,\"ilvl\":72,\"quality\":3,\"equipLoc\":\"INVTYPE_2HWEAPON\"}]},\"Aludra-Nightslayer\":{\"name\":\"Aludra\",\"realm\":\"Nightslayer\",\"class\":\"WARRIOR\",\"gearScore\":900,\"items\":[]}}}",
["updated"] = 1,
}
"#;
        let (next_raid, gear) = saved_state(snippet);
        assert_eq!(next_raid, "hyjal");
        assert_eq!(gear.len(), 2);
        let pyra = gear.iter().find(|row| row.name == "Pyra").unwrap();
        assert_eq!(pyra.realm, "Nightslayer");
        assert_eq!(pyra.class_name, "MAGE");
        assert_eq!(pyra.items.len(), 2);
        assert_eq!(pyra.items[0].slot, 1);
        assert_eq!(pyra.items[0].ilvl, 66);
        assert_eq!(pyra.items[0].quality, 4);
        assert_eq!(pyra.items[0].equip_loc, "INVTYPE_HEAD");
        assert_eq!(pyra.items[1].slot, 16);
        assert_eq!(pyra.items[1].ilvl, 72);
        assert_eq!(pyra.items[1].quality, 3);
        assert_eq!(pyra.items[1].equip_loc, "INVTYPE_2HWEAPON");
        let aludra = gear.iter().find(|row| row.name == "Aludra").unwrap();
        assert_eq!(aludra.class_name, "WARRIOR");
        assert!(aludra.items.is_empty());

        let missing = r#"["json"] = "{\"players\":{}}""#;
        assert_eq!(saved_state(missing).0, "deeps");
        assert!(saved_state("no json here").1.is_empty());
        assert_eq!(saved_state("no json here").0, "deeps");
    }

    #[test]
    fn post_builder_sets_user_agent() {
        let request = build_post("https://raidgate.appnest.cc/", "secret-token", b"{}");
        assert_eq!(request.method, "POST");
        assert_eq!(request.url, "https://raidgate.appnest.cc/api/v1/fights");
        assert!(!request.url.contains("secret-token"));
        assert_eq!(
            request
                .headers
                .iter()
                .find(|(name, _)| name == "User-Agent")
                .map(|(_, value)| value.as_str()),
            Some("RaidGate/1.0")
        );
        assert_eq!(
            request.headers,
            vec![
                ("User-Agent".to_string(), "RaidGate/1.0".to_string()),
                (
                    "Authorization".to_string(),
                    "Bearer secret-token".to_string()
                ),
                ("Content-Type".to_string(), "application/json".to_string()),
            ]
        );
        assert_eq!(request.body, b"{}");
    }

    #[test]
    fn hyphenated_saved_name_stays_van_gogh() {
        let trusted = r#"
["json"] = "{\"nextRaid\":\"deeps\",\"realm\":\"Vashai\",\"players\":{\"Van-Gogh\":{\"name\":\"Van-Gogh\",\"realm\":\"Vashai\",\"class\":\"WARRIOR\",\"items\":[{\"slot\":16,\"ilvl\":61,\"quality\":3,\"equipLoc\":\"INVTYPE_WEAPON\"}]},\"Aludra-Vashai\":{\"name\":\"Aludra\",\"realm\":\"Vashai\",\"class\":\"WARRIOR\",\"items\":[]}}}"
"#;
        let (next_raid, gear) = saved_state(trusted);
        assert_eq!(next_raid, "deeps");
        let van = gear.iter().find(|row| row.name == "Van-Gogh").unwrap();
        assert_ne!(van.name, "Van");
        assert_eq!(van.realm, "Vashai");
        assert_ne!(van.realm, "Gogh");
        assert_eq!(van.class_name, "WARRIOR");
        assert_eq!(van.items.len(), 1);
        assert_eq!(van.items[0].slot, 16);
        assert_eq!(van.items[0].ilvl, 61);
        assert_eq!(van.items[0].quality, 3);
        assert_eq!(van.items[0].equip_loc, "INVTYPE_WEAPON");
        assert_eq!(
            gear.iter().find(|row| row.name == "Aludra").unwrap().realm,
            "Vashai"
        );
        assert!(gear.iter().all(|row| row.name != "Van"));

        // The last hyphen piece is the realm. Van on Gogh is not joined.
        let split = r#"
["json"] = "{\"realm\":\"Vashai\",\"players\":{\"Van-Gogh\":{\"name\":\"Van\",\"realm\":\"Gogh\",\"class\":\"WARRIOR\",\"items\":[{\"slot\":2,\"ilvl\":63,\"quality\":3,\"equipLoc\":\"INVTYPE_NECK\"}]},\"Señor-Comrade\":{\"name\":\"Señor\",\"realm\":\"Comrade\",\"class\":\"WARLOCK\",\"items\":[]}}}"
"#;
        let (next_raid, gear) = saved_state(split);
        assert_eq!(next_raid, "deeps");
        let van = gear.iter().find(|row| row.name == "Van").unwrap();
        assert_eq!(van.realm, "Gogh");
        assert_ne!(van.realm, "Vashai");
        assert_eq!(van.class_name, "WARRIOR");
        assert_eq!(van.items[0].equip_loc, "INVTYPE_NECK");
        assert!(gear.iter().all(|row| row.name != "Van-Gogh"));
        let senor = gear.iter().find(|row| row.name == "Señor").unwrap();
        assert_eq!(senor.realm, "Comrade");
        assert_eq!(senor.class_name, "WARLOCK");
    }

    fn with_damage(name: &str, realm: &str, damage: u64) -> raidgate_model::Combatant {
        let mut player = raidgate_model::Combatant::new(name, realm);
        player.damage = damage;
        player
    }

    #[test]
    fn summary_drops_a_thin_world_fight() {
        let fights = vec![
            Fight {
                zone: "Magmadar".to_string(),
                seconds: 10.0,
                players: vec![raidgate_model::Combatant::new("Van", "Gogh")],
            },
            Fight {
                zone: String::new(),
                seconds: 1.0,
                players: Vec::new(),
            },
            Fight {
                zone: String::new(),
                seconds: 2.0,
                players: vec![with_damage("Solo", "Gogh", 9)],
            },
            Fight {
                zone: String::new(),
                seconds: 3.0,
                players: vec![
                    with_damage("Van", "Gogh", 9),
                    raidgate_model::Combatant::new("Healer", "Gogh"),
                ],
            },
            Fight {
                zone: String::new(),
                seconds: 6.0,
                players: vec![
                    with_damage("Van", "Gogh", 9),
                    with_damage("Aludra", "Vashai", 4),
                ],
            },
            Fight {
                zone: "Gehennas".to_string(),
                seconds: 5.0,
                players: vec![raidgate_model::Combatant::new("Aludra", "Vashai")],
            },
            Fight {
                zone: "Ragnaros".to_string(),
                seconds: 1.0,
                players: Vec::new(),
            },
        ];
        let kept = fights_with_players(&fights);
        assert_eq!(kept.len(), 3);
        assert_eq!(kept[0].zone, "Magmadar");
        assert_eq!(kept[0].players[0].name, "Van");
        assert_eq!(kept[0].players[0].realm, "Gogh");
        assert_eq!(kept[1].zone, "");
        assert_eq!(kept[1].players.len(), 2);
        assert!(kept[1].players.iter().all(|player| player.damage > 0));
        assert_eq!(kept[2].zone, "Gehennas");
        assert_eq!(kept[2].players[0].name, "Aludra");
        assert!(fights_with_players(&[]).is_empty());
    }
}
