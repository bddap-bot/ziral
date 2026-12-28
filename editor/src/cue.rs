//! Sound requests raised by editing commands.

use ziral_sim::sim::{Id, Item, Machine, Sim};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Pickup,
    Drop,
    Rotate,
    Delete,
    Edit,
}

impl Action {
    pub const ALL: [Self; 5] = [
        Self::Pickup,
        Self::Drop,
        Self::Rotate,
        Self::Delete,
        Self::Edit,
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ActionCue {
    pub action: Action,
    pub machine: Option<Machine>,
    pub count: usize,
    pub kinds: usize,
}

impl ActionCue {
    pub fn picked(action: Action, sim: &Sim, ids: impl IntoIterator<Item = Id>) -> Self {
        Self::new(action, ids.into_iter().map(|id| sim.item(id)))
    }

    pub fn of(action: Action, sim: &Sim) -> Self {
        Self::picked(action, sim, sim.ids())
    }

    pub fn new(action: Action, items: impl IntoIterator<Item = Item>) -> Self {
        let mut counts = [0usize; Machine::ALL.len()];
        let mut count = 0;
        for item in items {
            match item {
                Item::Machine(machine) => {
                    counts[Machine::ALL
                        .iter()
                        .position(|kind| *kind == machine)
                        .unwrap()] += 1;
                    count += 1;
                }
                Item::Atom(_) => count += 1,
                Item::Token(_) => {}
            }
        }
        let machine = counts
            .iter()
            .enumerate()
            .max_by_key(|(_, n)| **n)
            .filter(|(_, n)| **n > 0)
            .map(|(i, _)| Machine::ALL[i]);
        Self {
            action,
            machine,
            count: count.max(1),
            kinds: counts.iter().filter(|n| **n > 0).count(),
        }
    }
}
