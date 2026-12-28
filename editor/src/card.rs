//! The card that explains an item: its layout, its looping demonstration, and
//! what a point on it stands for.

use crate::edit::{Editor, Viewer};
use crate::geometry::{ATOM_RADIUS, HEX, px, quad};
use crate::motion::{Frame, phase};
use crate::record::Input;
use bevy_input::mouse::MouseButton;
use bevy_math::Vec2;
use ziral_sim::form::{Form, atom_machine, recipes};
use ziral_sim::sim::{self, DIRS, GlyphKind, Hex, Item, Machine, Sim, fixture};

pub const CARD_PAD: f32 = 12.0;
pub const SYMBOL_PX: f32 = 26.0;

pub const CARD_BORDER_PX: f32 = 2.0;

/// An item under the pointer, and whether it can be taken in hand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ItemTarget {
    pub item: Item,
    pub stock: bool,
}

impl ItemTarget {
    pub fn hover(self) -> Input {
        Input::Hover(Some(self.item))
    }

    pub fn press(self, point: Vec2, button: MouseButton) -> Input {
        if self.stock && button == MouseButton::Left {
            Input::Inventory(self.item)
        } else {
            Input::Pin(self.item, point, button)
        }
    }
}

pub fn recipe_center(form: &Form) -> Vec2 {
    form.atoms().iter().map(|(at, _)| px(*at)).sum::<Vec2>() / form.atoms().len() as f32
}

/// The item at `point` on the card of `item`, measured from the card's centre.
pub(crate) fn card_target(
    item: Item,
    point: Vec2,
    play: Option<&Play>,
    period: f32,
    motion: f32,
) -> Option<ItemTarget> {
    let card = layout(item);
    let found = item
        .recipe()
        .and_then(|recipe| {
            let local = point - card.recipe + recipe_center(recipe);
            recipe
                .atoms()
                .iter()
                .find(|(at, _)| local.distance(px(*at)) <= ATOM_RADIUS)
                .map(|(_, kind)| Item::Atom(*kind))
        })
        .or_else(|| {
            let play = play?;
            let local = point - card.field?;
            let (prev, sim) = play.sims();
            let frame = Frame::between(prev, sim, phase(play.since, period, motion));
            let viewer = Viewer::new(sim);
            Editor {
                encountered: None,
                sim,
                viewer: &viewer,
            }
            .target_item(local, &frame)
        })
        .or_else(|| {
            let local = point - card.picture;
            (local.abs().max_element() <= picture_side(item) / 2.0).then_some(item)
        });
    found.map(|item| ItemTarget { item, stock: false })
}

const RECIPE_BOUND: Machine = Machine::Glyph(GlyphKind::Output(sim::Tier::One));

pub(crate) fn recipe_side() -> f32 {
    quad(RECIPE_BOUND).side
}

pub fn picture_side(item: Item) -> f32 {
    match item {
        Item::Machine(machine) => quad(machine).side,
        Item::Atom(_) => unreachable!("an atom resolves to its route before sizing"),
        Item::Token(_) => SYMBOL_PX,
    }
}

/// Where a card's parts are, measured from its centre.
pub struct Layout {
    pub size: Vec2,
    pub picture: Vec2,
    pub recipe: Vec2,
    pub field: Option<Vec2>,
}

pub fn layout(item: Item) -> Layout {
    let picture = picture_side(item);
    let recipe = recipe_side();
    let bounds = match item {
        Item::Machine(machine) => Some(play_bounds(&playfield(machine))),
        Item::Token(_) => None,
        Item::Atom(_) => unreachable!("an atom resolves to its route before layout"),
    };
    let span = bounds.map_or(Vec2::ZERO, |(lo, hi)| hi - lo);
    let width = 3.0 * CARD_PAD + picture + recipe + bounds.map_or(0.0, |_| CARD_PAD + span.x);
    let size = Vec2::new(width, 2.0 * CARD_PAD + picture.max(recipe).max(span.y));
    let left = -size.x / 2.0 + CARD_PAD;
    let recipe_at = Vec2::new(left + picture + CARD_PAD + recipe / 2.0, 0.0);
    Layout {
        size,
        picture: Vec2::new(left + picture / 2.0, 0.0),
        recipe: recipe_at,
        field: bounds
            .map(|(lo, _)| Vec2::new(recipe_at.x + recipe / 2.0 + CARD_PAD, -span.y / 2.0) - lo),
    }
}

