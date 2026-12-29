//! The state retained independently for each view of a simulation.

use super::{Back, CardDrag, ClipboardRequest, FacingTween, Focus, Pinned, Press, Refused};
use crate::card::{CARD_BORDER_PX, Play, card_item};
use crate::cue::ActionCue;
use crate::geometry::Viewport;
use crate::motion::{MOTION, TICK_MS, TURN_MOTION, phase};
use bevy_input::mouse::MouseButton;
use bevy_math::Vec2;
use ziral_sim::sim::{self, Id, Item, Sim};

/// Everything about looking at and editing one simulation that is not part of it.
///
/// `ghost` is a preview some ticks ahead of the simulation; while it
/// exists, arms and atoms cannot be placed, and arms, atoms and portals cannot be deleted.
#[derive(Debug)]
pub struct Viewer {
    pub(crate) prev: Sim,
    pub(crate) ghost: Option<Sim>,
    pub(crate) since: f32,
    pub(crate) period: f32,
    pub(crate) motion: f32,
    pub(crate) running: bool,
    pub(crate) focus: Option<Focus>,
    pub(crate) down: Option<Press>,
    pub(crate) pointer: Option<Vec2>,
    pub(crate) over_ui: bool,
    pub(crate) hover: Option<Item>,
    pub(crate) palette_hover: Option<Item>,
    pub(crate) play: Option<Play>,
    pub(crate) pinned: Vec<Pinned>,
    pub(crate) pinned_play: Vec<Play>,
    pub(crate) next_card: u64,
    pub(crate) card_drag: Option<CardDrag>,
    pub(crate) events: Vec<sim::TickEvents>,
    pub(crate) score: Option<sim::TickEvents>,
    pub(crate) actions: Vec<ActionCue>,
    pub(crate) responses: Vec<(sim::TickEvent, f32)>,
    pub(crate) refused: Option<Refused>,
    pub(crate) turn: Option<FacingTween>,
    pub(crate) clipboard: Option<ClipboardRequest>,
}

impl Viewer {
    pub(crate) fn displayed<'a>(&'a self, sim: &'a Sim) -> &'a Sim {
        self.ghost.as_ref().unwrap_or(sim)
    }

    /// Advances only the motion clock, stopping at the end of this tick.
    pub fn elapse(&mut self, dt: f32) {
        self.since = (self.since + dt).min(self.period);
    }
    /// Completes interpolation without advancing the simulation.
    pub fn finish_motion(&mut self) {
        self.since = self.period;
    }
    /// The starting layout of the displayed transition.
    pub fn prev(&self) -> &Sim {
        &self.prev
    }
    #[cfg(feature = "testing")]
    /// The preview, if the viewer has stepped ahead.
    pub fn ghost(&self) -> &Option<Sim> {
        &self.ghost
    }
    /// Elapsed seconds within the displayed tick.
    pub fn since(&self) -> f32 {
        self.since
    }
    /// Returns to the start of the displayed transition.
    pub fn restart_motion(&mut self) {
        self.since = 0.0;
    }
    /// Seconds per tick. Infinity holds the scene still.
    pub fn period(&self) -> f32 {
        self.period
    }
    /// Chooses the tick duration in seconds for this viewer.
    pub fn set_period(&mut self, value: f32) {
        self.period = value;
    }
    /// Fraction of a tick spent animating a step.
    pub fn motion(&self) -> f32 {
        self.motion
    }
    /// Sets the animated fraction of each tick.
    pub fn set_motion(&mut self, value: f32) {
        self.motion = value;
    }
    /// Whether the clock may advance the displayed simulation.
    pub fn running(&self) -> bool {
        self.running
    }
    /// Pauses or resumes playback without discarding a preview.
    pub fn set_running(&mut self, value: bool) {
        self.running = value;
    }
    /// The current selection or in-progress edit.
    pub fn focus(&self) -> &Option<Focus> {
        &self.focus
    }
    /// The board press awaiting a drag or release.
    pub fn down(&self) -> Option<Press> {
        self.down
    }
    /// Last known board position in world coordinates.
    pub fn pointer(&self) -> Option<Vec2> {
        self.pointer
    }
    /// Moves the scripted pointer without changing panel hit testing.
    pub fn set_pointer(&mut self, value: Option<Vec2>) {
        self.pointer = value;
    }
    /// Whether a panel covers the pointer.
    pub fn over_ui(&self) -> bool {
        self.over_ui
    }
    /// Item shown on the hover card, with atoms resolved to their routes.
    pub fn hover(&self) -> Option<Item> {
        self.hover
    }
    /// The palette item under the pointer, before resolving its route.
    pub fn palette_hover(&self) -> Option<Item> {
        self.palette_hover
    }
    /// Records a palette hit independently of the hover card.
    pub fn set_palette_hover(&mut self, value: Option<Item>) {
        self.palette_hover = value;
    }
    /// Playback for the hover card.
    pub fn play(&self) -> Option<&Play> {
        self.play.as_ref()
    }
    /// Stages a hover animation at a particular tick.
    pub fn set_play(&mut self, play: Play) {
        self.play = Some(play);
    }
    /// Pinned cards in stacking order, before raising the focused card.
    pub fn pinned(&self) -> &[Pinned] {
        &self.pinned
    }
    /// Animation shared by all pinned cards for each machine.
    pub fn pinned_play(&self) -> &[Play] {
        &self.pinned_play
    }
    /// The current card gesture, if any.
    pub fn card_drag(&self) -> Option<CardDrag> {
        self.card_drag
    }
    /// Simulation events in tick order.
    pub fn events(&self) -> &[sim::TickEvents] {
        &self.events
    }
    /// Consumes the pending tick for sound playback.
    pub fn take_score(&mut self) -> Option<sim::TickEvents> {
        self.score.take()
    }
    #[cfg(feature = "testing")]
    /// The pending tick before sound playback.
    pub fn score(&self) -> &Option<sim::TickEvents> {
        &self.score
    }
    /// Drains pending editing cues in order.
    pub fn take_actions(&mut self) -> Vec<ActionCue> {
        std::mem::take(&mut self.actions)
    }
    #[cfg(feature = "testing")]
    /// Editing cues waiting for playback.
    pub fn actions(&self) -> &[ActionCue] {
        &self.actions
    }
    /// Visible machine responses paired with elapsed seconds.
    pub fn responses(&self) -> &[(sim::TickEvent, f32)] {
        &self.responses
    }
    /// The most recent placement refused for lack of inventory.
    pub fn refused(&self) -> &Option<Refused> {
        &self.refused
    }
    /// Stages an inventory refusal for display.
    pub fn set_refused(&mut self, refusal: Refused) {
        self.refused = Some(refusal);
    }
    /// Consumes the pending clipboard operation once.
    pub fn take_clipboard(&mut self) -> Option<ClipboardRequest> {
        self.clipboard.take()
    }
    #[cfg(feature = "testing")]
    /// The pending clipboard operation.
    pub fn clipboard(&self) -> &Option<ClipboardRequest> {
        &self.clipboard
    }

