//! What the player has in hand and the commands that change it.

use crate::card::{CARD_BORDER_PX, ItemTarget, Play, card_item, card_size, card_target};
use crate::cue::{Action, ActionCue};
use crate::geometry::{
    ATOM_RADIUS, MICRO_SCALE, Viewport, facing, hex_at, px, spin_angle, sweep, zoomed,
};
use crate::keys::instr_of;
use crate::motion::{Frame, MOTION, TICK_MS, TURN_MOTION, TWIST, phase};
use bevy_input::keyboard::KeyCode;
use bevy_input::mouse::MouseButton;
use bevy_math::Vec2;
use ziral_sim::form::{Form, Fragment, source_upgrade};
use ziral_sim::sim::{
    self, Arm, Glyph, GlyphKind, Hex, Id, Instr, Item, Machine, ORIGIN, Short, Sim, Spin,
};

pub const DRAG_PX: f32 = 6.0;

pub fn fresh(item: Item) -> Sim {
    let mut set = Sim::empty();
    match item {
        Item::Machine(Machine::Portal) => set.portals.push(Some(sim::Portal::new(ORIGIN))),
        Item::Machine(Machine::Arm(length)) => {
            set.arms.push(Arm::new(length, ORIGIN, 0, Vec::new()))
        }
        Item::Machine(Machine::Glyph(kind)) => set.glyphs.push(Some(Glyph::new(kind, ORIGIN, 0))),
        Item::Atom(kind) => {
            set.spawn(sim::Atom { kind, pos: ORIGIN });
        }
        Item::Token(_) => {}
    }
    set
}

fn machines(ids: &[Id]) -> Vec<Id> {
    ids.iter()
        .copied()
        .filter(|id| !matches!(id, Id::Atom(_)))
        .collect()
}

pub fn held_poses(set: &Sim, pointer: Vec2) -> Vec<Pose> {
    let pose = |id, cell: Hex, dir| Pose {
        id,
        at: pointer + px(cell),
        angle: facing(dir),
    };
    let portals = set.portals.iter().enumerate();
    let glyphs = set.glyphs.iter().enumerate();
    let arms = set.arms.iter().enumerate();
    let atoms = set.atoms.iter().enumerate();
    portals
        .filter_map(|(i, p)| p.as_ref().map(|p| pose(Id::Portal(i), p.at, 0)))
        .chain(glyphs.filter_map(|(i, g)| g.map(|g| pose(Id::Glyph(i), g.at, g.dir))))
        .chain(arms.map(|(i, a)| pose(Id::Arm(i), a.pivot, a.dir)))
        .chain(atoms.filter_map(|(i, a)| a.map(|a| pose(Id::Atom(i), a.pos, 0))))
        .collect()
}

/// Where a machine or atom is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub id: Id,
    pub at: Vec2,
    pub angle: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnTarget {
    Board(Id),
    Held,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct FacingTween {
    target: TurnTarget,
    centre: Vec2,
    pub(crate) from: Vec<Pose>,
    pub(crate) angle: f32,
    resume: Option<f32>,
}

impl FacingTween {
    pub(crate) fn progress(&self, t: f32) -> f32 {
        TWIST.at(t)
    }

    pub(crate) fn poses(&self, t: f32, centre: Vec2) -> Vec<Pose> {
        let progress = self.progress(t);
        let angle = self.angle * progress;
        self.from
            .iter()
            .map(|pose| Pose {
                id: pose.id,
                at: match self.target {
                    TurnTarget::Board(_) => pose.at.lerp(centre, progress),
                    TurnTarget::Held => sweep(self.centre, angle)(pose.at) + centre - self.centre,
                },
                angle: pose.angle + angle,
            })
            .collect()
    }
}

fn runs(set: &Sim) -> bool {
    !set.arms.is_empty() || set.atoms.iter().any(Option::is_some)
}

pub fn turn(set: &mut Sim, spin: Spin) {
    for portal in set.portals.iter_mut().flatten() {
        portal.at = portal.at.rotate(ORIGIN, spin);
    }
    for g in set.glyphs.iter_mut().flatten() {
        (g.at, g.dir) = (g.at.rotate(ORIGIN, spin), spin.turn(g.dir));
    }
    for a in &mut set.arms {
        (a.pivot, a.dir) = (a.pivot.rotate(ORIGIN, spin), spin.turn(a.dir));
    }
    for atom in set.atoms.iter_mut().flatten() {
        atom.pos = atom.pos.rotate(ORIGIN, spin);
    }
}

/// What putting down a held set returns to when it cannot land.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Back {
    Inventory,
    Pick {
        pick: Vec<Id>,
        carried: Vec<Id>,
        sim: Box<Sim>,
        prev: Box<Sim>,
        ghost: Option<Box<Sim>>,
        events: Vec<sim::TickEvents>,
    },
}

/// What keys act on.
#[derive(Clone, Debug, PartialEq)]
pub enum Focus {
    Pick(Vec<Id>),
    Tape {
        arm: usize,
        cursor: usize,
    },
    Hold {
        set: Box<Sim>,
        back: Back,
        offset: Vec2,
    },
    Card(u64),
}

impl Focus {
    fn picks(&self, id: Id) -> bool {
        match self {
            Focus::Pick(ids) => ids.contains(&id),
            Focus::Tape { arm, .. } => id == Id::Arm(*arm),
            Focus::Hold { .. } | Focus::Card(_) => false,
        }
    }

    pub fn picked(&self) -> Vec<Id> {
        match self {
            Focus::Pick(ids) => ids.clone(),
            Focus::Tape { arm, .. } => vec![Id::Arm(*arm)],
            Focus::Hold { .. } | Focus::Card(_) => Vec::new(),
        }
    }

