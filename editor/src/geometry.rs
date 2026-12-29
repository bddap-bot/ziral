//! Where cells, machines and the camera are on the plane.

use bevy_math::Vec2;
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;
use std::sync::OnceLock;
use ziral_sim::sim::Direction;
use ziral_sim::sim::{Arm, AtomKind, DIRS, GlyphKind, Hex, Machine, ORIGIN, Slot, Spin};

/// The camera scale at which a card is drawn at its own size.
pub const MICRO_SCALE: f32 = 0.5;

/// `scale` after `notches` of the wheel; opposite notches cancel.
pub fn zoomed(scale: f32, notches: f32) -> f32 {
    scale * (notches * 0.15).exp()
}

/// The part of the plane a window shows. Screen points run down from the top left, world points run up.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Viewport {
    pub cam: Vec2,
    pub size: Vec2,
    pub scale: f32,
}

impl Viewport {
    /// Half the visible extent, in world units.
    pub fn half(&self) -> Vec2 {
        self.size * self.scale / 2.0
    }

    /// The shorter visible extent, in world units.
    pub fn span(&self) -> f32 {
        self.scale * self.size.min_element()
    }

    /// The world point under a screen point; inverse of [`Viewport::screen`].
    pub fn world(&self, screen: Vec2) -> Vec2 {
        self.cam
            + Vec2::new(screen.x - self.size.x / 2.0, self.size.y / 2.0 - screen.y) * self.scale
    }

    /// The screen point over a world point; inverse of [`Viewport::world`].
    pub fn screen(&self, p: Vec2) -> Vec2 {
        let d = (p - self.cam) / self.scale;
        Vec2::new(self.size.x / 2.0 + d.x, self.size.y / 2.0 - d.y)
    }

    /// Zooms by wheel notches, keeping the world point under `screen` in place.
    pub fn scroll(&mut self, screen: Vec2, notches: f32) {
        self.zoom_about(screen, zoomed(self.scale, -notches).clamp(0.000001, 1.0e12));
    }

    pub(crate) fn zoom_about(&mut self, screen: Vec2, scale: f32) {
        let before = self.world(screen);
        self.scale = scale;
        self.cam += before - self.world(screen);
    }

    pub fn shows(&self, p: Vec2) -> bool {
        (p - self.cam).abs().cmplt(self.half()).all()
    }
}

/// The angle one step of `spin` turns a drawn machine.
pub fn spin_angle(spin: Spin) -> f32 {
    px(DIRS[0]).angle_to(px(spin.turn(Direction::East).step()))
}

/// Rotation about `centre` by `angle`.
pub(crate) fn sweep(centre: Vec2, angle: f32) -> impl Fn(Vec2) -> Vec2 {
    move |v| centre + Vec2::from_angle(angle).rotate(v - centre)
}

/// Distance from a cell's centre to its corners, in world units.
pub const HEX: f32 = 20.0;

/// The hole in the portal's frame.
pub const OPENING: Opening = Opening {
    centre: Vec2::new(0.05 * HEX, 0.0),
    radius: 0.62 * HEX,
    bite: Vec2::new(-0.95 * HEX, 0.0),
    bite_radius: 0.6 * HEX,
    rim: 0.05 * HEX,
    fringe: 0.25 * HEX,
};

/// Radius of a drawn atom, which is also its grab radius.
pub const ATOM_RADIUS: f32 = 0.4 * HEX;

const MARGIN: f32 = 1.0;

/// The world position of a cell's centre.
pub fn px(h: Hex) -> Vec2 {
    let q = h.q as f32;
    let r = h.r as f32;
    Vec2::new(HEX * 3f32.sqrt() * (q + r / 2.0), HEX * 1.5 * r)
}

/// The cell containing a world point; inverse of [`px`].
pub fn hex_at(p: Vec2) -> Hex {
    let r = p.y / (HEX * 1.5);
    let q = p.x / (HEX * 3f32.sqrt()) - r / 2.0;
    let y = -q - r;
    let (mut rq, ry, mut rr) = (q.round(), y.round(), r.round());
    let (dq, dy, dr) = ((rq - q).abs(), (ry - y).abs(), (rr - r).abs());
    if dq > dy && dq > dr {
        rq = -ry - rr;
    } else if dr > dy {
        rr = -rq - ry;
    }
    Hex::new(rq as i32, rr as i32)
}