    /// Updates both coordinates and hit testing from the same pointer sample.
    pub fn track_pointer(&mut self, point: Option<Vec2>, panel: bool) {
        self.pointer = point;
        self.over_ui = panel;
    }

    /// Focus an existing pinned card by its stacking order.
    pub fn focus_card(&mut self, index: usize) {
        if let Some(card) = self.pinned.get(index) {
            self.focus = Some(Focus::Card(card.id));
        }
    }

    /// Removes a card and discards playback unused by any remaining card.
    pub fn unpin(&mut self, id: u64) {
        self.pinned.retain(|card| card.id != id);
        self.pinned_play.retain(|play| {
            self.pinned
                .iter()
                .any(|card| card.item == Item::Machine(play.machine))
        });
        self.card_drag = None;
        self.focus = None;
    }

    pub(crate) fn move_card(&mut self, anchor: Vec2) {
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

    pub(crate) fn card_press(&mut self, id: u64, button: MouseButton) {
        if self.holding() || self.down.is_some() || self.card_drag.is_some() {
            return;
        }
        if self.pinned.iter().all(|card| card.id != id) {
            return;
        }
        self.focus = Some(Focus::Card(id));
        self.card_drag = Some(CardDrag::Move {
            id,
            moved: false,
            button,
        });
    }

    pub(crate) fn pin_at(&mut self, item: Item, at: Vec2, button: MouseButton) {
        if self.holding() || self.down.is_some() {
            return;
        }
        let id = self.pin_world(item, at);
        self.card_drag = Some(CardDrag::New { id, button });
    }

    /// Pins a card at a world position and returns its identifier.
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

    /// Changes the hover card, keeping playback when the resolved item is unchanged.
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

    /// Selects the given objects or clears the selection for an empty list.
    pub fn pick(&mut self, ids: Vec<Id>) {
        self.focus = (!ids.is_empty()).then_some(Focus::Pick(ids));
    }

    /// Includes the arm whose tape is focused in the selection.
    pub fn picks(&self, id: Id) -> bool {
        self.focus.as_ref().is_some_and(|f| f.picks(id))
    }

    /// Whether cancelling a held set would restore objects to the board.
    pub fn has_rollback(&self) -> bool {
        matches!(
            self.focus,
            Some(Focus::Hold {
                back: Back::Pick { .. },
                ..
            })
        )
    }

    /// Whether the viewer is carrying a set for placement.
    pub fn holding(&self) -> bool {
        matches!(self.focus, Some(Focus::Hold { .. }))
    }

    /// Board interpolation progress, accounting for a suspended turn.
    pub fn board_phase(&self) -> f32 {
        self.turn.as_ref().and_then(|turn| turn.resume).map_or_else(
            || self.phase(),
            |since| phase(since, self.period, self.motion),
        )
    }

    /// Turn interpolation progress from zero to one.
    pub fn turn_phase(&self) -> f32 {
        phase(self.since, self.period, TURN_MOTION)
    }

    /// Tick interpolation progress from zero to one.
    pub fn phase(&self) -> f32 {
        phase(self.since, self.period, self.motion)
    }

    /// Returns the frontmost card covering a screen position.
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

    /// Starts at the supplied layout with playback running and no selection.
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
