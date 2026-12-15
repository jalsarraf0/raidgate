//! Single-pass parser for WoW Forever combat logs.
//!
//! `push` takes arbitrary chunks, including a split in the middle of a line,
//! and returns fights that have closed. `finish` flushes the open fight and
//! any trailing partial line.

use raidgate_model::{Combatant, Fight, Spell, SpellKind};
use std::collections::HashMap;

const PLAYER: u32 = 0x400;
const PET: u32 = 0x1000;
const GUARDIAN: u32 = 0x2000;
/// Spell lines at this length use the advanced suffix (amount at 31/32).
/// Shorter spell lines keep the classic suffix: amount at index 12.
const ADVANCED_SPELL_FIELDS: usize = 36;
/// Swing lines at this length use advanced base damage at index 28.
/// Shorter swings keep the first suffix number (index 9).
const ADVANCED_SWING_FIELDS: usize = 35;
/// Field 33 is overkill or overheal on advanced lines, so it must be stored.
const STORED_FIELDS: usize = 34;

pub fn parse_all(text: &str) -> Vec<Fight> {
    let mut parser = Parser::new();
    let mut fights = parser.push(text);
    fights.extend(parser.finish());
    fights
}

pub struct Parser {
    pending: String,
    checked_bom: bool,
    pets: HashMap<String, String>,
    open: Option<OpenFight>,
    /// World and battlegrounds are not recorded. Unknown still records, so a
    /// boss log with no zone line keeps its pulls.
    place: Place,
}

impl Parser {
    pub fn new() -> Self {
        Self {
            pending: String::new(),
            checked_bom: false,
            pets: HashMap::new(),
            open: None,
            place: Place::Unknown,
        }
    }

    pub fn push(&mut self, chunk: &str) -> Vec<Fight> {
        self.pending.push_str(chunk);
        self.strip_bom();
        let buffer = std::mem::take(&mut self.pending);
        let mut closed = Vec::new();
        let start = self.feed(&buffer, &mut closed, false);
        if start == 0 {
            self.pending = buffer;
        } else if start < buffer.len() {
            self.pending.push_str(&buffer[start..]);
        }
        closed
    }

    pub fn finish(&mut self) -> Vec<Fight> {
        self.strip_bom();
        let buffer = std::mem::take(&mut self.pending);
        let mut closed = Vec::new();
        if !buffer.is_empty() {
            self.feed(&buffer, &mut closed, true);
        }
        if let Some(open) = self.open.take() {
            closed.push(open.into_fight());
        }
        closed
    }

    fn strip_bom(&mut self) {
        if self.checked_bom || self.pending.is_empty() {
            return;
        }
        if self.pending.starts_with('\u{feff}') {
            self.pending.drain(..'\u{feff}'.len_utf8());
        }
        self.checked_bom = true;
    }

    /// Returns the index of the unconsumed tail. `flush_tail` parses a final
    /// line that has no newline.
    fn feed(&mut self, buffer: &str, closed: &mut Vec<Fight>, flush_tail: bool) -> usize {
        let bytes = buffer.as_bytes();
        let mut start = 0;
        for (i, &byte) in bytes.iter().enumerate() {
            if byte != b'\n' {
                continue;
            }
            let end = if i > start && bytes[i - 1] == b'\r' {
                i - 1
            } else {
                i
            };
            if end > start {
                self.consume_line(&buffer[start..end], closed);
            }
            start = i + 1;
        }
        if flush_tail && start < buffer.len() {
            let mut end = buffer.len();
            if end > start && bytes[end - 1] == b'\r' {
                end -= 1;
            }
            if end > start {
                self.consume_line(&buffer[start..end], closed);
            }
            return buffer.len();
        }
        start
    }

    fn consume_line(&mut self, line: &str, closed: &mut Vec<Fight>) {
        let Some((when, csv_at)) = parse_prefix(line) else {
            return;
        };
        if csv_at > line.len() {
            return;
        }
        let csv = &line[csv_at..];
        let fields = scan_fields(csv);
        let action = {
            let Some(event_field) = fields.get(csv, 0) else {
                return;
            };
            let event = event_field.as_str().trim();
            if event.is_empty() {
                return;
            }
            classify(event)
        };
        match action {
            Action::Zone => self.note_zone(csv, &fields, closed),
            Action::Start => {
                // A named pull is inside a dungeon or raid, not a battleground.
                self.place = Place::Instance;
                if let Some(previous) = self.open.take() {
                    closed.push(previous.into_fight());
                }
                let mut fight = OpenFight::new(encounter_name(csv, &fields));
                fight.note(when);
                self.open = Some(fight);
            }
            Action::End => {
                if let Some(mut fight) = self.open.take() {
                    fight.note(when);
                    closed.push(fight.into_fight());
                }
            }
            Action::Ignore => {}
            Action::Summon | Action::Death | Action::Hit(_) | Action::Other
                if self.place == Place::World => {}
            Action::Summon => {
                self.remember_summon(csv, &fields);
                self.ensure_open().note(when);
            }
            Action::Death => {
                self.ensure_open().note(when);
                self.apply_death(csv, &fields);
            }
            Action::Hit(kind) => {
                self.ensure_open().note(when);
                self.apply_hit(csv, &fields, kind);
            }
            Action::Other => {
                self.ensure_open().note(when);
            }
        }
    }

    /// The instance flag is the last ZONE_CHANGE number. Battlegrounds and the
    /// open world use 0, so neither is stored. Dungeon and raid interiors use a
    /// positive flag.
    fn note_zone(&mut self, line: &str, fields: &FieldBuf, closed: &mut Vec<Fight>) {
        let id = fields
            .get(line, 1)
            .map(|field| field.as_str().trim().to_string())
            .unwrap_or_default();
        let name = fields
            .get(line, 2)
            .map(|field| field.as_str().trim().to_string())
            .unwrap_or_default();
        let flag = fields
            .get(line, 3)
            .map(|field| field.as_str().trim().to_string())
            .unwrap_or_default();
        let inside = instance_zone(&id, &name, &flag);
        if self.place == Place::Instance && !inside {
            if let Some(open) = self.open.take() {
                closed.push(open.into_fight());
            }
        }
        if !inside {
            self.open = None;
            self.place = Place::World;
            return;
        }
        self.place = Place::Instance;
    }

    fn ensure_open(&mut self) -> &mut OpenFight {
        if self.open.is_none() {
            self.open = Some(OpenFight::new(String::new()));
        }
        self.open.as_mut().unwrap()
    }

    fn remember_summon(&mut self, line: &str, fields: &FieldBuf) {
        if fields.count < 6 {
            return;
        }
        let flags = fields
            .get(line, 3)
            .map(|field| parse_flags(field.as_str()))
            .unwrap_or(0);
        if !is_player(flags) {
            return;
        }
        let Some(name_field) = fields.get(line, 2) else {
            return;
        };
        let name = name_field.as_str().trim();
        if !usable(name) {
            return;
        }
        let Some(guid_field) = fields.get(line, 5) else {
            return;
        };
        let guid = guid_field.as_str().trim();
        if guid.is_empty() || guid.eq_ignore_ascii_case("nil") {
            return;
        }
        self.pets.insert(guid.to_string(), name.to_string());
    }

