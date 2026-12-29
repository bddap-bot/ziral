//! Small worlds and gestures the tests of the editor and of the game share.

use crate::edit::{Back, DRAG_PX, Focus};
use crate::game::{Game, World, WorldAccess};
use crate::geometry::px;
use crate::keys::KEYS;
use bevy_math::Vec2;
use std::ops::Add;
use ziral_sim::form::Fragment;
use ziral_sim::sim::Direction;
use ziral_sim::sim::{
    self, Arm, ArmLength, Atom, AtomKind, Bond, BondKind, DIRS, Glyph, GlyphKind, Hex, Id, Instr,
    Item, Machine, ORIGIN, Short, Sim,
};

pub const SECOND_AT: Hex = Hex::new(0, -3);

pub fn portal_copy_game() -> Game {
    let mut sim = Sim::empty();
    let mut portal = sim::Portal::new(Hex::new(-4, 0));
    portal.sim = "B0,3 A1,3 0,3-1,3\narm 1 2,0 1 FwR 1\nbonder 0,2 4"
        .parse::<Fragment>()
        .unwrap()
        .into_sim();
    portal.sim.receive(Item::Atom(AtomKind::Cobalt));
    sim.portals.push(Some(portal));
    Game::new(sim)
}

pub fn lone(glyphs: Vec<Glyph>, arms: Vec<Arm>) -> World {
    let mut sim = Sim::empty();
    sim.glyphs = glyphs.into_iter().map(Some).collect();
    sim.arms = arms;
    World::new(sim)
}

pub fn hit(w: &World, point: Vec2) -> Option<Id> {
    crate::gesture::target(w, point)
}

pub fn drag(w: &mut World, from: Hex, to: Hex) {
    let mut gesture = w.press(px(from), px(from));
    w.drag(&mut gesture, px(from) + Vec2::new(DRAG_PX * 2.0, 0.0));
    w.pointer = Some(px(to));
    w.edit().release(Some(to));
}

pub fn bonder(at: Hex, dir: Direction) -> Glyph {
    Glyph {
        kind: GlyphKind::Bonder,
        at,
        dir,
        energy: sim::ActivationEnergy::default(),
    }
}

pub fn picked(ids: &[Id]) -> Option<Focus> {
    Some(Focus::Pick(ids.to_vec()))
}

pub fn stock_consumables(w: &mut World) {
    for item in KEYS.map(|k| Item::Token(k.instr)) {
        stocked(w, item, sim::DEFAULT_CAP);
    }
}

pub fn after_spending(sim: &Sim, item: Item, n: u32) -> Sim {
    let mut sim = sim.clone();
    for _ in 0..n {
        assert!(sim.inventory.spend(item));
    }
    sim
}

pub fn chain(w: &mut World) -> [usize; 3] {
    let [mid, right] = pair(w, ORIGIN, BondKind::Single);
    let left = w.sim.spawn(Atom {
        kind: AtomKind::Base,
        pos: DIRS[3],
    });
    w.sim.bonds.push(Bond {
        a: left,
        b: mid,
        kind: BondKind::Double,
    });
    w.prev = w.sim.clone();
    [left, mid, right]
}

pub fn pair(w: &mut World, at: Hex, kind: BondKind) -> [usize; 2] {
    let atom = |pos| Atom {
        kind: AtomKind::Base,
        pos,
    };
    let a = w.sim.spawn(atom(at));
    let b = w.sim.spawn(atom(at.add(DIRS[0])));
    w.sim.bonds.push(Bond { a, b, kind });
    w.prev = w.sim.clone();
    [a, b]
}

pub fn lift_at(w: &mut World, cell: Hex) {
    let mut gesture = w.press(px(cell), px(cell));
    w.drag(&mut gesture, px(cell) + Vec2::new(DRAG_PX * 2.0, 0.0));
}

pub fn held(w: &World) -> (Vec<Hex>, Vec<Bond>, Back) {
    let Some(Focus::Hold { set, back, .. }) = &w.focus else {
        panic!("not holding: {:?}", w.focus)
    };
    let cells = set.atoms.iter().flatten().map(|a| a.pos).collect();
    (cells, set.bonds.clone(), back.clone())
}

pub fn atoms(w: &World) -> Vec<Hex> {
    w.sim.atoms.iter().flatten().map(|a| a.pos).collect()
}

pub fn count(w: &World, item: impl Into<Item>) -> u32 {
    w.sim.inventory.count(item.into()).unwrap()
}

pub fn stocked(w: &mut World, item: impl Into<Item>, n: u32) {
    let item = item.into();
    for _ in 0..n {
        w.sim.receive(item);
    }
}

pub fn spawn(w: &mut World, q: i32, r: i32) -> usize {
    w.sim.spawn(Atom {
        kind: AtomKind::Base,
        pos: Hex::new(q, r),
    })
}

pub const BONDER: Item = Item::Machine(Machine::Glyph(GlyphKind::Bonder));

pub const ARM: Item = Item::Machine(Machine::Arm(ArmLength::One));

pub const GRAB: Item = Item::Token(Instr::Grab);

pub const SECOND: Item = Item::Machine(Machine::Glyph(GlyphKind::SecondBond));

pub fn copied() -> (World, String) {
    let arm = Arm::new(
        ArmLength::One,
        Hex::new(3, 0),
        Direction::East,
        vec![Instr::Grab, Instr::Grab],
    );
    let second = Glyph::new(GlyphKind::SecondBond, SECOND_AT, Direction::East);
    let mut w = lone(vec![bonder(ORIGIN, Direction::East), second], vec![arm]);
    w.running = false;
    let ids = [Id::Glyph(0), Id::Glyph(1), Id::Arm(0)];
    w.pick(ids.to_vec());
    let text = w.view().copy(&ids).unwrap();
    (w, text)
}

pub fn pasted(w: &mut World, text: &str, at: Hex) {
    assert!(w.edit().paste_text(text));
    w.press(px(at), px(at));
}

pub fn short(item: Item, have: u32, need: u32) -> Short {
    Short { item, have, need }
}

/// Drive a single world without a recording session. Keep the returned
/// recognizer for subsequent motion in the same gesture.
pub trait TestPointer: WorldAccess {
    fn press(&mut self, screen: Vec2, point: Vec2) -> crate::gesture::Gestures {
        let mut gestures = crate::gesture::Gestures::default();
        let crate::record::Input::Press { point, target } = gestures.press(self, screen, point)
        else {
            unreachable!()
        };
        self.edit().press_target(point, target);
        gestures
    }

    fn drag(&mut self, gesture: &mut crate::gesture::Gestures, screen: Vec2) {
        if gesture.drag(screen).is_some() {
            self.edit().begin_drag();
        }
    }
}

impl<T: WorldAccess> TestPointer for T {}
