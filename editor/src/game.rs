//! The overworld, the portal interior being visited, and moving between them.

use crate::card::Play;
use crate::cue::{Action, ActionCue};
use crate::edit::{CardDrag, Editor, Pinned, Pose, TurnTarget, Viewer};
use crate::geometry::{HEX, Viewport, aperture, hex_at, px, zoomed};
use crate::motion::Frame;
use bevy_ecs::resource::Resource;
use bevy_input::keyboard::KeyCode;
use bevy_input::mouse::MouseButton;
use bevy_math::Vec2;
use ziral_sim::sim::{self, Hex, Id, Item, Sim};

/// One simulation and the state of whoever views it.
#[derive(Debug)]
pub struct World {
    pub sim: Sim,
    pub viewer: Viewer,
}

/// How a portal's interior is framed in its opening.
#[derive(Clone, Copy)]
pub struct PortalView {
    pub center: Vec2,
    pub side: f32,
}

impl PortalView {
    pub fn tile() -> f32 {
        aperture().side
    }

    pub fn aperture(at: Hex) -> Vec2 {
        px(at) + aperture().centre
    }

    pub fn hop() -> f32 {
        zoomed(Self::tile(), 6.0)
    }

    fn cells(sim: &Sim) -> impl Iterator<Item = Hex> + '_ {
        sim.glyphs
            .iter()
            .flatten()
            .flat_map(|g| g.cells())
            .chain(sim.atoms.iter().flatten().map(|a| a.pos))
            .chain(sim.arms.iter().flat_map(|a| [a.pivot, a.hand()]))
            .chain(sim.portals.iter().flatten().map(|p| p.at))
    }

    pub fn extent(sim: &Sim) -> (Vec2, Vec2) {
        let mut lo = Vec2::splat(f32::INFINITY);
        let mut hi = Vec2::splat(f32::NEG_INFINITY);
        for cell in Self::cells(sim) {
            lo = lo.min(px(cell) - Vec2::splat(HEX));
            hi = hi.max(px(cell) + Vec2::splat(HEX));
        }
        if !lo.is_finite() {
            lo = Vec2::splat(-HEX);
            hi = Vec2::splat(HEX);
        }
        (lo, hi)
    }

    pub fn of(sim: &Sim) -> Self {
        let (lo, hi) = Self::extent(sim);
        let center = (lo + hi) / 2.0;
        let reach = Self::cells(sim)
            .map(|cell| px(cell).distance(center) + HEX)
            .fold(HEX, f32::max);
        Self {
            center,
            side: 2.0 * reach,
        }
    }

    pub fn scale(&self) -> f32 {
        Self::tile() / self.side
    }

    fn enter(&self, at: Hex, viewport: &mut Viewport) {
        viewport.cam = self.center + (viewport.cam - Self::aperture(at)) / self.scale();
        viewport.scale /= self.scale();
    }

    fn exit(&self, at: Hex, viewport: &mut Viewport) {
        viewport.cam = Self::aperture(at) + (viewport.cam - self.center) * self.scale();
        viewport.scale *= self.scale();
    }
}

/// Which world is on screen.
#[derive(Debug)]
pub enum Location {
    Overworld,
    Interior { portal: usize, viewer: Box<Viewer> },
}

/// The overworld and the portal interior on screen, if any. The overworld keeps running from inside.
#[derive(Resource)]
pub struct Game {
    pub overworld: World,
    pub location: Location,
    crossing: [f32; 2],
    pub cue: Option<bool>,
    pub camera_changes: Vec<(Hex, PortalView, bool)>,
    pins: std::collections::BTreeMap<usize, (Vec<Pinned>, Vec<Play>, u64)>,
}

impl std::fmt::Debug for Game {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Game")
            .field("state", &self.state())
            .field("overworld", &self.overworld.viewer)
            .field("location", &self.location)
            .finish()
    }
}

impl std::ops::Deref for Game {
    type Target = Viewer;
    fn deref(&self) -> &Viewer {
        match &self.location {
            Location::Overworld => &self.overworld.viewer,
            Location::Interior { viewer, .. } => viewer,
        }
    }
}

impl std::ops::DerefMut for Game {
    fn deref_mut(&mut self) -> &mut Viewer {
        match &mut self.location {
            Location::Overworld => &mut self.overworld.viewer,
            Location::Interior { viewer, .. } => viewer,
        }
    }
}

