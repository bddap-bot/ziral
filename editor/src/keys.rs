//! Which key writes which tape instruction.

use bevy_input::keyboard::KeyCode;
use ziral_sim::sim::Direction;
use ziral_sim::sim::{Instr, Spin};

/// A key and the instruction it writes.
#[derive(Clone, Copy, Debug)]
pub struct Key {
    pub code: KeyCode,
    pub instr: Instr,
}

impl Key {
    const fn new(code: KeyCode, instr: Instr) -> Self {
        Self { code, instr }
    }

    pub fn shifted(self) -> bool {
        matches!(self.instr, Instr::Move(_))
    }
}

/// Every instruction once, in inventory order.
pub const KEYS: [Key; 13] = [
    Key::new(KeyCode::KeyF, Instr::Grab),
    Key::new(KeyCode::KeyR, Instr::Drop),
    Key::new(KeyCode::KeyA, Instr::Rot(Spin::Ccw)),
    Key::new(KeyCode::KeyD, Instr::Rot(Spin::Cw)),
    Key::new(KeyCode::KeyQ, Instr::Pivot(Spin::Ccw)),
    Key::new(KeyCode::KeyE, Instr::Pivot(Spin::Cw)),
    Key::new(KeyCode::KeyX, Instr::Wait),
    Key::new(KeyCode::KeyW, Instr::Move(Direction::East)),
    Key::new(KeyCode::KeyE, Instr::Move(Direction::SouthEast)),
    Key::new(KeyCode::KeyC, Instr::Move(Direction::SouthWest)),
    Key::new(KeyCode::KeyX, Instr::Move(Direction::West)),
    Key::new(KeyCode::KeyZ, Instr::Move(Direction::NorthWest)),
    Key::new(KeyCode::KeyQ, Instr::Move(Direction::NorthEast)),
];

/// The instruction `code` writes, given whether shift is held.
pub(crate) fn instr_of(code: KeyCode, shift: bool) -> Option<Instr> {
    KEYS.into_iter()
        .find(|key| key.code == code && key.shifted() == shift)
        .map(|key| key.instr)
}
