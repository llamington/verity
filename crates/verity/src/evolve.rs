//! Evolving a stored Pokémon, as the games do it: what it can become, what it still needs, and
//! the change itself. The conditions come from PKHeX's evolution data
//! (`Legality/Evolutions/Methods/EvolutionMethod.cs`); legality judges the result.

use alloc::vec::Vec;

use crate::data::{Evolution, GameData, Strings};
use crate::legality::evo::is_level_up_required;
use crate::pkm::derived::gender_from_pid;
use crate::pkm::{Format, Pkm};

/// PKHeX `EvolutionType` values handled specially here.
mod method {
    pub const TRADE_HELD_ITEM: u8 = 6;
    pub const SILCOON: u8 = 12;
    pub const CASCOON: u8 = 13;
    /// Shedinja appears beside the Ninjask; the Nincada doesn't become it.
    pub const SHEDINJA: u8 = 15;
    pub const BEAUTY: u8 = 16;
    pub const ITEM_MALE: u8 = 17;
    pub const ITEM_FEMALE: u8 = 18;
    pub const HELD_ITEM_DAY: u8 = 19;
    pub const HELD_ITEM_NIGHT: u8 = 20;
    pub const LEVEL_MALE: u8 = 23;
    pub const LEVEL_FEMALE: u8 = 24;
}

const ANY_FORM: u8 = 255;

/// What a Pokémon lacks to evolve. Trades, stones, friendship, places and times aren't listed:
/// nothing in the Pokémon records them, so evolving assumes they were met.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Need {
    Level(u8),
    Beauty(u8),
}

/// One species a Pokémon can evolve into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub species: u16,
    pub form: u8,
    pub need: Option<Need>,
    /// The held item evolving uses up (0 for none): the one it needs, if it is holding it.
    pub uses_item: u16,
}

/// Whether the PID and gender, which never change, allow this evolution.
fn possible(m: &Evolution, pk: &Pkm) -> bool {
    match m.method {
        method::SHEDINJA => false,
        // PKHeX `WurmpleUtil.GetWurmpleEvoVal`.
        method::SILCOON => (pk.pid() >> 16) % 10 < 5,
        method::CASCOON => (pk.pid() >> 16) % 10 >= 5,
        method::ITEM_MALE | method::LEVEL_MALE => pk.gender() == 0,
        method::ITEM_FEMALE | method::LEVEL_FEMALE => pk.gender() == 1,
        _ => true,
    }
}

/// The level this Pokémon came to this game at. A transferred one's met level is its level on
/// arrival, and it evolves here, so levels it gained before don't count.
fn start_level(pk: &Pkm) -> u8 {
    // A Gen 5 hatched Pokémon is met at level 1, a Gen 4 one at 0.
    pk.met_level().max(1)
}

fn need(m: &Evolution, pk: &Pkm, level: u8) -> Option<Need> {
    if !is_level_up_required(m.method) {
        return None;
    }
    if m.method == method::BEAUTY && u16::from(pk.contest()[1]) < m.argument {
        return Some(Need::Beauty(m.argument.min(255) as u8));
    }
    // It must have gained a level in this game.
    let least = m
        .level
        .max(start_level(pk).saturating_add(m.level_up).min(101));
    (level < least).then_some(Need::Level(least))
}

/// What `pk` can evolve into next, in the games' order. Empty for an egg.
pub fn targets(game: &GameData, pk: &Pkm) -> Vec<Target> {
    let mut out: Vec<Target> = Vec::new();
    let species = pk.species();
    if species == 0 || species > game.max_species() || pk.is_egg() {
        return out;
    }
    let level = pk.level(&game.species_form(species, pk.form()).base_info());
    for m in game.evolutions(species as usize) {
        if m.species == 0 || m.species > game.max_species() || !possible(&m, pk) {
            continue;
        }
        let need = need(&m, pk, level);
        if matches!(need, Some(Need::Level(101..))) {
            continue;
        }
        let takes_item = matches!(
            m.method,
            method::TRADE_HELD_ITEM | method::HELD_ITEM_DAY | method::HELD_ITEM_NIGHT
        );
        let o = Target {
            species: m.species,
            form: if m.form == ANY_FORM {
                pk.form()
            } else {
                m.form
            },
            need,
            uses_item: if takes_item && pk.held_item() == m.argument {
                m.argument
            } else {
                0
            },
        };
        // Several ways to the same species (Feebas, Magneton): the first one that is met.
        match out.iter_mut().find(|p| p.species == o.species) {
            Some(p) if p.need.is_some() && o.need.is_none() => *p = o,
            Some(_) => {}
            None => out.push(o),
        }
    }
    out
}

/// The ability `pk` has as the species in `abilities`: evolving keeps the slot, which is the
/// hidden one, or set by the PID (bit 0 for a Gen 3 or 4 origin, bit 16 for Gen 5).
pub(crate) fn ability(pk: &Pkm, abilities: [u8; 3]) -> u8 {
    let [first, second, hidden] = abilities;
    let second_slot = if pk.format() == Format::Pk5 && pk.version() >= 20 {
        (pk.pid() >> 16) & 1 != 0
    } else {
        pk.pid() & 1 != 0
    };
    let a = if pk.format() == Format::Pk5 && pk.hidden_ability() {
        hidden
    } else if second_slot {
        second
    } else {
        first
    };
    if a == 0 { first } else { a }
}

/// Evolves `pk` into `species`: ability, gender, form, the held item used up and, unless it is
/// nicknamed, the new species name. EXP, moves and friendship stay. The caller refreshes party
/// stats and the checksum. Returns `false`, changing nothing, when `species` isn't one of
/// [`targets`]; an unmet [`Need`] is the caller's to judge.
///
/// `names` are the species names in `pk`'s format, by language.
#[must_use]
pub fn evolve(game: &GameData, pk: &mut Pkm, species: u16, names: &Strings) -> bool {
    let Some(o) = targets(game, pk).into_iter().find(|o| o.species == species) else {
        return false;
    };
    let to = game.species_form(o.species, o.form);
    pk.set_species(o.species);
    // Azurill and Marill have different gender ratios, so the gender can change.
    let gender = gender_from_pid(pk.pid(), to.gender_ratio());
    pk.set_fateful_gender_form(pk.fateful(), gender, o.form);
    pk.set_ability(ability(pk, to.abilities()));
    if o.uses_item != 0 {
        pk.set_held_item(0);
    }
    if !pk.is_nicknamed() {
        crate::edit::set_species_name(pk, names);
    }
    true
}
