use raidgate_model::{Combatant, Fight, Gear, GearItem, Spell, SpellKind};

/// GearScoreLite scale (Mirrikat45).
const SCALE: f64 = 1.8618;

const LETTERS: [&str; 7] = ["F", "D", "C", "B", "A", "S", "S+"];

#[derive(Clone, Debug, PartialEq)]
pub struct Rated {
    pub name: String,
    pub realm: String,
    pub class_name: String,
    pub role: String,
    pub gear_score: Option<u32>,
    pub gear_tier: String,
    pub damage: u64,
    pub healing: u64,
    pub overheal: u64,
    pub damage_taken: u64,
    pub deaths: u32,
    pub dps: f64,
    pub hps: f64,
    pub dtps: f64,
    pub dps_score: f64,
    pub heal_score: f64,
    pub tank_score: f64,
    pub dps_tier: String,
    pub heal_tier: String,
    pub tank_tier: String,
    pub invite: String,
    pub reasons: Vec<String>,
    /// The full read of this person for the raid: gear, spells, and the invite.
    pub analysis: Vec<String>,
    pub spells: Vec<Spell>,
}

struct RaidSpec {
    name: &'static str,
    gear: &'static str,
    dps: &'static str,
    healer: &'static str,
    tank: &'static str,
    deaths_dps: u32,
    deaths_healer: u32,
    deaths_tank: u32,
}

const DEEPS: RaidSpec = RaidSpec {
    name: "Barrow Deeps",
    gear: "C",
    dps: "C",
    healer: "C",
    tank: "B",
    deaths_dps: 6,
    deaths_healer: 4,
    deaths_tank: 2,
};

const HYJAL: RaidSpec = RaidSpec {
    name: "Hyjal Summit",
    gear: "B",
    dps: "B",
    healer: "B",
    tank: "A",
    deaths_dps: 8,
    deaths_healer: 6,
    deaths_tank: 3,
};

const ONYXIA: RaidSpec = RaidSpec {
    name: "Onyxia's Lair",
    gear: "B",
    dps: "B",
    healer: "B",
    tank: "A",
    deaths_dps: 4,
    deaths_healer: 3,
    deaths_tank: 2,
};

/// GearScoreLite item score. Floored, and never negative.
pub fn item_score(ilvl: u32, quality: u8, slot_mod: f64) -> u32 {
    let mut quality_scale = 1.0;
    let mut level = ilvl as f64;
    let mut rarity = quality;
    if rarity == 5 {
        quality_scale = 1.3;
        rarity = 4;
    } else if rarity == 0 || rarity == 1 {
        quality_scale = 0.005;
        rarity = 2;
    } else if rarity == 7 {
        // Heirloom: score as a rare of item level 187.05.
        rarity = 3;
        level = 187.05;
    }

    let (anchor, divisor) = if level < 100.0 && rarity == 4 {
        (0.25, 1.6275)
    } else if level <= 120.0 {
        match rarity {
            4 => (26.0, 1.2),
            3 => (0.75, 1.8),
            _ => (8.0, 2.0),
        }
    } else {
        match rarity {
            4 => (91.45, 0.65),
            3 => (81.375, 0.8125),
            _ => (73.0, 1.0),
        }
    };

    let raw = ((level - anchor) / divisor) * slot_mod * SCALE * quality_scale;
    floor_nonneg(raw)
}

/// Letter for a GearScore. `None` means gear was not inspected.
pub fn gear_tier(score: Option<u32>) -> &'static str {
    match score {
        None => "",
        Some(score) if score < 500 => "F",
        Some(score) if score < 742 => "D",
        Some(score) if score < 784 => "C",
        Some(score) if score < 916 => "B",
        Some(score) if score < 1049 => "A",
        Some(score) if score < 1122 => "S",
        Some(_) => "S+",
    }
}

/// Score every combatant for `next_raid`. An unknown raid is Barrow Deeps.
/// An empty zone is not a raid: the invite is `skip`, never yes, backup, or no.
pub fn rate(fight: &Fight, gear: &[Gear], next_raid: &str) -> Vec<Rated> {
    let roles = assign_roles(&fight.players);
    let seconds = if fight.seconds.is_finite() && fight.seconds >= 1.0 {
        fight.seconds
    } else {
        1.0
    };
    let raid = raid_for(next_raid);
    let dps_values = values_for(&fight.players, &roles, "dps", |player| player.damage);
    let heal_values = values_for(&fight.players, &roles, "healer", |player| player.healing);
    let tank_values = values_for(&fight.players, &roles, "tank", |player| player.damage_taken);
    let top_taken = fight
        .players
        .iter()
        .map(|player| player.damage_taken)
        .max()
        .unwrap_or(0);

    fight
        .players
        .iter()
        .zip(roles)
        .map(|(player, role)| {
            let matched = find_gear(gear, &player.name);
            let class_name = matched
                .map(|row| row.class_name.clone())
                .unwrap_or_default();
            let inspected = matched.map(|row| inspected_slots(&row.items));
            let gear_score = matched.map(|row| character_gear_score(&row.items, &row.class_name));
            // A short inspect is a sum, not a letter. F would call the player undergeared.
            let partial = inspected.is_some_and(|count| count < 12);
            let gear_letter = if partial { "" } else { gear_tier(gear_score) };
            let world = fight.zone.is_empty();
            let dps_tier = performance_letter(
                player.damage,
                &dps_values,
                role == "dps",
                player.deaths,
                world,
            );
            let heal_tier = performance_letter(
                player.healing,
                &heal_values,
                role == "healer",
                player.deaths,
                world,
            );
            let tank_tier = performance_letter(
                player.damage_taken,
                &tank_values,
                role == "tank",
                player.deaths,
                world,
            );
            let dps_score = metric_score(player.damage, &dps_values, role == "dps");
            let heal_raw = metric_score(player.healing, &heal_values, role == "healer");
            let heal_score =
                (heal_raw - overheal_penalty(player.healing, player.overheal)).clamp(0.0, 100.0);
            let tank_score = tank_points(player, top_taken);
            let role_letter = match role {
                "healer" => heal_tier,
                "tank" => tank_tier,
                _ => dps_tier,
            };
            let (invite, reasons) = invite_for(
                gear_score,
                gear_letter,
                role,
                role_letter,
                player.deaths,
                raid,
                inspected,
                world,
            );
            let analysis = write_analysis(
                player,
                role,
                gear_score,
                gear_letter,
                matched,
                &dps_tier,
                &heal_tier,
                &tank_tier,
                invite,
                raid.name,
                &fight.players,
                inspected,
                world,
            );
            Rated {
                name: player.name.clone(),
                realm: player.realm.clone(),
                class_name,
                role: role.to_string(),
                gear_score,
                gear_tier: gear_letter.to_string(),
                damage: player.damage,
                healing: player.healing,
                overheal: player.overheal,
                damage_taken: player.damage_taken,
                deaths: player.deaths,
                dps: player.damage as f64 / seconds,
                hps: player.healing as f64 / seconds,
                dtps: player.damage_taken as f64 / seconds,
                dps_score,
                heal_score,
                tank_score,
                dps_tier: dps_tier.to_string(),
                heal_tier: heal_tier.to_string(),
                tank_tier: tank_tier.to_string(),
                invite: invite.to_string(),
                reasons,
                analysis,
                spells: player.spells.clone(),
            }
        })
        .collect()
}