/// The angle a machine facing `dir` is drawn at.
pub fn facing(dir: Direction) -> f32 {
    px(dir.step()).to_angle()
}

/// What a cell of a machine is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Seat(Slot),
    Body,
    Pivot,
    Hand,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    pub at: Hex,
    pub role: Role,
}

/// Every cell a machine stands on, relative to its anchor and facing direction 0.
pub fn footprint(item: Machine) -> Vec<Cell> {
    match item {
        Machine::Portal => vec![Cell {
            at: ORIGIN,
            role: Role::Body,
        }],
        Machine::Arm(length) => Arm::new(length, ORIGIN, Direction::East, Vec::new())
            .cells()
            .into_iter()
            .enumerate()
            .map(|(i, at)| Cell {
                at,
                role: if i == 0 {
                    Role::Pivot
                } else if i == length.cells() as usize {
                    Role::Hand
                } else {
                    Role::Body
                },
            })
            .collect(),
        Machine::Glyph(kind @ GlyphKind::Output(_)) => kind
            .cells()
            .into_iter()
            .map(|at| Cell {
                at,
                role: Role::Body,
            })
            .collect(),
        Machine::Glyph(kind @ GlyphKind::Converter(AtomKind::Cobalt)) => {
            let input = kind.rule().slots[0];
            let output = kind.product().expect("a converter has an output");
            kind.cells()
                .into_iter()
                .map(|at| Cell {
                    at,
                    role: if at == input.at {
                        Role::Seat(input)
                    } else if at == output {
                        Role::Seat(Slot {
                            at,
                            kind: Some(AtomKind::Cobalt),
                            consumed: false,
                            bonds: Some(0),
                        })
                    } else {
                        Role::Body
                    },
                })
                .collect()
        }
        Machine::Glyph(kind) => kind
            .rule()
            .slots
            .iter()
            .map(|slot| Cell {
                at: slot.at,
                role: Role::Seat(*slot),
            })
            .chain(kind.body().iter().map(|at| Cell {
                at: *at,
                role: Role::Body,
            }))
            .collect(),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    pub centre: Vec2,
    pub side: f32,
}

/// The square a machine's sprite fills, relative to its anchor.
pub fn quad(item: Machine) -> Quad {
    let at: Vec<Vec2> = footprint(item).iter().map(|c| px(c.at)).collect();
    let centre = at.iter().sum::<Vec2>() / at.len() as f32;
    let radius = at.iter().map(|p| p.distance(centre)).fold(0.0, f32::max);
    Quad {
        centre,
        side: 2.0 * (radius + MARGIN * HEX),
    }
}

impl Quad {
    pub fn size(self) -> Vec2 {
        Vec2::splat(self.side)
    }
}

/// A disc with a smaller disc bitten out of it.
#[derive(Clone, Copy)]
pub struct Opening {
    pub centre: Vec2,
    pub radius: f32,
    pub bite: Vec2,
    pub bite_radius: f32,
    pub rim: f32,
    pub fringe: f32,
}

impl Opening {
    /// Distance inside the opening's edge; negative outside.
    pub fn depth(self, at: Vec2) -> f32 {
        (self.radius - at.distance(self.centre)).min(at.distance(self.bite) - self.bite_radius)
    }

    /// Distance inside the whole disc, hole and bite included; negative outside.
    pub fn body(self, at: Vec2) -> f32 {
        (self.depth(at) + self.rim).max(self.bite_radius - at.distance(self.bite))
    }
}

/// The smallest square around [`OPENING`].
pub fn aperture() -> Quad {
    static APERTURE: OnceLock<Quad> = OnceLock::new();
    *APERTURE.get_or_init(|| {
        let rim = |centre: Vec2, radius: f32| {
            (0..4096).map(move |k| centre + Vec2::from_angle(k as f32 / 4096.0 * TAU) * radius)
        };
        let (lo, hi) = rim(OPENING.centre, OPENING.radius)
            .chain(rim(OPENING.bite, OPENING.bite_radius))
            .filter(|at| OPENING.depth(*at) > -1e-3)
            .fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(lo, hi), at| {
                (lo.min(at), hi.max(at))
            });
        Quad {
            centre: (lo + hi) / 2.0,
            side: (hi - lo).max_element(),
        }
    })
}