    fn survive(mut self, sim: &Sim) -> Option<Focus> {
        if let Focus::Pick(ids) = &mut self {
            ids.retain(|id| !matches!(id, Id::Atom(i) if sim.atoms[*i].is_none()));
            if ids.is_empty() {
                return None;
            }
        }
        Some(self)
    }
}

/// What the held button has started.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Press {
    Atom {
        screen: Vec2,
        point: Vec2,
        id: usize,
    },
    Cell {
        screen: Vec2,
        point: Vec2,
        cell: Hex,
        target: Id,
    },
    Ground {
        screen: Vec2,
        world: Vec2,
    },
    Marquee {
        from: Vec2,
    },
}

/// A placement the inventory could not pay for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    pub at: Hex,
    pub short: Vec<Short>,
}

/// A card pinned to a world point.
#[derive(Clone, Debug, PartialEq)]
pub struct Pinned {
    pub id: u64,
    pub item: Item,
    pub anchor: Vec2,
    pub scale: f32,
}

impl Pinned {
    pub fn screen_rect(&self, viewport: &Viewport) -> (Vec2, Vec2) {
        let size = card_size(self.item) * self.scale * MICRO_SCALE / viewport.scale;
        (viewport.screen(self.anchor) - size / 2.0, size)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CardDrag {
    Move {
        id: u64,
        start: Vec2,
        moved: bool,
        button: MouseButton,
    },
    New {
        id: u64,
        button: MouseButton,
    },
}

impl CardDrag {
    pub fn button(self) -> MouseButton {
        match self {
            CardDrag::New { button, .. } | CardDrag::Move { button, .. } => button,
        }
    }
}

/// Clipboard work the application must do for the editor.
#[derive(Debug)]
pub enum ClipboardRequest {
    Read,
    Write(String),
}

/// Everything about looking at and editing one simulation that is not part of it.
///
/// `ghost` is a preview some ticks ahead of the simulation; while it
/// exists, arms and atoms cannot be placed, and arms, atoms and portals cannot be deleted.
#[derive(Debug)]
pub struct Viewer {
    pub prev: Sim,
    pub ghost: Option<Sim>,
    pub since: f32,
    pub period: f32,
    pub motion: f32,
    pub running: bool,
    pub focus: Option<Focus>,
    pub down: Option<Press>,
    pub pointer: Option<Vec2>,
    pub over_ui: bool,
    pub hover: Option<Item>,
    pub palette_hover: Option<Item>,
    pub play: Option<Play>,
    pub pinned: Vec<Pinned>,
    pub pinned_play: Vec<Play>,
    pub(crate) next_card: u64,
    pub card_drag: Option<CardDrag>,
    pub events: Vec<sim::TickEvents>,
    pub score: Option<sim::TickEvents>,
    pub actions: Vec<ActionCue>,
    pub responses: Vec<(sim::TickEvent, f32)>,
    pub refused: Option<Refused>,
    pub(crate) turn: Option<FacingTween>,
    pub clipboard: Option<ClipboardRequest>,
}

impl Viewer {
    pub fn new(sim: &Sim) -> Self {
        Viewer {
            prev: sim.clone(),
            ghost: None,
            since: 0.0,
            period: TICK_MS / 1000.0,
            motion: MOTION,
            running: true,
            focus: None,
            down: None,
            pointer: None,
            over_ui: false,
            hover: None,
            palette_hover: None,
            play: None,
            pinned: Vec::new(),
            pinned_play: Vec::new(),
            next_card: 0,
            card_drag: None,
            events: Vec::new(),
            score: None,
            actions: Vec::new(),
            responses: Vec::new(),
            refused: None,
            turn: None,
            clipboard: None,
        }
    }
}

/// One simulation with its viewer, borrowed to read or to edit.
///
/// `encountered` is set inside a portal: only those kinds of item may be placed, and they are free.
pub struct Editor<'a, S, V> {
    pub encountered: Option<&'a [Item]>,
    pub sim: S,
    pub viewer: V,
}

impl<S, V: std::ops::Deref<Target = Viewer>> std::ops::Deref for Editor<'_, S, V> {
    type Target = Viewer;
    fn deref(&self) -> &Viewer {
        &self.viewer
    }
}

impl<S, V: std::ops::DerefMut<Target = Viewer>> std::ops::DerefMut for Editor<'_, S, V> {
    fn deref_mut(&mut self) -> &mut Viewer {
        &mut self.viewer
    }
}