impl Game {
    pub fn replace_with(&mut self, mut next: Game) {
        let mut changes = std::mem::take(&mut self.camera_changes);
        if let Location::Interior { portal, .. } = self.location {
            changes.push((
                self.overworld.sim.portals[portal].as_ref().unwrap().at,
                PortalView::of(self.sim()),
                false,
            ));
        }
        changes.append(&mut next.camera_changes);
        next.camera_changes = changes;
        *self = next;
    }
    pub fn restore(&mut self, sim: Sim) {
        let changed = self.overworld.sim != sim;
        let cue = ActionCue::of(Action::Edit, &sim);
        self.replace_with(Self::new(sim));
        if changed {
            self.actions.push(cue);
        }
    }
    pub fn enter(&mut self, portal: Option<usize>) -> bool {
        if self.holding() || self.card_drag.is_some() {
            return false;
        }
        match (&self.location, portal) {
            (Location::Overworld, Some(index))
                if self
                    .overworld
                    .sim
                    .portals
                    .get(index)
                    .is_some_and(Option::is_some) =>
            {
                self.camera_changes.push((
                    self.overworld.sim.portals[index].as_ref().unwrap().at,
                    PortalView::of(&self.portal(index).sim),
                    true,
                ));
                let mut viewer = Viewer::new(&self.portal(index).sim);
                viewer.running = false;
                if let Some((cards, play, next)) = self.pins.remove(&index) {
                    viewer.pinned = cards;
                    viewer.pinned_play = play;
                    viewer.next_card = next;
                }
                self.location = Location::Interior {
                    portal: index,
                    viewer: Box::new(viewer),
                };
            }
            (Location::Interior { portal, .. }, None) => {
                self.camera_changes.push((
                    self.overworld.sim.portals[*portal].as_ref().unwrap().at,
                    PortalView::of(&self.portal(*portal).sim),
                    false,
                ));
                let cards = (
                    self.pinned.clone(),
                    self.pinned_play.clone(),
                    self.next_card,
                );
                self.pins.insert(*portal, cards);
                self.overworld.prev.portals = self.overworld.sim.portals.clone();
                self.location = Location::Overworld;
                self.overworld.down = None;
                self.overworld.pointer = None;
            }
            _ => return false,
        }
        let direction = usize::from(portal.is_some());
        if self.crossing[direction] == 0.0 {
            self.cue = Some(portal.is_some());
            self.crossing[direction] = 0.25;
        }
        true
    }

    pub fn state(&self) -> Sim {
        let mut sim = self.overworld.snapshot();
        if let Location::Interior { portal, .. } = self.location {
            sim.portals[portal].as_mut().unwrap().sim = self.snapshot();
        }
        sim
    }

    pub fn from_world(overworld: World) -> Self {
        Self {
            overworld,
            location: Location::Overworld,
            crossing: [0.0; 2],
            cue: None,
            camera_changes: Vec::new(),
            pins: std::collections::BTreeMap::new(),
        }
    }

    pub fn inside(&self) -> bool {
        matches!(self.location, Location::Interior { .. })
    }

    pub fn portal(&self, index: usize) -> &sim::Portal {
        self.overworld.sim.portals[index].as_ref().unwrap()
    }

    pub(crate) fn crossing(&self, viewport: &Viewport, focus: Vec2) -> Option<Option<usize>> {
        if self.holding() || self.card_drag.is_some() {
            return None;
        }
        match self.location {
            Location::Overworld if viewport.span() <= PortalView::hop() => self
                .overworld
                .sim
                .portals
                .iter()
                .position(|portal| portal.as_ref().is_some_and(|p| p.at == hex_at(focus)))
                .map(Some),
            Location::Interior { portal, .. } => (viewport.span()
                * PortalView::of(&self.portal(portal).sim).scale()
                > PortalView::hop())
            .then_some(None),
            _ => None,
        }
    }

    pub fn zoom(
        &self,
        viewport: &mut Viewport,
        screen: Vec2,
        notches: f32,
        crossable: bool,
    ) -> Option<Option<usize>> {
        let mut next = viewport.clone();
        next.scroll(screen, notches);
        let inward = notches > 0.0;
        let crossing = self
            .crossing(&next, next.world(screen))
            .filter(|to| crossable && to.is_some() == inward);
        if crossing.is_some() || !inward || next.span() > PortalView::hop() {
            *viewport = next;
        }
        crossing
    }

