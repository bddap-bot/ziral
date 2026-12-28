//! The text form of a saved simulation.

use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::fmt;
use ziral_sim::sim::{ActivationEnergy, AtomKind, DIRS, GlyphKind, Instr, Sim, Stall};

#[derive(Deserialize, Serialize)]
struct Save<'a> {
    build: Cow<'a, str>,
    sim: Cow<'a, Sim>,
}

/// Why a text does not load as a save.
#[derive(Debug)]
pub enum SaveError {
    /// The text is not a save.
    Malformed(serde_json::Error),
    /// A build other than the one reading it wrote the save.
    OtherBuild,
    /// The save describes a simulation that cannot exist.
    Inconsistent,
}

impl fmt::Display for SaveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Malformed(_) | Self::Inconsistent => "The save file is not valid.",
            Self::OtherBuild => "The save belongs to a different build.",
        })
    }
}

impl std::error::Error for SaveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Malformed(error) => Some(error),
            Self::OtherBuild | Self::Inconsistent => None,
        }
    }
}

/// Writes `sim` as a save that only the same `build` can [`decode`].
pub fn encode(sim: &Sim, build: &str) -> String {
    serde_json::to_string(&Save {
        build: Cow::Borrowed(build),
        sim: Cow::Borrowed(sim),
    })
    .expect("a simulation serializes")
}

/// Reads a save written by the same `build`.
pub fn decode(text: &str, build: &str) -> Result<Sim, SaveError> {
    let save: Save = serde_json::from_str(text).map_err(SaveError::Malformed)?;
    if save.build != build {
        return Err(SaveError::OtherBuild);
    }
    let mut sim = save.sim.into_owned();
    normalize(&mut sim)?;
    Ok(sim)
}

/// Snaps inventory caps to whole pips and refuses a simulation the editor could not have made.
pub(crate) fn normalize(sim: &mut Sim) -> Result<(), SaveError> {
    let mut sound = sim.inventory.snap_caps() && consistent(sim);
    for portal in sim.portals.iter_mut().flatten() {
        sound = sound
            && portal.sim.portals.iter().all(Option::is_none)
            && portal.sim.inventory.snap_caps()
            && consistent(&portal.sim);
    }
    if sound {
        Ok(())
    } else {
        Err(SaveError::Inconsistent)
    }
}

fn consistent(sim: &Sim) -> bool {
    let directions = sim.arms.iter().all(|arm| arm.dir < DIRS.len())
        && sim
            .glyphs
            .iter()
            .flatten()
            .all(|glyph| glyph.dir < DIRS.len());
    let moves = sim
        .arms
        .iter()
        .flat_map(|arm| &arm.tape)
        .all(|instr| !matches!(instr, Instr::Move(dir) if *dir >= DIRS.len()));
    let energy = sim
        .arms
        .iter()
        .all(|arm| arm.energy.level() <= ActivationEnergy::FULL.level())
        && sim
            .glyphs
            .iter()
            .flatten()
            .all(|glyph| glyph.energy.level() <= ActivationEnergy::FULL.level());
    let stalls = sim
        .arms
        .iter()
        .all(|arm| !matches!(arm.stall, Some(Stall::Hand(other)) if other >= sim.arms.len()));
    let glyphs = sim
        .glyphs
        .iter()
        .flatten()
        .all(|glyph| !matches!(glyph.kind, GlyphKind::Converter(AtomKind::Base)));
    let bonds = sim.bonds.iter().all(|bond| {
        bond.a != bond.b
            && sim.atoms.get(bond.a).is_some_and(Option::is_some)
            && sim.atoms.get(bond.b).is_some_and(Option::is_some)
    });
    directions && moves && energy && stalls && glyphs && bonds && sim.inventory.valid()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ziral_sim::sim;

    const BUILD: &str = "test";

    #[test]
    fn save_round_trip_preserves_the_simulation() {
        let mut before = sim::start();
        before.step();
        let save = encode(&before, BUILD);
        assert_eq!(decode(&save, BUILD).unwrap(), before);
    }

    #[test]
    fn save_from_another_build_is_refused() {
        let save = encode(&sim::start(), BUILD);
        assert!(matches!(
            decode(&save, "another-build"),
            Err(SaveError::OtherBuild)
        ));
    }

    #[test]
    fn legacy_inventory_caps_snap_to_the_nearest_whole_pip() {
        let save = encode(&sim::start(), BUILD);
        let mut save: serde_json::Value = serde_json::from_str(&save).unwrap();
        let caps = save["sim"]["inventory"]["cap"].as_array_mut().unwrap();
        let old = [0, 1, 2, 3, 6, 7, 9, 12, 15, 17, 255];
        let expected = [1, 1, 2, 4, 8, 8, 8, 16, 16, 16, 256];
        for (cap, value) in caps.iter_mut().zip(old.into_iter().cycle()) {
            *cap = value.into();
        }
        let decoded = decode(&serde_json::to_string(&save).unwrap(), BUILD).unwrap();
        let encoded: serde_json::Value = serde_json::from_str(&encode(&decoded, BUILD)).unwrap();
        let snapped = encoded["sim"]["inventory"]["cap"].as_array().unwrap();
        for (cap, expected) in snapped.iter().zip(expected.into_iter().cycle()) {
            assert_eq!(cap.as_u64(), Some(expected));
        }
    }

    #[test]
    fn an_inventory_cap_above_the_bound_remains_an_invalid_save() {
        let save = encode(&sim::start(), BUILD);
        let mut save: serde_json::Value = serde_json::from_str(&save).unwrap();
        save["sim"]["inventory"]["cap"][0] = (sim::MAX_CAP + 1).into();
        assert!(matches!(
            decode(&serde_json::to_string(&save).unwrap(), BUILD),
            Err(SaveError::Inconsistent)
        ));
    }
}
