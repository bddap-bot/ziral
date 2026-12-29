//! Resolve pointer gestures before recording so replay never has to hit-test.

use crate::card::ItemTarget;
use crate::edit::{CardDrag, DRAG_PX};
use crate::game::{Game, WorldAccess};
use crate::geometry::{Viewport, hex_at, zoomed};
use crate::motion::Frame;
use crate::record::Input;
use bevy_input::{ButtonInput, mouse::MouseButton};
use bevy_math::Vec2;
use ziral_sim::sim::Id;

/// Screen-space origin of the pending gesture. Keep one per pointer, across frames.
#[derive(Default)]
pub struct Gestures {
    start: Option<Vec2>,
}

/// Hit information from the visible interface, before any button changes take effect.
#[derive(Default)]
pub struct Surface {
    pub item: Option<ItemTarget>,
    pub card: Option<u64>,
    pub tape: Option<usize>,
    pub panel: bool,
}

impl Surface {
    /// Cards and item hotspots also block placement on the board.
    pub fn over_ui(&self) -> bool {
        self.panel || self.card.is_some() || self.item.is_some()
    }
}

pub(crate) fn target(world: &impl WorldAccess, point: Vec2) -> Option<Id> {
    let frame = Frame::between(&world.prev, world.shown(), world.phase());
    world.view().hit(point, &frame)
}

impl Gestures {
    /// Resolve a board press at the displayed animation phase.
    pub fn press(&mut self, game: &impl WorldAccess, screen: Vec2, point: Vec2) -> Input {
        self.start = Some(screen);
        Input::Press {
            point,
            target: target(game, point),
        }
    }

    /// Only the first motion strictly beyond the click tolerance begins a drag.
    pub fn drag(&mut self, screen: Vec2) -> Option<Input> {
        if self.start?.distance(screen) <= DRAG_PX {
            return None;
        }
        self.start = None;
        Some(Input::Drag)
    }

    /// A release outside the board cancels the drop.
    pub fn release(&mut self, point: Option<Vec2>) -> Input {
        self.start = None;
        Input::Release(point.map(hex_at))
    }

    /// Wheel motion affects only the topmost card under the cursor.
    pub fn resize_card(
        game: &Game,
        cursor: Vec2,
        notches: f32,
        viewport: &Viewport,
    ) -> Option<Input> {
        let id = game.card_at(cursor, viewport)?;
        let card = game.pinned.iter().find(|card| card.id == id)?;
        Some(Input::ScaleCard(
            id,
            zoomed(card.scale, notches).clamp(0.05, 8.0),
        ))
    }

    /// Focus a pinned card without moving it until the pointer moves.
    pub fn card(
        &mut self,
        id: u64,
        cursor: Vec2,
        viewport: &Viewport,
        button: MouseButton,
    ) -> Input {
        self.start = Some(cursor);
        Input::Card(id, viewport.world(cursor), button)
    }

    /// A stationary click focuses an existing card without shifting its anchor.
    pub fn move_card(&self, game: &Game, cursor: Vec2, viewport: &Viewport) -> Option<Input> {
        let drag = game.card_drag?;
        if matches!(drag, CardDrag::Move { moved: false, .. }) && self.start == Some(cursor) {
            return None;
        }
        Some(Input::MoveCard(viewport.world(cursor)))
    }