    pub fn reframe(&mut self, viewport: &mut Viewport) {
        for (at, fit, entering) in self.camera_changes.drain(..) {
            if entering {
                fit.enter(at, viewport);
            } else {
                fit.exit(at, viewport);
            }
        }
        viewport.scale = viewport
            .scale
            .max(PortalView::hop() / viewport.size.min_element());
    }
}

impl WorldAccess for Game {
    fn new(sim: Sim) -> Self {
        Self::from_world(World::new(sim))
    }

    fn sim(&self) -> &Sim {
        match self.location {
            Location::Overworld => &self.overworld.sim,
            Location::Interior { portal, .. } => &self.portal(portal).sim,
        }
    }

    fn view(&self) -> Editor<'_, &Sim, &Viewer> {
        Editor {
            encountered: self.inside().then_some(&self.overworld.sim.encountered),
            sim: self.sim(),
            viewer: self,
        }
    }

    fn edit(&mut self) -> Editor<'_, &mut Sim, &mut Viewer> {
        match &mut self.location {
            Location::Overworld => self.overworld.edit(),
            Location::Interior { portal, viewer } => Editor {
                encountered: Some(&self.overworld.sim.encountered),
                sim: &mut self.overworld.sim.portals[*portal].as_mut().unwrap().sim,
                viewer,
            },
        }
    }

    fn advance(&mut self, dt: f32) {
        for remaining in &mut self.crossing {
            *remaining = (*remaining - dt).max(0.0);
        }
        self.overworld.running = true;
        self.overworld.advance(dt);
        if self.inside() {
            self.overworld.score = None;
            let mut editor = self.edit();
            editor.animate(dt);
            if editor.running && !editor.has_rollback() && editor.since >= editor.period {
                editor.forward();
            }
        }
    }

    fn key(&mut self, key: KeyCode, shift: bool) {
        if matches!(key, KeyCode::Space | KeyCode::KeyG | KeyCode::KeyS)
            && (!self.inside() || self.has_rollback())
        {
            return;
        }
        self.edit().key(key, shift);
        if !self.inside() && !self.holding() {
            self.pins.retain(|index, _| {
                self.overworld
                    .sim
                    .portals
                    .get(*index)
                    .is_some_and(Option::is_some)
            });
        }
    }
}

impl std::ops::Deref for World {
    type Target = Viewer;
    fn deref(&self) -> &Viewer {
        &self.viewer
    }
}

impl std::ops::DerefMut for World {
    fn deref_mut(&mut self) -> &mut Viewer {
        &mut self.viewer
    }
}

/// The editing commands of [`Editor`], for whatever holds the world being edited.
pub trait WorldAccess: std::ops::DerefMut<Target = Viewer> + Sized {
    fn new(sim: Sim) -> Self;
    fn sim(&self) -> &Sim;
    fn view(&self) -> Editor<'_, &Sim, &Viewer>;
    fn edit(&mut self) -> Editor<'_, &mut Sim, &mut Viewer>;
    fn shown(&self) -> &Sim {
        self.ghost.as_ref().unwrap_or(self.sim())
    }

    fn advance(&mut self, dt: f32) {
        self.edit().advance(dt)
    }

    fn pin_world(&mut self, item: Item, anchor: Vec2) -> u64 {
        self.edit().pin_world(item, anchor)
    }

    fn pin_at(&mut self, item: Item, at: Vec2, button: MouseButton) {
        self.edit().pin_at(item, at, button)
    }

    fn card_press(&mut self, id: u64, pointer: Vec2, button: MouseButton) {
        self.edit().card_press(id, pointer, button)
    }

    fn card_drag(&mut self, pointer: Vec2, viewport: &Viewport) {
        self.edit().card_drag(pointer, viewport)
    }

    fn move_card(&mut self, anchor: Vec2) {
        self.edit().move_card(anchor)
    }

    fn end_card_drag(&mut self, pointer: Option<Vec2>, viewport: &Viewport) -> Option<CardDrag> {
        self.edit().end_card_drag(pointer, viewport)
    }

    fn card_at(&self, pointer: Vec2, viewport: &Viewport) -> Option<u64> {
        self.view().card_at(pointer, viewport)
    }