    fn apply_death(&mut self, line: &str, fields: &FieldBuf) {
        if fields.count < 8 {
            return;
        }
        let Some(name_field) = fields.get(line, 6) else {
            return;
        };
        let name = name_field.as_str().trim();
        let flags = fields
            .get(line, 7)
            .map(|field| parse_flags(field.as_str()))
            .unwrap_or(0);
        if !is_player(flags) || !usable(name) {
            return;
        }
        let Some(open) = self.open.as_mut() else {
            return;
        };
        let player = open.player(name);
        player.deaths = player.deaths.saturating_add(1);
    }

    fn apply_hit(&mut self, line: &str, fields: &FieldBuf, kind: HitKind) {
        let Some(loc) = hit_indexes(fields.count, kind) else {
            return;
        };
        let Some(amount_field) = fields.get(line, loc.amount_at) else {
            return;
        };
        let Some(gross) = parse_amount(amount_field.as_str()) else {
            return;
        };
        let (amount, over) = resolve_amount(line, fields, &loc, gross);
        let spell_field = loc.spell_at.and_then(|index| fields.get(line, index));
        let spell_name = spell_field
            .as_ref()
            .map(|field| field.as_str().trim())
            .filter(|name| usable(name));

        let source_flags = fields
            .get(line, 3)
            .map(|field| parse_flags(field.as_str()))
            .unwrap_or(0);
        let source_name_field = fields.get(line, 2);
        let source_name = source_name_field
            .as_ref()
            .map(|field| field.as_str().trim())
            .unwrap_or("");
        let actor_owned = if is_pet_or_guardian(source_flags) {
            let guid = fields
                .get(line, 1)
                .map(|field| field.as_str().trim().to_string())
                .unwrap_or_default();
            self.pets.get(&guid).filter(|name| usable(name)).cloned()
        } else {
            None
        };
        let credit_player =
            !is_pet_or_guardian(source_flags) && is_player(source_flags) && usable(source_name);

        let dest_name_field = fields.get(line, 6);
        let dest_name = dest_name_field
            .as_ref()
            .map(|field| field.as_str().trim())
            .unwrap_or("");
        let dest_flags = fields
            .get(line, 7)
            .map(|field| parse_flags(field.as_str()))
            .unwrap_or(0);

        let Some(open) = self.open.as_mut() else {
            return;
        };
        let heal = matches!(kind, HitKind::Heal);
        if let Some(owner) = actor_owned.as_deref() {
            credit(open, owner, amount, over, spell_name, heal);
        } else if credit_player {
            credit(open, source_name, amount, over, spell_name, heal);
        }
        if !heal && is_player(dest_flags) && !is_player(source_flags) && usable(dest_name) {
            let player = open.player(dest_name);
            player.damage_taken = player.damage_taken.saturating_add(amount);
        }
    }
}

impl Default for Parser {
    fn default() -> Self {
        Self::new()
    }
}

fn credit(
    open: &mut OpenFight,
    token: &str,
    amount: u64,
    over: Option<u64>,
    spell_name: Option<&str>,
    heal: bool,
) {
    let player = open.player(token);
    if heal {
        player.healing = player.healing.saturating_add(amount);
        if let Some(extra) = over {
            player.overheal = player.overheal.saturating_add(extra);
        }
        if let Some(name) = spell_name {
            player.add_spell(name, amount, SpellKind::Heal);
        }
    } else {
        player.damage = player.damage.saturating_add(amount);
        if let Some(name) = spell_name {
            player.add_spell(name, amount, SpellKind::Damage);
        }
    }
}

struct HitLoc {
    amount_at: usize,
    extra_at: Option<usize>,
    spell_at: Option<usize>,
    mode: SuffixMode,
}

enum SuffixMode {
    /// Amount is stored as written. For heals, `extra_at` is overheal and is
    /// not subtracted. For damage, `extra_at` is overkill and is not subtracted.
    Short,
    /// Field 32 is the gross heal. Field 33 is overheal. Store the net.
    AdvancedHeal,
    /// `amount_at` is base damage. `extra_at` is overkill and is subtracted
    /// when it is >= 0. A negative overkill (no killing blow) subtracts nothing.
    AdvancedDamage,
}

fn hit_indexes(count: usize, kind: HitKind) -> Option<HitLoc> {
    if count < 9 {
        return None;
    }
    match kind {
        HitKind::Swing if count >= ADVANCED_SWING_FIELDS => Some(HitLoc {
            amount_at: 28,
            extra_at: Some(30),
            spell_at: None,
            mode: SuffixMode::AdvancedDamage,
        }),
        HitKind::Swing if count >= 10 => Some(HitLoc {
            amount_at: 9,
            extra_at: None,
            spell_at: None,
            mode: SuffixMode::Short,
        }),
        HitKind::Swing => None,
        HitKind::Damage if count >= ADVANCED_SPELL_FIELDS => Some(HitLoc {
            amount_at: 31,
            extra_at: Some(33),
            spell_at: Some(10),
            mode: SuffixMode::AdvancedDamage,
        }),
        HitKind::Heal if count >= ADVANCED_SPELL_FIELDS => Some(HitLoc {
            amount_at: 32,
            extra_at: Some(33),
            spell_at: Some(10),
            mode: SuffixMode::AdvancedHeal,
        }),
        HitKind::Damage | HitKind::Heal if count >= 13 => Some(HitLoc {
            amount_at: 12,
            extra_at: Some(13),
            spell_at: Some(10),
            mode: SuffixMode::Short,
        }),
        HitKind::Damage | HitKind::Heal => None,
    }
}

fn resolve_amount(line: &str, fields: &FieldBuf, loc: &HitLoc, gross: u64) -> (u64, Option<u64>) {
    match loc.mode {
        SuffixMode::Short => {
            let over = loc.extra_at.and_then(|index| {
                fields
                    .get(line, index)
                    .and_then(|field| parse_positive(field.as_str()))
            });
            (gross, over)
        }
        SuffixMode::AdvancedHeal => {
            let overheal = extra_non_negative(line, fields, loc.extra_at);
            (gross.saturating_sub(overheal), positive(overheal))
        }
        SuffixMode::AdvancedDamage => {
            let overkill = extra_non_negative(line, fields, loc.extra_at);
            (gross.saturating_sub(overkill), None)
        }
    }
}

fn extra_non_negative(line: &str, fields: &FieldBuf, index: Option<usize>) -> u64 {
    index
        .and_then(|index| fields.get(line, index))
        .map(|field| parse_non_negative(field.as_str()))
        .unwrap_or(0)
}

fn positive(value: u64) -> Option<u64> {
    if value > 0 {
        Some(value)
    } else {
        None
    }
}

#[derive(Clone, Copy)]
enum HitKind {
    Swing,
    Damage,
    Heal,
}