    /// Dispatch in button order. The receiver must apply each input immediately,
    /// since pressing a card can start a drag in this same frame.
    pub fn update(
        &mut self,
        game: &mut Game,
        buttons: &ButtonInput<MouseButton>,
        screen: Option<Vec2>,
        viewport: &Viewport,
        surface: Surface,
        mut send: impl FnMut(&mut Game, Input),
    ) {
        use MouseButton::{Left, Right};
        if buttons.get_just_pressed().next().is_some() {
            self.start = screen;
        }
        if let Some(cursor) = screen {
            let point = viewport.world(cursor);
            for button in [Left, Right] {
                if buttons.just_pressed(button) && game.card_drag.is_none() {
                    if let Some(item) = surface.item {
                        send(game, item.press(point, button));
                    } else if let Some(id) = surface.card {
                        send(game, self.card(id, cursor, viewport, button));
                    }
                }
            }
        }
        if buttons.just_pressed(Left) && surface.item.is_none() && surface.card.is_none() {
            if let Some(arm) = surface.tape {
                if let Some(row) = game.shown().arms.get(arm) {
                    send(
                        game,
                        Input::Tape {
                            arm,
                            cursor: row.tape.len(),
                        },
                    );
                }
            } else if !surface.panel
                && let Some(cursor) = screen
            {
                let input = self.press(game, cursor, viewport.world(cursor));
                send(game, input);
            }
        }
        let held = buttons.pressed(Left) || buttons.pressed(Right);
        if let Some(drag) = game.card_drag {
            let released = buttons.just_released(drag.button());
            if (held || released)
                && let Some(input) =
                    screen.and_then(|cursor| self.move_card(game, cursor, viewport))
            {
                send(game, input);
            }
            if released {
                send(game, Input::EndCard(surface.panel));
            }
        } else {
            if held && let Some(input) = screen.and_then(|cursor| self.drag(cursor)) {
                send(game, input);
            }
            if buttons.just_released(Left) {
                send(
                    game,
                    self.release(
                        screen
                            .filter(|_| !surface.over_ui())
                            .map(|c| viewport.world(c)),
                    ),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_input::mouse::MouseButton::{Left, Right};
    use ziral_sim::sim::{AtomKind, Item, Sim};

    #[test]
    fn board_drag_crosses_the_screen_threshold_once_and_panel_drop_cancels() {
        let mut game = Game::new(Sim::empty());
        let mut gestures = Gestures::default();
        let viewport = Viewport {
            cam: Vec2::ZERO,
            size: Vec2::splat(800.0),
            scale: 4.0,
        };
        let mut buttons = ButtonInput::default();
        let mut inputs = Vec::new();
        buttons.press(Left);
        for (distance, panel) in [
            (0., false),
            (DRAG_PX, false),
            (DRAG_PX + 1., false),
            (20., false),
            (21., true),
        ] {
            if panel {
                buttons.release(Left);
            }
            let cursor = viewport.size / 2. + Vec2::X * distance;
            gestures.update(
                &mut game,
                &buttons,
                Some(cursor),
                &viewport,
                Surface {
                    panel,
                    ..Default::default()
                },
                |game, input| {
                    input.apply(game);
                    inputs.push(input);
                },
            );
            if distance == DRAG_PX {
                assert_eq!(inputs.len(), 1);
            }
            buttons.clear();
        }
        assert_eq!(
            inputs,
            [
                Input::Press {
                    point: Vec2::ZERO,
                    target: None
                },
                Input::Drag,
                Input::Release(None)
            ]
        );
        assert!(game.down.is_none());
    }

    #[test]
    fn releasing_a_new_pin_over_a_panel_discards_it_even_outside_the_window() {
        let mut game = Game::new(Sim::empty());
        let mut gestures = Gestures::default();
        let viewport = Viewport {
            cam: Vec2::ZERO,
            size: Vec2::splat(800.0),
            scale: 1.0,
        };
        let mut buttons = ButtonInput::default();
        buttons.press(Right);
        let item = ItemTarget {
            item: Item::Atom(AtomKind::Base),
            stock: true,
        };
        gestures.update(
            &mut game,
            &buttons,
            Some(Vec2::ZERO),
            &viewport,
            Surface {
                item: Some(item),
                ..Default::default()
            },
            |game, input| input.apply(game),
        );
        assert_eq!(game.pinned.len(), 1);
        buttons.clear();
        buttons.release(Right);
        gestures.update(
            &mut game,
            &buttons,
            None,
            &viewport,
            Surface {
                panel: true,
                ..Default::default()
            },
            |game, input| input.apply(game),
        );
        assert!(game.pinned.is_empty());
        assert!(game.card_drag.is_none());
    }
}
