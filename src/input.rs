//! Convert window events and UI hit tests into editor inputs.
use super::*;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::window::CursorLeft;
use ziral_editor::card::ItemTarget;
use ziral_editor::gesture::Surface;

pub(super) fn hover(
    mut world: ResMut<Game>,
    mut session: ResMut<session::Session>,
    window: Single<&Window, With<PrimaryWindow>>,
    rows: Query<(&PaletteRow, &Interaction)>,
    mut left: MessageReader<CursorLeft>,
) {
    if session.replaying() {
        left.clear();
        return;
    }
    if left.read().next().is_some() {
        session.send(&mut world, session::Input::Hover(None));
        session.send(&mut world, session::Input::Palette(None));
    }
    if window.cursor_position().is_some() {
        let item = rows
            .iter()
            .find(|(_, i)| **i != Interaction::None)
            .map(|(row, _)| row.0);
        if item != world.palette_hover() {
            session.send(&mut world, session::Input::Palette(item));
        }
    }
}

#[derive(Resource, Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Controls {
    pub(super) pan_speed: f32,
    pub(super) hover_seconds: f64,
}

impl Controls {
    pub(super) const STANDARD: Self = Self {
        pan_speed: 1.0,
        hover_seconds: 0.8,
    };

    pub(super) fn pan(self, delta: Vec2, scale: f32) -> Vec2 {
        Vec2::new(-delta.x, delta.y) * scale * self.pan_speed
    }
}

type ViewInput<'w> = (
    Res<'w, ButtonInput<MouseButton>>,
    Res<'w, AccumulatedMouseScroll>,
    Res<'w, AccumulatedMouseMotion>,
    Res<'w, Controls>,
);

pub(super) fn view(
    mut world: ResMut<Game>,
    mut session: ResMut<session::Session>,
    input: ViewInput,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&mut Transform, &mut Projection), With<IsDefaultUiCamera>>,
    palette: Query<&Interaction, With<PaletteRow>>,
    mut right_pan: Local<bool>,
) {
    let (buttons, scroll, motion, controls) = input;
    let (mut transform, mut projection) = camera.into_inner();
    let Some(mut viewport) = window_viewport(&window, &transform, &projection) else {
        return;
    };
    let Projection::Orthographic(ortho) = &mut *projection else {
        return;
    };
    if !session.replaying() && scroll.delta != Vec2::ZERO {
        let screen = window.cursor_position();
        let point = screen.map(|c| viewport.world(c));
        let panel = world.palette_hover().is_some()
            || screen.is_some_and(|c| world.card_at(c, &viewport).is_some());
        session.pointer(
            &mut world,
            session::Pointer {
                screen,
                viewport: viewport.clone(),
                world: point,
                cell: point.map(hex_at),
                panel,
            },
            true,
        );
        session.send(
            &mut world,
            session::Input::Wheel(scroll.delta, scroll.unit == MouseScrollUnit::Pixel),
        );
    }
    let notches = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y,
        MouseScrollUnit::Pixel => scroll.delta.y / 40.0,
    };
    if !session.replaying()
        && let Some(item) = world.palette_hover()
        && notches.round() != 0.0
    {
        session.send(
            &mut world,
            session::Input::Cap(item, notches.round() as i32),
        );
    }
    if scroll.delta.y != 0.0
        && (session.replaying() || world.palette_hover().is_none())
        && let Some(c) = window.cursor_position()
    {
        let card = if !session.replaying()
            && let Some(input) = Gestures::resize_card(&world, c, notches, &viewport)
        {
            session.send(&mut world, input);
            true
        } else {
            false
        };
        if !card {
            if let Some(destination) = world.zoom(&mut viewport, c, notches, !session.replaying()) {
                session.send(&mut world, session::Input::Focus(destination));
                world.reframe(&mut viewport);
            }
            ortho.scale = viewport.scale;
            transform.translation = viewport.cam.extend(transform.translation.z);
        }
    }
    if buttons.just_pressed(MouseButton::Right) {
        *right_pan = world.card_drag().is_none()
            && palette
                .iter()
                .all(|interaction| *interaction == Interaction::None)
            && window
                .cursor_position()
                .is_none_or(|c| world.card_at(c, &viewport).is_none());
    }
    if buttons.just_released(MouseButton::Right) {
        *right_pan = false;
    }
    if board_pan_active(&buttons, *right_pan) {
        transform.translation += controls.pan(motion.delta, ortho.scale).extend(0.0);
    }
}

