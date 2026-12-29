//! The inputs of a session, which replay to the same game.

use crate::edit::{CardDrag, Focus};
use crate::game::{Crossing, Game, WorldAccess};
use crate::geometry::Viewport;
use crate::save;
use bevy_input::keyboard::KeyCode;
use bevy_input::mouse::MouseButton;
use bevy_math::Vec2;
use serde::{Deserialize, Serialize};
use std::fmt;
use ziral_sim::sim::{self, Hex, Id, Item, Sim};

/// Where the pointer is, and what the interface under it was at that moment.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pointer {
    pub screen: Option<Vec2>,
    pub viewport: Viewport,
    pub world: Option<Vec2>,
    pub cell: Option<Hex>,
    pub panel: bool,
}

/// One change to a [`Game`]. Applying the same inputs to the same game gives the same game. Raw wheel, button and
/// key-up events are recorded for analysis and change nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Input {
    #[serde(rename = "f")]
    Frame(f32),
    Pointer(Pointer),
    Press {
        point: Vec2,
        target: Option<Id>,
    },
    Drag,
    Release(Option<Hex>),
    Inventory(Item),
    Tape {
        arm: usize,
        cursor: usize,
    },
    Key(KeyCode, bool),
    Hover(Option<Item>),
    Palette(Option<Item>),
    Cap(Item, i32),
    Pin(Item, Vec2, MouseButton),
    Card(u64, Vec2, MouseButton),
    MoveCard(Vec2),
    EndCard(bool),
    ScaleCard(u64, f32),
    Wheel(Vec2, bool),
    Import(Box<Sim>),
    Paste(Box<Sim>),
    Button(MouseButton, bool),
    KeyUp(KeyCode),
    Refill,
    Focus(Crossing),
    Restore(Box<Sim>),
}

impl Input {
    /// Makes this change to `world`.
    pub fn apply(&self, world: &mut Game) {
        match self {
            Self::Frame(dt) => {
                world.clipboard = None;
                world.advance(*dt);
            }
            Self::Pointer(p) => {
                world.track_pointer(p.world, p.panel);
            }
            Self::Press { point, target } => world.edit().press_target(*point, *target),
            Self::Drag => world.edit().begin_drag(),
            Self::Release(cell) => world.edit().release(*cell),
            Self::Inventory(item) => world.edit().lift_inventory(*item),
            Self::Tape { arm, cursor } => {
                world.edit().focus_tape(*arm);
                if let Some(Focus::Tape { cursor: at, .. }) = &mut world.focus {
                    *at = *cursor;
                }
            }
            Self::Key(key, shift) => world.key(*key, *shift),
            Self::Hover(item) => world.set_hover(*item),
            Self::Palette(item) => world.palette_hover = *item,
            Self::Cap(item, n) => world.edit().set_cap(*item, *n),
            Self::Pin(item, at, button) => world.pin_at(*item, *at, *button),
            Self::Card(id, _, button) => world.card_press(*id, *button),
            Self::MoveCard(at) => world.move_card(*at),
            Self::EndCard(panel) => {
                if let Some(CardDrag::New { id, .. }) = world.card_drag.take()
                    && *panel
                {
                    world.unpin(id);
                }
            }
            Self::ScaleCard(id, scale) => {
                if let Some(card) = world.pinned.iter_mut().find(|card| card.id == *id) {
                    card.scale = *scale;
                }
            }
            Self::Import(sim) => world.restore(*sim.clone()),
            Self::Paste(sim) => world.edit().lift(*sim.clone()),
            Self::Focus(portal) => {
                world.cross(*portal);
            }
            Self::Restore(sim) => world.replace_with(Game::new(*sim.clone())),
            Self::Refill => world.edit().refill(),
            Self::Wheel(..) | Self::Button(..) | Self::KeyUp(_) => {}
        }
    }
}

