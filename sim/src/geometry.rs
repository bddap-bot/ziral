//! Axial hex coordinates and clockwise facings.
use serde::{Deserialize, Serialize};
use std::ops::{Add, Sub};

/// The six neighbour directions, numbered clockwise from east on disk.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
#[serde(try_from = "usize", into = "usize")]
pub enum Direction {
    East,
    SouthEast,
    SouthWest,
    West,
    NorthWest,
    NorthEast,
}

impl Direction {
    /// All facings in wire order.
    pub const ALL: [Self; 6] = [
        Self::East,
        Self::SouthEast,
        Self::SouthWest,
        Self::West,
        Self::NorthWest,
        Self::NorthEast,
    ];

    /// One cell along this direction.
    pub const fn step(self) -> Hex {
        DIRS[self as usize]
    }

    /// Rotate clockwise by a number of sixth turns.
    pub fn rotated(self, turns: usize) -> Self {
        Self::ALL[(self as usize + turns % 6) % 6]
    }
}

impl TryFrom<usize> for Direction {
    type Error = &'static str;

    fn try_from(index: usize) -> Result<Self, Self::Error> {
        Self::ALL
            .get(index)
            .copied()
            .ok_or("direction must be in 0..6")
    }
}

impl From<Direction> for usize {
    fn from(direction: Direction) -> Self {
        direction as usize
    }
}

/// A cell in axial coordinates: `q` steps right, `r` steps up and to the right.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Hex {
    pub q: i32,
    pub r: i32,
}

/// The steps to a cell's six neighbours, clockwise from the right. A direction is an index into this.
pub const DIRS: [Hex; 6] = [
    Hex { q: 1, r: 0 },
    Hex { q: 1, r: -1 },
    Hex { q: 0, r: -1 },
    Hex { q: -1, r: 0 },
    Hex { q: -1, r: 1 },
    Hex { q: 0, r: 1 },
];

pub const ORIGIN: Hex = Hex::new(0, 0);

impl Hex {
    pub const fn new(q: i32, r: i32) -> Self {
        Hex { q, r }
    }

    pub fn checked_add(self, o: Hex) -> Option<Hex> {
        Some(Hex::new(self.q.checked_add(o.q)?, self.r.checked_add(o.r)?))
    }

    pub fn scale(self, n: i32) -> Hex {
        Hex::new(self.q * n, self.r * n)
    }

    /// Distance in cells from [`ORIGIN`].
    pub const fn ring(self) -> i32 {
        let (q, r, s) = (self.q.abs(), self.r.abs(), (self.q + self.r).abs());
        if q >= r && q >= s {
            q
        } else if r >= s {
            r
        } else {
            s
        }
    }

    /// A hash of the cell, for varying what looks the same everywhere.
    pub fn scramble(self) -> u32 {
        let mut x = (self.q as u32).wrapping_mul(0x9E37_79B1);
        x ^= x >> 15;
        x ^= (self.r as u32).wrapping_mul(0x85EB_CA77);
        x = x.wrapping_mul(0x2C1B_3C6D);
        x ^ (x >> 12)
    }

    pub fn rotate(self, pivot: Hex, spin: Spin) -> Hex {
        let d = self.sub(pivot);
        let d = match spin {
            Spin::Cw => Hex::new(d.q + d.r, -d.q),
            Spin::Ccw => Hex::new(-d.r, d.q + d.r),
        };
        pivot.add(d)
    }

    /// This offset turned clockwise from facing 0 to facing `dir`.
    pub fn turned(self, dir: usize) -> Hex {
        (0..dir % 6).fold(self, |h, _| h.rotate(ORIGIN, Spin::Cw))
    }
}

impl std::ops::Add for Hex {
    type Output = Self;

    fn add(self, o: Self) -> Self {
        Hex::new(self.q + o.q, self.r + o.r)
    }
}

impl std::ops::Sub for Hex {
    type Output = Self;

    fn sub(self, o: Self) -> Self {
        Hex::new(self.q - o.q, self.r - o.r)
    }
}

/// A single sixth turn.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub enum Spin {
    Cw,
    Ccw,
}

impl Spin {
    /// Apply this turn to a facing.
    pub fn turn(self, dir: Direction) -> Direction {
        let step = match self {
            Spin::Cw => 1,
            Spin::Ccw => 5,
        };
        dir.rotated(step)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_numbers_follow_clockwise_neighbours() {
        for (i, dir) in Direction::ALL.into_iter().enumerate() {
            let wire = i.to_string();
            assert_eq!(serde_json::to_string(&dir).unwrap(), wire);
            assert_eq!(serde_json::from_str::<Direction>(&wire).unwrap(), dir);
            assert_eq!(dir.step(), DIRS[i]);
            assert_eq!(
                Spin::Cw.turn(dir).step(),
                dir.step().rotate(ORIGIN, Spin::Cw)
            );
            assert_eq!(Spin::Ccw.turn(Spin::Cw.turn(dir)), dir);
        }
    }

    #[test]
    fn invalid_facings_and_tape_moves_fail_on_input() {
        for value in ["-1", "6", "256"] {
            assert!(serde_json::from_str::<Direction>(value).is_err());
            let instr = format!(r#"{{"Move":{value}}}"#);
            assert!(serde_json::from_str::<crate::sim::Instr>(&instr).is_err());
        }
    }
}