fn board_pan_active(buttons: &ButtonInput<MouseButton>, right_pan: bool) -> bool {
    !buttons.just_pressed(MouseButton::Right)
        && (buttons.pressed(MouseButton::Middle)
            || buttons.pressed(MouseButton::Right) && right_pan)
}

type EditUi<'w, 's> = (
    Query<
        'w,
        's,
        (
            Option<&'static PaletteRow>,
            Option<&'static TapeRow>,
            &'static Interaction,
        ),
    >,
    Query<
        'w,
        's,
        (
            &'static PaletteRow,
            &'static ComputedNode,
            &'static UiGlobalTransform,
        ),
    >,
    Query<
        'w,
        's,
        (
            &'static ComputedNode,
            &'static UiGlobalTransform,
            &'static InheritedVisibility,
        ),
        Or<(With<PaletteRow>, With<TapeRow>, With<SaveAction>)>,
    >,
    Query<'w, 's, &'static Interaction, With<SaveAction>>,
);

#[derive(Default)]
pub(super) struct HoverPause {
    candidate: Option<(Item, Vec2, Vec2)>,
    since: f64,
}

impl HoverPause {
    pub(super) fn update(
        &mut self,
        candidate: Option<(Item, Vec2, Vec2)>,
        now: f64,
        delay: f64,
    ) -> Option<Item> {
        if self.candidate != candidate {
            self.candidate = candidate;
            self.since = now;
        }
        candidate
            .filter(|_| now - self.since >= delay)
            .map(|(item, _, _)| item)
    }
}

type EditInput<'w> = (
    Res<'w, ButtonInput<KeyCode>>,
    Res<'w, ButtonInput<MouseButton>>,
    Res<'w, Time>,
    Res<'w, Controls>,
);