/// Why a text does not load as a record.
#[derive(Debug)]
pub enum RecordError {
    /// The text is not a record.
    Malformed(serde_json::Error),
    /// The record starts from a world this build does not start from.
    OtherBuild,
    /// A frame runs time backwards or without end.
    Clock,
    /// An input is out of range or out of step with the clock.
    Input,
    /// An input names something its world does not hold.
    Target,
}

impl fmt::Display for RecordError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(error) => error.fmt(f),
            Self::OtherBuild => f.write_str("The record belongs to a different build or seed."),
            Self::Clock => f.write_str("Invalid clock."),
            Self::Input => f.write_str("Invalid input."),
            Self::Target => f.write_str("Invalid target."),
        }
    }
}

impl std::error::Error for RecordError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Malformed(error) => error.source(),
            _ => None,
        }
    }
}

/// A session: every input with the time it was applied, in order.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Record {
    pub build: String,
    pub seed: u64,
    pub inputs: Vec<(f64, Input)>,
}

impl Record {
    /// Reads a record made by `build`, refusing one that replay could not follow.
    pub fn decode(text: &str, build: &str) -> Result<Self, RecordError> {
        #[derive(Deserialize)]
        struct Origin {
            build: String,
            seed: u64,
        }
        // Another build may spell its inputs differently, so its origin is read first.
        let origin: Origin = serde_json::from_str(text).map_err(RecordError::Malformed)?;
        if origin.build != build || origin.seed != 0 {
            return Err(RecordError::OtherBuild);
        }
        let mut record: Self = serde_json::from_str(text).map_err(RecordError::Malformed)?;
        let mut elapsed = 0.0;
        for (at, input) in &mut record.inputs {
            if let Input::Frame(dt) = input {
                if !dt.is_finite() || *dt < 0.0 {
                    return Err(RecordError::Clock);
                }
                elapsed += f64::from(*dt);
            }
            if !at.is_finite() || (*at - elapsed).abs() > 0.000001 || !input.valid() {
                return Err(RecordError::Input);
            }
            *at = elapsed;
        }
        let mut world = Game::new(sim::start());
        for (_, input) in &record.inputs {
            if !input.valid_target(&world) {
                return Err(RecordError::Target);
            }
            input.apply(&mut world);
        }
        Ok(record)
    }

    /// Time of the last input.
    pub fn duration(&self) -> f64 {
        self.inputs.last().map_or(0.0, |(at, _)| *at)
    }

    pub fn world_at(&self, end: usize) -> Game {
        let mut world = Game::new(sim::start());
        for (_, input) in &self.inputs[..end] {
            input.apply(&mut world);
        }
        world.clipboard = None;
        world.score = None;
        world.actions.clear();
        world.overworld.actions.clear();
        world
    }
}

impl Input {
    fn valid(&self) -> bool {
        let point = |point: &Vec2| point.is_finite() && point.abs().max_element() <= 1_000_000.0;
        fn cell(cell: Hex) -> bool {
            cell.q.unsigned_abs() <= 1_000_000 && cell.r.unsigned_abs() <= 1_000_000
        }
        fn coordinates(sim: &Sim) -> bool {
            sim.arms.iter().all(|arm| cell(arm.pivot))
                && sim.glyphs.iter().flatten().all(|glyph| cell(glyph.at))
                && sim.atoms.iter().flatten().all(|atom| cell(atom.pos))
                && sim
                    .portals
                    .iter()
                    .flatten()
                    .all(|portal| cell(portal.at) && coordinates(&portal.sim))
        }
        match self {
            Self::Pointer(p) => {
                p.world.as_ref().is_none_or(point)
                    && p.screen.as_ref().is_none_or(point)
                    && p.cell.is_none_or(cell)
                    && point(&p.viewport.cam)
                    && point(&p.viewport.size)
                    && p.viewport.size.cmpgt(Vec2::ZERO).all()
                    && p.viewport.scale.is_finite()
                    && p.viewport.scale > 0.0
            }
            Self::Press { point: at, .. } => point(at),
            Self::Release(at) => at.is_none_or(cell),
            Self::Pin(_, at, _) | Self::Card(_, at, _) | Self::MoveCard(at) => point(at),
            Self::ScaleCard(_, scale) => scale.is_finite() && *scale > 0.0,
            Self::Wheel(delta, _) => point(delta),
            Self::Import(sim) | Self::Paste(sim) | Self::Restore(sim) => {
                coordinates(sim) && save::normalize(&mut sim.clone()).is_ok()
            }
            _ => true,
        }
    }