fn write_analysis(
    player: &Combatant,
    role: &str,
    gear_score: Option<u32>,
    gear_letter: &str,
    gear: Option<&Gear>,
    dps_tier: &str,
    heal_tier: &str,
    tank_tier: &str,
    invite: &str,
    raid_name: &str,
    roster: &[Combatant],
    inspected: Option<usize>,
    world: bool,
) -> Vec<String> {
    let role_word = match role {
        "healer" => "healer",
        "tank" => "tank",
        _ => "damage",
    };
    let mut lines = vec![format!(
        "{name} is on {role_word}. {damage} damage ({dps_tier}), {healing} healing ({heal_tier}), {taken} damage taken ({tank_tier}), {deaths} deaths.",
        name = player.name,
        damage = player.damage,
        healing = player.healing,
        taken = player.damage_taken,
        deaths = player.deaths,
    )];

    let raid_damage: u64 = roster.iter().map(|row| row.damage).sum();
    if raid_damage > 0 && player.damage > 0 {
        let share = player.damage.saturating_mul(100) / raid_damage;
        lines.push(format!(
            "{share}% of the fight's damage came from {name}.",
            name = player.name
        ));
    }

    match gear_score {
        Some(score) => {
            if inspected.is_some_and(|count| count < 12) {
                let count = inspected.unwrap_or(0);
                lines.push(format!(
                    "Gear score {score} is incomplete. Only {count} of 16 slots were inspected. A full set of item-level 66 epics is 916, the start of A. B is 784 through 915."
                ));
            } else {
                lines.push(format!(
                    "Gear score {score} is {gear_letter}. A full set of item-level 66 epics is 916, the start of A. B is 784 through 915."
                ));
            }
            if let Some(gear) = gear {
                let mut weak: Vec<(u32, String)> = gear
                    .items
                    .iter()
                    .filter(|item| item.slot != 4 && item.slot != 19)
                    .map(|item| {
                        let key = loc_key(&item.equip_loc);
                        let score = item_score(item.ilvl, item.quality, slot_mod_of(&key));
                        let label = format!(
                            "{slot} {quality} item level {ilvl} ({score})",
                            slot = slot_label(&key),
                            quality = quality_word(item.quality),
                            ilvl = item.ilvl,
                        );
                        (score, label)
                    })
                    .collect();
                weak.sort_by_key(|row| row.0);
                let shown: Vec<&str> = weak.iter().take(3).map(|row| row.1.as_str()).collect();
                if !shown.is_empty() {
                    lines.push(format!("Weakest pieces: {}.", shown.join("; ")));
                }
            }
        }
        None => lines.push(
            "Gear was not in this upload. The invite stays backup until the addon inspect is stored with the fight."
                .to_string(),
        ),
    }

    if let Some(top) = player.spells.iter().max_by_key(|spell| spell.amount) {
        let total = match top.kind {
            SpellKind::Damage => player.damage,
            SpellKind::Heal => player.healing,
        };
        let share = if total == 0 {
            0
        } else {
            top.amount.saturating_mul(100) / total
        };
        let kind = match top.kind {
            SpellKind::Damage => "damage",
            SpellKind::Heal => "healing",
        };
        lines.push(format!(
            "Largest {kind} spell is {name} for {amount} ({share}% of that total).",
            name = top.name,
            amount = top.amount
        ));
    }

    // Healing on the combatant is already effective. Overheal stays a separate total.
    if player.overheal > 0 {
        let heal_all = player.healing.saturating_add(player.overheal);
        if heal_all > 0 {
            let pct = player.overheal.saturating_mul(100) / heal_all;
            lines.push(format!(
                "{pct}% of healing was overheal ({over} of {all}).",
                over = player.overheal,
                all = heal_all
            ));
        }
    }

    if world {
        // A world scrape is not an invite to the next named raid.
        lines.push("It is not a raid pull.".to_string());
    } else {
        lines.push(format!("Invite for {raid_name} is {invite}."));
    }
    lines.push(next_step(
        role,
        gear_score,
        gear_letter,
        invite,
        player,
        inspected,
    ));
    lines
}

fn next_step(
    role: &str,
    gear_score: Option<u32>,
    gear_letter: &str,
    invite: &str,
    player: &Combatant,
    inspected: Option<usize>,
) -> String {
    if gear_score.is_none() {
        return "Next: stand in range out of combat so RaidGate can inspect gear.".to_string();
    }
    if inspected.is_some_and(|count| count < 12) {
        return "Next: stand in range out of combat so RaidGate can finish the inspect. This score is incomplete.".to_string();
    }
    if invite == "yes" {
        return format!(
            "Next: Gear {gear_letter} and the {role} numbers already clear this raid. Hold the deaths at {deaths}.",
            deaths = player.deaths
        );
    }
    if role == "healer" && player.overheal > 0 {
        let heal_all = player.healing.saturating_add(player.overheal);
        if heal_all > 0 && player.overheal.saturating_mul(100) / heal_all >= 40 {
            return "Next: cancel heals on full targets. Overheal is most of the healing."
                .to_string();
        }
    }
    if role == "tank" && player.deaths > 0 {
        return "Next: cut the deaths. A tank death moves the invite faster than another upgrade."
            .to_string();
    }
    "Next: replace the weakest pieces above. The letter moves when the whole set crosses the next band.".to_string()
}

fn slot_label(key: &str) -> &'static str {
    match key {
        "HEAD" => "head",
        "NECK" => "neck",
        "SHOULDER" => "shoulders",
        "CHEST" | "ROBE" => "chest",
        "WAIST" => "waist",
        "LEGS" => "legs",
        "FEET" => "feet",
        "WRIST" => "wrists",
        "HAND" => "hands",
        "FINGER" => "ring",
        "TRINKET" => "trinket",
        "CLOAK" => "cloak",
        "WEAPONMAINHAND" | "WEAPON" => "weapon",
        "WEAPONOFFHAND" | "HOLDABLE" => "off-hand",
        "SHIELD" => "shield",
        "2HWEAPON" => "two-hander",
        "RANGED" | "THROWN" | "RANGEDRIGHT" | "RELIC" => "ranged",
        _ => "slot",
    }
}

fn quality_word(quality: u8) -> &'static str {
    match quality {
        5 => "legendary",
        4 => "epic",
        3 => "rare",
        2 => "uncommon",
        _ => "common",
    }
}

fn floor_nonneg(raw: f64) -> u32 {
    if !raw.is_finite() || raw <= 0.0 {
        return 0;
    }
    let floored = raw.floor();
    if floored >= u32::MAX as f64 {
        u32::MAX
    } else {
        floored as u32
    }
}