pub(super) fn edit(
    mut world: ResMut<Game>,
    mut session: ResMut<session::Session>,
    locals: (Local<Gestures>, Local<HoverPause>),
    input: EditInput,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Transform, &Projection), With<IsDefaultUiCamera>>,
    edit_ui: EditUi,
) {
    let (keys, buttons, time, controls) = input;
    let (mut gestures, mut hover_pause) = locals;
    if session.replaying() {
        for key in [KeyCode::Space, KeyCode::KeyG, KeyCode::KeyS] {
            if keys.just_pressed(key) {
                session.control(&mut world, key);
            }
        }
        return;
    }
    let (ui, inventory, panels, save) = edit_ui;
    let (transform, projection) = camera.into_inner();
    let Some(viewport) = window_viewport(&window, transform, projection) else {
        return;
    };
    let screen = window.cursor_position();
    let card = screen.and_then(|point| world.card_at(point, &viewport));
    let physical = screen.map(|point| point * window.scale_factor());
    let inventory_at = physical
        .filter(|_| card.is_none() && !keys.pressed(KeyCode::Tab))
        .and_then(|point| {
            inventory
                .iter()
                .find(|(_, node, transform)| node.contains_point(**transform, point))
                .map(|(row, _, _)| row.0)
        });
    let over_panel = keys.pressed(KeyCode::Tab)
        || physical.is_some_and(|point| {
            panels.iter().any(|(node, transform, visible)| {
                visible.get() && node.contains_point(*transform, point)
            })
        })
        || ui.iter().any(|(_, _, i)| *i != Interaction::None)
        || save.iter().any(|i| *i != Interaction::None);
    let target = screen.and_then(|point| world.view().item_target(point, &viewport, inventory_at));
    let surface = Surface {
        item: target,
        card,
        tape: ui
            .iter()
            .find(|(_, _, i)| **i == Interaction::Pressed)
            .and_then(|(_, row, _)| row?.arm()),
        panel: over_panel,
    };
    let over_ui = surface.over_ui();
    let force = buttons.get_just_pressed().next().is_some()
        || buttons.get_just_released().next().is_some()
        || keys.get_just_pressed().next().is_some();
    let point = screen.map(|c| viewport.world(c));
    session.pointer(
        &mut world,
        session::Pointer {
            screen,
            viewport: viewport.clone(),
            world: point,
            cell: point.map(hex_at),
            panel: over_ui,
        },
        force,
    );
    world.track_pointer(point, over_ui);
    for button in buttons.get_just_pressed() {
        session.send(&mut world, session::Input::Button(*button, true));
    }
    for button in buttons.get_just_released() {
        session.send(&mut world, session::Input::Button(*button, false));
    }
    for key in keys.get_just_released() {
        session.send(&mut world, session::Input::KeyUp(*key));
    }

    gestures.update(
        &mut world,
        &buttons,
        screen,
        &viewport,
        surface,
        |game, input| session.send(game, input),
    );

    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let mut pressed: Vec<KeyCode> = keys.get_just_pressed().copied().collect();
    pressed.sort_unstable();
    for key in pressed {
        session.send(&mut world, session::Input::Key(key, shift));
    }
    let busy = force
        || buttons.get_pressed().next().is_some()
        || keys.get_pressed().next().is_some()
        || world.down().is_some()
        || world.holding()
        || world.card_drag().is_some();
    let candidate = screen
        .zip(point)
        .filter(|_| !busy && !over_ui)
        .and_then(|(screen, point)| {
            let frame = Frame::between(world.prev(), world.shown(), world.phase());
            world
                .view()
                .target_item(point, &frame)
                .map(|item| (item, screen, point))
        });
    let paused = hover_pause.update(candidate, time.elapsed_secs_f64(), controls.hover_seconds);
    let item = if busy {
        None
    } else {
        target.map(|target| target.item).or(paused)
    };
    if screen.is_some() && world.hover() != item.map(card_item) {
        let input = target
            .filter(|_| !busy)
            .map_or(session::Input::Hover(item), ItemTarget::hover);
        session.send(&mut world, input);
    }
}

#[test]
fn tutorial_requires_a_fresh_stationary_pause_after_motion_or_work() {
    let mut pause = HoverPause::default();
    let mut update =
        |candidate, now| pause.update(candidate, now, Controls::STANDARD.hover_seconds);
    let item = Item::Machine(Machine::Arm(ArmLength::One));
    let target = Some((item, Vec2::ZERO, Vec2::ZERO));
    assert_eq!(update(target, 1.0), None);
    assert_eq!(update(target, 1.79), None);
    assert_eq!(update(target, 1.81), Some(item));
    for step in 1..20 {
        let moving = Some((item, Vec2::splat(step as f32), Vec2::ZERO));
        assert_eq!(update(moving, 2.0 + step as f64), None);
    }
    assert_eq!(update(target, 30.0), None);
    assert_eq!(update(target, 30.81), Some(item));
    assert_eq!(update(None, 31.0), None);
    assert_eq!(update(None, 40.0), None);
    assert_eq!(update(target, 41.0), None);
    assert_eq!(update(target, 41.81), Some(item));
    let panned = Some((item, Vec2::ZERO, Vec2::ONE));
    assert_eq!(update(panned, 42.0), None);
    assert_eq!(update(panned, 42.81), Some(item));
}

#[test]
fn a_right_press_waits_for_targeting_before_board_pan_motion_starts() {
    let mut buttons = ButtonInput::default();
    buttons.press(MouseButton::Right);
    buttons.press(MouseButton::Middle);
    assert!(!board_pan_active(&buttons, true));
    buttons.clear_just_pressed(MouseButton::Right);
    assert!(board_pan_active(&buttons, true));
}