enum Action {
    Start,
    End,
    Death,
    Summon,
    Hit(HitKind),
    Zone,
    /// Same swing logged a second time. Not a hit and not a timestamp.
    Ignore,
    Other,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Place {
    Unknown,
    Instance,
    World,
}

fn classify(event: &str) -> Action {
    match event {
        "ENCOUNTER_START" => Action::Start,
        "ENCOUNTER_END" => Action::End,
        "ZONE_CHANGE" => Action::Zone,
        "UNIT_DIED" => Action::Death,
        "SPELL_SUMMON" => Action::Summon,
        "SWING_DAMAGE_LANDED" => Action::Ignore,
        "SWING_DAMAGE" => Action::Hit(HitKind::Swing),
        "SPELL_DAMAGE" | "SPELL_PERIODIC_DAMAGE" | "RANGE_DAMAGE" => Action::Hit(HitKind::Damage),
        "SPELL_HEAL" | "SPELL_PERIODIC_HEAL" => Action::Hit(HitKind::Heal),
        _ => Action::Other,
    }
}

struct OpenFight {
    zone: String,
    first_ms: Option<i64>,
    last_ms: i64,
    players: Vec<PlayerAcc>,
    index: HashMap<String, usize>,
}

impl OpenFight {
    fn new(zone: String) -> Self {
        Self {
            zone,
            first_ms: None,
            last_ms: 0,
            players: Vec::new(),
            index: HashMap::new(),
        }
    }

    fn note(&mut self, when: i64) {
        if self.first_ms.is_none() {
            self.first_ms = Some(when);
        }
        self.last_ms = when;
    }

    fn player(&mut self, token: &str) -> &mut PlayerAcc {
        if let Some(&idx) = self.index.get(token) {
            return &mut self.players[idx];
        }
        let (name, realm) = split_name(token);
        let idx = self.players.len();
        self.index.insert(token.to_string(), idx);
        self.players.push(PlayerAcc {
            name: name.to_string(),
            realm: realm.to_string(),
            damage: 0,
            healing: 0,
            overheal: 0,
            damage_taken: 0,
            deaths: 0,
            spells: Vec::new(),
        });
        &mut self.players[idx]
    }

    fn into_fight(self) -> Fight {
        let seconds = match self.first_ms {
            Some(first) => span_seconds(first, self.last_ms),
            None => 1.0,
        };
        let mut players = Vec::with_capacity(self.players.len());
        for row in self.players {
            if row.damage == 0
                && row.healing == 0
                && row.overheal == 0
                && row.damage_taken == 0
                && row.deaths == 0
            {
                continue;
            }
            let mut spells = row.spells;
            spells.sort_by(|left, right| {
                right
                    .amount
                    .cmp(&left.amount)
                    .then_with(|| left.name.cmp(&right.name))
                    .then_with(|| kind_rank(left.kind).cmp(&kind_rank(right.kind)))
            });
            spells.truncate(8);
            let mut combatant = Combatant::new(row.name, row.realm);
            combatant.damage = row.damage;
            combatant.healing = row.healing;
            combatant.overheal = row.overheal;
            combatant.damage_taken = row.damage_taken;
            combatant.deaths = row.deaths;
            combatant.spells = spells;
            players.push(combatant);
        }
        Fight {
            zone: self.zone,
            seconds,
            players,
        }
    }
}

struct PlayerAcc {
    name: String,
    realm: String,
    damage: u64,
    healing: u64,
    overheal: u64,
    damage_taken: u64,
    deaths: u32,
    spells: Vec<Spell>,
}

impl PlayerAcc {
    fn add_spell(&mut self, name: &str, amount: u64, kind: SpellKind) {
        if amount == 0 {
            return;
        }
        if let Some(existing) = self
            .spells
            .iter_mut()
            .find(|spell| spell.name == name && spell.kind == kind)
        {
            existing.amount = existing.amount.saturating_add(amount);
            return;
        }
        self.spells.push(Spell {
            name: name.to_string(),
            amount,
            kind,
        });
    }
}

fn kind_rank(kind: SpellKind) -> u8 {
    match kind {
        SpellKind::Damage => 0,
        SpellKind::Heal => 1,
    }
}

fn instance_zone(id: &str, name: &str, flag: &str) -> bool {
    if battleground(id, name) {
        return false;
    }
    matches!(flag.parse::<u32>(), Ok(value) if value > 0)
}

fn battleground(id: &str, name: &str) -> bool {
    const IDS: &[&str] = &["30", "489", "529", "566"];
    if IDS.contains(&id) {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    [
        "arathi basin",
        "warsong gulch",
        "alterac valley",
        "eye of the storm",
    ]
    .iter()
    .any(|place| lower.contains(place))
}

fn encounter_name(line: &str, fields: &FieldBuf) -> String {
    fields
        .get(line, 2)
        .map(|field| field.as_str().trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_default()
}

fn split_name(token: &str) -> (&str, &str) {
    // After the region tag, Forever writes Name-Realm. The realm is the last piece.
    let name = strip_region(token);
    if let Some((left, realm)) = name.rsplit_once('-') {
        if !left.is_empty() && !realm.is_empty() && usable(realm) {
            return (left, realm);
        }
    }
    (name, "")
}

/// Forever appends `-PvP-US` (or PvE/RP/Normal and EU/KR/TW/CN). The character
/// token is whatever is left, including a hyphenated name.
fn strip_region(token: &str) -> &str {
    let Some((head, region)) = token.rsplit_once('-') else {
        return token;
    };
    if !is_region(region) {
        return token;
    }
    let Some((name, kind)) = head.rsplit_once('-') else {
        return token;
    };
    if !name.is_empty() && is_region_type(kind) {
        name
    } else {
        token
    }
}

fn is_region(region: &str) -> bool {
    matches!(region, "US" | "EU" | "KR" | "TW" | "CN")
}

fn is_region_type(kind: &str) -> bool {
    matches!(kind, "PvP" | "PvE" | "RP" | "Normal")
}

fn usable(text: &str) -> bool {
    !text.is_empty() && !text.eq_ignore_ascii_case("nil")
}

fn is_player(flags: u32) -> bool {
    flags & PLAYER != 0
}

fn is_pet_or_guardian(flags: u32) -> bool {
    flags & (PET | GUARDIAN) != 0
}

fn parse_flags(raw: &str) -> u32 {
    let text = raw.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("nil") {
        return 0;
    }
    if let Some(hex) = text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        return u32::from_str_radix(hex, 16).unwrap_or(0);
    }
    text.parse().unwrap_or(0)
}

fn parse_amount(raw: &str) -> Option<u64> {
    let text = raw.trim().strip_prefix('+').unwrap_or(raw.trim());
    if text.is_empty() || text.eq_ignore_ascii_case("nil") {
        return None;
    }
    if let Ok(value) = text.parse::<u64>() {
        return Some(value);
    }
    if text.starts_with('-') {
        return None;
    }
    let value: f64 = text.parse().ok()?;
    if value.is_finite() && value >= 0.0 && value <= u64::MAX as f64 {
        Some(value as u64)
    } else {
        None
    }
}

/// Zero when the field is missing, `nil`, or negative. Positive values pass
/// through. Advanced overkill uses `-1` for a hit that did not kill.
fn parse_non_negative(raw: &str) -> u64 {
    let text = raw.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("nil") {
        return 0;
    }
    if let Ok(value) = text.parse::<i64>() {
        return if value > 0 { value as u64 } else { 0 };
    }
    text.parse::<u64>().unwrap_or(0)
}

fn parse_positive(raw: &str) -> Option<u64> {
    let text = raw.trim().strip_prefix('+').unwrap_or(raw.trim());
    if text.is_empty() || text.eq_ignore_ascii_case("nil") {
        return None;
    }
    if let Ok(value) = text.parse::<i64>() {
        return if value > 0 { Some(value as u64) } else { None };
    }
    let value: f64 = text.parse().ok()?;
    if value.is_finite() && value > 0.0 && value <= u64::MAX as f64 {
        Some(value as u64)
    } else {
        None
    }
}

fn span_seconds(first: i64, last: i64) -> f64 {
    let mut end = last;
    let mut added = 0;
    while end < first && added < 400 {
        end += 86_400_000;
        added += 1;
    }
    let seconds = (end - first) as f64 / 1000.0;
    if seconds < 1.0 {
        1.0
    } else {
        seconds
    }
}

/// Days since the civil epoch. 1970-01-01 is day 0.
fn days_from_civil(year: i32, month: u32, day: u32) -> i64 {
    let mut y = i64::from(year);
    let m = i64::from(month);
    let d = i64::from(day);
    if m <= 2 {
        y -= 1;
    }
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy as u64;
    era * 146097 + doe as i64 - 719468
}

fn civil_millis(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
    millis: u32,
) -> i64 {
    days_from_civil(year, month, day) * 86_400_000
        + i64::from(hour) * 3_600_000
        + i64::from(minute) * 60_000
        + i64::from(second) * 1_000
        + i64::from(millis)
}

fn parse_prefix(line: &str) -> Option<(i64, usize)> {
    let bytes = line.as_bytes();
    let mut i = 0;
    let month = read_digits(bytes, &mut i, 1, 2)?;
    if !(1..=12).contains(&month) {
        return None;
    }
    expect(bytes, &mut i, b'/')?;
    let day = read_digits(bytes, &mut i, 1, 2)?;
    if !(1..=31).contains(&day) {
        return None;
    }
    let year = if bytes.get(i) == Some(&b'/') {
        i += 1;
        read_digits(bytes, &mut i, 4, 4)? as i32
    } else {
        2000
    };
    expect(bytes, &mut i, b' ')?;
    let hour = read_digits(bytes, &mut i, 1, 2)?;
    if hour > 23 {
        return None;
    }
    expect(bytes, &mut i, b':')?;
    let minute = read_digits(bytes, &mut i, 2, 2)?;
    if minute > 59 {
        return None;
    }
    expect(bytes, &mut i, b':')?;
    let second = read_digits(bytes, &mut i, 2, 2)?;
    if second > 59 {
        return None;
    }
    expect(bytes, &mut i, b'.')?;
    let millis = read_digits(bytes, &mut i, 3, 3)?;
    if !skip_offset(bytes, &mut i) {
        return None;
    }
    if bytes.get(i) != Some(&b' ') || bytes.get(i + 1) != Some(&b' ') {
        return None;
    }
    i += 2;
    Some((
        civil_millis(year, month, day, hour, minute, second, millis),
        i,
    ))
}

fn expect(bytes: &[u8], i: &mut usize, want: u8) -> Option<()> {
    if bytes.get(*i) == Some(&want) {
        *i += 1;
        Some(())
    } else {
        None
    }
}

fn read_digits(bytes: &[u8], i: &mut usize, min: usize, max: usize) -> Option<u32> {
    let start = *i;
    while *i < bytes.len() && *i - start < max && bytes[*i].is_ascii_digit() {
        *i += 1;
    }
    let count = *i - start;
    if count < min {
        return None;
    }
    let mut value = 0u32;
    for &byte in &bytes[start..*i] {
        value = value * 10 + u32::from(byte - b'0');
    }
    Some(value)
}

fn skip_offset(bytes: &[u8], i: &mut usize) -> bool {
    let Some(byte) = bytes.get(*i).copied() else {
        return true;
    };
    if byte != b'+' && byte != b'-' && !byte.is_ascii_digit() {
        return true;
    }
    if byte == b'+' || byte == b'-' {
        *i += 1;
    }
    let start = *i;
    while *i < bytes.len() && bytes[*i].is_ascii_digit() {
        *i += 1;
    }
    *i > start
}

struct FieldBuf {
    spans: [Raw; STORED_FIELDS],
    count: usize,
}

impl Default for FieldBuf {
    fn default() -> Self {
        Self {
            spans: [Raw {
                start: 0,
                end: 0,
                unescape: false,
            }; STORED_FIELDS],
            count: 0,
        }
    }
}

impl FieldBuf {
    fn push(&mut self, start: usize, end: usize, unescape: bool) {
        if self.count < self.spans.len() {
            self.spans[self.count] = Raw {
                start: start as u32,
                end: end as u32,
                unescape,
            };
        }
        self.count += 1;
    }

    fn get<'a>(&self, line: &'a str, index: usize) -> Option<Field<'a>> {
        if index >= self.count || index >= self.spans.len() {
            return None;
        }
        let raw = self.spans[index];
        let start = raw.start as usize;
        let end = raw.end as usize;
        if end > line.len() || start > end {
            return None;
        }
        let slice = &line[start..end];
        if raw.unescape {
            Some(Field::Owned(unescape_quotes(slice)))
        } else {
            Some(Field::Borrowed(slice))
        }
    }
}