fn loc_key(equip_loc: &str) -> String {
    let upper = equip_loc.trim().to_ascii_uppercase();
    upper.strip_prefix("INVTYPE_").unwrap_or(&upper).to_string()
}

fn slot_mod_of(key: &str) -> f64 {
    match key {
        "HEAD" | "CHEST" | "ROBE" | "WEAPONMAINHAND" | "WEAPONOFFHAND" | "WEAPON" | "SHIELD"
        | "HOLDABLE" => 1.0,
        "2HWEAPON" => 2.0,
        "SHOULDER" | "WAIST" | "FEET" | "HAND" => 0.75,
        "LEGS" => 1.0,
        "NECK" | "WRIST" | "FINGER" | "TRINKET" | "CLOAK" => 0.5625,
        "RANGED" | "THROWN" | "RANGEDRIGHT" | "RELIC" => 0.3164,
        _ => 0.0,
    }
}

fn is_offhand(slot: u8, key: &str) -> bool {
    matches!(key, "WEAPONOFFHAND" | "SHIELD" | "HOLDABLE") || (slot == 17 && key == "WEAPON")
}

fn is_hunter_melee(key: &str) -> bool {
    matches!(
        key,
        "WEAPONMAINHAND" | "WEAPONOFFHAND" | "WEAPON" | "2HWEAPON" | "SHIELD" | "HOLDABLE"
    )
}

fn is_hunter_ranged(key: &str) -> bool {
    matches!(key, "RANGED" | "THROWN" | "RANGEDRIGHT" | "RELIC")
}

/// Gear rows that count, excluding shirt (4) and tabard (19). Duplicate slots count.
fn inspected_slots(items: &[GearItem]) -> usize {
    items
        .iter()
        .filter(|item| item.slot != 4 && item.slot != 19)
        .count()
}

fn character_gear_score(items: &[GearItem], class_name: &str) -> u32 {
    let counted: Vec<(&GearItem, String)> = items
        .iter()
        .filter(|item| item.slot != 4 && item.slot != 19)
        .map(|item| (item, loc_key(&item.equip_loc)))
        .collect();
    if counted.is_empty() {
        return 0;
    }
    let hunter = class_name.trim().eq_ignore_ascii_case("hunter");
    let has_two_hand = counted.iter().any(|(_, key)| key == "2HWEAPON");
    let has_offhand = counted.iter().any(|(item, key)| is_offhand(item.slot, key));
    let halve_weapons = has_two_hand && has_offhand;
    let mut total = 0.0;
    for (item, key) in &counted {
        let mut score = f64::from(item_score(item.ilvl, item.quality, slot_mod_of(key)));
        if hunter && is_hunter_melee(key) {
            score *= 0.3164;
        } else if hunter && is_hunter_ranged(key) {
            score *= 5.3224;
        }
        if halve_weapons && (key == "2HWEAPON" || is_offhand(item.slot, key)) {
            score *= 0.5;
        }
        total += score;
    }
    // The 1e-6 keeps a float like n.999999 from flooring to n.
    floor_nonneg(total + 1e-6)
}

fn find_gear<'a>(gear: &'a [Gear], name: &str) -> Option<&'a Gear> {
    gear.iter().find(|row| row.name.eq_ignore_ascii_case(name))
}

fn assign_roles(players: &[Combatant]) -> Vec<&'static str> {
    let mut roles = vec![None; players.len()];
    for (index, player) in players.iter().enumerate() {
        if player.healing > 0 && (player.healing as u128) > (player.damage as u128) * 2 {
            roles[index] = Some("healer");
        }
    }
    let total_taken: u128 = players
        .iter()
        .map(|player| player.damage_taken as u128)
        .sum();
    let open: Vec<usize> = roles
        .iter()
        .enumerate()
        .filter_map(|(index, role)| role.is_none().then_some(index))
        .collect();
    let qualifiers: Vec<usize> = open
        .iter()
        .copied()
        .filter(|&index| {
            let player = &players[index];
            (player.damage_taken as u128).saturating_mul(4) >= total_taken
                && player.damage_taken > player.damage
        })
        .collect();
    if !qualifiers.is_empty() {
        for index in qualifiers {
            roles[index] = Some("tank");
        }
    } else if !open.is_empty() {
        let mut ranked = open;
        ranked.sort_by(|&left, &right| {
            players[right]
                .damage_taken
                .cmp(&players[left].damage_taken)
                .then(left.cmp(&right))
        });
        let top = ranked[0];
        let top_taken = players[top].damage_taken as u128;
        let next_taken = if ranked.len() > 1 {
            players[ranked[1]].damage_taken as u128
        } else {
            0
        };
        if top_taken > 0 && top_taken >= next_taken.saturating_mul(2) {
            roles[top] = Some("tank");
        }
    }
    roles
        .into_iter()
        .map(|role| role.unwrap_or("dps"))
        .collect()
}

fn values_for(
    players: &[Combatant],
    roles: &[&str],
    role: &str,
    metric: impl Fn(&Combatant) -> u64,
) -> Vec<u64> {
    players
        .iter()
        .zip(roles)
        .filter(|(_, assigned)| **assigned == role)
        .map(|(player, _)| metric(player))
        .collect()
}

fn percentile(value: u64, population: &[u64]) -> f64 {
    if value == 0 || population.is_empty() {
        return 0.0;
    }
    let at_or_below = population.iter().filter(|sample| **sample <= value).count();
    100.0 * at_or_below as f64 / population.len() as f64
}

fn metric_score(value: u64, population: &[u64], in_role: bool) -> f64 {
    if in_role {
        percentile(value, population)
    } else if value == 0 {
        0.0
    } else {
        // Off-role output is scored as a group of one.
        100.0
    }
}

fn distinct_higher(value: u64, population: &[u64]) -> usize {
    let mut higher: Vec<u64> = population
        .iter()
        .copied()
        .filter(|sample| *sample > value)
        .collect();
    higher.sort_unstable();
    higher.dedup();
    higher.len()
}

fn letter_rank(letter: &str) -> usize {
    LETTERS
        .iter()
        .position(|candidate| *candidate == letter)
        .unwrap_or(0)
}

fn drop_letter(letter: &str, steps: usize) -> &'static str {
    LETTERS[letter_rank(letter).saturating_sub(steps)]
}