impl<S: std::ops::Deref<Target = Sim>, V: std::ops::Deref<Target = Viewer>> Editor<'_, S, V> {
    pub fn available(&self, item: Item) -> bool {
        match self.encountered {
            Some(kinds) => item != Item::Machine(Machine::Portal) && kinds.contains(&item),
            None => self
                .sim
                .inventory
                .count(item)
                .is_some_and(|count| count > 0),
        }
    }

    pub fn card_at(&self, pointer: Vec2, viewport: &Viewport) -> Option<u64> {
        let covers = |card: &Pinned| {
            let (at, size) = card.screen_rect(viewport);
            let rim = Vec2::splat(CARD_BORDER_PX);
            pointer.cmpge(at - rim).all() && pointer.cmple(at + size + rim).all()
        };
        let focused = match self.focus {
            Some(Focus::Card(id)) => Some(id),
            _ => None,
        };
        focused
            .filter(|id| {
                self.pinned
                    .iter()
                    .any(|card| card.id == *id && covers(card))
            })
            .or_else(|| {
                self.pinned
                    .iter()
                    .rev()
                    .find(|card| covers(card))
                    .map(|card| card.id)
            })
    }

    pub fn item_target(
        &self,
        pointer: Vec2,
        viewport: &Viewport,
        inventory: Option<Item>,
    ) -> Option<ItemTarget> {
        if let Some(id) = self.card_at(pointer, viewport) {
            let card = self.pinned.iter().find(|card| card.id == id)?;
            let local = (viewport.world(pointer) - card.anchor) / (card.scale * MICRO_SCALE);
            let play = self.pinned_play.iter().find(|play| {
                Some(play.machine)
                    == match card.item {
                        Item::Machine(machine) => Some(machine),
                        _ => None,
                    }
            });
            card_target(card.item, local, play, self.period, self.motion)
        } else {
            inventory.map(|item| ItemTarget {
                item,
                stock: self.available(item),
            })
        }
    }

    fn shown(&self) -> &Sim {
        self.ghost.as_ref().unwrap_or(&self.sim)
    }

    pub fn ghosts(&self) -> u64 {
        self.shown().tick - self.sim.tick
    }

    fn editable(&self, moves: bool) -> bool {
        !moves || self.ghost.is_none()
    }

    pub fn phase(&self) -> f32 {
        phase(self.since, self.period, self.motion)
    }

    pub fn turn_phase(&self) -> f32 {
        phase(self.since, self.period, TURN_MOTION)
    }

    pub fn board_phase(&self) -> f32 {
        self.turn.as_ref().and_then(|turn| turn.resume).map_or_else(
            || self.phase(),
            |since| phase(since, self.period, self.motion),
        )
    }

    fn resting_poses(&self, target: TurnTarget, centre: Vec2) -> Vec<Pose> {
        match target {
            TurnTarget::Board(id) => {
                let (at, dir) = match id {
                    Id::Portal(i) => (self.sim.portals[i].as_ref().unwrap().at, 0),
                    Id::Arm(i) => match self.sim.arms.get(i) {
                        Some(arm) => (arm.pivot, arm.dir),
                        None => return Vec::new(),
                    },
                    Id::Glyph(i) => match self.sim.glyphs.get(i).copied().flatten() {
                        Some(glyph) => (glyph.at, glyph.dir),
                        None => return Vec::new(),
                    },
                    Id::Atom(_) => unreachable!("an atom has no facing"),
                };
                vec![Pose {
                    id,
                    at: px(at),
                    angle: facing(dir),
                }]
            }
            TurnTarget::Held => match &self.focus {
                Some(Focus::Hold { set, offset, .. }) => held_poses(set, centre - *offset),
                _ => Vec::new(),
            },
        }
    }

    pub fn facing_poses(&self, target: TurnTarget, centre: Vec2) -> Vec<Pose> {
        match &self.turn {
            Some(turn) if turn.target == target && self.turn_phase() < 1.0 => {
                turn.poses(self.turn_phase(), centre)
            }
            _ => self.resting_poses(target, centre),
        }
    }

    fn turn_source(&self, target: TurnTarget, centre: Vec2) -> Vec<Pose> {
        let TurnTarget::Board(id @ Id::Arm(i)) = target else {
            return self.resting_poses(target, centre);
        };
        let frame = Frame::between(&self.prev, self.shown(), self.phase());
        frame.arms.get(i).map_or_else(Vec::new, |arm| {
            vec![Pose {
                id,
                at: arm.pivot,
                angle: (arm.hand - arm.pivot).to_angle(),
            }]
        })
    }

    pub fn board_turn_pose(&self) -> Option<Pose> {
        let TurnTarget::Board(id) = self.turn.as_ref()?.target else {
            return None;
        };
        let centre = self
            .resting_poses(TurnTarget::Board(id), Vec2::ZERO)
            .first()?
            .at;
        self.facing_poses(TurnTarget::Board(id), centre)
            .into_iter()
            .next()
    }

    pub fn holding(&self) -> bool {
        matches!(self.focus, Some(Focus::Hold { .. }))
    }

    pub fn has_rollback(&self) -> bool {
        matches!(
            self.focus,
            Some(Focus::Hold {
                back: Back::Pick { .. },
                ..
            })
        )
    }

    pub fn snapshot(&self) -> Sim {
        match &self.focus {
            Some(Focus::Hold {
                back: Back::Pick { sim, .. },
                ..
            }) => (**sim).clone(),
            _ => self.sim.clone(),
        }
    }

    pub fn picks(&self, id: Id) -> bool {
        self.focus.as_ref().is_some_and(|f| f.picks(id))
    }

    fn glyph(&self, i: usize) -> Glyph {
        self.sim.glyphs[i].unwrap()
    }

    pub fn dir(&self, id: Id) -> usize {
        match id {
            Id::Portal(_) => 0,
            Id::Arm(i) => self.shown().arms[i].dir,
            Id::Glyph(i) => self.glyph(i).dir,
            Id::Atom(_) => unreachable!("an atom has no direction"),
        }
    }

    pub fn anchor(&self, id: Id) -> Hex {
        match id {
            Id::Portal(i) => self.shown().portals[i].as_ref().unwrap().at,
            Id::Arm(i) => self.shown().arms[i].pivot,
            Id::Glyph(i) => self.glyph(i).at,
            Id::Atom(i) => self.shown().atoms[i].unwrap().pos,
        }
    }

    pub fn cells(&self, id: Id) -> Vec<Hex> {
        match id {
            Id::Arm(i) => self.shown().arms[i].cells(),
            _ => self.shown().stands(id).collect(),
        }
    }

    fn hand_ids(&self) -> impl Iterator<Item = Id> + '_ {
        let sim = self.shown();
        let arms = (0..sim.arms.len()).map(Id::Arm);
        let glyphs = sim
            .glyphs
            .iter()
            .enumerate()
            .filter(|(_, g)| g.is_some_and(|g| !g.kind.is_source()));
        arms.chain(glyphs.map(|(i, _)| Id::Glyph(i))).chain(
            sim.portals
                .iter()
                .enumerate()
                .filter_map(|(i, p)| p.as_ref().map(|_| Id::Portal(i))),
        )
    }

    pub fn hit(&self, point: Vec2, frame: &Frame) -> Option<Id> {
        let cell = hex_at(point);
        let changing = frame.sim != self.shown();
        let machine = self
            .hand_ids()
            .filter(|id| self.cells(*id).contains(&cell))
            .min_by_key(|id| {
                let anchor = self.anchor(*id);
                (anchor != cell, anchor.r, anchor.q)
            });
        let mut cell_atom = None;
        let mut body_atom: Option<((i32, i32), Id)> = None;
        for (i, atom) in self.shown().atoms.iter().enumerate() {
            let Some(atom) = atom else { continue };
            let key = (atom.pos.r, atom.pos.q);
            if atom.pos == cell {
                cell_atom = Some(Id::Atom(i));
            }
            if frame
                .atoms
                .get(i)
                .copied()
                .flatten()
                .is_some_and(|at| point.distance(at) <= ATOM_RADIUS)
                && !(changing
                    && self.events.last().is_some_and(|tick| {
                        tick.events.iter().any(|event| {
                            matches!(event, sim::TickEvent::Consumed { atoms, .. } if atoms.contains(&i))
                        })
                    }))
                && body_atom.is_none_or(|(other, _)| key < other)
            {
                body_atom = Some((key, Id::Atom(i)));
            }
        }
        let body_atom = body_atom.map(|(_, id)| id);
        body_atom.or(machine).or(cell_atom)
    }

    pub fn target_item(&self, point: Vec2, frame: &Frame) -> Option<Item> {
        self.hit(point, frame).map(|id| self.shown().item(id))
    }

    pub fn marquee(&self, a: Vec2, b: Vec2) -> Vec<Id> {
        let (lo, hi) = (a.min(b), a.max(b));
        let inside = |c: Hex| {
            let p = px(c);
            p.cmpge(lo).all() && p.cmple(hi).all()
        };
        let atoms = self.shown().atoms.iter().enumerate();
        self.hand_ids()
            .chain(atoms.filter_map(|(i, a)| a.map(|_| Id::Atom(i))))
            .filter(|id| self.cells(*id).into_iter().any(inside))
            .collect()
    }

    fn carried(&self, ids: &[Id]) -> Vec<Id> {
        let mut carried = machines(ids);
        for id in ids {
            if let Id::Atom(i) = id
                && !carried.contains(id)
            {
                carried.extend(self.shown().component(*i).into_iter().map(Id::Atom));
            }
        }
        carried
    }

    fn lifted(&self, ids: &[Id], grab: Hex) -> Sim {
        let atoms: Vec<usize> = ids
            .iter()
            .filter_map(|id| match id {
                Id::Atom(i) => Some(*i),
                _ => None,
            })
            .collect();
        let mut set = self.shown().fragment(&atoms, grab);
        for id in ids {
            match *id {
                Id::Portal(i) => {
                    let mut portal = self.shown().portals[i].as_ref().unwrap().clone();
                    portal.at = portal.at - grab;
                    set.portals.push(Some(portal));
                }
                Id::Arm(i) => {
                    let a = &self.shown().arms[i];
                    let mut arm = Arm::new(a.length, a.pivot - grab, a.dir, a.tape.clone());
                    arm.pc = a.pc;
                    set.arms.push(arm);
                }
                Id::Glyph(i) => {
                    let g = self.glyph(i);
                    set.glyphs.push(Some(Glyph {
                        at: g.at - grab,
                        ..g
                    }));
                }
                Id::Atom(_) => {}
            }
        }
        set
    }

    fn edits(&self, ids: &[Id]) -> bool {
        self.editable(ids.iter().any(|id| id.moves()))
    }

    pub fn copy(&self, ids: &[Id]) -> Option<String> {
        let set = self.lifted(&self.carried(ids), ORIGIN);
        set.ids()
            .next()
            .and_then(|_| Fragment::of(&set).ok())
            .map(|fragment| fragment.to_string())
    }
}