    fn valid_target(&self, world: &Game) -> bool {
        match self {
            Self::Press { target, .. } => target.is_none_or(|id| match id {
                Id::Portal(i) => world.shown().portals.get(i).is_some_and(Option::is_some),
                Id::Arm(i) => i < world.shown().arms.len(),
                Id::Glyph(i) => world.shown().glyphs.get(i).is_some_and(Option::is_some),
                Id::Atom(i) => world.shown().atoms.get(i).is_some_and(Option::is_some),
            }),
            Self::Tape { arm, cursor } => world
                .shown()
                .arms
                .get(*arm)
                .is_some_and(|a| *cursor <= a.tape.len()),
            _ => true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ziral_sim::sim::{Arm, ArmLength};

    const BUILD: &str = "test";

    fn empty() -> Record {
        Record {
            build: BUILD.to_owned(),
            seed: 0,
            inputs: Vec::new(),
        }
    }

    fn decode(record: &Record) -> Result<Record, RecordError> {
        Record::decode(&serde_json::to_string(record).unwrap(), BUILD)
    }

    #[test]
    fn decode_checks_all_inputs_before_replay_and_rejects_extreme_coordinates() {
        let mut record = empty();
        for value in [f32::MAX, 1e30, 1_000_001.0, -1_000_001.0, -1e30, f32::MIN] {
            for point in [Vec2::new(value, 0.0), Vec2::new(0.0, value)] {
                let mut initial = Sim::empty();
                initial.arms.push(Arm::new(
                    ArmLength::One,
                    Hex::new(-10, -10),
                    ziral_sim::sim::Direction::East,
                    Vec::new(),
                ));
                record.inputs = vec![
                    (0.0, Input::Restore(Box::new(initial))),
                    (0.0, Input::Key(KeyCode::Space, false)),
                    (
                        0.0,
                        Input::Press {
                            point,
                            target: Some(Id::Arm(0)),
                        },
                    ),
                    (0.0, Input::Drag),
                ];
                assert!(matches!(decode(&record), Err(RecordError::Input)));
                record.inputs = vec![
                    (
                        0.0,
                        Input::Tape {
                            arm: usize::MAX,
                            cursor: 0,
                        },
                    ),
                    (
                        0.0,
                        Input::Press {
                            point,
                            target: None,
                        },
                    ),
                    (0.0, Input::Drag),
                ];
                assert!(matches!(decode(&record), Err(RecordError::Input)));
            }
        }
        for value in [i32::MIN, i32::MAX] {
            record.inputs = vec![(0.0, Input::Release(Some(Hex::new(value, 0))))];
            assert!(matches!(decode(&record), Err(RecordError::Input)));
        }
        record.inputs = vec![
            (
                0.0,
                Input::Press {
                    point: Vec2::new(1000.0, -1000.0),
                    target: None,
                },
            ),
            (0.0, Input::Drag),
        ];
        assert!(decode(&record).is_ok());
    }

    #[test]
    fn replay_refuses_other_builds_and_invalid_clocks() {
        let mut record = empty();
        record.build = "another-build".into();
        assert!(matches!(decode(&record), Err(RecordError::OtherBuild)));
        let foreign = r#"{"build":"another-build","seed":0,"inputs":[[0.0,{"Unknown":1}]]}"#;
        assert!(matches!(
            Record::decode(foreign, BUILD),
            Err(RecordError::OtherBuild)
        ));
        record.build = BUILD.into();
        record.inputs.push((0.0, Input::Frame(-0.1)));
        assert!(matches!(decode(&record), Err(RecordError::Clock)));
    }
}