fn performance_letter(
    value: u64,
    population: &[u64],
    in_role: bool,
    deaths: u32,
    world: bool,
) -> &'static str {
    if !in_role {
        if value == 0 {
            return "F";
        }
        return if deaths < 3 { "A" } else { "C" };
    }
    if value == 0 {
        return "F";
    }
    let size = population.len();
    if size < 4 {
        let higher = distinct_higher(value, population);
        let letter = match higher {
            0 => "A",
            1 => "B",
            2 => "C",
            _ => "F",
        };
        return if deaths >= 3 {
            drop_letter(letter, 2)
        } else {
            letter
        };
    }
    let pct = percentile(value, population);
    // A world scrape is not a raid. S and S+ are reserved for a named instance.
    if !world && size >= 8 && pct >= 90.0 && deaths == 0 {
        return "S+";
    }
    if !world && size >= 8 && pct >= 75.0 {
        return "S";
    }
    if pct >= 60.0 {
        "A"
    } else if pct >= 40.0 {
        "B"
    } else if pct >= 20.0 {
        "C"
    } else if pct >= 10.0 {
        "D"
    } else {
        "F"
    }
}

fn overheal_penalty(healing: u64, overheal: u64) -> f64 {
    let healing = healing as f64;
    let overheal = overheal as f64;
    let denom = (healing + overheal).max(1.0);
    (overheal / denom * 30.0).min(30.0)
}

fn tank_points(player: &Combatant, top_taken: u64) -> f64 {
    let survival = (100.0 - 15.0 * f64::from(player.deaths)).max(0.0);
    let soak = 100.0 * player.damage_taken as f64 / top_taken.max(1) as f64;
    let uptime = if player.damage_taken > 0 || player.damage > 0 || player.healing > 0 {
        100.0
    } else {
        0.0
    };
    (0.45 * survival + 0.35 * soak + 0.20 * uptime).clamp(0.0, 100.0)
}

fn raid_for(next_raid: &str) -> &'static RaidSpec {
    match next_raid.trim().to_ascii_lowercase().as_str() {
        "hyjal" => &HYJAL,
        "onyxia" => &ONYXIA,
        _ => &DEEPS,
    }
}

fn role_floor(raid: &'static RaidSpec, role: &str) -> &'static str {
    match role {
        "healer" => raid.healer,
        "tank" => raid.tank,
        _ => raid.dps,
    }
}

fn death_cap(raid: &RaidSpec, role: &str) -> u32 {
    match role {
        "healer" => raid.deaths_healer,
        "tank" => raid.deaths_tank,
        _ => raid.deaths_dps,
    }
}

fn shortfall(have: &str, need: &str) -> usize {
    letter_rank(need).saturating_sub(letter_rank(have))
}

fn metric_name(role: &str) -> &'static str {
    match role {
        "healer" => "Healing",
        "tank" => "Tank",
        _ => "Damage",
    }
}

/// Yes when gear, the role letter, and deaths all clear.
/// Backup is exactly one miss: one letter total, or deaths at most two over the cap.
/// Missing gear is a backup when the role letter is at least C and deaths are inside the cap.
/// Fewer than 12 inspected slots is never a yes. A passing role letter is backup.
/// `world` means the fight zone was empty. That is not a raid, so the invite is skip.
fn invite_for(
    gear_score: Option<u32>,
    gear_letter: &str,
    role: &str,
    role_letter: &str,
    deaths: u32,
    raid: &'static RaidSpec,
    inspected: Option<usize>,
    world: bool,
) -> (&'static str, Vec<String>) {
    if world {
        return (
            "skip",
            vec!["This was not inside a raid. No invite.".to_string()],
        );
    }
    let cap = death_cap(raid, role);
    let floor = role_floor(raid, role);
    let partial = inspected.is_some_and(|count| count < 12);
    let gear_line = if partial {
        format!(
            "Only {} of 16 slots were inspected.",
            inspected.unwrap_or(0)
        )
    } else if gear_score.is_none() {
        "Gear was not inspected.".to_string()
    } else {
        format!(
            "Gear is {gear_letter} and {} wants {}.",
            raid.name, raid.gear
        )
    };
    let unit = if deaths == 1 { "time" } else { "times" };
    let reasons = vec![
        gear_line,
        format!(
            "{} rank is {role_letter} and {} wants {floor}.",
            metric_name(role),
            raid.name
        ),
        format!("Died {deaths} {unit}; the {role} cap is {cap}."),
    ];
    if partial {
        // The partial sum is not a gear letter, so it cannot add a miss or a yes.
        let role_short = shortfall(role_letter, floor);
        if role_short == 0 && deaths <= cap {
            return ("backup", reasons);
        }
        if role_short == 1 && deaths <= cap {
            return ("backup", reasons);
        }
        if role_short == 0 && deaths <= cap.saturating_add(2) {
            return ("backup", reasons);
        }
        return ("no", reasons);
    }
    if gear_score.is_none() {
        if letter_rank(role_letter) >= letter_rank("C") && deaths <= cap {
            return ("backup", reasons);
        }
        return ("no", reasons);
    }
    let gear_short = shortfall(gear_letter, raid.gear);
    let role_short = shortfall(role_letter, floor);
    if gear_short == 0 && role_short == 0 && deaths <= cap {
        return ("yes", reasons);
    }
    if gear_short + role_short == 1 && deaths <= cap {
        return ("backup", reasons);
    }
    if gear_short == 0 && role_short == 0 && deaths <= cap.saturating_add(2) {
        return ("backup", reasons);
    }
    ("no", reasons)
}

#[cfg(test)]
mod tests {
    use super::*;
    use raidgate_model::{Combatant, Fight, Gear, GearItem, Spell, SpellKind};

    fn item(slot: u8, equip_loc: &str, ilvl: u32, quality: u8) -> GearItem {
        GearItem {
            slot,
            ilvl,
            quality,
            equip_loc: equip_loc.to_string(),
        }
    }

    fn heads(count: usize) -> Vec<GearItem> {
        // Same slot on purpose: only shirt and tabard are ignored, not duplicates.
        (0..count).map(|_| item(1, "INVTYPE_HEAD", 66, 4)).collect()
    }

    /// Pad a score dial up to 12 counted rows so the letter tests stay full inspects.
    fn complete(mut items: Vec<GearItem>) -> Vec<GearItem> {
        let extras = [
            (2u8, "INVTYPE_NECK"),
            (3, "INVTYPE_SHOULDER"),
            (5, "INVTYPE_CHEST"),
            (6, "INVTYPE_WAIST"),
            (7, "INVTYPE_LEGS"),
            (8, "INVTYPE_FEET"),
            (9, "INVTYPE_WRIST"),
            (10, "INVTYPE_HAND"),
            (11, "INVTYPE_FINGER"),
            (12, "INVTYPE_FINGER"),
            (13, "INVTYPE_TRINKET"),
            (14, "INVTYPE_TRINKET"),
            (15, "INVTYPE_CLOAK"),
            (16, "INVTYPE_WEAPONMAINHAND"),
            (17, "INVTYPE_WEAPONOFFHAND"),
            (18, "INVTYPE_RANGED"),
        ];
        for (slot, loc) in extras {
            if inspected_slots(&items) >= 12 {
                break;
            }
            items.push(item(slot, loc, 1, 0));
        }
        items
    }

    fn gear(name: &str, class_name: &str, items: Vec<GearItem>) -> Gear {
        Gear {
            name: name.to_string(),
            realm: "Realm".to_string(),
            class_name: class_name.to_string(),
            items,
        }
    }