    fn resize_card(&mut self, pointer: Vec2, notches: f32, viewport: &Viewport) -> bool {
        self.edit().resize_card(pointer, notches, viewport)
    }

    fn unpin(&mut self, id: u64) {
        self.edit().unpin(id)
    }

    fn lift_inventory(&mut self, item: Item) {
        self.edit().lift_inventory(item)
    }

    fn set_cap(&mut self, item: Item, notches: i32) {
        self.edit().set_cap(item, notches)
    }

    fn refill(&mut self) {
        self.edit().refill()
    }

    fn ghosts(&self) -> u64 {
        self.view().ghosts()
    }

    fn step(&mut self) {
        self.edit().step()
    }

    fn resim(&mut self, n: u64) {
        self.edit().resim(n)
    }

    fn phase(&self) -> f32 {
        self.view().phase()
    }

    fn turn_phase(&self) -> f32 {
        self.view().turn_phase()
    }

    fn board_phase(&self) -> f32 {
        self.view().board_phase()
    }

    fn facing_poses(&self, target: TurnTarget, centre: Vec2) -> Vec<Pose> {
        self.view().facing_poses(target, centre)
    }

    fn board_turn_pose(&self) -> Option<Pose> {
        self.view().board_turn_pose()
    }

    fn holding(&self) -> bool {
        self.view().holding()
    }

    fn has_rollback(&self) -> bool {
        self.view().has_rollback()
    }

    fn snapshot(&self) -> Sim {
        self.view().snapshot()
    }

    fn focus_tape(&mut self, arm: usize) {
        self.edit().focus_tape(arm)
    }

    fn pick(&mut self, ids: Vec<Id>) {
        self.edit().pick(ids)
    }

    fn picks(&self, id: Id) -> bool {
        self.view().picks(id)
    }

    fn dir(&self, id: Id) -> usize {
        self.view().dir(id)
    }

    fn anchor(&self, id: Id) -> Hex {
        self.view().anchor(id)
    }

    fn cells(&self, id: Id) -> Vec<Hex> {
        self.view().cells(id)
    }

    fn hit(&self, point: Vec2, frame: &Frame) -> Option<Id> {
        self.view().hit(point, frame)
    }

    fn target_item(&self, point: Vec2, frame: &Frame) -> Option<Item> {
        self.view().target_item(point, frame)
    }

    fn set_hover(&mut self, item: Option<Item>) {
        self.edit().set_hover(item)
    }

    fn marquee(&self, a: Vec2, b: Vec2) -> Vec<Id> {
        self.view().marquee(a, b)
    }

    fn delete(&mut self, ids: &[Id]) {
        self.edit().delete(ids)
    }

    fn copy(&self, ids: &[Id]) -> Option<String> {
        self.view().copy(ids)
    }

    fn paste_text(&mut self, text: &str) -> bool {
        self.edit().paste_text(text)
    }

    fn lift(&mut self, set: Sim) {
        self.edit().lift(set)
    }

    fn press(&mut self, screen: Vec2, point: Vec2) {
        self.edit().press(screen, point)
    }

    fn press_target(&mut self, screen: Vec2, point: Vec2, target: Option<Id>) {
        self.edit().press_target(screen, point, target)
    }

    fn drag(&mut self, screen: Vec2) {
        self.edit().drag(screen)
    }

    fn begin_drag(&mut self) {
        self.edit().begin_drag()
    }

    fn release(&mut self, at: Option<Hex>) {
        self.edit().release(at)
    }

    fn place(&mut self, at: Option<Hex>) {
        self.edit().place(at)
    }

    fn key(&mut self, key: KeyCode, shift: bool) {
        self.edit().key(key, shift)
    }
}

impl WorldAccess for World {
    fn new(sim: Sim) -> Self {
        Self {
            viewer: Viewer::new(&sim),
            sim,
        }
    }
    fn sim(&self) -> &Sim {
        &self.sim
    }
    fn view(&self) -> Editor<'_, &Sim, &Viewer> {
        Editor {
            encountered: None,
            sim: &self.sim,
            viewer: &self.viewer,
        }
    }
    fn edit(&mut self) -> Editor<'_, &mut Sim, &mut Viewer> {
        Editor {
            encountered: None,
            sim: &mut self.sim,
            viewer: &mut self.viewer,
        }
    }
}
