//! How a tick is shown between two simulation states.

use crate::geometry::{px, spin_angle, sweep};
use bevy_math::{FloatExt, Vec2};
use ziral_sim::sim::{self, Hex, Sim};

/// Length of a simulation tick at normal speed.
pub const TICK_MS: f32 = 400.0;

pub(crate) const MOTION: f32 = 1.0;

pub(crate) const TURN_MOTION: f32 = 0.6;

/// Progress through a motion that takes `motion` of `period`; past 1 once finished.
pub fn phase(since: f32, period: f32, motion: f32) -> f32 {
    let span = period * motion;
    if span > 0.0 { since / span } else { 1.0 }
}

pub const RING_CLOSED: f32 = 0.5;

pub const RING_OPEN: f32 = 0.9;

pub struct ArmPose {
    pub pivot: Vec2,
    pub hand: Vec2,
    pub ring: f32,
}

/// Where everything is drawn at one instant between two ticks.
pub struct Frame<'a> {
    pub sim: &'a Sim,
    pub responses: &'a [(sim::TickEvent, f32)],
    pub tick: f32,
    pub atoms: Vec<Option<Vec2>>,
    pub arms: Vec<ArmPose>,
}

impl Frame<'_> {
    pub fn settled(s: &Sim) -> Frame<'_> {
        Frame {
            sim: s,
            responses: &[],
            tick: s.tick as f32,
            atoms: s.atoms.iter().map(|a| a.map(|a| px(a.pos))).collect(),
            arms: s
                .arms
                .iter()
                .map(|a| ArmPose {
                    pivot: px(a.pivot),
                    hand: px(a.hand()),
                    ring: grip(a.holding),
                })
                .collect(),
        }
    }

    /// The frame `t` of the way from `prev` to `cur`. At 1 and beyond it is `cur` at rest.
    pub fn between<'a>(prev: &'a Sim, cur: &'a Sim, t: f32) -> Frame<'a> {
        if t >= 1.0 {
            return Frame::settled(cur);
        }
        let mut frame = Frame::settled(prev);
        frame.tick += (cur.tick as f32 - frame.tick) * t;
        for (i, (a, b)) in prev.arms.iter().zip(&cur.arms).enumerate() {
            let e = Swing::from_cell(a.pivot).at(t);
            let pose = &mut frame.arms[i];
            pose.ring = grip(a.holding) + (grip(b.holding) - grip(a.holding)) * e;
            let (about, shift) = match (a.swung(b), px(b.pivot) - px(a.pivot)) {
                (Some((centre, spin)), _) => (Some((px(centre), spin)), Vec2::ZERO),
                (None, step) if step != Vec2::ZERO => (None, step * e),
                _ => continue,
            };
            let carried =
                |v: Vec2| about.map_or(v, |(c, spin)| sweep(c, spin_angle(spin) * e)(v)) + shift;
            pose.pivot += shift;
            pose.hand = carried(pose.hand);
            if a.holding
                && let Some(id) = prev.atom_at(a.hand())
            {
                for id in prev.component(id) {
                    frame.atoms[id] = frame.atoms[id].map(&carried);
                }
            }
        }
        frame
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Swing {
    pub(crate) creep: f32,
    pub(crate) release: f32,
    pub(crate) run: f32,
    pub(crate) half_bounces: u32,
    pub(crate) decay: f32,
}

pub(crate) const SWING: Swing = Swing {
    creep: 0.15,
    release: 0.25,
    run: 0.25,
    half_bounces: 5,
    decay: 4.5,
};

pub(crate) const SPREAD: Swing = Swing {
    creep: 0.025,
    release: 0.05,
    run: 0.03,
    half_bounces: 1,
    decay: 1.5,
};

impl Swing {
    pub(crate) fn from_cell(cell: Hex) -> Swing {
        const STEPS: u32 = 65;
        const FEWEST_BOUNCES: u32 = SWING.half_bounces - SPREAD.half_bounces;
        fn draw(bits: &mut u32, steps: u32) -> u32 {
            let d = *bits % steps;
            *bits /= steps;
            d
        }
        let bits = &mut cell.scramble();
        let mut unit =
            |half: f32| half * (draw(bits, STEPS) as f32 / ((STEPS - 1) / 2) as f32 - 1.0);
        Swing {
            creep: SWING.creep + unit(SPREAD.creep),
            release: SWING.release + unit(SPREAD.release),
            run: SWING.run + unit(SPREAD.run),
            decay: SWING.decay + unit(SPREAD.decay),
            half_bounces: FEWEST_BOUNCES + draw(bits, 2 * SPREAD.half_bounces + 1),
        }
    }

    fn arrival(&self) -> f32 {
        self.release + self.run
    }

    pub(crate) fn at(&self, t: f32) -> f32 {
        let t = t.min(1.0);
        if t < self.release {
            let u = t / self.release;
            return self.creep * u * u * (3.0 - 2.0 * u);
        }
        if t < self.arrival() {
            return self.creep.lerp(1.0, (t - self.release) / self.run);
        }
        let speed = (1.0 - self.creep) / self.run;
        let duration = 1.0 - self.arrival();
        let omega = std::f32::consts::PI * self.half_bounces as f32 / duration;
        let after = t - self.arrival();
        let wave = (omega * after).sin() - after / duration * (omega * duration).sin();
        1.0 + speed / omega * (-self.decay * after).exp() * wave
    }
}

/// The easing of a machine turned by hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Twist {
    overshoot: f32,
}

pub(crate) const TWIST: Twist = Twist { overshoot: 1.2 };

impl Twist {
    pub fn at(&self, t: f32) -> f32 {
        let v = t.min(1.0) - 1.0;
        1.0 + (self.overshoot + 1.0) * v * v * v + self.overshoot * v * v
    }
}

fn grip(holding: bool) -> f32 {
    if holding { RING_CLOSED } else { RING_OPEN }
}