    fn player(name: &str) -> Combatant {
        Combatant::new(name, "Realm")
    }

    fn fight(seconds: f64, players: Vec<Combatant>) -> Fight {
        Fight {
            zone: "Test".to_string(),
            seconds,
            players,
        }
    }

    fn full_epic_set() -> Vec<GearItem> {
        let layout = [
            (1, "INVTYPE_HEAD"),
            (2, "INVTYPE_NECK"),
            (3, "INVTYPE_SHOULDER"),
            (5, "INVTYPE_CHEST"),
            (6, "INVTYPE_WAIST"),
            (7, "INVTYPE_LEGS"),
            (8, "INVTYPE_FEET"),
            (9, "INVTYPE_WRIST"),
            (10, "INVTYPE_HAND"),
            (11, "INVTYPE_FINGER"),
            (12, "INVTYPE_FINGER"),
            (13, "INVTYPE_TRINKET"),
            (14, "INVTYPE_TRINKET"),
            (15, "INVTYPE_CLOAK"),
            (16, "INVTYPE_WEAPONMAINHAND"),
            (17, "INVTYPE_WEAPONOFFHAND"),
            (18, "INVTYPE_RANGED"),
        ];
        let mut items: Vec<GearItem> = layout
            .into_iter()
            .map(|(slot, loc)| item(slot, loc, 66, 4))
            .collect();
        items.push(item(4, "INVTYPE_BODY", 1, 1));
        items.push(item(19, "INVTYPE_TABARD", 60, 4));
        items
    }

    fn score_of(class_name: &str, items: Vec<GearItem>) -> u32 {
        let row = rate(
            &fight(10.0, vec![player("Hero")]),
            &[gear("hero", class_name, items)],
            "deeps",
        );
        row[0].gear_score.expect("inspected")
    }

    #[test]
    fn item_score_vectors() {
        assert_eq!(item_score(66, 4, 1.0), 75);
        assert_eq!(item_score(76, 4, 1.0), 86);
        assert_eq!(item_score(60, 3, 1.0), 61);
        assert_eq!(item_score(52, 2, 1.0), 40);
        assert_eq!(item_score(66, 4, 0.3164), 23);
        assert_eq!(item_score(76, 4, 2.0), 173);
        assert_eq!(item_score(66, 5, 1.0), 97);
        assert_eq!(item_score(60, 7, 1.0), 242);
        assert_eq!(item_score(300, 7, 1.0), 242);
        assert_eq!(item_score(66, 0, 1.0), 0);
        assert_eq!(item_score(1, 2, 1.0), 0);
        assert_eq!(item_score(66, 4, 0.0), 0);
        assert_eq!(item_score(100, 4, 1.0), 114);
        assert_eq!(item_score(120, 4, 1.0), 145);
        assert_eq!(item_score(121, 4, 1.0), 84);
    }

    #[test]
    fn gear_tier_bounds() {
        assert_eq!(gear_tier(None), "");
        assert_eq!(gear_tier(Some(0)), "F");
        assert_eq!(gear_tier(Some(499)), "F");
        assert_eq!(gear_tier(Some(500)), "D");
        assert_eq!(gear_tier(Some(741)), "D");
        assert_eq!(gear_tier(Some(742)), "C");
        assert_eq!(gear_tier(Some(783)), "C");
        assert_eq!(gear_tier(Some(784)), "B");
        assert_eq!(gear_tier(Some(915)), "B");
        assert_eq!(gear_tier(Some(916)), "A");
        assert_eq!(gear_tier(Some(1048)), "A");
        assert_eq!(gear_tier(Some(1049)), "S");
        assert_eq!(gear_tier(Some(1121)), "S");
        assert_eq!(gear_tier(Some(1122)), "S+");
    }

    #[test]
    fn full_epic_set_is_916_and_weapons_follow_hunter_rules() {
        assert_eq!(score_of("Mage", full_epic_set()), 916);
        assert_eq!(score_of("mage", full_epic_set()), 916);
        let two_hand = item(16, "INVTYPE_2HWEAPON", 76, 4);
        let offhand = item(17, "INVTYPE_WEAPONOFFHAND", 66, 4);
        assert_eq!(score_of("Warrior", vec![two_hand.clone()]), 173);
        assert_eq!(
            score_of("Warrior", vec![two_hand.clone(), offhand.clone()]),
            124
        );
        assert_eq!(score_of("hunter", vec![two_hand, offhand]), 39);
        let main = item(16, "INVTYPE_WEAPONMAINHAND", 66, 4);
        let shield = item(17, "INVTYPE_SHIELD", 66, 4);
        let ranged = item(18, "INVTYPE_RANGED", 66, 4);
        assert_eq!(score_of("Warrior", vec![main.clone(), shield.clone()]), 150);
        assert_eq!(score_of("Hunter", vec![shield]), 23);
        assert_eq!(score_of("HUNTER", vec![main, ranged]), 146);
        assert_eq!(score_of("Warrior", vec![item(1, "NOT_A_SLOT", 66, 4)]), 0);
        // A one-hand weapon in the offhand slot counts as the offhand.
        assert_eq!(
            score_of(
                "Warrior",
                vec![item(16, "2HWEAPON", 76, 4), item(17, "WEAPON", 66, 4),]
            ),
            124
        );
    }