#[derive(Clone, Copy)]
struct Raw {
    start: u32,
    end: u32,
    unescape: bool,
}

enum Field<'a> {
    Borrowed(&'a str),
    Owned(String),
}

impl<'a> Field<'a> {
    fn as_str(&self) -> &str {
        match self {
            Field::Borrowed(text) => text,
            Field::Owned(text) => text,
        }
    }
}

fn scan_fields(line: &str) -> FieldBuf {
    let mut buf = FieldBuf::default();
    if line.is_empty() {
        return buf;
    }
    let bytes = line.as_bytes();
    let mut i = 0;
    loop {
        let start;
        let end;
        let unescape;
        if i < bytes.len() && bytes[i] == b'"' {
            i += 1;
            start = i;
            let mut escaped = false;
            while i < bytes.len() {
                if bytes[i] == b'"' {
                    if i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                        escaped = true;
                        i += 2;
                        continue;
                    }
                    break;
                }
                i += 1;
            }
            end = i;
            unescape = escaped;
            if i < bytes.len() && bytes[i] == b'"' {
                i += 1;
            }
        } else {
            start = i;
            while i < bytes.len() && bytes[i] != b',' {
                i += 1;
            }
            end = i;
            unescape = false;
        }
        buf.push(start, end, unescape);
        if i >= bytes.len() {
            break;
        }
        if bytes[i] == b',' {
            i += 1;
            if i == bytes.len() {
                buf.push(i, i, false);
                break;
            }
            continue;
        }
        break;
    }
    buf
}