impl<S: std::ops::DerefMut<Target = Sim>, V: std::ops::DerefMut<Target = Viewer>> Editor<'_, S, V> {
    fn score(&mut self, tick: &sim::TickEvents) {
        if let Some(score) = &mut self.score {
            score.events.extend(tick.events.iter().cloned());
        } else {
            self.score = Some(tick.clone());
        }
    }

    pub fn forward(&mut self) {
        self.end_turn();
        self.down = None;
        self.unpick_atoms();
        let prev = self.shown().clone();
        let mut ghost = prev.clone();
        let tick = ghost.step();
        self.score(&tick);
        self.events.push(tick);
        self.prev = prev;
        self.ghost = Some(ghost);
        self.since = 0.0;
    }
    pub fn advance(&mut self, dt: f32) {
        self.animate(dt);
        if self.running && !self.has_rollback() && self.since >= self.period {
            self.since = 0.0;
            self.step();
        }
    }

    pub fn animate(&mut self, dt: f32) {
        self.responses.retain_mut(|(_, elapsed)| {
            *elapsed += dt;
            *elapsed < TICK_MS / 1000.0
        });
        if !self.has_rollback() || self.turn.is_some() {
            self.since = (self.since + dt).min(self.period);
        }
        if self.turn.is_some() && self.turn_phase() >= 1.0 {
            self.end_turn();
        }
        let period = self.period;
        if let Some(play) = &mut self.play {
            play.advance(dt, period);
        }
        for play in &mut self.pinned_play {
            play.advance(dt, period);
        }
    }

    pub fn pin_world(&mut self, item: Item, anchor: Vec2) -> u64 {
        let item = card_item(item);
        let id = self.next_card;
        self.next_card += 1;
        if let Item::Machine(machine) = item
            && self.pinned_play.iter().all(|play| play.machine != machine)
        {
            self.pinned_play.push(Play::at(machine, 0));
        }
        self.pinned.push(Pinned {
            id,
            item,
            anchor,
            scale: 1.0,
        });
        self.focus = Some(Focus::Card(id));
        id
    }

    pub fn pin_at(&mut self, item: Item, at: Vec2, button: MouseButton) {
        if self.holding() || self.down.is_some() {
            return;
        }
        let id = self.pin_world(item, at);
        self.card_drag = Some(CardDrag::New { id, button });
    }

    pub fn card_press(&mut self, id: u64, pointer: Vec2, button: MouseButton) {
        if self.holding() || self.down.is_some() || self.card_drag.is_some() {
            return;
        }
        if self.pinned.iter().all(|card| card.id != id) {
            return;
        }
        self.focus = Some(Focus::Card(id));
        self.card_drag = Some(CardDrag::Move {
            id,
            start: pointer,
            moved: false,
            button,
        });
    }

    pub fn card_drag(&mut self, pointer: Vec2, viewport: &Viewport) {
        let moved = !matches!(self.card_drag, Some(CardDrag::Move { start, moved: false, .. }) if start == pointer);
        if moved {
            self.move_card(viewport.world(pointer));
        }
    }

    pub fn move_card(&mut self, anchor: Vec2) {
        let Some(drag) = self.card_drag else { return };
        let id = match drag {
            CardDrag::Move { id, .. } | CardDrag::New { id, .. } => id,
        };
        let Some(card) = self.pinned.iter_mut().find(|card| card.id == id) else {
            self.card_drag = None;
            return;
        };
        card.anchor = anchor;
        if let Some(CardDrag::Move { moved, .. }) = &mut self.card_drag {
            *moved = true;
        }
    }

    pub fn end_card_drag(
        &mut self,
        pointer: Option<Vec2>,
        viewport: &Viewport,
    ) -> Option<CardDrag> {
        if let Some(pointer) = pointer {
            self.card_drag(pointer, viewport);
        }
        self.card_drag.take()
    }

    pub fn resize_card(&mut self, pointer: Vec2, notches: f32, viewport: &Viewport) -> bool {
        let Some(id) = self.card_at(pointer, viewport) else {
            return false;
        };
        let card = self.pinned.iter_mut().find(|card| card.id == id).unwrap();
        card.scale = zoomed(card.scale, notches).clamp(0.05, 8.0);
        true
    }

    pub fn unpin(&mut self, id: u64) {
        self.pinned.retain(|card| card.id != id);
        let viewer = &mut *self.viewer;
        viewer.pinned_play.retain(|play| {
            viewer
                .pinned
                .iter()
                .any(|card| card.item == Item::Machine(play.machine))
        });
        self.card_drag = None;
        self.focus = None;
    }

    pub fn lift_inventory(&mut self, item: Item) {
        self.refused = None;
        if matches!(item, Item::Machine(_) | Item::Atom(_)) && self.available(item) {
            self.lift(fresh(item));
        }
    }

    pub fn set_cap(&mut self, item: Item, notches: i32) {
        if self.has_rollback() {
            return;
        }
        let before = self.sim.inventory;
        self.sim.inventory.set_cap(item, notches);
        if before != self.sim.inventory {
            self.queue_action(ActionCue::new(Action::Edit, [item]));
        }
        self.resim(self.ghosts());
    }

    pub fn refill(&mut self) {
        if self.has_rollback() {
            return;
        }
        let before = self.sim.inventory;
        self.sim.fill_inventory();
        if before != self.sim.inventory {
            self.queue_action(ActionCue::new(Action::Edit, []));
        }
        self.resim(self.ghosts());
    }

    fn unpick_atoms(&mut self) {
        if let Some(Focus::Pick(ids)) = &mut self.focus {
            ids.retain(|id| !matches!(id, Id::Atom(_)));
            if ids.is_empty() {
                self.focus = None;
            }
        }
    }

    pub fn step(&mut self) {
        if self.ghost.is_some() {
            self.unpick_atoms();
        }
        self.ghost = None;
        self.prev = self.sim.clone();
        let tick = self.sim.step();
        if let Some(Press::Atom { id, .. }) = self.down
            && tick.events.iter().any(
                |event| matches!(event, sim::TickEvent::Consumed { atoms, .. } if atoms.contains(&id)),
            )
        {
            self.down = None;
        }
        self.score(&tick);
        self.events = vec![tick];

        self.focus = self.focus.take().and_then(|f| f.survive(&self.sim));
    }

    pub fn resim(&mut self, n: u64) {
        if n > 0 || self.ghost.is_some() {
            self.unpick_atoms();
        }
        let (ghost, events) = self.sim.replayed(n);
        self.events = events;
        self.ghost = (n > 0).then_some(ghost);
        self.prev = self.shown().clone();
    }

    fn end_turn(&mut self) {
        if let Some(since) = self.turn.take().and_then(|turn| turn.resume) {
            self.since = since;
        }
    }

    fn action(&mut self, action: Action, set: &Sim) {
        let cue = ActionCue::of(action, set);
        self.queue_action(cue);
    }

    fn queue_action(&mut self, cue: ActionCue) {
        if self.actions.len() < 8 {
            self.actions.push(cue);
        }
    }

    fn begin_turn(&mut self, target: TurnTarget, spin: Spin, centre: Vec2) {
        let cue = match (&self.focus, target) {
            (Some(Focus::Hold { set, .. }), TurnTarget::Held) => ActionCue::of(Action::Rotate, set),
            (_, TurnTarget::Board(id)) => ActionCue::picked(Action::Rotate, &self.sim, [id]),
            _ => unreachable!(),
        };
        self.queue_action(cue);
        let phase = self.turn_phase();
        let resume = self
            .turn
            .as_ref()
            .filter(|turn| turn.target == target)
            .and_then(|turn| turn.resume)
            .or_else(|| (target == TurnTarget::Held).then_some(self.since));
        let (from, remaining) = match &self.turn {
            Some(turn) if turn.target == target && phase < 1.0 => (
                turn.poses(phase, centre),
                turn.angle * (1.0 - turn.progress(phase)),
            ),
            _ => {
                let from = self.turn_source(target, centre);
                let remaining = from
                    .first()
                    .zip(self.resting_poses(target, centre).first())
                    .map_or(0.0, |(from, rest)| {
                        Vec2::from_angle(from.angle).angle_to(Vec2::from_angle(rest.angle))
                    });
                (from, remaining)
            }
        };
        let angle = spin_angle(spin);
        self.turn = Some(FacingTween {
            target,
            centre,
            from,
            angle: remaining + angle,
            resume,
        });
        self.since = 0.0;
    }

    pub fn focus_tape(&mut self, arm: usize) {
        self.refused = None;
        if self.holding() {
            return;
        }
        let cursor = self.shown().arms[arm].tape.len();
        self.focus = Some(Focus::Tape { arm, cursor });
    }

    pub fn pick(&mut self, ids: Vec<Id>) {
        self.focus = (!ids.is_empty()).then_some(Focus::Pick(ids));
    }

    pub fn set_hover(&mut self, item: Option<Item>) {
        let item = item.map(card_item);
        if self.hover == item {
            return;
        }
        self.hover = item;
        self.play = match item {
            Some(Item::Machine(machine)) => Some(Play::at(machine, 0)),
            Some(Item::Token(_)) | None => None,
            Some(Item::Atom(_)) => unreachable!("an atom resolves to its route before hover"),
        };
    }

    fn set_pose(&mut self, id: Id, at: Hex, dir: usize) {
        match id {
            Id::Portal(i) => self.sim.portals[i].as_mut().unwrap().at = at,
            Id::Arm(i) => {
                (self.sim.arms[i].pivot, self.sim.arms[i].dir) = (at, dir);
                self.unstall();
            }
            Id::Glyph(i) => {
                if let Some(g) = &mut self.sim.glyphs[i] {
                    (g.at, g.dir) = (at, dir);
                }
            }
            Id::Atom(i) => self.sim.atoms[i].as_mut().unwrap().pos = at,
        }
    }

    fn unstall(&mut self) {
        for a in &mut self.sim.arms {
            a.stall = None;
        }
    }

    fn remove(&mut self, ids: &[Id]) {
        if !self.edits(ids) {
            return;
        }
        self.end_turn();
        Self::remove_from(&mut self.sim, ids);
        self.focus = None;
        self.down = None;
        self.resim(self.ghosts());
    }

    fn remove_from(sim: &mut Sim, ids: &[Id]) {
        let (mut arms, mut glyphs, mut atoms) = (Vec::new(), Vec::new(), Vec::new());
        for id in ids {
            match id {
                Id::Portal(i) => sim.portals[*i] = None,
                Id::Arm(i) => arms.push(*i),
                Id::Glyph(i) => glyphs.push(*i),
                Id::Atom(i) => atoms.push(*i),
            }
        }
        for i in glyphs {
            sim.glyphs[i] = None;
        }
        atoms.retain(|i| *i < sim.atoms.len());
        sim.consume(&atoms);
        arms.sort_unstable_by(|a, b| b.cmp(a));
        if !arms.is_empty() {
            for arm in &mut sim.arms {
                arm.stall = None;
            }
        }
        for i in arms {
            sim.arms.remove(i);
        }
    }

    fn lift_pick(&mut self, pick: Vec<Id>, grab: Hex) {
        self.end_turn();
        let carried = self.carried(&pick);
        let set = self.lifted(&carried, grab);
        self.action(Action::Pickup, &set);
        let sim = Box::new(self.sim.clone());
        let prev = Box::new(self.prev.clone());
        let rollback_ghost = self.ghost.clone().map(Box::new);
        let events = self.events.clone();
        let canonical = if self.ghost.is_some() {
            machines(&carried)
        } else {
            carried.clone()
        };
        Self::remove_from(&mut self.sim, &canonical);
        Self::remove_from(&mut self.prev, &carried);
        if let Some(ghost) = &mut self.ghost {
            Self::remove_from(ghost, &carried);
        }
        self.events.clear();
        self.focus = Some(Focus::Hold {
            set: Box::new(set),
            offset: Vec2::ZERO,
            back: Back::Pick {
                pick,
                carried,
                sim,
                prev,
                ghost: rollback_ghost,
                events,
            },
        });
        self.down = None;
    }

    pub fn delete(&mut self, ids: &[Id]) {
        if !self.edits(ids) {
            return;
        }
        let set = self.lifted(&machines(ids), ORIGIN);
        let cue = ActionCue::picked(Action::Delete, &self.sim, ids.iter().copied());
        self.queue_action(cue);
        self.return_to_inventory(&set);
        self.remove(ids);
    }

    fn return_to_inventory(&mut self, set: &Sim) {
        if self.encountered.is_none() {
            for item in set.bill() {
                self.sim.receive(item);
            }
        }
    }

    fn paste(&mut self) {
        self.clipboard = Some(ClipboardRequest::Read);
    }

    pub fn paste_text(&mut self, text: &str) -> bool {
        if self.holding() {
            return false;
        }
        let Ok(fragment) = text.parse::<Fragment>() else {
            return false;
        };
        self.lift(fragment.into_sim());
        true
    }

    pub fn lift(&mut self, set: Sim) {
        if set.ids().next().is_none()
            || self.holding()
            || (self.encountered.is_some() && set.items().any(|item| !self.available(item)))
        {
            return;
        }
        self.end_turn();
        self.action(Action::Pickup, &set);
        self.focus = Some(Focus::Hold {
            set: Box::new(set),
            offset: Vec2::ZERO,
            back: Back::Inventory,
        });
        self.down = None;
    }

    pub fn press(&mut self, screen: Vec2, point: Vec2) {
        let frame = Frame::between(&self.prev, self.shown(), self.phase());
        self.press_target(screen, point, self.hit(point, &frame));
    }

    pub fn press_target(&mut self, screen: Vec2, point: Vec2, target: Option<Id>) {
        self.refused = None;
        let cell = hex_at(point);
        if self.holding() {
            self.place(Some(cell));
            return;
        }
        let in_pick = target
            .is_some_and(|id| matches!(&self.focus, Some(Focus::Pick(ids)) if ids.contains(&id)));
        match target {
            Some(_) if in_pick => {}
            Some(Id::Arm(arm)) => self.focus_tape(arm),
            Some(id) => self.pick(vec![id]),
            None => {}
        }
        self.down = Some(match target {
            Some(Id::Atom(id)) => Press::Atom { screen, point, id },
            Some(target @ (Id::Portal(_) | Id::Arm(_) | Id::Glyph(_))) => Press::Cell {
                screen,
                point,
                cell,
                target,
            },
            None => Press::Ground {
                screen,
                world: point,
            },
        });
    }

    pub fn drag(&mut self, screen: Vec2) {
        if matches!(self.down, Some(Press::Atom { screen: start, .. } | Press::Cell { screen: start, .. } | Press::Ground { screen: start, .. }) if start.distance(screen) > DRAG_PX)
        {
            self.begin_drag();
        }
    }

    pub fn begin_drag(&mut self) {
        let grab = match self.down {
            Some(Press::Atom { id, point, .. }) => self
                .shown()
                .atoms
                .get(id)
                .copied()
                .flatten()
                .map(|atom| (atom.pos, point)),
            Some(Press::Cell { cell, point, .. }) => Some((cell, point)),
            Some(Press::Ground { world, .. }) => {
                self.down = Some(Press::Marquee { from: world });
                return;
            }
            _ => return,
        };
        let ids = self.focus.as_ref().map_or(Vec::new(), Focus::picked);
        match grab {
            Some((grab, point)) if !ids.is_empty() => {
                self.lift_pick(ids, grab);
                if let Some(Focus::Hold { offset, .. }) = &mut self.focus {
                    *offset = point - px(grab);
                }
            }
            _ => self.down = None,
        }
    }

    pub fn release(&mut self, at: Option<Hex>) {
        match self.down.take() {
            Some(Press::Marquee { from }) => {
                let to = at.and(self.pointer);
                let ids = to.map_or(Vec::new(), |to| self.marquee(from, to));
                self.pick(ids);
            }
            Some(Press::Ground { .. }) => self.focus = None,
            Some(Press::Cell { cell, target, .. }) if at == Some(cell) && !self.holding() => {
                if let Id::Arm(arm) = target {
                    self.focus_tape(arm);
                }
                if let Some((index, portal)) = self
                    .sim
                    .portals
                    .iter()
                    .enumerate()
                    .find_map(|(i, p)| p.as_ref().filter(|p| p.at == cell).map(|p| (i, p)))
                    && let Ok(fragment) = Fragment::of(&portal.sim)
                {
                    let event = sim::TickEvent::Copied {
                        portal: index,
                        at: cell,
                    };
                    let tick = sim::TickEvents {
                        tick: self.sim.tick,
                        events: vec![event.clone()],
                    };
                    self.clipboard = Some(ClipboardRequest::Write(fragment.to_string()));
                    self.score(&tick);
                    self.responses.push((event, 0.0));
                    self.lift(fragment.into_sim());
                }
            }
            _ => self.place(at),
        }
    }

    pub fn place(&mut self, at: Option<Hex>) {
        self.end_turn();
        let Some(Focus::Hold { set, back, .. }) =
            self.focus.take_if(|f| matches!(f, Focus::Hold { .. }))
        else {
            return;
        };
        if self.ghost.is_none()
            && let Some(at) = at
            && let Some(glyph) = self.sim.glyphs.iter().position(|g| {
                g.is_some_and(|g| g.kind == GlyphKind::Source && g.cells().any(|cell| cell == at))
            })
            && Form::of(&set) == *source_upgrade()
        {
            let mut upgraded = self.sim.clone();
            if let Some(tick) = upgraded.upgrade(glyph, &set) {
                if back == Back::Inventory
                    && self.encountered.is_none()
                    && let Err(short) = upgraded.inventory.spend_all(&set.bill())
                {
                    self.refused = Some(Refused { at, short });
                    self.pop(back);
                    return;
                }
                *self.sim = upgraded;
                self.prev = self.sim.clone();
                self.score(&tick);
                self.events = vec![tick];
                self.since = 0.0;
            } else {
                self.pop(back);
            }
            return;
        }
        let legal = |at: &Hex| self.editable(runs(&set)) && self.sim.fits(&set, *at, &[]);
        let Some(at) = at.filter(legal) else {
            self.pop(back);
            return;
        };
        if back == Back::Inventory
            && self.encountered.is_none()
            && let Err(short) = self.sim.inventory.spend_all(&set.bill())
        {
            self.refused = Some(Refused { at, short });
            self.pop(back);
            return;
        }
        self.action(Action::Drop, &set);
        let ghosts = self.ghosts();
        let ids = match back {
            Back::Pick {
                pick, carried, sim, ..
            } => {
                *self.sim = *sim;
                let kind = |of: fn(&Id) -> bool| carried.iter().copied().filter(of);
                for (id, a) in kind(|id| matches!(id, Id::Arm(_))).zip(&set.arms) {
                    self.set_pose(id, at + a.pivot, a.dir);
                }
                let portals = set.portals.iter().flatten();
                for (id, portal) in kind(|id| matches!(id, Id::Portal(_))).zip(portals) {
                    self.set_pose(id, at + portal.at, 0);
                }
                let glyphs = set.glyphs.iter().flatten();
                for (id, g) in kind(|id| matches!(id, Id::Glyph(_))).zip(glyphs) {
                    self.set_pose(id, at + g.at, g.dir);
                }
                let atoms = set.atoms.iter().flatten();
                for (id, atom) in kind(|id| matches!(id, Id::Atom(_))).zip(atoms) {
                    self.set_pose(id, at + atom.pos, 0);
                }
                pick
            }
            Back::Inventory => self.sim.place(&set, at),
        };
        self.pick(ids);
        self.resim(ghosts);
    }

    fn pop(&mut self, back: Back) {
        self.end_turn();
        if let Back::Pick {
            pick,
            sim,
            prev,
            ghost,
            events,
            ..
        } = back
        {
            *self.sim = *sim;
            self.prev = *prev;
            self.ghost = ghost.map(|ghost| *ghost);
            self.events = events;
            self.pick(pick);
        }
    }

    pub fn key(&mut self, key: KeyCode, shift: bool) {
        use KeyCode::*;
        if key == KeyM {
            return;
        }
        self.refused = None;
        if matches!(key, Space | KeyG | KeyS) && self.has_rollback() {
            return;
        }
        match key {
            Space => {
                self.down = None;
                self.running = !self.running;
                return;
            }
            KeyG => {
                if !self.running {
                    self.forward();
                }
                return;
            }
            KeyS => {
                if let (false, Some(n)) = (self.running, self.ghosts().checked_sub(1)) {
                    self.end_turn();
                    self.down = None;
                    self.resim(n);
                    self.queue_action(ActionCue::new(Action::Edit, []));
                }
                return;
            }
            _ => {}
        }
        let instr = instr_of(key, shift);
        if self.holding() {
            if let (Some(Instr::Rot(spin)), Some(pointer)) = (instr, self.pointer) {
                self.begin_turn(TurnTarget::Held, spin, pointer);
            }
            match (key, instr) {
                (Escape, _) => {
                    let Some(Focus::Hold { back, .. }) = self.focus.take() else {
                        unreachable!()
                    };
                    self.pop(back);
                }
                (KeyZ, _) => {
                    let Some(Focus::Hold { back, .. }) = &self.focus else {
                        unreachable!()
                    };
                    match back {
                        Back::Inventory => {
                            self.end_turn();
                            self.focus = None;
                        }
                        Back::Pick { pick, .. } if self.edits(pick) => {
                            let pick = pick.clone();
                            let Some(Focus::Hold { back, .. }) = self.focus.take() else {
                                unreachable!()
                            };
                            self.pop(back);
                            self.delete(&pick);
                        }
                        _ => {}
                    }
                }
                (_, Some(Instr::Rot(spin))) => {
                    let Some(Focus::Hold { set, offset, .. }) = &mut self.focus else {
                        unreachable!()
                    };
                    turn(set, spin);
                    *offset = Vec2::from_angle(spin_angle(spin)).rotate(*offset);
                }
                _ => {}
            }
            return;
        }
        match self.focus.clone() {
            Some(Focus::Hold { .. }) => unreachable!(),
            Some(Focus::Pick(ids)) => match key {
                _ if shift => {}
                Escape => self.focus = None,
                KeyZ => self.delete(&ids),
                KeyX | KeyC if !self.edits(&machines(&ids)) => {}
                KeyX | KeyC => {
                    if let Some(text) = self.copy(&ids) {
                        self.clipboard = Some(ClipboardRequest::Write(text));
                        if key == KeyX {
                            self.delete(&machines(&ids));
                        }
                    }
                }
                KeyV => self.paste(),
                _ => {
                    if let ([id], Some(Instr::Rot(spin))) = (ids.as_slice(), instr)
                        && !matches!(id, Id::Atom(_))
                        && self.editable(id.moves())
                    {
                        let at = self.anchor(*id);
                        let mut set = self.lifted(&ids, at);
                        turn(&mut set, spin);
                        if self.sim.fits(&set, at, &ids) {
                            self.begin_turn(TurnTarget::Board(*id), spin, px(at));
                            self.set_pose(*id, at, spin.turn(self.dir(*id)));
                            self.resim(self.ghosts());
                        }
                    }
                }
            },
            Some(Focus::Tape { arm, cursor }) => {
                if key == Escape {
                    self.focus = None;
                    return;
                }
                let sim = &mut *self.sim;
                let len = sim.arms[arm].tape.len();
                let cursor = cursor.min(len);
                let cursor = match key {
                    ArrowLeft => cursor.saturating_sub(1),
                    ArrowRight => (cursor + 1).min(len),
                    Home => 0,
                    End => len,
                    KeyZ | Backspace if cursor > 0 && !shift => {
                        let erased = sim.arms[arm].tape.remove(cursor - 1);
                        if self.encountered.is_none() {
                            sim.receive(Item::Token(erased));
                        }
                        cursor - 1
                    }
                    _ => match instr {
                        Some(instr)
                            if self.encountered.map_or_else(
                                || sim.inventory.spend(Item::Token(instr)),
                                |kinds| kinds.contains(&Item::Token(instr)),
                            ) =>
                        {
                            sim.arms[arm].tape.insert(cursor, instr);
                            cursor + 1
                        }
                        _ => cursor,
                    },
                };
                let edited = sim.arms[arm].tape.len() != len;
                self.focus = Some(Focus::Tape { arm, cursor });
                if edited {
                    self.queue_action(ActionCue::new(
                        Action::Edit,
                        [Item::Machine(self.sim.arms[arm].machine())],
                    ));
                }
                if edited && self.ghost.is_some() {
                    self.resim(self.ghosts());
                }
            }
            Some(Focus::Card(id)) => match key {
                Escape => self.focus = None,
                KeyZ => self.unpin(id),
                _ => {}
            },
            None => {
                if key == KeyV {
                    self.paste();
                }
            }
        }
    }
}