    #[test]
    fn roles_scores_and_barrow_reasons() {
        let mut mage = player("Mage");
        mage.damage = 5000;
        let mut priest = player("Priest");
        priest.damage = 200;
        priest.healing = 7000;
        priest.overheal = 3000;
        let mut warrior = player("Warrior");
        warrior.damage = 800;
        warrior.damage_taken = 9000;
        warrior.deaths = 4;
        let rows = rate(
            &fight(100.0, vec![mage, priest, warrior]),
            &[
                gear("mage", "Mage", full_epic_set()),
                gear("PRIEST", "Priest", complete(heads(8))),
                gear("Warrior", "Warrior", complete(heads(6))),
            ],
            "deeps",
        );
        assert_eq!(
            rows.iter().map(|row| row.role.as_str()).collect::<Vec<_>>(),
            ["dps", "healer", "tank"]
        );
        let mage = &rows[0];
        assert_eq!(mage.class_name, "Mage");
        assert_eq!(mage.gear_score, Some(916));
        assert_eq!(mage.gear_tier, "A");
        assert_eq!(mage.dps, 50.0);
        assert_eq!(mage.hps, 0.0);
        assert_eq!(mage.dtps, 0.0);
        assert_eq!(mage.dps_score, 100.0);
        assert_eq!(mage.heal_score, 0.0);
        assert_eq!(mage.tank_score, 65.0);
        assert_eq!(
            (
                mage.dps_tier.as_str(),
                mage.heal_tier.as_str(),
                mage.tank_tier.as_str()
            ),
            ("A", "F", "F")
        );
        assert_eq!(mage.invite, "yes");
        assert_eq!(
            mage.reasons,
            [
                "Gear is A and Barrow Deeps wants C.",
                "Damage rank is A and Barrow Deeps wants C.",
                "Died 0 times; the dps cap is 6.",
            ]
        );

        let priest = &rows[1];
        assert_eq!(priest.gear_score, Some(600));
        assert_eq!(priest.gear_tier, "D");
        assert_eq!(priest.dps, 2.0);
        assert_eq!(priest.hps, 70.0);
        assert_eq!(priest.dps_score, 100.0);
        assert_eq!(priest.heal_score, 91.0);
        assert_eq!(priest.tank_score, 65.0);
        assert_eq!(
            (
                priest.dps_tier.as_str(),
                priest.heal_tier.as_str(),
                priest.tank_tier.as_str()
            ),
            ("A", "A", "F")
        );
        assert_eq!(priest.invite, "backup");
        assert_eq!(
            priest.reasons,
            [
                "Gear is D and Barrow Deeps wants C.",
                "Healing rank is A and Barrow Deeps wants C.",
                "Died 0 times; the healer cap is 4.",
            ]
        );

        let warrior = &rows[2];
        assert_eq!(warrior.gear_score, Some(450));
        assert_eq!(warrior.gear_tier, "F");
        assert_eq!(warrior.dps, 8.0);
        assert_eq!(warrior.dtps, 90.0);
        assert_eq!(warrior.dps_score, 100.0);
        assert_eq!(warrior.heal_score, 0.0);
        assert_eq!(warrior.tank_score, 73.0);
        assert_eq!(
            (
                warrior.dps_tier.as_str(),
                warrior.heal_tier.as_str(),
                warrior.tank_tier.as_str()
            ),
            ("C", "F", "C")
        );
        assert_eq!(warrior.invite, "no");
        assert_eq!(
            warrior.reasons,
            [
                "Gear is F and Barrow Deeps wants C.",
                "Tank rank is C and Barrow Deeps wants B.",
                "Died 4 times; the tank cap is 2.",
            ]
        );
    }

    #[test]
    fn missing_gear_and_unknown_raid() {
        let mut rogue = player("Rogue");
        rogue.damage = 1000;
        rogue.deaths = 2;
        let row = &rate(&fight(50.0, vec![rogue]), &[], "onyxia")[0];
        assert_eq!(row.gear_score, None);
        assert_eq!(row.gear_tier, "");
        assert_eq!(row.class_name, "");
        assert_eq!(row.dps_tier, "A");
        assert_eq!(row.invite, "backup");
        assert_eq!(
            row.reasons,
            [
                "Gear was not inspected.",
                "Damage rank is A and Onyxia's Lair wants B.",
                "Died 2 times; the dps cap is 4.",
            ]
        );

        let quiet = &rate(&fight(50.0, vec![player("Rogue")]), &[], "  DEEPS ")[0];
        assert_eq!(quiet.dps_tier, "F");
        assert_eq!(quiet.invite, "no");

        let mut over = player("Rogue");
        over.damage = 1000;
        over.deaths = 9;
        let over = &rate(&fight(50.0, vec![over]), &[], "karazhan")[0];
        assert_eq!(over.invite, "no");
        assert_eq!(over.reasons[0], "Gear was not inspected.");
        assert!(over.reasons[1].contains("Barrow Deeps"));
    }