pub fn card_size(item: Item) -> Vec2 {
    layout(item).size
}

/// The items the inventory lists, in order.
pub fn palette() -> impl Iterator<Item = Item> {
    recipes()
        .iter()
        .map(|(item, _)| *item)
        .chain(sim::AtomKind::ALL.map(Item::Atom))
}

/// The item whose card explains `item`: an atom is explained by the machine that makes it.
pub fn card_item(item: Item) -> Item {
    match item {
        Item::Atom(kind) => Item::Machine(atom_machine(kind)),
        item => item,
    }
}

pub(crate) const HOLD: u64 = 3;

/// A machine's demonstration, simulated once and shown in a loop.
#[derive(Clone, Debug, PartialEq)]
pub struct Play {
    pub machine: Machine,
    pub at: u64,
    pub since: f32,
    pub(crate) frames: Vec<Sim>,
    pub events: Vec<sim::TickEvents>,
}

impl Play {
    /// The demonstration of `machine`, starting at tick `at` or its last tick.
    pub fn at(machine: Machine, at: u64) -> Play {
        let fixture = fixture(machine);
        let mut sim = fixture.sim;
        let mut frames = vec![sim.clone()];
        let mut events = Vec::new();
        for _ in 0..fixture.ticks {
            events.push(sim.step());
            frames.push(sim.clone());
        }
        debug_assert!((fixture.done)(&sim), "{machine:?}");
        Play {
            machine,
            at: at.min(fixture.ticks),
            since: 0.0,
            frames,
            events,
        }
    }

    fn step(&mut self) {
        let ticks = self.events.len() as u64;
        self.at = (self.at + 1) % (ticks + HOLD + 1);
    }

    pub fn advance(&mut self, dt: f32, period: f32) {
        self.since = (self.since + dt).min(period);
        if self.since >= period {
            self.since = 0.0;
            self.step();
        }
    }

    /// The states before and after the tick being shown.
    pub fn sims(&self) -> (&Sim, &Sim) {
        let ticks = self.events.len() as u64;
        let shown = self.at.min(ticks);
        let sim = &self.frames[shown as usize];
        let prev = if self.at > ticks || shown == 0 {
            sim
        } else {
            &self.frames[shown as usize - 1]
        };
        (prev, sim)
    }
}

/// The cells drawn under a machine's demonstration.
pub fn playfield(machine: Machine) -> Vec<Hex> {
    let sim = fixture(machine).sim;
    let mut cells: Vec<Hex> = sim.ids().flat_map(|id| sim.stands(id)).collect();
    cells.extend(sim.arms.iter().flat_map(|arm| {
        let radius = arm.length.cells();
        (-radius..=radius).flat_map(move |q| {
            (-radius..=radius)
                .map(move |r| arm.pivot + Hex::new(q, r))
                .filter(move |cell| (*cell - arm.pivot).ring() <= radius)
        })
    }));
    let mut tiles: Vec<Hex> = cells
        .iter()
        .flat_map(|c| DIRS.iter().map(|d| *c + *d).chain([*c]))
        .collect();
    tiles.sort_by_key(|h| (h.r, h.q));
    tiles.dedup();
    tiles
}

pub(crate) fn play_bounds(tiles: &[Hex]) -> (Vec2, Vec2) {
    let reach = Vec2::new(HEX * 3f32.sqrt() / 2.0, HEX);
    tiles
        .iter()
        .map(|h| px(*h))
        .fold((Vec2::INFINITY, Vec2::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p - reach), hi.max(p + reach))
        })
}
