//! Shared fight and gear records. The parser fills combat totals.
//! The scorer adds letters. The server stores the scored rows.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SpellKind {
    Damage,
    Heal,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Spell {
    pub name: String,
    pub amount: u64,
    pub kind: SpellKind,
}

/// One character's totals for a single fight.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Combatant {
    pub name: String,
    pub realm: String,
    pub damage: u64,
    pub healing: u64,
    pub overheal: u64,
    pub damage_taken: u64,
    pub deaths: u32,
    pub spells: Vec<Spell>,
}

impl Combatant {
    pub fn new(name: impl Into<String>, realm: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            realm: realm.into(),
            damage: 0,
            healing: 0,
            overheal: 0,
            damage_taken: 0,
            deaths: 0,
            spells: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fight {
    /// Boss name, or empty when the events were outside an encounter.
    pub zone: String,
    pub seconds: f64,
    pub players: Vec<Combatant>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GearItem {
    pub slot: u8,
    pub ilvl: u32,
    pub quality: u8,
    pub equip_loc: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gear {
    pub name: String,
    pub realm: String,
    pub class_name: String,
    pub items: Vec<GearItem>,
}

/// What the watcher posts. One object, not the raw combat log.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Summary {
    pub next_raid: String,
    pub fights: Vec<Fight>,
    pub gear: Vec<Gear>,
}