fn unescape_quotes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '"' && chars.peek() == Some(&'"') {
            chars.next();
            out.push('"');
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use raidgate_model::SpellKind;

    fn row(hms: &str, csv: &str) -> String {
        format!("11/15 {hms}  {csv}\n")
    }

    fn spell(
        event: &str,
        source_name: &str,
        dest_name: &str,
        spell_name: &str,
        amount: u64,
        over: u64,
    ) -> String {
        format!(
            "{event},Player-1,{source_name},0x511,0x0,Creature-1,{dest_name},0xa48,0x0,1,{spell_name},4,{amount},{over},4,0,0,0,0,0,0,0"
        )
    }

    fn named<'a>(fight: &'a Fight, name: &str) -> &'a Combatant {
        fight
            .players
            .iter()
            .find(|player| player.name == name)
            .unwrap_or_else(|| panic!("missing {name}"))
    }

    fn sample() -> String {
        [
            row(
                "21:00:00.000",
                r#"ENCOUNTER_START,664,"Magmadar",1,40,409"#,
            ),
            row(
                "21:00:10.000",
                r#"SPELL_DAMAGE,Player-1168-00000001,"Aludra-Vashai",0x511,0x0,Creature-0-1-409-1-11982-00000001,"Magmadar",0xa48,0x0,2136,"Fireball",4,500,0,4,0,0,0,1,0,0,0"#,
            ),
            row(
                "21:00:20.000",
                r#"SPELL_HEAL,Player-1168-00000002,"Cyndus-Vashai",0x511,0x0,Player-1168-00000003,"Tanky-Vashai",0x511,0x0,2061,"Flash Heal",8,800,150,0,1"#,
            ),
            row(
                "21:00:30.000",
                r#"SWING_DAMAGE,Creature-0-1-409-1-11982-00000001,"Magmadar",0xa48,0x0,Player-1168-00000003,"Tanky-Vashai",0x511,0x0,1200,-1,1,0,0,0,nil,nil,nil,nil"#,
            ),
            row(
                "21:00:40.000",
                r#"UNIT_DIED,0000000000000000,nil,0x80000000,0x0,Player-1168-00000003,"Tanky-Vashai",0x511,0x0"#,
            ),
            row("21:01:00.000", r#"ENCOUNTER_END,664,"Magmadar",1,40,1"#),
        ]
        .concat()
    }

    #[test]
    fn short_sample_damage_and_heal() {
        let fights = parse_all(&sample());
        assert_eq!(fights.len(), 1);
        let fight = &fights[0];
        assert_eq!(fight.zone, "Magmadar");
        assert_eq!(fight.seconds, 60.0);
        assert_eq!(fight.players.len(), 3);
        let aludra = named(fight, "Aludra");
        assert_eq!(aludra.realm, "Vashai");
        assert_eq!(aludra.damage, 500);
        assert_eq!(aludra.healing, 0);
        assert_eq!(
            aludra.spells,
            vec![Spell {
                name: "Fireball".to_string(),
                amount: 500,
                kind: SpellKind::Damage,
            }]
        );
        let cyndus = named(fight, "Cyndus");
        assert_eq!(cyndus.healing, 800);
        assert_eq!(cyndus.overheal, 150);
        assert_eq!(
            cyndus.spells,
            vec![Spell {
                name: "Flash Heal".to_string(),
                amount: 800,
                kind: SpellKind::Heal,
            }]
        );
        let tanky = named(fight, "Tanky");
        assert_eq!(tanky.damage_taken, 1200);
        assert_eq!(tanky.deaths, 1);
        assert_eq!(tanky.damage, 0);
        assert!(tanky.spells.is_empty());
        assert!(fight.players.iter().all(|player| player.name != "Magmadar"));
    }

    #[test]
    fn two_encounters_are_two_fights() {
        let text = [
            row("21:00:00.000", r#"ENCOUNTER_START,1,"Magmadar",1,40,409"#),
            row(
                "21:00:10.000",
                &spell(
                    "SPELL_DAMAGE",
                    r#""Aludra-Vashai""#,
                    r#""Magmadar""#,
                    r#""Fireball""#,
                    100,
                    0,
                ),
            ),
            row("21:00:20.000", r#"ENCOUNTER_END,1,"Magmadar",1,40,1"#),
            row("21:05:00.000", r#"ENCOUNTER_START,2,"Gehennas",1,40,409"#),
            row(
                "21:05:05.000",
                &spell(
                    "SPELL_DAMAGE",
                    r#""Cyndus-Vashai""#,
                    r#""Gehennas""#,
                    r#""Smite""#,
                    50,
                    0,
                ),
            ),
            row("21:05:15.000", r#"ENCOUNTER_END,2,"Gehennas",1,40,1"#),
        ]
        .concat();
        let fights = parse_all(&text);
        assert_eq!(
            fights
                .iter()
                .map(|fight| fight.zone.as_str())
                .collect::<Vec<_>>(),
            vec!["Magmadar", "Gehennas"]
        );
        assert_eq!(fights[0].seconds, 20.0);
        assert_eq!(named(&fights[0], "Aludra").damage, 100);
        assert_eq!(fights[1].seconds, 15.0);
        assert_eq!(named(&fights[1], "Cyndus").damage, 50);
    }

    #[test]
    fn outside_encounter_damage_is_kept() {
        let text = [
            row(
                "21:00:00.000",
                &spell(
                    "SPELL_DAMAGE",
                    r#""Aludra-Vashai""#,
                    r#""Imp""#,
                    r#""Fireball""#,
                    9999,
                    0,
                ),
            ),
            row("21:00:01.000", r#"ENCOUNTER_START,1,"Magmadar",1,40,409"#),
            row(
                "21:00:02.000",
                &spell(
                    "SPELL_DAMAGE",
                    r#""Aludra-Vashai""#,
                    r#""Magmadar""#,
                    r#""Fireball""#,
                    10,
                    0,
                ),
            ),
            row("21:00:03.000", r#"ENCOUNTER_END,1,"Magmadar",1,40,1"#),
            row(
                "21:00:04.000",
                &spell(
                    "SPELL_DAMAGE",
                    r#""Aludra-Vashai""#,
                    r#""Imp""#,
                    r#""Fireball""#,
                    8888,
                    0,
                ),
            ),
        ]
        .concat();
        let fights = parse_all(&text);
        assert_eq!(
            fights
                .iter()
                .map(|fight| fight.zone.as_str())
                .collect::<Vec<_>>(),
            vec!["", "Magmadar", ""]
        );
        assert_eq!(named(&fights[0], "Aludra").damage, 9999);
        assert_eq!(named(&fights[1], "Aludra").damage, 10);
        assert_eq!(named(&fights[2], "Aludra").damage, 8888);
        let outside: u64 = fights
            .iter()
            .filter(|fight| fight.zone.is_empty())
            .flat_map(|fight| fight.players.iter())
            .map(|player| player.damage)
            .sum();
        assert_eq!(outside, 9999 + 8888);
    }

    #[test]
    fn world_and_battleground_combat_is_dropped() {
        let hit = |amount| spell("SPELL_DAMAGE", r#""Aludra-Vashai""#, r#""Imp""#, r#""Fireball""#, amount, 0);
        let text = [
            row("21:00:00.000", r#"ZONE_CHANGE,0,"Wetlands",0"#),
            row("21:00:01.000", &hit(100)),
            row("21:00:02.000", r#"ZONE_CHANGE,529,"Arathi Basin",0"#),
            row("21:00:03.000", &hit(200)),
            row("21:00:04.000", r#"ZONE_CHANGE,3001,"The Shaper's Terrace",1"#),
            row("21:00:05.000", &hit(300)),
            row("21:00:06.000", r#"ENCOUNTER_START,3503,"Cinder",1,5,3001"#),
            row("21:00:07.000", &hit(400)),
            row("21:00:08.000", r#"ENCOUNTER_END,3503,"Cinder",1,5,1"#),
            row("21:00:09.000", r#"ZONE_CHANGE,30,"Alterac Valley",1"#),
            row("21:00:10.000", &hit(500)),
            row("21:00:11.000", r#"ZONE_CHANGE,0,"Elwynn Forest",0"#),
            row("21:00:12.000", &hit(600)),
        ]
        .concat();
        let fights = parse_all(&text);
        let damage: u64 = fights
            .iter()
            .flat_map(|fight| fight.players.iter())
            .map(|player| player.damage)
            .sum();
        assert_eq!(damage, 300 + 400);
        assert_eq!(
            fights
                .iter()
                .map(|fight| fight.zone.as_str())
                .filter(|zone| !zone.is_empty())
                .collect::<Vec<_>>(),
            vec!["Cinder"]
        );
    }

    #[test]
    fn chunk_split_in_the_middle_of_a_line() {
        let text = [
            row("21:00:00.000", r#"ENCOUNTER_START,1,"Magmadar",1,40,409"#),
            row(
                "21:00:10.000",
                &spell(
                    "SPELL_DAMAGE",
                    r#""Aludra-Vashai""#,
                    r#""Imp""#,
                    r#""Fireball""#,
                    500,
                    0,
                ),
            ),
            row("21:00:20.000", r#"ENCOUNTER_END,1,"Magmadar",1,40,1"#),
            row(
                "21:00:30.000",
                &spell(
                    "SPELL_DAMAGE",
                    r#""Aludra-Vashai""#,
                    r#""Imp""#,
                    r#""Fireball""#,
                    40,
                    0,
                ),
            ),
        ]
        .concat();
        let split_at = text.find("Fireball").expect("spell") + 4;
        let mut parser = Parser::new();
        assert!(parser.push(&text[..split_at]).is_empty());
        assert!(parser.push(&text[split_at..split_at + 3]).is_empty());
        let closed = parser.push(&text[split_at + 3..]);
        assert_eq!(closed.len(), 1);
        assert_eq!(closed[0].zone, "Magmadar");
        assert_eq!(named(&closed[0], "Aludra").damage, 500);
        let tail = parser.finish();
        assert_eq!(tail.len(), 1);
        assert_eq!(tail[0].zone, "");
        assert_eq!(named(&tail[0], "Aludra").damage, 40);
        let mut combined = closed;
        combined.extend(tail);
        assert_eq!(combined, parse_all(&text));
    }

    #[test]
    fn advanced_spell_amount_is_index_31() {
        let mut fields = vec![String::new(); 36];
        fields[0] = "SPELL_DAMAGE".to_string();
        fields[1] = "Player-1".to_string();
        fields[2] = "\"Aludra-Vashai-PvP-US\"".to_string();
        fields[3] = "0x511".to_string();
        fields[4] = "0x0".to_string();
        fields[5] = "Creature-1".to_string();
        fields[6] = "\"Ravasaur\"".to_string();
        fields[7] = "0xa48".to_string();
        fields[8] = "0x0".to_string();
        fields[9] = "11567".to_string();
        fields[10] = "\"Heroic Strike\"".to_string();
        fields[11] = "0x1".to_string();
        fields[12] = "999999".to_string();
        fields[31] = "371".to_string();
        fields[32] = "0".to_string();
        let text = format!("12/15/2026 15:30:32.901-6  {}\n", fields.join(","));
        let fights = parse_all(&text);
        assert_eq!(fights.len(), 1);
        assert_eq!(fights[0].zone, "");
        let aludra = &fights[0].players[0];
        assert_eq!(aludra.name, "Aludra");
        assert_eq!(aludra.realm, "Vashai");
        assert_eq!(aludra.damage, 371);
        assert_eq!(
            aludra.spells,
            vec![Spell {
                name: "Heroic Strike".to_string(),
                amount: 371,
                kind: SpellKind::Damage,
            }]
        );
    }

    #[test]
    fn advanced_swing_uses_index_28_not_the_guid() {
        let mut fields = vec![String::new(); 38];
        fields[0] = "SWING_DAMAGE".to_string();
        fields[1] = "Player-1".to_string();
        fields[2] = "\"Aludra-Vashai-PvP-US\"".to_string();
        fields[3] = "0x511".to_string();
        fields[4] = "0x0".to_string();
        fields[5] = "Creature-1".to_string();
        fields[6] = "\"Ravasaur\"".to_string();
        fields[7] = "0xa48".to_string();
        fields[8] = "0x0".to_string();
        fields[9] = "999999".to_string();
        fields[28] = "80".to_string();
        fields[29] = "-1".to_string();
        let text = format!("12/15/2026 15:30:31.764-6  {}\n", fields.join(","));
        let player = &parse_all(&text)[0].players[0];
        assert_eq!(player.name, "Aludra");
        assert_eq!(player.damage, 80);
        assert!(player.spells.is_empty());
    }

    #[test]
    fn pet_swing_credits_the_owner() {
        let text = [
            row(
                "21:00:00.000",
                r#"SPELL_SUMMON,Player-1,"Aludra-Vashai",0x511,0x0,Pet-1,"Wolf",0x1114,0x0,123,"Call Pet",1"#,
            ),
            row(
                "21:00:01.000",
                r#"SWING_DAMAGE,Pet-1,"Wolf",0x1114,0x0,Creature-1,"Imp",0xa48,0x0,250,0,1,0,0,0,nil"#,
            ),
            row(
                "21:00:01.500",
                r#"SPELL_SUMMON,Player-2,"Cyndus-Vashai",0x511,0x0,Guardian-1,"Totem",0x2114,0x0,77,"Totem",8"#,
            ),
            row(
                "21:00:02.000",
                r#"SPELL_PERIODIC_HEAL,Guardian-1,"Totem",0x2114,0x0,Player-2,"Cyndus-Vashai",0x511,0x0,88,"Healing Stream",8,40,5,0,0"#,
            ),
            row(
                "21:00:03.000",
                r#"SPELL_DAMAGE,Pet-9,"Stray",0x1114,0x0,Creature-1,"Imp",0xa48,0x0,1,"Claw",1,999,0,1,0,0,0,0,0,0,0"#,
            ),
        ]
        .concat();
        let fights = parse_all(&text);
        assert_eq!(fights.len(), 1);
        assert_eq!(fights[0].zone, "");
        assert_eq!(fights[0].seconds, 3.0);
        assert_eq!(fights[0].players.len(), 2);
        let aludra = named(&fights[0], "Aludra");
        assert_eq!(aludra.damage, 250);
        assert!(aludra.spells.is_empty());
        let cyndus = named(&fights[0], "Cyndus");
        assert_eq!(cyndus.healing, 40);
        assert_eq!(cyndus.overheal, 5);
        assert!(fights[0]
            .players
            .iter()
            .all(|player| player.name != "Wolf" && player.name != "Stray"));
    }

    #[test]
    fn keeps_at_most_eight_spells() {
        let mut lines = vec![
            row(
                "21:00:00.000",
                &spell(
                    "SPELL_DAMAGE",
                    r#""Aludra-Vashai""#,
                    r#""Imp""#,
                    r#""Fireball""#,
                    100,
                    0,
                ),
            ),
            row(
                "21:00:01.000",
                &spell(
                    "SPELL_DAMAGE",
                    r#""Aludra-Vashai""#,
                    r#""Imp""#,
                    r#""Fireball""#,
                    50,
                    0,
                ),
            ),
            row(
                "21:00:02.000",
                &spell(
                    "SPELL_DAMAGE",
                    r#""Aludra-Vashai""#,
                    r#""Imp""#,
                    r#""Foo, Bar""#,
                    85,
                    0,
                ),
            ),
        ];
        for index in 1..=8 {
            lines.push(row(
                &format!("21:00:{:02}.000", index + 2),
                &spell(
                    "SPELL_DAMAGE",
                    r#""Aludra-Vashai""#,
                    r#""Imp""#,
                    &format!(r#""Spell {index}""#),
                    index * 10,
                    0,
                ),
            ));
        }
        let player = &parse_all(&lines.concat())[0].players[0];
        assert_eq!(player.spells.len(), 8);
        assert_eq!(player.spells[0].name, "Fireball");
        assert_eq!(player.spells[0].amount, 150);
        let names: Vec<&str> = player
            .spells
            .iter()
            .map(|spell| spell.name.as_str())
            .collect();
        assert!(names.contains(&"Foo, Bar"));
        assert!(!names.contains(&"Spell 1"));
        assert!(player
            .spells
            .windows(2)
            .all(|pair| pair[0].amount >= pair[1].amount));
    }

    #[test]
    fn leading_bom_and_empty_log() {
        assert!(parse_all("").is_empty());
        assert!(parse_all("COMBAT_LOG_VERSION,9,ADVANCED_LOG_ENABLED,0\n").is_empty());
        let text = sample();
        let bom = format!("\u{feff}{text}");
        assert_eq!(parse_all(&bom), parse_all(&text));
        let mut parser = Parser::new();
        assert!(parser.push("\u{feff}").is_empty());
        assert_eq!(parser.push(&text).len(), 1);
        assert!(parser.finish().is_empty());
    }

    #[test]
    fn seconds_floor_and_midnight() {
        let brief = [
            row(
                "21:00:00.000",
                &spell(
                    "SPELL_DAMAGE",
                    r#""Aludra-Vashai""#,
                    r#""Imp""#,
                    r#""Fireball""#,
                    1,
                    0,
                ),
            ),
            row(
                "21:00:00.500",
                &spell(
                    "SPELL_DAMAGE",
                    r#""Aludra-Vashai""#,
                    r#""Imp""#,
                    r#""Fireball""#,
                    1,
                    0,
                ),
            ),
        ]
        .concat();
        assert_eq!(parse_all(&brief)[0].seconds, 1.0);
        let held = [
            row(
                "21:00:00.000",
                &spell(
                    "SPELL_DAMAGE",
                    r#""Aludra-Vashai""#,
                    r#""Imp""#,
                    r#""Fireball""#,
                    1,
                    0,
                ),
            ),
            row(
                "21:00:01.500",
                &spell(
                    "SPELL_DAMAGE",
                    r#""Aludra-Vashai""#,
                    r#""Imp""#,
                    r#""Fireball""#,
                    1,
                    0,
                ),
            ),
        ]
        .concat();
        assert_eq!(parse_all(&held)[0].seconds, 1.5);
        let wrapped = [
            row(
                "23:59:59.000",
                &spell(
                    "SPELL_DAMAGE",
                    r#""Aludra-Vashai""#,
                    r#""Imp""#,
                    r#""Fireball""#,
                    1,
                    0,
                ),
            ),
            row(
                "00:00:01.000",
                &spell(
                    "SPELL_DAMAGE",
                    r#""Aludra-Vashai""#,
                    r#""Imp""#,
                    r#""Fireball""#,
                    1,
                    0,
                ),
            ),
        ]
        .concat();
        assert_eq!(parse_all(&wrapped)[0].seconds, 2.0);
        let dated = "\
12/15/2026 23:59:59.000-6  SPELL_DAMAGE,Player-1,\"Aludra-Vashai\",0x511,0x0,Creature-1,\"Imp\",0xa48,0x0,1,\"Fireball\",4,1,0,4,0,0,0,0,0,0,0
12/16/2026 00:00:01.000-6  SPELL_DAMAGE,Player-1,\"Aludra-Vashai\",0x511,0x0,Creature-1,\"Imp\",0xa48,0x0,1,\"Fireball\",4,1,0,4,0,0,0,0,0,0,0
";
        assert_eq!(parse_all(dated)[0].seconds, 2.0);
    }

    #[test]
    fn quotes_and_blank_names() {
        let fields = scan_fields(r#"SPELL,"Foo, Bar",1,"say ""hi"""#);
        let line = r#"SPELL,"Foo, Bar",1,"say ""hi"""#;
        assert_eq!(fields.count, 4);
        assert_eq!(fields.get(line, 1).unwrap().as_str(), "Foo, Bar");
        assert_eq!(fields.get(line, 3).unwrap().as_str(), "say \"hi\"");
        let text = [
            row(
                "21:00:00.000",
                &spell("SPELL_DAMAGE", "nil", r#""Imp""#, r#""Fireball""#, 999, 0),
            ),
            row(
                "21:00:01.000",
                &spell("SPELL_DAMAGE", r#""""#, r#""Imp""#, r#""Fireball""#, 999, 0),
            ),
        ]
        .concat();
        assert!(parse_all(&text)[0].players.is_empty());
    }

    /// Build a combat-log line with `len` fields. Unset fields are `nil`, so a
    /// reader that picks the wrong index does not accidentally parse a number.
    fn advanced_line(event: &str, source: &str, len: usize, sets: &[(usize, &str)]) -> String {
        let mut fields = vec!["nil".to_string(); len];
        fields[0] = event.to_string();
        fields[1] = "Player-1".to_string();
        fields[2] = format!("\"{source}\"");
        fields[3] = "0x511".to_string();
        fields[4] = "0x0".to_string();
        fields[5] = "Creature-1".to_string();
        fields[6] = "\"Imp\"".to_string();
        fields[7] = "0xa48".to_string();
        fields[8] = "0x0".to_string();
        for &(index, value) in sets {
            fields[index] = value.to_string();
        }
        format!("12/15/2026 15:30:32.901-6  {}\n", fields.join(","))
    }

    #[test]
    fn advanced_heal_uses_field_32_gross_and_field_33_overheal() {
        let even = advanced_line(
            "SPELL_HEAL",
            "Cyndus-Vashai-PvP-US",
            36,
            &[(10, "\"Flash Heal\""), (31, "100"), (32, "100"), (33, "0")],
        );
        let player = &parse_all(&even)[0].players[0];
        assert_eq!(player.healing, 100);
        assert_eq!(player.overheal, 0);
        assert_eq!(player.spells[0].amount, 100);

        // Field 31 is healed-to-HP. It must not be the amount, and field 32
        // must not be stored as overheal.
        let partial = advanced_line(
            "SPELL_HEAL",
            "Cyndus-Vashai-PvP-US",
            36,
            &[
                (10, "\"Chain Heal\""),
                (31, "9999"),
                (32, "1061"),
                (33, "906"),
            ],
        );
        let player = &parse_all(&partial)[0].players[0];
        assert_eq!(player.healing, 155);
        assert_eq!(player.overheal, 906);
        assert_eq!(player.spells[0].name, "Chain Heal");
        assert_eq!(player.spells[0].amount, 155);

        let renew = advanced_line(
            "SPELL_PERIODIC_HEAL",
            "Cyndus-Vashai-PvP-US",
            36,
            &[(10, "\"Renew\""), (31, "40"), (32, "40"), (33, "0")],
        );
        let player = &parse_all(&renew)[0].players[0];
        assert_eq!(player.healing, 40);
        assert_eq!(player.overheal, 0);

        let wasted = advanced_line(
            "SPELL_HEAL",
            "Cyndus-Vashai-PvP-US",
            36,
            &[
                (10, "\"Chain Heal\""),
                (31, "1061"),
                (32, "1061"),
                (33, "1061"),
            ],
        );
        let player = &parse_all(&wasted)[0].players[0];
        assert_eq!(player.healing, 0);
        assert_eq!(player.overheal, 1061);
        assert!(player.spells.is_empty());
    }

    #[test]
    fn advanced_damage_subtracts_overkill_and_ignores_raw_and_absorbed() {
        let killing = advanced_line(
            "SPELL_DAMAGE",
            "Aludra-Vashai-PvP-US",
            42,
            &[
                (10, "\"Fireball\""),
                (12, "999999"),
                (31, "500"),
                (32, "9000"),
                (33, "120"),
                (37, "10000"),
            ],
        );
        let player = &parse_all(&killing)[0].players[0];
        assert_eq!(player.damage, 380);
        assert_eq!(player.spells[0].amount, 380);

        let alive = advanced_line(
            "RANGE_DAMAGE",
            "Aludra-Vashai-PvP-US",
            42,
            &[
                (10, "\"Shoot\""),
                (31, "500"),
                (32, "9000"),
                (33, "-1"),
                (37, "40"),
            ],
        );
        assert_eq!(parse_all(&alive)[0].players[0].damage, 500);

        let tick = advanced_line(
            "SPELL_PERIODIC_DAMAGE",
            "Aludra-Vashai-PvP-US",
            42,
            &[(10, "\"Corruption\""), (31, "80"), (32, "80"), (33, "0")],
        );
        assert_eq!(parse_all(&tick)[0].players[0].damage, 80);
    }

    #[test]
    fn swing_damage_landed_does_not_add_damage() {
        let swing = advanced_line(
            "SWING_DAMAGE",
            "Aludra-Vashai-PvP-US",
            38,
            &[
                (9, "999999"),
                (28, "200"),
                (29, "9999"),
                (30, "50"),
                (34, "10000"),
            ],
        );
        let landed = advanced_line(
            "SWING_DAMAGE_LANDED",
            "Aludra-Vashai-PvP-US",
            38,
            &[(9, "999999"), (28, "5000"), (30, "-1")],
        );
        let fights = parse_all(&format!("{swing}{landed}"));
        assert_eq!(fights.len(), 1);
        assert_eq!(fights[0].players.len(), 1);
        assert_eq!(fights[0].players[0].damage, 150);
        assert!(fights[0].players[0].spells.is_empty());
        assert!(parse_all(&landed).is_empty());

        let glancing = advanced_line(
            "SWING_DAMAGE",
            "Aludra-Vashai-PvP-US",
            38,
            &[(28, "80"), (29, "-1"), (30, "-1")],
        );
        assert_eq!(parse_all(&glancing)[0].players[0].damage, 80);
    }

    #[test]
    fn short_suffix_does_not_subtract_overkill_or_overheal() {
        let damage = row(
            "21:00:00.000",
            &spell(
                "SPELL_DAMAGE",
                r#""Aludra-Vashai""#,
                r#""Imp""#,
                r#""Fireball""#,
                500,
                400,
            ),
        );
        assert_eq!(parse_all(&damage)[0].players[0].damage, 500);

        let heal = row(
            "21:00:00.000",
            &spell(
                "SPELL_HEAL",
                r#""Cyndus-Vashai""#,
                r#""Tanky-Vashai""#,
                r#""Flash Heal""#,
                800,
                150,
            ),
        );
        let player = &parse_all(&heal)[0].players[0];
        assert_eq!(player.healing, 800);
        assert_eq!(player.overheal, 150);

        let swing = advanced_line(
            "SWING_DAMAGE",
            "Aludra-Vashai",
            34,
            &[(9, "40"), (28, "999")],
        );
        assert_eq!(parse_all(&swing)[0].players[0].damage, 40);

        let spell_35 = advanced_line(
            "SPELL_DAMAGE",
            "Aludra-Vashai",
            35,
            &[(10, "\"Fireball\""), (12, "40"), (13, "10"), (31, "999")],
        );
        assert_eq!(parse_all(&spell_35)[0].players[0].damage, 40);

        let swing_35 = advanced_line(
            "SWING_DAMAGE",
            "Aludra-Vashai",
            35,
            &[(9, "999"), (28, "40"), (30, "-1")],
        );
        assert_eq!(parse_all(&swing_35)[0].players[0].damage, 40);
    }

    #[test]
    fn forever_names_strip_region_and_split_known_realms() {
        let cases = [
            ("Van-Gogh-PvP-US", "Van", "Gogh"),
            ("Glo-Rillaa-PvP-US", "Glo", "Rillaa"),
            ("Roshjan-Frigks-PvP-US", "Roshjan", "Frigks"),
            ("Señor-Comrade-PvP-US", "Señor", "Comrade"),
            ("Storm-Shadowbane-PvP-US", "Storm", "Shadowbane"),
            ("Celestian-Silverhand-PvP-US", "Celestian", "Silverhand"),
            ("Aludra-Vashai-PvP-US", "Aludra", "Vashai"),
            ("Aludra-Vashai-PvE-EU", "Aludra", "Vashai"),
            ("Aludra-Vashai-RP-KR", "Aludra", "Vashai"),
            ("Aludra-Vashai-Normal-TW", "Aludra", "Vashai"),
            ("Celestian-Silverhand-PvP-CN", "Celestian", "Silverhand"),
            ("Van-Gogh", "Van", "Gogh"),
            ("Aludra-Vashai", "Aludra", "Vashai"),
        ];
        for (token, name, realm) in cases {
            let text = row(
                "21:00:00.000",
                &spell(
                    "SPELL_DAMAGE",
                    &format!("\"{token}\""),
                    r#""Imp""#,
                    r#""Fireball""#,
                    10,
                    0,
                ),
            );
            let player = &parse_all(&text)[0].players[0];
            assert_eq!(player.name, name, "{token}");
            assert_eq!(player.realm, realm, "{token}");
        }
    }
}
