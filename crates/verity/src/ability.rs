//! Switching a Pokémon to its species' other regular ability. The ability goes with the PID
//! (bit 0 for a Gen 3 or 4 origin, bit 16 for Gen 5), so a switch finds another PID its origin
//! could have had, keeping its nature, gender and shininess. Nothing is written.

use crate::data::encounters::EncounterKind;
use crate::evolve;
use crate::generate::api4::{self, Error};
use crate::legality::analysis4::{Context4, Matched};
use crate::legality::analysis5::Context5;
use crate::legality::verdict;
use crate::pkm::derived::gender_from_pid;
use crate::pkm::{Format, Pkm};

/// A PID and IVs that go with the other ability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switch {
    pub ability: u8,
    pub pid: u32,
    /// HP, Atk, Def, Spe, SpA, SpD.
    pub ivs: [u8; 6],
    /// Total IV points away from the request.
    pub distance: u32,
    /// The IVs come from the same RNG as the PID, so neither can change alone.
    pub ivs_tied: bool,
}

/// How an origin ties the PID down.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Route {
    /// Gen 5: the ability bit is free.
    Gen5,
    /// Bred in Gen 4: the PID is free of the IVs, but holds the nature and gender.
    Bred4,
    /// A Gen 4 wild slot: the PID and IVs come from one seed.
    Wild4,
}

/// The legality data of the save's generation (see [`verdict::check`]).
#[derive(Clone, Copy)]
pub struct Judge<'a> {
    pub generation: u8,
    pub c4: Option<&'a Context4<'a>>,
    pub c5: Option<&'a Context5<'a>>,
}

impl Judge<'_> {
    /// Whether `new` fails no check that `old` passes.
    fn no_worse(&self, old: &Pkm, new: &Pkm) -> bool {
        let check = |pk| verdict::check(self.generation, pk, self.c4, self.c5);
        match (check(old), check(new)) {
            (Ok(a), Ok(b)) => b.invalid.iter().all(|id| a.invalid.contains(id)),
            _ => false,
        }
    }

    fn abilities(&self, pk: &Pkm) -> Option<[u8; 3]> {
        let game = match pk.format() {
            Format::Pk4 => &self.c4?.hgss,
            Format::Pk5 => &self.c5?.b2w2,
        };
        Some(game.species_form(pk.species(), pk.form()).abilities())
    }
}

fn route(j: &Judge, pk: &Pkm) -> Option<Route> {
    let matched = verdict::check(j.generation, pk, j.c4, j.c5).ok()?.matched;
    if pk.format() == Format::Pk5 && pk.version() >= 20 {
        return Some(Route::Gen5);
    }
    match matched {
        Matched::Egg { .. } if pk.version() > 5 => Some(Route::Bred4),
        Matched::Slot { encounter, .. }
            if pk.format() == Format::Pk4 && encounter.kind() == Some(EncounterKind::Slot4) =>
        {
            Some(Route::Wild4)
        }
        _ => None,
    }
}

/// `pk` with the switch's values.
fn with(pk: &Pkm, ability: u8, pid: u32, ivs: [u8; 6]) -> Pkm {
    let mut p = pk.clone();
    p.set_pid(pid);
    p.set_ability(ability);
    p.set_ivs(ivs);
    p.refresh_checksum();
    p
}

fn own_ivs(pk: &Pkm) -> [u8; 6] {
    pk.ivs().map(|v| v as u8)
}

/// The species' other regular ability, if `pk` has one of two and isn't an egg.
fn other_of(j: &Judge, pk: &Pkm) -> Option<u8> {
    let [a, b, _] = j.abilities(pk)?;
    if a == b || a == 0 || b == 0 || pk.is_egg() || pk.hidden_ability() {
        return None;
    }
    match pk.ability() {
        x if x == a => Some(b),
        x if x == b => Some(a),
        _ => None,
    }
}