    #[test]
    fn large_group_percentiles_and_small_group_deaths() {
        let mut players = Vec::new();
        let mut gear_rows = Vec::new();
        for (index, damage) in [80, 70, 60, 50, 40, 30, 20, 10].into_iter().enumerate() {
            let name = format!("P{index}");
            let mut person = player(&name);
            person.damage = damage;
            players.push(person);
            gear_rows.push(gear(&name, "Mage", full_epic_set()));
        }
        let report = rate(&fight(100.0, players.clone()), &gear_rows, "hyjal");
        assert_eq!(
            report
                .iter()
                .map(|row| row.dps_tier.as_str())
                .collect::<Vec<_>>(),
            ["S+", "S", "S", "A", "B", "C", "C", "D"]
        );
        assert_eq!(
            report.iter().map(|row| row.dps_score).collect::<Vec<_>>(),
            [100.0, 87.5, 75.0, 62.5, 50.0, 37.5, 25.0, 12.5]
        );
        // Hyjal wants damage B. C is one short, D is two short.
        assert_eq!(
            report
                .iter()
                .map(|row| row.invite.as_str())
                .collect::<Vec<_>>(),
            ["yes", "yes", "yes", "yes", "yes", "backup", "backup", "no"]
        );

        let mut died = players.clone();
        died[0].deaths = 1;
        let top = &rate(&fight(100.0, died), &gear_rows, "hyjal")[0];
        assert_eq!(top.dps_tier, "S");
        assert_eq!(top.invite, "yes");
        assert!(top
            .reasons
            .iter()
            .any(|line| line == "Died 1 time; the dps cap is 8."));

        let mut tied = Vec::new();
        for index in 0..8 {
            let mut person = player(&format!("T{index}"));
            person.damage = 100;
            tied.push(person);
        }
        let tied_report = rate(&fight(10.0, tied), &[], "deeps");
        assert!(tied_report
            .iter()
            .all(|row| row.dps_tier == "S+" && row.dps_score == 100.0));

        let zeros: Vec<Combatant> = (0..8).map(|index| player(&format!("Z{index}"))).collect();
        let zero_report = rate(&fight(10.0, zeros), &[], "deeps");
        assert!(zero_report
            .iter()
            .all(|row| row.dps_tier == "F" && row.dps_score == 0.0 && row.invite == "no"));

        let mut band = Vec::new();
        for (index, damage) in [50, 40, 30, 20, 10].into_iter().enumerate() {
            let mut person = player(&format!("B{index}"));
            person.damage = damage;
            if index == 0 {
                person.deaths = 5;
            }
            band.push(person);
        }
        let band_report = rate(&fight(10.0, band), &[], "deeps");
        assert_eq!(
            band_report
                .iter()
                .map(|row| row.dps_score)
                .collect::<Vec<_>>(),
            [100.0, 80.0, 60.0, 40.0, 20.0]
        );
        assert_eq!(
            band_report
                .iter()
                .map(|row| row.dps_tier.as_str())
                .collect::<Vec<_>>(),
            ["A", "A", "A", "B", "C"]
        );

        let mut wide = Vec::new();
        for damage in (1..=20).rev() {
            let mut person = player(&format!("W{damage}"));
            person.damage = damage;
            wide.push(person);
        }
        let wide_report = rate(&fight(10.0, wide), &[], "onyxia");
        assert_eq!(wide_report[0].dps_tier, "S+");
        assert_eq!(wide_report[18].dps_score, 10.0);
        assert_eq!(wide_report[18].dps_tier, "D");
        assert_eq!(wide_report[19].dps_score, 5.0);
        assert_eq!(wide_report[19].dps_tier, "F");

        let mut small = Vec::new();
        for (name, damage, deaths) in [("A", 300, 3), ("B", 200, 0), ("C", 40, 3)] {
            let mut person = player(name);
            person.damage = damage;
            person.deaths = deaths;
            small.push(person);
        }
        let letters: Vec<_> = rate(&fight(10.0, small), &[], "deeps")
            .into_iter()
            .map(|row| row.dps_tier)
            .collect();
        assert_eq!(letters, ["C", "B", "F"]);

        let mut tied_small = Vec::new();
        for (name, damage, deaths) in [("A", 100, 3), ("B", 100, 0), ("C", 50, 0)] {
            let mut person = player(name);
            person.damage = damage;
            person.deaths = deaths;
            tied_small.push(person);
        }
        let tied_small = rate(&fight(10.0, tied_small), &[], "deeps");
        assert_eq!(
            tied_small
                .iter()
                .map(|row| row.dps_tier.as_str())
                .collect::<Vec<_>>(),
            ["C", "A", "B"]
        );
        assert_eq!(tied_small[0].dps_score, 100.0);
        assert_eq!(tied_small[1].dps_score, 100.0);
        assert!((tied_small[2].dps_score - 100.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn role_detection_and_off_role_letters() {
        let mut pair_a = player("MT");
        pair_a.damage = 100;
        pair_a.damage_taken = 5000;
        let mut pair_b = player("OT");
        pair_b.damage = 100;
        pair_b.damage_taken = 4000;
        let mut pair_c = player("Mage");
        pair_c.damage = 8000;
        pair_c.damage_taken = 100;
        assert_eq!(
            rate(&fight(10.0, vec![pair_a, pair_b, pair_c]), &[], "deeps")
                .into_iter()
                .map(|row| row.role)
                .collect::<Vec<_>>(),
            ["tank", "tank", "dps"]
        );

        let mut bear = player("Bear");
        bear.damage = 5000;
        bear.damage_taken = 3000;
        let mut cat = player("Cat");
        cat.damage = 4000;
        cat.damage_taken = 500;
        assert_eq!(
            rate(&fight(10.0, vec![bear.clone(), cat]), &[], "deeps")
                .into_iter()
                .map(|row| row.role)
                .collect::<Vec<_>>(),
            ["tank", "dps"]
        );
        let mut close = player("Cat");
        close.damage = 4000;
        close.damage_taken = 2000;
        assert_eq!(
            rate(&fight(10.0, vec![bear, close]), &[], "deeps")
                .into_iter()
                .map(|row| row.role)
                .collect::<Vec<_>>(),
            ["dps", "dps"]
        );

        let mut anchor = player("Bear");
        anchor.damage_taken = 10_000;
        let mut off = player("Mage");
        off.damage = 100;
        off.healing = 40;
        off.damage_taken = 25;
        let row = &rate(&fight(10.0, vec![off, anchor.clone()]), &[], "deeps")[0];
        assert_eq!(row.role, "dps");
        assert_eq!(
            (
                row.dps_tier.as_str(),
                row.heal_tier.as_str(),
                row.tank_tier.as_str()
            ),
            ("A", "A", "A")
        );
        assert_eq!(row.heal_score, 100.0);

        let mut punished = player("Mage");
        punished.damage = 100;
        punished.healing = 50;
        punished.overheal = 50;
        let punished = &rate(&fight(10.0, vec![punished]), &[], "deeps")[0];
        assert_eq!(punished.role, "dps");
        assert_eq!(punished.heal_score, 85.0);
        assert_eq!(punished.heal_tier, "A");

        let mut dead = player("Mage");
        dead.damage = 100;
        dead.healing = 40;
        dead.damage_taken = 25;
        dead.deaths = 3;
        let dead = &rate(&fight(10.0, vec![dead, anchor]), &[], "deeps")[0];
        assert_eq!(dead.role, "dps");
        assert_eq!(
            (
                dead.dps_tier.as_str(),
                dead.heal_tier.as_str(),
                dead.tank_tier.as_str()
            ),
            ("C", "C", "C")
        );

        let mut fast = player("Mage");
        fast.damage = 10;
        let fast = &rate(&fight(0.2, vec![fast]), &[], "no-such-raid")[0];
        assert_eq!(fast.dps, 10.0);
        assert_eq!(fast.invite, "backup");
    }

    #[test]
    fn invite_floors_and_one_miss() {
        fn solo(
            role_stat: &str,
            gear_items: Option<Vec<GearItem>>,
            deaths: u32,
            raid: &str,
        ) -> String {
            let mut person = player("Mage");
            person.deaths = deaths;
            match role_stat {
                "healer" => person.healing = 1000,
                "tank" => person.damage_taken = 1000,
                _ => person.damage = 100,
            }
            let gear_rows = match gear_items {
                Some(items) => vec![gear("Mage", "Mage", complete(items))],
                None => Vec::new(),
            };
            rate(&fight(10.0, vec![person]), &gear_rows, raid)[0]
                .invite
                .clone()
        }

        assert_eq!(solo("dps", Some(heads(10)), 0, "deeps"), "yes");
        assert_eq!(solo("dps", Some(heads(8)), 0, "deeps"), "backup");
        assert_eq!(solo("dps", Some(heads(6)), 0, "deeps"), "no");
        assert_eq!(solo("dps", Some(heads(11)), 0, "hyjal"), "yes");
        assert_eq!(solo("dps", Some(heads(10)), 0, "hyjal"), "backup");
        assert_eq!(solo("dps", Some(heads(11)), 0, "onyxia"), "yes");
        assert_eq!(solo("dps", Some(heads(10)), 0, "Onyxia"), "backup");
        assert_eq!(solo("dps", None, 0, "deeps"), "backup");
        assert_eq!(solo("dps", None, 7, "deeps"), "no");
        assert_eq!(solo("healer", Some(full_epic_set()), 0, "hyjal"), "yes");
        assert_eq!(solo("tank", Some(full_epic_set()), 0, "deeps"), "yes");
        assert_eq!(solo("tank", Some(full_epic_set()), 0, "hyjal"), "yes");

        let mut tanks = Vec::new();
        for (name, taken) in [("A", 40), ("B", 35), ("C", 25)] {
            let mut person = player(name);
            person.damage_taken = taken;
            tanks.push(person);
        }
        let gear_rows: Vec<Gear> = ["A", "B", "C"]
            .into_iter()
            .map(|name| gear(name, "Warrior", full_epic_set()))
            .collect();
        let tank_rows = rate(&fight(10.0, tanks), &gear_rows, "deeps");
        assert_eq!(
            tank_rows
                .iter()
                .map(|row| (
                    row.role.as_str(),
                    row.tank_tier.as_str(),
                    row.invite.as_str()
                ))
                .collect::<Vec<_>>(),
            [
                ("tank", "A", "yes"),
                ("tank", "B", "yes"),
                ("tank", "C", "backup"),
            ]
        );
        let hyjal_tanks = rate(
            &fight(
                10.0,
                tank_rows
                    .iter()
                    .map(|row| {
                        let mut person = player(&row.name);
                        person.damage_taken = match row.name.as_str() {
                            "A" => 40,
                            "B" => 35,
                            _ => 25,
                        };
                        person
                    })
                    .collect(),
            ),
            &gear_rows,
            "hyjal",
        );
        assert_eq!(
            hyjal_tanks
                .iter()
                .map(|row| row.invite.as_str())
                .collect::<Vec<_>>(),
            ["yes", "backup", "no"]
        );

        // Eight damage dealers so deaths do not drop the letter.
        let mut crowd = Vec::new();
        let mut crowd_gear = Vec::new();
        for index in 0..8 {
            let name = format!("D{index}");
            let mut person = player(&name);
            person.damage = 100;
            if index == 0 {
                person.deaths = 8;
            }
            crowd.push(person);
            crowd_gear.push(gear(&name, "Mage", full_epic_set()));
        }
        let deeps = &rate(&fight(10.0, crowd.clone()), &crowd_gear, "deeps")[0];
        assert_eq!(deeps.dps_tier, "S");
        assert_eq!(deeps.invite, "backup");
        crowd[0].deaths = 9;
        assert_eq!(
            rate(&fight(10.0, crowd.clone()), &crowd_gear, "deeps")[0].invite,
            "no"
        );
        crowd[0].deaths = 8;
        assert_eq!(
            rate(&fight(10.0, crowd.clone()), &crowd_gear, "hyjal")[0].invite,
            "yes"
        );
        crowd[0].deaths = 10;
        assert_eq!(
            rate(&fight(10.0, crowd.clone()), &crowd_gear, "hyjal")[0].invite,
            "backup"
        );
        crowd[0].deaths = 6;
        assert_eq!(
            rate(&fight(10.0, crowd), &crowd_gear, "onyxia")[0].invite,
            "backup"
        );
    }

    #[test]
    fn partial_inspect_is_not_f_and_analysis_uses_stored_numbers() {
        let mut mage = player("Mage");
        mage.damage = 5000;
        mage.spells.push(Spell {
            name: "Fireball".to_string(),
            amount: 5000,
            kind: SpellKind::Damage,
        });
        let mut items = vec![
            item(1, "INVTYPE_HEAD", 66, 4),
            item(5, "INVTYPE_CHEST", 66, 4),
            item(7, "INVTYPE_LEGS", 66, 4),
        ];
        items.push(item(4, "INVTYPE_BODY", 1, 1));
        items.push(item(19, "INVTYPE_TABARD", 60, 4));
        let row = &rate(
            &fight(100.0, vec![mage]),
            &[gear("Mage", "Mage", items)],
            "deeps",
        )[0];
        assert_eq!(row.gear_score, Some(225));
        assert_eq!(row.gear_tier, "");
        assert_ne!(row.gear_tier, "F");
        assert_eq!(row.invite, "backup");
        assert_ne!(row.invite, "yes");
        assert_eq!(
            row.reasons,
            [
                "Only 3 of 16 slots were inspected.",
                "Damage rank is A and Barrow Deeps wants C.",
                "Died 0 times; the dps cap is 6.",
            ]
        );
        let text = row.analysis.join("\n");
        assert!(text.contains("incomplete"));
        assert!(text.contains("Only 3 of 16 slots were inspected."));
        assert!(!text.contains("Gear score 225 is F"));
        assert!(!text.contains("F-tier"));
        assert!(text.contains("100% of the fight's damage came from Mage."));
        assert!(text.contains("Weakest pieces:"));
        assert!(text.contains("head epic item level 66 (75)"));
        assert!(text.contains("chest epic item level 66 (75)"));
        assert!(text.contains("legs epic item level 66 (75)"));
        assert!(text.contains("Largest damage spell is Fireball for 5000 (100% of that total)."));
        assert!(!text.contains("overheal"));
        assert!(!text.contains("100% of healing was overheal"));
        assert_eq!(
            row.analysis
                .iter()
                .filter(|line| line.starts_with("Next:"))
                .count(),
            1
        );

        let mut priest = player("Priest");
        priest.damage = 10;
        priest.healing = 50;
        priest.overheal = 50;
        priest.spells.push(Spell {
            name: "Flash Heal".to_string(),
            amount: 50,
            kind: SpellKind::Heal,
        });
        let priest = &rate(
            &fight(10.0, vec![priest]),
            &[gear("Priest", "Priest", full_epic_set())],
            "deeps",
        )[0];
        let priest_text = priest.analysis.join("\n");
        assert!(priest_text.contains("50% of healing was overheal (50 of 100)."));
        assert!(priest_text
            .contains("Largest healing spell is Flash Heal for 50 (100% of that total)."));
        assert!(!priest_text.contains("100% of healing was overheal"));
        assert_eq!(
            priest
                .analysis
                .iter()
                .filter(|line| line.starts_with("Next:"))
                .count(),
            1
        );

        let mut dry = player("Dry");
        dry.damage = 20;
        dry.healing = 100;
        dry.overheal = 0;
        let dry = &rate(
            &fight(10.0, vec![dry]),
            &[gear("Dry", "Mage", full_epic_set())],
            "deeps",
        )[0];
        let dry_text = dry.analysis.join("\n");
        assert!(!dry_text.contains("overheal"));
        assert!(!dry_text.contains("100% of healing was overheal"));
        assert!(dry_text.contains("Gear score 916 is A."));
        assert!(!dry_text.to_ascii_lowercase().contains("incomplete"));
    }

    #[test]
    fn empty_zone_skips_invite_named_zone_can_still_be_yes() {
        let mut healer = player("Priest");
        healer.healing = 8_000;
        healer.damage = 200;
        let rows = vec![gear("Priest", "Priest", full_epic_set())];

        let mut world = fight(60.0, vec![healer.clone()]);
        world.zone.clear();
        let world = &rate(&world, &rows, "deeps")[0];
        assert_eq!(world.role, "healer");
        assert_eq!(world.gear_score, Some(916));
        assert_eq!(world.invite, "skip");
        assert_ne!(world.invite, "yes");
        assert_ne!(world.invite, "backup");
        assert_ne!(world.invite, "no");
        assert_eq!(world.reasons[0], "This was not inside a raid. No invite.");
        let text = world.analysis.join("\n");
        assert!(
            text.to_ascii_lowercase().contains("not a raid pull"),
            "{text}"
        );
        assert!(
            !text.contains("Barrow Deeps"),
            "world analysis must not invite to Barrow Deeps: {text}"
        );
        assert!(!text.to_ascii_lowercase().contains("invited to"));

        let mut named = fight(60.0, vec![healer]);
        named.zone = "Barrow Deeps".to_string();
        let named = &rate(&named, &rows, "deeps")[0];
        assert_eq!(named.role, "healer");
        assert_eq!(named.invite, "yes");
    }
}
