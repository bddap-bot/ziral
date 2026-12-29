//! The overworld, the portal interior being visited, and moving between them.

use crate::card::Play;
use crate::cue::{Action, ActionCue};
use crate::edit::{Editor, Pinned, Viewer};
use crate::geometry::{HEX, Viewport, aperture, hex_at, px, zoomed};
use bevy_ecs::resource::Resource;
use bevy_input::keyboard::KeyCode;
use bevy_math::Vec2;
use ziral_sim::sim::{self, Hex, Sim};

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

/// A change of focus across a portal. Recordings store the destination
/// as the portal index on entry and null on exit.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum Crossing {
    Enter(usize),
    Exit,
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
    pub cue: Option<Crossing>,
    pub camera_changes: Vec<(Hex, PortalView, Crossing)>,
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
                Crossing::Exit,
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
    /// Returns false without changing focus for an invalid destination or active drag.
    pub fn cross(&mut self, destination: Crossing) -> bool {
        if self.holding() || self.card_drag.is_some() {
            return false;
        }
        match (&self.location, destination) {
            (Location::Overworld, Crossing::Enter(index))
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
                    destination,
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
            (Location::Interior { portal, .. }, Crossing::Exit) => {
                self.camera_changes.push((
                    self.overworld.sim.portals[*portal].as_ref().unwrap().at,
                    PortalView::of(&self.portal(*portal).sim),
                    destination,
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
        let direction = usize::from(matches!(destination, Crossing::Enter(_)));
        if self.crossing[direction] == 0.0 {
            self.cue = Some(destination);
            self.crossing[direction] = 0.25;
        }
        true
    }

    pub fn state(&self) -> Sim {
        let mut sim = self.overworld.view().snapshot();
        if let Location::Interior { portal, .. } = self.location {
            sim.portals[portal].as_mut().unwrap().sim = self.view().snapshot();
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

    pub(crate) fn crossing(&self, viewport: &Viewport, focus: Vec2) -> Option<Crossing> {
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
                .map(Crossing::Enter),
            Location::Interior { portal, .. } => (viewport.span()
                * PortalView::of(&self.portal(portal).sim).scale()
                > PortalView::hop())
            .then_some(Crossing::Exit),
            _ => None,
        }
    }

    pub fn zoom(
        &self,
        viewport: &mut Viewport,
        screen: Vec2,
        notches: f32,
        crossable: bool,
    ) -> Option<Crossing> {
        let mut next = viewport.clone();
        next.scroll(screen, notches);
        let inward = notches > 0.0;
        let crossing = self
            .crossing(&next, next.world(screen))
            .filter(|to| crossable && matches!(to, Crossing::Enter(_)) == inward);
        if crossing.is_some() || !inward || next.span() > PortalView::hop() {
            *viewport = next;
        }
        crossing
    }

    pub fn reframe(&mut self, viewport: &mut Viewport) {
        for (at, fit, entering) in self.camera_changes.drain(..) {
            if let Crossing::Enter(_) = entering {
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
}

impl Game {
    /// Advances the overworld clock and any playing interior preview.
    pub fn advance(&mut self, dt: f32) {
        for remaining in &mut self.crossing {
            *remaining = (*remaining - dt).max(0.0);
        }
        self.overworld.running = true;
        self.overworld.edit().advance(dt);
        if self.inside() {
            self.overworld.score = None;
            let mut editor = self.edit();
            editor.animate(dt);
            if editor.running && !editor.has_rollback() && editor.since >= editor.period {
                editor.forward();
            }
        }
    }

    /// Applies a shortcut, restricting playback controls to portal previews.
    pub fn key(&mut self, key: KeyCode, shift: bool) {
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

/// Borrows the active simulation and viewer together for editing.
pub trait WorldAccess: std::ops::DerefMut<Target = Viewer> + Sized {
    fn new(sim: Sim) -> Self;
    fn sim(&self) -> &Sim;
    fn view(&self) -> Editor<'_, &Sim, &Viewer>;
    fn edit(&mut self) -> Editor<'_, &mut Sim, &mut Viewer>;
    fn shown(&self) -> &Sim {
        self.displayed(self.sim())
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