/// The ability `pk` can switch to. `None` when it has no other regular one, or its origin (a gift
/// with a fixed ability, say) allows no switch. A Gen 4 wild catch can still turn out to have no
/// matching spread: [`switch`] tells.
pub fn other(j: &Judge, pk: &Pkm) -> Option<u8> {
    let to = other_of(j, pk)?;
    match route(j, pk)? {
        Route::Wild4 => Some(to),
        r => free_pid(j, pk, r, to).map(|_| to),
    }
}

/// The PID for `to` when it doesn't move the IVs.
fn free_pid(j: &Judge, pk: &Pkm, route: Route, to: u8) -> Option<u32> {
    let ok = |pid: &u32| {
        let p = with(pk, to, *pid, own_ivs(pk));
        evolve::ability(&p, j.abilities(pk).unwrap_or_default()) == to && j.no_worse(pk, &p)
    };
    if route == Route::Gen5 {
        // Bit 16 is in neither the nature, which Gen 5 stores apart, nor the gender byte. It moves
        // the shiny value within its pair, so shininess stays too.
        return Some(pk.pid() ^ 0x1_0000).filter(ok);
    }
    let game = match pk.format() {
        Format::Pk4 => &j.c4?.hgss,
        Format::Pk5 => &j.c5?.b2w2,
    };
    let ratio = game.species_form(pk.species(), pk.form()).gender_ratio();
    let old = pk.pid();
    let keeps = |pid: &u32| {
        let shiny = crate::pkm::derived::is_shiny(*pid, pk.tid(), pk.sid());
        pid & 1 != old & 1
            && pid % 25 == old % 25
            && gender_from_pid(*pid, ratio) == gender_from_pid(old, ratio)
            && shiny == pk.is_shiny()
    };
    // Legality still decides on the rarer rules (Wurmple, Nidoran), so a few may fail it.
    const TRIES: usize = 32;
    if pk.is_shiny() {
        let ids = u32::from(pk.tid() ^ pk.sid());
        (0..=0xFFFFu32)
            .map(|i| (old & 0xFFFF).wrapping_add(i) & 0xFFFF)
            .flat_map(|low| (0..8).map(move |x| (low ^ ids ^ x) << 16 | low))
            .filter(keeps)
            .take(TRIES)
            .find(ok)
    } else {
        // Odd multiples of 25 keep the nature and flip bit 0.
        (0..10_000u32)
            .map(|k| old.wrapping_add(25 * (2 * k + 1)))
            .filter(keeps)
            .take(TRIES)
            .find(ok)
    }
}

/// The switch to [`other`], with the legal IVs closest to `ivs`. Only a Gen 4 wild catch's IVs
/// change; `budget` caps its search as in [`api4::closest_ivs_for`].
pub fn switch(j: &Judge, pk: &Pkm, ivs: [u8; 6], budget: u32) -> Result<Switch, Error> {
    let to = other_of(j, pk).ok_or(Error::AbilityUnavailable)?;
    let route = route(j, pk).ok_or(Error::AbilityUnavailable)?;
    if route != Route::Wild4 {
        let pid = free_pid(j, pk, route, to).ok_or(Error::AbilityUnavailable)?;
        return Ok(Switch {
            ability: to,
            pid,
            ivs,
            distance: 0,
            ivs_tied: false,
        });
    }
    let c4 = j.c4.ok_or(Error::AbilityUnavailable)?;
    let bit = (pk.pid() & 1) as u8 ^ 1;
    let f = api4::closest_ivs_with(c4, pk, ivs, bit, budget)?;
    let p = with(pk, to, f.pid, f.ivs);
    if evolve::ability(&p, j.abilities(pk).unwrap_or_default()) != to || !j.no_worse(pk, &p) {
        return Err(Error::AbilityUnavailable);
    }
    Ok(Switch {
        ability: to,
        pid: f.pid,
        ivs: f.ivs,
        distance: f.distance,
        ivs_tied: true,
    })
}
