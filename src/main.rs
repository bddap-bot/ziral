#[cfg(not(target_arch = "wasm32"))]
mod analysis;
mod bench;
mod gallery;
#[cfg(not(target_arch = "wasm32"))]
mod paint;
mod persist;
#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
mod reload;
mod session;
mod sound;

use ziral_sim::{form, sim};
use ziral_ui::*;
use ziral_visual::*;
use ziral_world::*;

use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::prelude::*;
use bevy::ui::IsDefaultUiCamera;
use bevy::window::{CursorLeft, PrimaryWindow};
use form::Fragment;
use sim::{
    Arm, ArmLength, DIRS, Direction, Glyph, GlyphKind, Hex, Instr, Item, Machine, ORIGIN, Sim,
};
use ziral_editor::{
    card::{ItemTarget, card_item},
    edit::ClipboardRequest,
    game::{Crossing, Game, PortalView, World, WorldAccess},
    geometry::{MICRO_SCALE, Viewport, hex_at, px},
    gesture::{Gestures, Surface},
    motion::Frame,
    save,
};

#[cfg(not(target_arch = "wasm32"))]
use {
    bevy::{camera::RenderTarget, image::Image},
    form::{Form, recipes},
    look::Glaze,
    sim::{BondKind, Id, Short, Spin, fixture},
    ziral_editor::{
        card::{Play, card_size, palette},
        edit::{self, DRAG_PX, Focus, Refused, fresh},
        game::Location,
        geometry::ATOM_RADIUS,
        keys::KEYS,
        motion::TICK_MS,
    },
};

const FOCUS: Hex = Hex::new(0, -1);

const INVENTORY_TOKEN: &str = "5J7bZuSjtiUSsQg-OdG3iiu3";

#[cfg(test)]
mod render_test;

#[derive(Resource)]
struct Saved {
    attempted: Sim,
    refused: bool,
}

impl Saved {
    fn store(&mut self, sim: Sim, slot: &str) {
        self.attempted = sim;
        match persist::store(&self.attempted, slot) {
            Ok(()) => self.refused = false,
            Err(reason) if !self.refused => {
                persist::refuse(&reason);
                self.refused = true;
            }
            Err(_) => {}
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn clipboard(text: &str) {
    static HELD: std::sync::Mutex<Option<arboard::Clipboard>> = std::sync::Mutex::new(None);
    let mut held = HELD.lock().unwrap();
    let written = match &mut *held {
        Some(c) => c.set_text(text),
        None => arboard::Clipboard::new().and_then(|mut c| {
            let written = c.set_text(text);
            *held = Some(c);
            written
        }),
    };
    written.unwrap_or_else(|e| panic!("the clipboard refused the fragment: {e}"));
}

#[cfg(not(target_arch = "wasm32"))]
fn clipboard_text() -> Option<String> {
    arboard::Clipboard::new()
        .and_then(|mut clipboard| clipboard.get_text())
        .ok()
}

#[cfg(target_arch = "wasm32")]
fn clipboard(text: &str) {
    let written = web_sys::window()
        .expect("a window")
        .navigator()
        .clipboard()
        .write_text(text);
    wasm_bindgen_futures::spawn_local(async move {
        wasm_bindgen_futures::JsFuture::from(written)
            .await
            .unwrap_or_else(|e| panic!("the clipboard refused the fragment: {e:?}"));
    });
}

#[cfg(target_arch = "wasm32")]
fn clipboard_text() {
    let read = web_sys::window()
        .expect("a window")
        .navigator()
        .clipboard()
        .read_text();
    wasm_bindgen_futures::spawn_local(async move {
        let text = wasm_bindgen_futures::JsFuture::from(read)
            .await
            .ok()
            .and_then(|text| text.as_string());
        if let Some(text) = text {
            *PASTED.lock().unwrap() = Some(text);
        }
    });
}

#[cfg(target_arch = "wasm32")]
static PASTED: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

fn clipboard_paste(mut world: ResMut<Game>, mut session: ResMut<session::Session>) {
    if session.replaying() {
        world.take_clipboard();
        return;
    }
    if let Some(request) = world.take_clipboard() {
        if let ClipboardRequest::Write(text) = request {
            clipboard(&text);
        } else {
            #[cfg(target_arch = "wasm32")]
            clipboard_text();
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(text) = clipboard_text() {
                session.paste(&mut world, &text);
            }
        }
    }
    #[cfg(target_arch = "wasm32")]
    if let Some(text) = PASTED.lock().unwrap().take() {
        session.paste(&mut world, &text);
    }
}

#[cfg(target_arch = "wasm32")]
#[wasm_bindgen::prelude::wasm_bindgen(inline_js = r#"
const fragments = [];
export function listen_fragment() {
    addEventListener("hashchange", event => {
        fragments.push(new URL(event.newURL).hash.slice(1));
    });
    fragments.push(location.hash.slice(1));
}
export function take_fragment() {
    return fragments.shift();
}
export function clear_fragment(fragment) {
    if (location.hash.slice(1) === fragment)
        history.replaceState(null, "", location.pathname + location.search);
}
"#)]
extern "C" {
    fn listen_fragment();
    fn take_fragment() -> Option<String>;
    fn clear_fragment(fragment: &str);
}

#[cfg(not(target_arch = "wasm32"))]
fn listen_fragment() {}

#[cfg(not(target_arch = "wasm32"))]
fn take_fragment() -> Option<String> {
    None
}

#[cfg(not(target_arch = "wasm32"))]
fn clear_fragment(_: &str) {}

#[cfg(test)]
fn consume_inventory_fragment(world: &mut World, fragment: &str, clear: impl FnOnce(&str)) {
    if fragment != INVENTORY_TOKEN {
        return;
    }
    world.edit().refill();
    clear(fragment);
}

fn fragments(
    mut commands: Commands,
    mut world: ResMut<Game>,
    mut session: ResMut<session::Session>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&mut Transform, &mut Projection), With<IsDefaultUiCamera>>,
) {
    if session.replaying() {
        return;
    }
    if world.has_rollback() {
        return;
    }
    let (mut transform, mut projection) = camera.into_inner();
    while let Some(fragment) = take_fragment() {
        if fragment == INVENTORY_TOKEN {
            session.send(&mut world, session::Input::Refill);
            clear_fragment(&fragment);
        } else if fragment == bench::TOKEN
            && let Projection::Orthographic(ortho) = &mut *projection
        {
            let (cam, scale) = bench::load(&mut world, &mut session, window.size());
            transform.translation = cam.extend(transform.translation.z);
            ortho.scale = scale;
            commands.insert_resource(bench::Bench { cam, scale });
            clear_fragment(&fragment);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn app(world: World) -> App {
    game_app(Game::from_world(world))
}

fn game_app(world: Game) -> App {
    let mut app = App::new();
    let session = session::Session::new(&world.state());
    let saved = Saved {
        attempted: world.state(),
        refused: false,
    };
    app.insert_resource(world)
        .insert_resource(session)
        .insert_resource(saved)
        .insert_resource(Controls::STANDARD)
        .insert_resource(ClearColor(brass(0.65)))
        .insert_gizmo_config(
            DefaultGizmoConfigGroup,
            GizmoConfig {
                line: GizmoLineConfig {
                    width: LINE_PX,
                    ..default()
                },
                ..default()
            },
        )
        .insert_gizmo_config(
            CardGizmos,
            GizmoConfig {
                render_layers: CARD,
                line: GizmoLineConfig {
                    width: LINE_PX,
                    ..default()
                },
                ..default()
            },
        )
        .add_systems(
            Startup,
            (listen_fragment, (|| brass(0.5)).pipe(fire_kiln), spawn_ui).chain(),
        )
        .add_systems(
            Update,
            (
                clipboard_paste,
                fragments,
                hover,
                sound::unlock,
                view,
                bench::pan,
                run_ticks,
                play_sound,
                edit,
                persistence,
                focus_camera,
                session::flush,
                panels(),
                drawing(),
                overlays(),
                render_instruction_symbols,
            )
                .chain(),
        );
    app
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(status) = analysis::run(&args) {
        std::process::exit(status);
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(status) = bench::run(&args) {
        std::process::exit(status);
    }
    #[cfg(not(target_arch = "wasm32"))]
    let (args, replay) = {
        let mut args = args;
        let replay = session::argument(&mut args);
        (args, replay)
    };
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(status) = paint::run(&args) {
        std::process::exit(status);
    }
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(status) = shot::sound(&args) {
        std::process::exit(status);
    }
    #[cfg(not(target_arch = "wasm32"))]
    if gallery::command(&args) {
        return;
    }
    let mut app = match shot::parse(&args) {
        Some((world, shot)) => shot::app(world, shot),
        None => {
            let mut app = game_app(Game::new(persist::restore(Game::new(sim::start()).state())));
            #[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
            app.init_resource::<Preload>();
            app.add_plugins(DefaultPlugins.set(WindowPlugin {
                primary_window: Some(Window {
                    title: "ziral".into(),
                    canvas: Some("#ziral".into()),
                    fit_canvas_to_parent: true,
                    ..default()
                }),
                ..default()
            }))
            .add_systems(Startup, (spawn_camera, sound::load));
            #[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
            app.add_plugins(reload::plugin);
            app
        }
    };
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(record) = replay {
        let end = args.iter().any(|arg| arg == "--shot");
        let session = session::open(record, &mut app.world_mut().resource_mut::<Game>(), end);
        app.insert_resource(session);
    }
    lit_plugin(&mut app);
    app.run();
}

fn play_sound(
    mut commands: Commands,
    mut world: ResMut<Game>,
    bank: Option<ResMut<sound::Bank>>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Transform, &Projection), With<IsDefaultUiCamera>>,
) {
    let tick = world.take_score();
    let cue = world.cue.take();
    let actions = world.take_actions();
    let Some(mut bank) = bank.filter(|bank| bank.unlocked) else {
        return;
    };
    let (transform, projection) = camera.into_inner();
    let Some(view) = window_viewport(&window, transform, projection) else {
        return;
    };
    sound::play_actions(&mut commands, &mut bank, &actions, 1.0 / (1.0 + view.scale));
    if let Some(tick) = tick {
        sound::play(&mut commands, &bank, &sound::score(&tick), (&view).into());
    }
    if let Some(entering) = cue {
        let machine = Machine::Glyph(if matches!(entering, Crossing::Enter(_)) {
            GlyphKind::Source
        } else {
            GlyphKind::Bonder
        });
        sound::play(
            &mut commands,
            &bank,
            &[sound::Hit {
                machine,
                instrument: sound::instrument(machine),
                upgrade: false,
                at: ORIGIN,
            }],
            sound::View {
                center: Vec2::ZERO,
                half: Vec2::ONE,
                scale: 1.0,
            },
        );
    }
}

fn view_scale(value: &str) -> f32 {
    let zoom: f32 = value.trim().parse().expect("numeric starting zoom");
    assert!(zoom.is_finite() && zoom > 0.0, "invalid starting zoom");
    MICRO_SCALE / zoom
}

fn spawn_camera(mut commands: Commands) {
    let mut projection = OrthographicProjection::default_2d();
    projection.scale = view_scale(include_str!("zoom.txt"));
    commands.spawn((
        Camera2d,
        IsDefaultUiCamera,
        Projection::Orthographic(projection),
        Transform::from_translation(px(FOCUS).extend(0.0)),
    ));
}

fn hover(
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

fn run_ticks(mut world: ResMut<Game>, mut session: ResMut<session::Session>, time: Res<Time>) {
    session.advance(&mut world, time.delta_secs());
}

fn focus_camera(
    mut game: ResMut<Game>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&mut Transform, &mut Projection), With<IsDefaultUiCamera>>,
) {
    if game.camera_changes.is_empty() {
        return;
    }
    let (mut transform, mut projection) = camera.into_inner();
    let mut viewport = window_viewport(&window, &transform, &projection).unwrap();
    game.reframe(&mut viewport);
    transform.translation = viewport.cam.extend(transform.translation.z);
    let Projection::Orthographic(ortho) = &mut *projection else {
        return;
    };
    ortho.scale = viewport.scale;
}

#[derive(Resource, Clone, Copy, Debug, PartialEq, serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Controls {
    pan_speed: f32,
    hover_seconds: f64,
}

impl Controls {
    const STANDARD: Self = Self {
        pan_speed: 1.0,
        hover_seconds: 0.8,
    };

    fn pan(self, delta: Vec2, scale: f32) -> Vec2 {
        Vec2::new(-delta.x, delta.y) * scale * self.pan_speed
    }
}

type ViewInput<'w> = (
    Res<'w, ButtonInput<MouseButton>>,
    Res<'w, AccumulatedMouseScroll>,
    Res<'w, AccumulatedMouseMotion>,
    Res<'w, Controls>,
);

fn view(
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
struct HoverPause {
    candidate: Option<(Item, Vec2, Vec2)>,
    since: f64,
}

impl HoverPause {
    fn update(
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

fn edit(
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

fn persistence(
    mut world: ResMut<Game>,
    mut saved: ResMut<Saved>,
    mut session: ResMut<session::Session>,
    actions: Query<(&SaveAction, &Interaction), Changed<Interaction>>,
    bench: Option<Res<bench::Bench>>,
) {
    for (action, interaction) in &actions {
        if *interaction != Interaction::Pressed {
            continue;
        }
        match action {
            SaveAction::Export => persist::download(&world.state()),
            SaveAction::Import => persist::choose(),
        }
    }
    if let Some(text) = persist::take() {
        if serde_json::from_str::<serde_json::Value>(&text)
            .is_ok_and(|value| value.get("inputs").is_some())
        {
            match session::Record::decode(&text, persist::BUILD_TAG) {
                Ok(record) => {
                    session.finish();
                    *session = session::open(record, &mut world, false);
                }
                Err(reason) => persist::refuse(&reason.to_string()),
            }
        } else {
            match save::decode(&text, persist::BUILD_TAG) {
                Ok(sim) => {
                    if session.replaying() {
                        *session = session::Session::new(&sim);
                    }
                    session.send(&mut world, session::Input::Import(Box::new(sim)));
                }
                Err(reason) => persist::refuse(&reason.to_string()),
            }
        }
    }
    if session.replaying() {
        return;
    }
    let state = world.state();
    if saved.attempted != state {
        saved.store(
            state,
            if bench.is_some() {
                persist::BENCH_SLOT
            } else {
                persist::SLOT
            },
        );
    }
}

#[cfg(target_arch = "wasm32")]
mod shot {
    pub enum Shot {}

    pub fn parse(_: &[String]) -> Option<(super::World, Shot)> {
        None
    }

    pub fn app(_: super::World, shot: Shot) -> super::App {
        match shot {}
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod shot {
    use super::*;
    use bevy::app::{AppExit, ScheduleRunnerPlugin};

    use bevy::image::Image;
    use bevy::input::ButtonState;
    use bevy::input::keyboard::{Key, KeyboardInput, NativeKey};
    use bevy::input::mouse::{MouseButtonInput, MouseMotion};
    use bevy::render::RenderPlugin;
    use bevy::render::render_resource::{TextureFormat, TextureUsages};
    use bevy::render::view::window::screenshot::{Screenshot, save_to_disk};
    use bevy::time::TimeUpdateStrategy;

    use std::path::PathBuf;
    use std::time::Duration;

    const WIDE_SCALE: f32 = 1.5;
    const FRAME: Duration = Duration::from_nanos(16_666_667);

    pub(crate) mod scenes;
    pub(crate) use scenes::SHOT_PX;
    use scenes::{Act, Frame, WARM, WindowAct, scene};

    #[derive(Resource)]
    pub struct Shot {
        path: PathBuf,
        clip: Option<u32>,
        frame: Frame,
        script: Vec<(u32, Act)>,
        warm: u32,
        frames: u32,
        target: Option<Handle<Image>>,
        moving_view: bool,
    }

    pub fn parse(args: &[String]) -> Option<(World, Shot)> {
        const USAGE: &str = "usage: ziral --shot <png> <scene> <ticks> | ziral --shot <dir> <scene> <ticks> <play> <tick_ms> <motion>";
        let num = |s: &String| s.parse::<f32>().expect(USAGE);
        let (path, view, ticks, clip) = match args {
            [_] => return None,
            [_, flag, path, view, ticks] if flag == "--shot" => (path, view, ticks, None),
            [_, flag, path, view, ticks, play, tick_ms, motion] if flag == "--shot" => (
                path,
                view,
                ticks,
                Some((num(play), num(tick_ms), num(motion))),
            ),
            _ => panic!("{USAGE}"),
        };
        let (mut world, frame, script, warm) = scene(view, ticks.parse().expect(USAGE));
        let clip = clip.map(|(play, tick_ms, motion)| {
            world.set_period(tick_ms / 1000.0);
            world.set_motion(motion);
            (play * world.period() / FRAME.as_secs_f32()).round() as u32
        });
        let shot = Shot {
            path: PathBuf::from(path),
            clip,
            frame,
            script,
            warm,
            frames: 0,
            target: None,
            moving_view: view == "sound",
        };
        Some((world, shot))
    }

    pub fn sound(args: &[String]) -> Option<i32> {
        const USAGE: &str = "usage: ziral --sound-proof <wav> <score> <ticks>";
        let [_, flag, wav, score, ticks] = args else {
            return None;
        };
        if flag != "--sound-proof" {
            return None;
        }
        let (mut world, _, _, _) = scene("sound", 0);
        let count = ticks.parse().expect(USAGE);
        let ticks = (0..count)
            .map(|tick| {
                (
                    world.sim.step(),
                    sound_view(tick as f32 / count.max(1) as f32),
                )
            })
            .collect::<Vec<_>>();
        let (text, audio) = crate::sound::proof(&ticks);
        std::fs::write(wav, audio).unwrap_or_else(|error| panic!("{wav}: {error}"));
        std::fs::write(score, text).unwrap_or_else(|error| panic!("{score}: {error}"));
        Some(0)
    }

    #[cfg(test)]
    pub fn still(view: &str, dir: PathBuf, frames: u32) -> App {
        let (mut world, frame, script, warm) = scene(view, 0);
        world.set_period(f32::INFINITY);
        let shot = Shot {
            path: dir,
            clip: Some(frames),
            frame,
            script,
            warm,
            frames: 0,
            target: None,
            moving_view: false,
        };
        let mut app = app(world, shot);
        if view == "ghost" {
            let mut game = app.world_mut().resource_mut::<Game>();
            let fixture = std::mem::replace(&mut *game, Game::new(sim::start())).overworld;
            game.overworld.sim.portals[0].as_mut().unwrap().sim = fixture.sim;
            game.location = Location::Interior {
                portal: 0,
                viewer: Box::new(fixture.viewer),
            };
        }
        app
    }

    pub fn gallery(world: World) -> App {
        capture_app(
            world,
            Shot {
                path: PathBuf::new(),
                clip: Some(1),
                frame: Frame::Micro,
                script: Vec::new(),
                warm: WARM,
                frames: 0,
                target: None,
                moving_view: false,
            },
        )
    }

    pub fn target(shot: Res<Shot>) -> Handle<Image> {
        shot.target.clone().unwrap()
    }

    pub fn app(world: World, shot: Shot) -> App {
        let mut app = capture_app(world, shot);
        app.add_systems(Update, move_sound_view.before(view))
            .add_systems(Update, capture.after(run_ticks).before(edit));
        app
    }

    fn capture_app(world: World, shot: Shot) -> App {
        let mut app = super::app(world);
        if shot.clip.is_some() {
            app.insert_resource(TimeUpdateStrategy::ManualDuration(FRAME));
        }
        headless(&mut app, true);
        app.insert_resource(shot)
            .add_systems(Startup, spawn_offscreen_camera);
        app
    }

    static RENDER_INSTANCE: std::sync::OnceLock<bevy::render::renderer::RenderInstance> =
        std::sync::OnceLock::new();

    struct RetainRenderInstance;

    impl Plugin for RetainRenderInstance {
        fn build(&self, _: &mut App) {}

        fn finish(&self, app: &mut App) {
            RENDER_INSTANCE.get_or_init(|| {
                app.sub_app(bevy::render::RenderApp)
                    .world()
                    .resource::<bevy::render::renderer::RenderInstance>()
                    .clone()
            });
        }
    }

    pub(crate) fn headless(app: &mut App, synchronous_pipeline_compilation: bool) {
        app.add_plugins(
            DefaultPlugins
                .set(RenderPlugin {
                    synchronous_pipeline_compilation,
                    ..default()
                })
                .set(WindowPlugin {
                    primary_window: Some(Window {
                        resolution: (SHOT_PX.x, SHOT_PX.y).into(),
                        ..default()
                    }),
                    exit_condition: bevy::window::ExitCondition::DontExit,
                    ..default()
                })
                .disable::<bevy::winit::WinitPlugin>(),
        )
        .add_plugins((
            RetainRenderInstance,
            ScheduleRunnerPlugin::run_loop(Duration::ZERO),
        ));
    }

    #[test]
    fn headless_teardown_keeps_the_driver_instance_alive() {
        let mut app = App::new();
        headless(&mut app, true);
        while app.plugins_state() != bevy::app::PluginsState::Ready {
            bevy::tasks::tick_global_task_pools_on_main_thread();
        }
        app.finish();
        app.cleanup();
        let instance = std::sync::Arc::downgrade(&RENDER_INSTANCE.get().unwrap().0);
        drop(app);
        assert!(instance.upgrade().is_some());
    }

    fn spawn_offscreen_camera(
        mut commands: Commands,
        mut images: ResMut<Assets<Image>>,
        mut shot: ResMut<Shot>,
    ) {
        let mut image =
            Image::new_target_texture(SHOT_PX.x, SHOT_PX.y, TextureFormat::Rgba8UnormSrgb, None);
        image.texture_descriptor.usage |= TextureUsages::COPY_SRC;
        let handle = images.add(image);
        let mut projection = OrthographicProjection::default_2d();
        let center = match shot.frame {
            Frame::Wide => {
                projection.scale = WIDE_SCALE;
                let pivots: Vec<Vec2> = sim::PLACEMENTS.iter().map(|h| px(*h)).collect();
                pivots.iter().sum::<Vec2>() / pivots.len() as f32
            }
            Frame::Micro => {
                projection.scale = MICRO_SCALE;
                px(FOCUS)
            }
        };
        commands.spawn((
            Camera2d,
            Camera::default(),
            Projection::Orthographic(projection),
            Transform::from_translation(center.extend(0.0)),
            RenderTarget::Image(handle.clone().into()),
            IsDefaultUiCamera,
        ));
        shot.target = Some(handle);
    }

    fn key(key_code: KeyCode, state: ButtonState, window: Entity) -> KeyboardInput {
        KeyboardInput {
            key_code,
            logical_key: Key::Unidentified(NativeKey::Unidentified),
            state,
            text: None,
            repeat: false,
            window,
        }
    }

    type Board<'w, 's> = Single<
        'w,
        's,
        (&'static mut Transform, &'static mut Projection),
        (With<IsDefaultUiCamera>, Without<CardCamera>),
    >;

    type Input<'w, 's> = (
        MessageWriter<'w, KeyboardInput>,
        MessageWriter<'w, MouseButtonInput>,
        MessageWriter<'w, MouseMotion>,
        Query<
            'w,
            's,
            (
                &'static PaletteRow,
                &'static UiGlobalTransform,
                &'static mut Interaction,
            ),
        >,
        ResMut<'w, ButtonInput<MouseButton>>,
        Board<'w, 's>,
        Local<'s, Gestures>,
    );

    fn capture(
        mut commands: Commands,
        mut shot: ResMut<Shot>,
        mut world: ResMut<Game>,
        window: Single<(Entity, &mut Window), With<PrimaryWindow>>,
        cards: Query<(&CardCamera, &Camera), With<CardCamera>>,
        input: Input,
        mut exit: MessageWriter<AppExit>,
    ) {
        let (mut keyboard, mut mouse, mut motion, mut inventory, mut buttons, board, mut gestures) =
            input;
        let hover = cards
            .iter()
            .find(|(kind, _)| **kind == CardCamera::Hover)
            .and_then(|(_, camera)| camera.viewport.as_ref());
        if let (true, Some(v)) = (shot.frames == shot.warm, hover) {
            println!(
                "card {} {} {} {}",
                v.physical_position.x, v.physical_position.y, v.physical_size.x, v.physical_size.y
            );
        }
        let (window, mut primary) = window.into_inner();
        let (mut board_transform, mut board_projection) = board.into_inner();
        shot.frames += 1;
        for (frame, act) in shot.script.clone() {
            if frame != shot.frames {
                continue;
            }
            let viewport = window_viewport(&primary, &board_transform, &board_projection).unwrap();
            let Some(act) = act.perform(&mut world, &viewport, &mut gestures) else {
                continue;
            };
            match act {
                WindowAct::Down(code) => {
                    keyboard.write(key(code, ButtonState::Pressed, window));
                }
                WindowAct::Up(code) => {
                    keyboard.write(key(code, ButtonState::Released, window));
                }
                WindowAct::CursorOnCard(index, offset) => {
                    let card = &world.pinned()[index];
                    primary.set_cursor_position(Some(viewport.screen(card.anchor) + offset));
                }
                WindowAct::PressInventory(item) => {
                    let mut pointer = None;
                    for (row, transform, mut interaction) in &mut inventory {
                        *interaction = if row.0 == item {
                            pointer = Some(transform.translation / primary.scale_factor());
                            Interaction::Pressed
                        } else {
                            Interaction::None
                        };
                    }
                    primary.set_cursor_position(pointer);
                    buttons.press(MouseButton::Left);
                }
                WindowAct::Nudge(delta) => {
                    for (_, _, mut interaction) in &mut inventory {
                        *interaction = Interaction::None;
                    }
                    let from = primary.cursor_position().unwrap_or_default();
                    primary.set_cursor_position(Some(from + delta));
                    motion.write(MouseMotion { delta });
                }
                WindowAct::Mouse(button, state) => {
                    mouse.write(MouseButtonInput {
                        button,
                        state,
                        window,
                    });
                }
                WindowAct::EndCard => {
                    buttons.release(MouseButton::Left);
                }
                WindowAct::PanBoard(delta) => {
                    board_transform.translation += delta.extend(0.0);
                }
                WindowAct::ZoomBoard(notches) => {
                    let mut viewport =
                        window_viewport(&primary, &board_transform, &board_projection).unwrap();
                    let centre = viewport.size / 2.0;
                    if let Some(destination) = world.zoom(&mut viewport, centre, notches, true) {
                        world.cross(destination);
                        world.reframe(&mut viewport);
                    }
                    let Projection::Orthographic(ortho) = &mut *board_projection else {
                        unreachable!()
                    };
                    ortho.scale = viewport.scale;
                    board_transform.translation = viewport.cam.extend(0.0);
                }
            }
        }
        let warm = shot.warm;
        if shot.frames == warm && shot.clip.is_some() {
            world.set_running(true);
            world.restart_motion();
        }
        let n = shot.frames.wrapping_sub(warm);
        let count = shot.clip.unwrap_or(1);
        if n < count {
            let path = match shot.clip {
                Some(_) => shot.path.join(format!("{n:05}.png")),
                None => shot.path.clone(),
            };
            commands
                .spawn(Screenshot::image(
                    shot.target
                        .clone()
                        .expect("the offscreen camera spawned first"),
                ))
                .observe(save_to_disk(path));
        }
        if n == count + 120 {
            exit.write(AppExit::Success);
        }
    }

    fn move_sound_view(
        shot: Res<Shot>,
        mut world: ResMut<Game>,
        mut camera: Single<&mut Transform, (With<IsDefaultUiCamera>, Without<CardCamera>)>,
    ) {
        if !shot.moving_view {
            return;
        }
        let count = shot.clip.unwrap_or(1);
        let progress =
            shot.frames.saturating_add(1).saturating_sub(shot.warm) as f32 / count.max(1) as f32;
        camera.translation = sound_view(progress).center.extend(0.0);
        if shot.clip.is_some() && shot.frames + 1 == shot.warm {
            world.set_running(true);
            world.finish_motion();
        }
    }

    fn sound_view(progress: f32) -> crate::sound::View {
        crate::sound::View {
            center: px(Hex::new(-8, 0)).lerp(px(Hex::new(8, 0)), progress),
            half: Vec2::new(1280.0, 720.0) * MICRO_SCALE / 2.0,
            scale: MICRO_SCALE,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bevy::{
        camera::visibility::RenderLayers,
        color::Alpha,
        sprite_render::{AlphaMode2d, Material2d},
    };
    use look::Shape;
    use sim::Stall;
    use std::ops::Add;
    use ziral_editor::edit::{Back, CardDrag, Pinned, held_poses};
    use ziral_editor::testing::*;
    use ziral_editor::{
        card::{SYMBOL_PX, layout, playfield},
        geometry::{HEX, OPENING, Quad, aperture, quad},
    };

    #[test]
    fn portal_copy_drives_its_instrument_motion_and_emitter_once_per_click_across_ticks() {
        let mut game = portal_copy_game();
        let at = game.portal(0).at;
        let pickup = sound::ActionCue::of(sound::Action::Pickup, &game.portal(0).sim);
        for _ in 0..2 {
            game.press(px(at), px(at));
            game.edit().release(Some(at));
            game.key(KeyCode::Escape, false);
            game.edit().release(Some(at));
        }
        assert_eq!(game.actions(), [pickup; 2]);
        game.advance(0.2);
        game.overworld.edit().step();
        let tick = game.take_score().unwrap();
        let hits = sound::score(&tick);
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().all(|hit| hit.machine == Machine::Portal
            && hit.at == at
            && hit.instrument == sound::instrument(Machine::Portal)));
        assert_eq!(game.responses().len(), 2);
        let mut frame = Frame::settled(game.sim());
        frame.responses = game.responses();
        let answers = responses(&frame, Machine::Portal, 0);
        assert_eq!(answers.clone().count(), 2);
        let pulse: f32 = answers.map(|(_, phase)| rig::pulse(true, phase)).sum();
        assert!(pulse > 1.99);
        assert_eq!(responses(&frame, Machine::Portal, 1).count(), 0);
        let (event, elapsed) = &game.responses()[0];
        assert!(rig::activation(Machine::Portal).matches(event, 0));
        assert!(!rig::activation(Machine::Portal).matches(event, 1));
        let phase = elapsed / (TICK_MS / 1000.0);
        let scale = rig::entry(Machine::Portal)
            .motion
            .unwrap()
            .scale(rig::pulse(true, phase));
        assert!(scale > 1.1);
        let (emitter, count) = particles::burst(
            Machine::Portal,
            0,
            sim::ActivationEnergy::FULL,
            std::slice::from_ref(event),
        )
        .unwrap();
        assert_eq!(emitter.look, particles::Look::Steam);
        assert_eq!(count, 8);
        assert!(
            particles::burst(
                Machine::Portal,
                1,
                sim::ActivationEnergy::FULL,
                std::slice::from_ref(event)
            )
            .is_none()
        );
        game.advance(0.21);
        assert!(game.responses().is_empty());
        assert!(sound::score(&game.take_score().unwrap()).is_empty());
        game.cross(Crossing::Enter(0));
        game.advance(0.4);
        game.advance(0.4);
        assert!(game.overworld.score().is_none());
    }

    #[test]
    fn portal_copy_ignores_drags_and_cancelled_presses_and_empty_contents_clear_the_clipboard() {
        let mut game = portal_copy_game();
        let at = game.portal(0).at;
        game.press(px(at), px(at));
        game.edit().release(None);
        assert!(game.clipboard().is_none());
        let mut gesture = game.press(px(at), px(at));
        game.drag(&mut gesture, px(at) + Vec2::splat(DRAG_PX * 2.0));
        game.edit().release(Some(Hex::new(-3, 0)));
        assert!(game.clipboard().is_none());
        assert!(game.responses().is_empty());
        assert!(game.score().is_none());
        let at = game.portal(0).at;
        assert_eq!(at, Hex::new(-3, 0));
        game.overworld.sim.portals[0].as_mut().unwrap().sim = Sim::empty();
        game.press(px(at), px(at));
        game.edit().release(Some(at));
        assert!(
            matches!(game.take_clipboard(), Some(ClipboardRequest::Write(text)) if text.is_empty())
        );
        assert_eq!(sound::score(&game.take_score().unwrap()).len(), 1);
        let mut session = session::Session::new(&game.state());
        session.paste(&mut game, "");
        assert!(!game.holding());
    }

    #[test]
    fn portal_card_enters_the_same_canonical_fixture() {
        let fixture = fixture(Machine::Portal);
        let fit = PortalView::of(&fixture.sim.portals[0].as_ref().unwrap().sim);
        for (tick, scale) in [(0, fit.scale()), (fixture.ticks, 1.0)] {
            let fills = card_fills(Machine::Portal, tick);
            let scale_at = |z: f32| {
                fills
                    .iter()
                    .find(|(at, _)| (at.z - z).abs() < 1e-4)
                    .map(|(_, scale)| *scale)
            };
            let under = layer::LIFT + layer::GLYPHS - layer::INTERIOR;
            let bead = scale_at(under + layer::BEAD * layer::INTERIOR / layer::SCENE)
                .expect("fixture bead");
            let floor = scale_at(under).expect("interior floor");
            assert!((bead - HEX * 0.4 * scale).abs() < 1e-3);
            assert!((floor - scale).abs() < 1e-4);
        }
    }

    #[test]
    fn portal_preview_fits_the_baseline_and_each_world_uses_its_own_tiles() {
        let _render = render_test::lock();
        for inside in [false, true] {
            let dir = std::env::temp_dir().join(format!(
                "ziral-portal-surfaces-{}-{inside}",
                std::process::id()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let mut app = shot::still("portal", dir.clone(), 2);
            lit_plugin(&mut app);
            if inside {
                app.world_mut()
                    .resource_mut::<Game>()
                    .cross(Crossing::Enter(0));
            }
            app.add_systems(
                Update,
                (move |mut game: ResMut<Game>,
                       camera: Single<
                    (&mut Transform, &mut Projection),
                    With<IsDefaultUiCamera>,
                >| {
                    game.camera_changes.clear();
                    let (mut transform, mut projection) = camera.into_inner();
                    transform.translation = Vec3::ZERO;
                    let Projection::Orthographic(ortho) = &mut *projection else {
                        unreachable!()
                    };
                    ortho.scale = if inside { 0.02 } else { 1.0 };
                })
                .before(view),
            );
            let seen = std::sync::Arc::new(std::sync::Mutex::new(false));
            let probe = seen.clone();
            app.add_systems(
                Last,
                move |world: Res<Game>,
                      kiln: Res<Kiln>,
                      board: Query<(&MeshMaterial2d<ColorMaterial>, &Transform), With<Board>>,
                      fills: Query<
                    (&MeshMaterial2d<ColorMaterial>, &Transform, &RenderLayers),
                    With<Fill>,
                >| {
                    assert_eq!(world.inside(), inside);
                    if board.is_empty() {
                        return;
                    }
                    for (material, transform) in &board {
                        let skin = look::tile(hex_at(transform.translation.truncate()), inside);
                        assert_eq!(&material.0, kiln.skin(skin), "world tile texture");
                    }
                    if !inside {
                        let portal = world.portal(0);
                        let fit = PortalView::of(&portal.sim);
                        let atom = portal.sim.atoms.iter().flatten().next().unwrap();
                        let expected = PortalView::aperture(portal.at)
                            + (px(atom.pos) - fit.center) * fit.scale();
                        assert!(
                            fills.iter().any(|(material, transform, layers)| *layers
                                == RenderLayers::default()
                                && material.0 == kiln.fired(look::atom(atom.kind).skin)[1]
                                && transform.translation.truncate().distance(expected) < 1e-3
                                && (transform.scale.x - ATOM_RADIUS * fit.scale()).abs() < 1e-3),
                            "preview uses the canonical fitted extent"
                        );
                    }
                    *probe.lock().unwrap() = true;
                },
            );
            assert_eq!(app.run(), bevy::app::AppExit::Success);
            assert!(*seen.lock().unwrap());
            std::fs::remove_dir_all(dir).unwrap();
        }
    }

    #[test]
    fn portal_interior_lies_under_its_housing_over_its_floor_and_under_its_clip() {
        type Window<'w, 's> = (
            Query<'w, 's, (Entity, &'static Transform, &'static RenderLayers), With<Fill>>,
            Query<'w, 's, &'static MeshMaterial2d<ColorMaterial>, With<Fill>>,
            Query<'w, 's, &'static Sprite, With<Fill>>,
            Query<'w, 's, &'static MeshMaterial2d<Clip>, With<Fill>>,
            Res<'w, Assets<Clip>>,
        );
        let _render = render_test::lock();
        let dir = std::env::temp_dir().join(format!("ziral-portal-floor-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = shot::still("portal", dir.clone(), 2);
        lit_plugin(&mut app);
        let mut game = app.world_mut().resource_mut::<Game>();
        game.overworld.sim.portals[0].as_mut().unwrap().sim =
            "B0,3 A1,3 0,3-1,3\narm 1 2,0 1 FwR 1\nbonder 0,2 4"
                .parse::<Fragment>()
                .unwrap()
                .into_sim();
        game.overworld.edit().reset_interpolation();
        app.add_systems(
            Update,
            (|mut game: ResMut<Game>,
              camera: Single<(&mut Transform, &mut Projection), With<IsDefaultUiCamera>>| {
                game.camera_changes.clear();
                let (mut transform, mut projection) = camera.into_inner();
                transform.translation = Vec3::ZERO;
                let Projection::Orthographic(ortho) = &mut *projection else {
                    unreachable!()
                };
                ortho.scale = 1.0;
            })
            .before(view),
        );
        let seen = std::sync::Arc::new(std::sync::Mutex::new(false));
        let probe = seen.clone();
        app.add_systems(
            Last,
            move |world: Res<Game>,
                  kiln: Res<Kiln>,
                  (fills, colors, sprites, clips, materials): Window| {
                let at = PortalView::aperture(world.portal(0).at);
                let drawn: Vec<(Entity, f32)> = fills
                    .iter()
                    .filter(|(_, transform, layers)| {
                        **layers == RenderLayers::default()
                            && (transform.translation.truncate() - at).abs().max_element()
                                < PortalView::tile() / 2.0
                    })
                    .map(|(e, transform, _)| (e, transform.translation.z))
                    .collect();
                let housing = kiln.image(look::machine(Machine::Portal).skin);
                let is_housing = |e: Entity| sprites.get(e).is_ok_and(|s| s.image == housing);
                let is_floor = |e: Entity| {
                    colors
                        .get(e)
                        .is_ok_and(|m| look::ETHEREAL.iter().any(|skin| m.0 == kiln.fired(*skin)[1]))
                };
                let is_clip = |e: Entity| clips.contains(e);
                let [(_, housing)] = drawn
                    .iter()
                    .filter(|(e, _)| is_housing(*e))
                    .collect::<Vec<_>>()[..]
                else {
                    return;
                };
                let floors: Vec<f32> = drawn
                    .iter()
                    .filter(|(e, _)| is_floor(*e))
                    .map(|(_, z)| *z)
                    .collect();
                assert!(
                    floors.len() > 1,
                    "the window shows {} interior tiles",
                    floors.len()
                );
                let floor = &floors.iter().copied().fold(f32::MIN, f32::max);
                assert!(
                    floor < housing,
                    "the floor at {floor} covers the housing at {housing}"
                );
                let [(_, clip)] = drawn
                    .iter()
                    .filter(|(e, _)| is_clip(*e))
                    .collect::<Vec<_>>()[..]
                else {
                    panic!("the window draws one clip")
                };
                let sorted = clip + materials.get(&kiln.clip.1).unwrap().depth_bias();
                let inside: Vec<f32> = drawn
                    .iter()
                    .filter(|(e, _)| !is_housing(*e) && !is_floor(*e) && !is_clip(*e))
                    .map(|(_, z)| *z)
                    .collect();
                assert!(
                    inside.len() >= 5,
                    "the interior's glyph, arm, atoms and bond are drawn"
                );
                assert!(
                    sorted < floors.iter().copied().fold(f32::MAX, f32::min)
                        && inside.iter().all(|z| z > floor && z < clip)
                        && clip < housing,
                    "the clip sorts at {sorted} and hides below {clip}; the floor tops at {floor}, the housing at {housing}, inside {inside:?}"
                );
                *probe.lock().unwrap() = true;
            },
        );
        assert_eq!(app.run(), bevy::app::AppExit::Success);
        assert!(*seen.lock().unwrap());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn portal_record_replays_focus_edits_and_both_clocks() {
        let mut live = Game::new(sim::start());
        let mut session = session::Session::new(&live.state());
        for input in [
            session::Input::Focus(Crossing::Enter(0)),
            session::Input::Frame(0.4),
            session::Input::Key(KeyCode::KeyG, false),
            session::Input::Tape { arm: 0, cursor: 3 },
            session::Input::Key(KeyCode::KeyZ, false),
            session::Input::Focus(Crossing::Exit),
            session::Input::Frame(0.4),
        ] {
            session.send(&mut live, input);
        }
        let record = session::Record::decode(
            &serde_json::to_string(&session.record).unwrap(),
            persist::BUILD_TAG,
        )
        .unwrap();
        assert_eq!(
            analysis::summarize(&record)["tape_edits_per_arm"][0]["edits"],
            1
        );
        let mut replay = Game::new(sim::start());
        session::open(record, &mut replay, true);
        assert_eq!(replay.state(), live.state());
        assert_eq!(replay.overworld.sim.tick, 2);
        assert_eq!(replay.portal(0).sim.arms[0].tape.len(), 2);
        assert!(!replay.inside());
    }

    #[test]
    fn portal_restore_composes_pending_and_applied_camera_crossings() {
        for applied in [false, true] {
            for legacy in [false, true] {
                let mut game = Game::new(sim::start());
                let initial = game.state();
                let mut viewport = Viewport {
                    cam: px(sim::START_PORTAL),
                    size: Vec2::new(1280.0, 720.0),
                    scale: 0.1,
                };
                let before = viewport.clone();
                game.cross(Crossing::Enter(0));
                if applied {
                    game.reframe(&mut viewport);
                }
                let input = if legacy {
                    session::Input::Import(Box::new(initial))
                } else {
                    session::Input::Restore(Box::new(initial))
                };
                let mut session = session::Session::new(&game.state());
                session.send(&mut game, input);
                game.reframe(&mut viewport);
                assert!(!game.inside());
                assert!(viewport.cam.distance(before.cam) < 0.0001);
                assert!((viewport.scale - before.scale).abs() < 0.0001);
            }
        }
    }

    #[test]
    fn portal_refill_replays_inventory_at_the_current_position() {
        let mut game = Game::new(sim::start());
        game.cross(Crossing::Enter(0));
        game.key(KeyCode::KeyG, false);
        let mut session = session::Session::new(&game.state());
        session.send(&mut game, session::Input::Refill);
        assert_eq!(game.view().ghosts(), 1);
        assert_eq!(game.shown(), &game.sim().replay(1));
        for item in palette() {
            assert_eq!(
                game.sim().inventory.count(item),
                game.sim().inventory.cap(item)
            );
        }
    }

    #[test]
    fn portal_crossing_renders_the_same_window_tiles_included() {
        let _render = render_test::lock();
        let dir =
            std::env::temp_dir().join(format!("ziral-portal-crossing-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = shot::still("portal", dir.clone(), 8);
        lit_plugin(&mut app);
        app.add_systems(Update, (
            |mut game: ResMut<Game>, mut frame: Local<u32>, camera: Single<(&mut Transform, &mut Projection), With<IsDefaultUiCamera>>| {
                *frame += 1;
                if *frame <= 28 {
                    let mut viewport = Viewport {
                        cam: px(sim::START_PORTAL), size: Vec2::new(1280.0, 720.0), scale: PortalView::hop() / 720.0,
                    };
                    if *frame == 28 {
                        assert!(game.cross(Crossing::Enter(0)));
                        game.reframe(&mut viewport);
                    }
                    let (mut transform, mut projection) = camera.into_inner();
                    transform.translation = viewport.cam.extend(0.0);
                    let Projection::Orthographic(ortho) = &mut *projection else { unreachable!() };
                    ortho.scale = viewport.scale;
                }
            }
        ).before(view));
        app.add_systems(
            PostUpdate,
            |mut commands: Commands, controls: Query<Entity, With<Node>>| {
                for control in &controls {
                    commands.entity(control).insert(Visibility::Hidden);
                }
            },
        );
        app.run();
        let before = image::open(dir.join("00000.png")).unwrap().to_rgba8();
        let after = image::open(dir.join("00007.png")).unwrap().to_rgba8();
        assert_eq!(before.dimensions(), (1280, 720));
        let world = PortalView::hop() / 720.0;
        let window = |x: u32, y: u32| {
            let at = Vec2::new(x as f32 - 640.0, 360.0 - y as f32) * world;
            OPENING.depth(at) > OPENING.fringe + 2.0 * world
        };
        let changed = before
            .enumerate_pixels()
            .zip(after.pixels())
            .filter(|((x, y, a), b)| {
                window(*x, *y) && a.0.iter().zip(b.0).any(|(a, b)| a.abs_diff(b) > 2)
            })
            .count();
        assert!(
            changed < 100,
            "{changed} window pixels changed across the crossing"
        );
        let colors: std::collections::HashSet<_> = before
            .enumerate_pixels()
            .filter(|(x, y, _)| window(*x, *y))
            .map(|(_, _, pixel)| pixel.0)
            .collect();
        assert!(
            colors.len() > 1000,
            "the interior must actually be rendered"
        );
        let Quad { centre, side } = aperture();
        let beyond = |x: u32, y: u32| {
            let at = Vec2::new(x as f32 - 640.0, 360.0 - y as f32) * world;
            (at - centre).abs().max_element() < side / 2.0 && OPENING.body(at) < -2.0 * world
        };
        let (outside, kept) = before
            .enumerate_pixels()
            .zip(after.pixels())
            .filter(|((x, y, _), _)| beyond(*x, *y))
            .fold((0, 0), |(n, same), ((_, _, a), b)| {
                (n + 1, same + usize::from(a == b))
            });
        assert!(
            outside > 1000 && kept * 10 < outside,
            "{kept} of {outside} pixels beyond the rim already showed the interior before the crossing"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    const SEAM_TONE: f32 = 0.05;

    const SEAM_GRAIN: f32 = 0.015;

    const BLUR_PX: f32 = 1.0;

    type InstructionSymbols<'w, 's> = Query<
        'w,
        's,
        (
            &'static InstructionSymbol,
            Option<&'static ImageNode>,
            Option<&'static MeshMaterial2d<ColorMaterial>>,
        ),
    >;

    #[test]
    fn dropping_the_source_upgrade_consumes_it_once_and_refusal_pops_back_byte_equal() {
        for blocked in [false, true] {
            let mut w = lone(
                vec![Glyph::new(GlyphKind::Source, ORIGIN, Direction::East)],
                vec![],
            );
            let home = Hex::new(8, 0);
            let set = form::source_upgrade().sim();
            w.sim.place(&set, home);
            if blocked {
                w.sim
                    .arms
                    .push(Arm::new(ArmLength::One, DIRS[0], Direction::East, vec![]));
            }
            let before = serde_json::to_vec(&w.sim).unwrap();
            let id = w
                .sim
                .atom_at(home.add(form::source_upgrade().atoms()[0].0))
                .unwrap();
            let cell = w.sim.atoms[id].unwrap().pos;
            lift_at(&mut w, cell);
            w.edit().release(Some(ORIGIN));
            if blocked {
                assert_eq!(serde_json::to_vec(&w.sim).unwrap(), before);
                assert!(w.score().is_none());
            } else {
                assert_eq!(w.sim.glyphs[0].unwrap().kind, GlyphKind::SourceTwo);
                assert_eq!(w.sim.atoms.iter().flatten().count(), 0);
                let tick = w.take_score().unwrap();
                assert_eq!(
                    tick.events,
                    vec![sim::TickEvent::Upgraded {
                        glyph: 0,
                        at: ORIGIN
                    }]
                );
                assert_eq!(sound::score(&tick).len(), 1);
                assert!(sound::score(&tick)[0].upgrade);
                let (_, count) = particles::burst(
                    Machine::Glyph(GlyphKind::SourceTwo),
                    0,
                    sim::ActivationEnergy::FULL,
                    &tick.events,
                )
                .unwrap();
                assert_eq!(count, 48);
                w.edit().release(Some(ORIGIN));
                assert!(w.score().is_none());
            }
        }
    }

    #[test]
    fn the_tier_two_source_card_plays_both_outlets() {
        let source = Machine::Glyph(GlyphKind::SourceTwo);
        let card = layout(source.into());
        let beads = |tick| {
            card_fills(source, tick)
                .into_iter()
                .filter(|(at, _)| (at.z - (layer::BEAD + layer::LIFT)).abs() < 1e-3)
                .map(|(at, scale)| (at.truncate(), scale))
                .collect::<Vec<_>>()
        };
        assert!(beads(0).is_empty());
        assert_eq!(
            beads(1),
            [ORIGIN, DIRS[0]].map(|at| (card.field.unwrap() + px(at), HEX * 0.4))
        );
        let fixture = fixture(source);
        assert!((fixture.done)(&fixture.sim.replay(1)));
    }

    #[test]
    fn ghost_frames_keep_lit_rigs_solid_skins_and_the_step_tally() {
        let _render = render_test::lock();
        let dir = std::env::temp_dir().join(format!("ziral-ghost-material-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = shot::still("ghost", dir.clone(), 120);
        lit_plugin(&mut app);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let probe = seen.clone();
        app.add_systems(
            Last,
            move |world: Res<Game>,
                  kiln: Res<Kiln>,
                  materials: Res<Assets<ColorMaterial>>,
                  rigs: Query<(&MeshMaterial2d<Lit>, &RenderLayers), With<Fill>>,
                  marks: Single<(&Marks, Option<&Children>)>| {
                let n = world.view().ghosts();
                assert_eq!(marks.0.0, n);
                assert_eq!(marks.1.map_or(0, |children| children.len()), n as usize);
                for material in kiln.skin_materials() {
                    assert_eq!(materials.get(material).unwrap().color, Color::WHITE);
                }
                assert_eq!(materials.get(&kiln.patina).unwrap().color.alpha(), 0.5);
                let actual: Vec<_> = rigs
                    .iter()
                    .filter(|(_, layers)| **layers == RenderLayers::default())
                    .map(|(material, _)| &material.0)
                    .collect();
                let kiln = &*kiln;
                let expected: Vec<_> = world
                    .shown()
                    .arms
                    .iter()
                    .map(|arm| kiln.lit(look::machine(arm.machine()).skin, arm.energy))
                    .collect();
                assert_eq!(
                    actual.len(),
                    expected.len(),
                    "every displayed machine keeps its material"
                );
                for material in &expected {
                    assert_eq!(
                        actual.iter().filter(|m| *m == material).count(),
                        expected.iter().filter(|m| *m == material).count(),
                        "the lit material keeps the displayed activation energy"
                    );
                }
                let mut seen = probe.lock().unwrap();
                if seen.last() != Some(&n) {
                    seen.push(n);
                }
            },
        );
        assert_eq!(app.run(), bevy::app::AppExit::Success);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(*seen.lock().unwrap(), [0, 1, 2, 1]);
    }

    fn still_frames(view: &str, n: u32) -> Vec<image::RgbaImage> {
        let _render = render_test::lock();
        let dir = std::env::temp_dir().join(format!("ziral-{view}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = shot::still(view, dir.clone(), n);
        lit_plugin(&mut app);
        if view.starts_with("source-ring:") {
            app.add_systems(
                Last,
                |fills: Query<(&Transform, &RenderLayers), With<MeshMaterial2d<Lit>>>,
                 world: Res<Game>| {
                    let mut depths: Vec<_> = fills
                        .iter()
                        .filter(|(_, layers)| **layers == RenderLayers::default())
                        .map(|(t, _)| t.translation.z)
                        .collect();
                    if depths.is_empty() {
                        return;
                    }
                    depths.sort_by(f32::total_cmp);
                    assert!(
                        depths.windows(2).all(|pair| pair[0] < pair[1]),
                        "machines share a depth: {depths:?}"
                    );
                    assert_eq!(depths.len(), world.sim().glyphs.iter().flatten().count());
                },
            );
        }
        let exit = app.run();
        let frames: Vec<_> = (0..n)
            .map(|k| std::fs::read(dir.join(format!("{k:05}.png"))))
            .collect();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(exit, bevy::app::AppExit::Success);
        frames
            .into_iter()
            .map(|png| image::load_from_memory(&png.unwrap()).unwrap().into_rgba8())
            .collect()
    }

    fn assert_surface_at_corners(
        frame: &image::RgbaImage,
        site: &str,
        corners: [(u32, u32); 4],
        surface: [[u8; 3]; 4],
    ) {
        for (corner, expected) in corners.into_iter().zip(surface) {
            let actual = &frame[corner].0[..3];
            let distance = actual
                .iter()
                .zip(expected)
                .map(|(actual, expected)| actual.abs_diff(expected))
                .max()
                .unwrap();
            assert!(
                distance <= 24,
                "{site} corner {corner:?} is {actual:?}, {distance} from its exposed surface {expected:?}"
            );
        }
        let plum = Glaze::Plum
            .rgb()
            .map(|channel| (255.0 * channel).round() as u8);
        let [(left, top), (right, _), (_, bottom), _] = corners;
        let visible = (top..=bottom)
            .flat_map(|y| (left..=right).map(move |x| (x, y)))
            .filter(|point| {
                frame[*point].0[..3]
                    .iter()
                    .zip(plum)
                    .all(|(actual, expected)| actual.abs_diff(expected) <= 50)
            })
            .count();
        assert!(visible >= 4, "{site} has only {visible} plum symbol pixels");
    }

    #[test]
    fn two_frames_of_a_still_scene_with_overlapping_arms_are_pixel_identical() {
        let frames = still_frames("wide", 2);
        let (a, b) = (&frames[0], &frames[1]);
        let changed = a
            .enumerate_pixels()
            .zip(b.pixels())
            .filter(|((_, _, p), q)| p != q)
            .map(|((x, y, _), _)| (x, y))
            .collect::<Vec<_>>();
        assert!(
            changed.is_empty(),
            "{} pixels differ between two frames of a still scene, first at {:?}",
            changed.len(),
            changed[0]
        );
    }

    #[test]
    fn a_source_ring_keeps_separate_machine_depths_and_identical_frames_at_two_zooms() {
        for view in ["source-ring:near", "source-ring:far"] {
            let (world, ..) = shot::scenes::scene(view, 0);
            let mut occupied = std::collections::HashSet::new();
            for glyph in world.sim.glyphs.iter().flatten() {
                for cell in glyph.cells() {
                    assert!(
                        occupied.insert(cell),
                        "overlapping machine footprints at {cell:?}"
                    );
                }
            }
            let frames = still_frames(view, 8);
            for frame in &frames[1..] {
                assert!(frames[0].as_raw() == frame.as_raw(), "{view} flickered");
            }
        }
    }

    struct Seam {
        cells: [Hex; 2],
        samples: usize,
        mean: [f32; 3],
        grain: f32,
    }

    fn seams(frame: &image::RgbaImage) -> Vec<Seam> {
        let centre = Vec2::new(frame.width() as f32, frame.height() as f32) / 2.0;
        let to_frame = |w: Vec2| centre + (w - px(FOCUS)) * Vec2::new(1.0, -1.0) / MICRO_SCALE;
        let ring = look::ring();
        let half_grout =
            HEX * 3f32.sqrt() / 2.0 * (ring.end() - ring.start()) / MICRO_SCALE - BLUR_PX;
        let half_edge = HEX / 2.0 / MICRO_SCALE - 2.0 * BLUR_PX;
        let reach = half_grout.max(half_edge).ceil();
        let inside = |p: Vec2| {
            p.x >= PALETTE_WIDTH + 16.0 + reach
                && p.x < frame.width() as f32 - reach
                && p.y >= reach
                && p.y < frame.height() as f32 - reach
        };
        let mut out = Vec::new();
        for q in -40..40 {
            for r in -20..20 {
                let h = Hex::new(q, r);
                for dir in &DIRS[..3] {
                    let n = h.add(*dir);
                    let mid = to_frame((px(h) + px(n)) / 2.0);
                    if !inside(mid) {
                        continue;
                    }
                    let across = (to_frame(px(n)) - to_frame(px(h))).normalize();
                    let along = across.perp();
                    let (x0, y0) = ((mid.x - reach) as u32, (mid.y - reach) as u32);
                    let shades: Vec<[f32; 3]> = (y0..y0 + 2 * reach as u32)
                        .flat_map(|y| (x0..x0 + 2 * reach as u32).map(move |x| (x, y)))
                        .filter(|(x, y)| {
                            let v = Vec2::new(*x as f32 + 0.5, *y as f32 + 0.5) - mid;
                            v.dot(across).abs() <= half_grout && v.dot(along).abs() <= half_edge
                        })
                        .map(|(x, y)| [0, 1, 2].map(|c| f32::from(frame[(x, y)].0[c]) / 255.0))
                        .collect();
                    let mean = [0, 1, 2]
                        .map(|c| shades.iter().map(|s| s[c]).sum::<f32>() / shades.len() as f32);
                    let shade = |s: &[f32; 3]| s.iter().sum::<f32>() / 3.0;
                    let m = shade(&mean);
                    let grain = (shades.iter().map(|s| (shade(s) - m).powi(2)).sum::<f32>()
                        / shades.len() as f32)
                        .sqrt();
                    out.push(Seam {
                        cells: [h, n],
                        samples: shades.len(),
                        mean,
                        grain,
                    });
                }
            }
        }
        out
    }

    #[test]
    fn every_seam_between_tiles_is_grout() {
        let frame = &still_frames("board", 1)[0];
        let seams = seams(frame);
        assert!(seams.len() > 400, "only {} seams in view", seams.len());
        let thin = seams.iter().min_by_key(|s| s.samples).unwrap();
        assert!(
            thin.samples as f32 >= HEX / MICRO_SCALE,
            "only {} pixels sampled between {:?}",
            thin.samples,
            thin.cells
        );
        let expected = look::grout_color().to_srgba();
        let expected = [expected.red, expected.green, expected.blue];
        let name = |s: &Seam| s.cells.map(|h| (h, look::tile(h, false)));
        let tone = |s: &Seam| {
            (0..3)
                .map(|c| (s.mean[c] - expected[c]).abs())
                .fold(0.0, f32::max)
        };
        let off = seams
            .iter()
            .max_by(|a, b| tone(a).total_cmp(&tone(b)))
            .unwrap();
        assert!(
            tone(off) <= SEAM_TONE,
            "the seam between {:?} is {:?}, {:.3} from grout {expected:?}",
            name(off),
            off.mean,
            tone(off)
        );
        let flat = seams
            .iter()
            .min_by(|a, b| a.grain.total_cmp(&b.grain))
            .unwrap();
        assert!(
            flat.grain >= SEAM_GRAIN,
            "the seam between {:?} is a solid colour: {:.3} grain",
            name(flat),
            flat.grain
        );
    }

    #[test]
    fn the_first_click_opens_a_placed_pasted_or_selected_arms_full_tape_at_every_zoom() {
        let _render = render_test::lock();
        let dir = std::env::temp_dir().join(format!("ziral-first-tape-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = shot::still("start", dir.clone(), 1);
        lit_plugin(&mut app);
        #[derive(Resource, Default)]
        struct TapeFrame(usize);
        app.init_resource::<TapeFrame>();
        let checked = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let probe = checked.clone();
        app.add_systems(
            Update,
            (move |mut game: ResMut<Game>,
                   mut frame: ResMut<TapeFrame>,
                   camera: Single<(&mut Transform, &mut Projection), With<IsDefaultUiCamera>>| {
                frame.0 += 1;
                if !(10..118).contains(&frame.0) {
                    return;
                }
                let case = (frame.0 - 10) / 6;
                let step = (frame.0 - 10) % 6;
                if step == 0 {
                    let tape = if case.is_multiple_of(2) { vec![] } else { vec![Instr::Grab, Instr::Rot(Spin::Cw)] };
                    let mut world = World::new(Sim::empty());
                    world.set_running(false);
                    world.edit().refill();
                    match (case / 2) % 3 {
                        0 => {
                            world.sim.arms.push(Arm::new(ArmLength::One, ORIGIN, Direction::East, tape));
                            world.edit().reset_interpolation();
                            world.pick(vec![Id::Arm(0)]);
                        }
                        1 => {
                            world.edit().lift_inventory(Item::Machine(Machine::Arm(ArmLength::One)));
                            world.edit().release(Some(ORIGIN));
                            world.sim.arms[0].tape = tape;
                            world.edit().reset_interpolation();
                        }
                        _ => {
                            let mut set = Sim::empty();
                            set.arms.push(Arm::new(ArmLength::One, ORIGIN, Direction::East, tape));
                            assert!(world.edit().paste_text(&Fragment::of(&set).unwrap().to_string()));
                            world.edit().release(Some(ORIGIN));
                        }
                    }
                    assert_eq!(*world.focus(), Some(Focus::Pick(vec![Id::Arm(0)])));
                    *game = Game::from_world(world);
                    let (mut transform, mut projection) = camera.into_inner();
                    transform.translation = Vec3::ZERO;
                    let Projection::Orthographic(ortho) = &mut *projection else { unreachable!() };
                    ortho.scale = [0.1, 0.5, 4.0][case / 6];
                } else if step == 2 {
                    game.press(px(ORIGIN), px(ORIGIN));
                    game.edit().release(Some(ORIGIN));
                }
            }).after(edit).before(tapes),
        );
        app.add_systems(
            Last,
            move |game: Res<Game>,
                  rows: Query<(&TapeRow, &ComputedNode, Option<&Children>)>,
                  nodes: Query<&ComputedNode>,
                  frame: Res<TapeFrame>| {
                if !(10..118).contains(&frame.0) || (frame.0 - 10) % 6 != 2 {
                    return;
                }
                let drawn = rows.iter().find(|(row, _, _)| row.arm() == Some(0)).map(
                    |(row, node, children)| {
                        (
                            row.line.clone(),
                            node.size(),
                            children.is_some_and(|children| {
                                children.iter().any(|child| {
                                    nodes
                                        .get(child)
                                        .is_ok_and(|node| node.size().y >= SYMBOL_PX)
                                })
                            }),
                        )
                    },
                );
                probe.lock().unwrap().push((
                    frame.0,
                    tape_line(&*game, 0),
                    game.focus().clone(),
                    drawn,
                ));
            },
        );
        assert_eq!(app.run(), bevy::app::AppExit::Success);
        let checked = checked.lock().unwrap();
        assert_eq!(checked.len(), 18);
        for (frame, expected, focus, drawn) in checked.iter() {
            let (line, size, full_child) = drawn.as_ref().expect("the arm must have a tape row");
            assert_eq!(line.as_ref(), Some(expected));
            assert!(
                size.y >= SYMBOL_PX + 2.0 * CURSOR_PX,
                "first-click tape is a thin line on frame {frame}: {size:?}, focus {focus:?}"
            );
            assert_eq!(expected.cursor, Some(expected.tape.len()), "frame {frame}");
            assert!(
                full_child,
                "frame {frame} must draw the tape contents in full"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_walk_scene_repeats_its_lap_with_the_same_stall() {
        let (mut world, _, _, _) = shot::scenes::scene("walk", 0);
        let lap = 11;
        let stalls = |world: &mut World| -> Vec<Option<Stall>> {
            (0..lap)
                .map(|_| {
                    world.sim.step();
                    world.sim.arms[0].stall
                })
                .collect()
        };

        let first = stalls(&mut world);
        let home = world.sim.arms[0].clone();
        assert_eq!(home.pivot, Hex::new(-4, 0));
        assert_eq!(first.iter().filter(|s| s.is_some()).count(), 3);
        assert_eq!(first[2..5], [Some(Stall::Illegal); 3]);
        assert_eq!(stalls(&mut world), first);
        assert_eq!(world.sim.arms[0].pivot, home.pivot);
        assert!(world.sim.arms[1].stall.is_none());
    }

    #[test]
    fn the_delete_scene_leaves_the_ends_of_the_chain_unbonded() {
        let w = played("delete", 90);
        assert_eq!(*w.focus(), picked(&[Id::Atom(1)]));
        assert_eq!(atoms(&w).len(), 3);
        let w = played("delete", 100);
        assert_eq!(*w.focus(), None);
        assert_eq!(atoms(&w), vec![DIRS[3], DIRS[0]]);
        assert!(w.sim.bonds.is_empty());
        assert!(!w.running());
    }

    fn paused(n: usize) -> World {
        let (mut w, _, _, _) = shot::scenes::scene("walk", 2);
        stock_consumables(&mut w);
        for _ in 0..n {
            w.edit().key(KeyCode::KeyG, false);
        }
        w
    }

    #[test]
    fn n_presses_of_g_show_one_replay_of_n_ticks_from_ghost0_and_leave_it_untouched() {
        let w = paused(0);
        let ghost0 = w.sim.clone();
        let w = paused(5);
        let (_, expected_events) = w.sim.replayed(5);
        assert_eq!(w.view().ghosts(), 5);
        assert_eq!(w.sim, ghost0);
        assert_eq!(*w.shown(), w.sim.replay(5));
        assert_eq!(*w.prev(), w.sim.replay(4));
        assert_eq!(w.events(), expected_events);
        assert_ne!(*w.shown(), ghost0);
        assert_eq!(w.since(), 0.0);
    }

    #[test]
    fn a_tape_edit_at_n_re_sims_to_the_ghost_n_of_stepping_from_scratch_with_that_tape() {
        let mut w = paused(3);
        w.edit().focus_tape(0);
        w.edit().key(KeyCode::Home, false);
        w.edit().key(KeyCode::KeyD, false);
        assert_eq!(w.sim.arms[0].tape[0], Instr::Rot(Spin::Cw));
        let mut scratch = paused(3);
        scratch.sim.arms[0].tape.insert(0, Instr::Rot(Spin::Cw));
        scratch.sim = after_spending(&scratch.sim, Item::Token(Instr::Rot(Spin::Cw)), 1);
        assert_eq!(w.sim, scratch.sim);
        scratch.edit().resim(3);
        assert_eq!(w.view().ghosts(), 3);
        assert_eq!(*w.shown(), *scratch.shown());
        assert_eq!(*w.shown(), w.sim.replay(3));
        assert_eq!(*w.prev(), *w.shown());
        assert_eq!(*w.focus(), Some(Focus::Tape { arm: 0, cursor: 1 }));
    }

    #[test]
    fn an_arm_edit_at_n_is_refused_and_ghost0_is_unchanged() {
        let mut w = paused(4);
        stocked(&mut w, Machine::Arm(ArmLength::One), 1);
        let ghost0 = w.sim.clone();
        let ghost4 = w.shown().clone();
        let pivot = ghost4.arms[0].pivot;
        assert_ne!(pivot, ghost0.arms[0].pivot);
        let beside = px(pivot) + Vec2::new(ATOM_RADIUS + 4.0, 0.0);
        let mut gesture = w.press(beside, beside);
        w.drag(&mut gesture, beside + Vec2::new(DRAG_PX * 2.0, 0.0));
        let to = pivot.add(Hex::new(3, 0));
        w.set_pointer(Some(px(to)));
        w.edit().release(Some(to));
        assert_eq!(*w.focus(), picked(&[Id::Arm(0)]));
        w.edit().key(KeyCode::KeyD, false);
        w.edit().key(KeyCode::KeyC, false);
        w.edit().key(KeyCode::KeyX, false);
        w.edit().key(KeyCode::KeyZ, false);
        w.edit()
            .lift(fresh(Item::Machine(Machine::Arm(ArmLength::One))));
        w.edit().place(Some(Hex::new(5, 5)));
        assert_eq!(w.sim, ghost0);
        assert_eq!(*w.shown(), ghost4);
        assert_eq!(*w.focus(), None);
        assert_eq!(*w.refused(), None);
    }

    #[test]
    fn z_on_an_arm_held_at_a_ghost_frame_keeps_it_out_of_the_world_and_in_the_hand() {
        let mut w = paused(4);
        let pivot = w.shown().arms[0].pivot;
        let start = px(pivot) + Vec2::new(ATOM_RADIUS + 4.0, 0.0);
        let mut gesture = w.press(start, start);
        let pointer = start + Vec2::new(DRAG_PX * 2.0, 0.0);
        w.set_pointer(Some(pointer));
        w.drag(&mut gesture, pointer);
        let before = w.focus().clone();
        w.edit().key(KeyCode::KeyZ, false);
        assert_eq!(*w.focus(), before);
        let Some(Focus::Hold { set, .. }) = w.focus() else {
            panic!("the arm is not held")
        };
        assert_eq!(held_poses(set, pointer).len(), 1);
        assert_eq!(w.shown().arms.len(), 1);
    }

    #[test]
    fn playback_and_inventory_changes_during_a_drag_change_nothing() {
        let mut w = paused(0);
        let pivot = w.shown().arms[0].pivot;
        let atom = w.shown().atom_at(ORIGIN).unwrap();
        w.pick(vec![Id::Arm(0), Id::Atom(atom)]);
        let mut gesture = w.press(px(pivot), px(pivot));
        let pointer = px(pivot) + Vec2::new(DRAG_PX * 2.0, 0.0);
        w.set_pointer(Some(pointer));
        w.drag(&mut gesture, pointer);
        assert!(
            matches!(w.focus(), Some(Focus::Hold { set, .. }) if set.arms.len() == 1 && set.atoms.iter().flatten().count() == 1)
        );
        let item = Item::Machine(Machine::Glyph(GlyphKind::Bonder));
        let (sim, ghost, focus, running, since) = (
            w.sim.clone(),
            w.ghost().clone(),
            w.focus().clone(),
            w.running(),
            w.since(),
        );
        w.edit().key(KeyCode::KeyG, false);
        w.edit().key(KeyCode::KeyS, false);
        w.edit().key(KeyCode::Space, false);
        w.edit().set_cap(item, 1);
        let dt = w.period();
        w.edit().advance(dt);
        assert_eq!(
            (
                w.sim,
                w.viewer.ghost().clone(),
                w.viewer.focus().clone(),
                w.viewer.running(),
                w.viewer.since()
            ),
            (sim, ghost, focus, running, since)
        );
    }

    #[test]
    fn a_glyph_placed_at_n_appears_in_ghost0_and_in_the_re_simmed_ghost_n() {
        let mut w = paused(2);
        let ghost0 = w.sim.clone();
        let at = Hex::new(5, 5);
        stocked(&mut w, Machine::Glyph(GlyphKind::Bonder), 1);
        w.edit()
            .lift(fresh(Item::Machine(Machine::Glyph(GlyphKind::Bonder))));
        w.edit().place(Some(at));
        let placed = Some(bonder(at, Direction::East));
        assert_eq!(w.sim.glyphs.last().copied(), Some(placed));
        assert_eq!(w.shown().glyphs.last().copied(), Some(placed));
        assert_eq!(w.view().ghosts(), 2);
        assert_eq!(*w.shown(), w.sim.replay(2));
        assert_eq!(w.sim.arms, ghost0.arms);
        assert_eq!(*w.focus(), picked(&[Id::Glyph(0)]));
        w.edit().key(KeyCode::KeyZ, false);
        let mut cleared = ghost0.clone();
        cleared.glyphs.push(None);
        cleared.receive(Item::Machine(Machine::Glyph(GlyphKind::Bonder)));
        assert_eq!(w.sim, cleared);
        assert_eq!(*w.shown(), cleared.replay(2));
    }

    #[test]
    fn the_step_keys_never_reach_the_tape_editor() {
        assert!(
            KEYS.iter()
                .all(|k| k.code != KeyCode::KeyS && k.code != KeyCode::KeyG)
        );
        let mut w = paused(0);

        w.edit().focus_tape(0);
        w.edit().key(KeyCode::ArrowLeft, false);
        w.edit().key(KeyCode::KeyF, false);
        let focus = w.focus().clone();
        let tape = w.sim.arms[0].tape.clone();
        w.edit().key(KeyCode::KeyG, false);
        w.edit().key(KeyCode::KeyG, false);
        w.edit().key(KeyCode::KeyS, false);
        assert_eq!(w.view().ghosts(), 1);
        assert_eq!(w.sim.arms[0].tape, tape);
        assert_eq!(w.shown().arms[0].tape, tape);
        assert_eq!(*w.focus(), focus);
    }

    #[test]
    fn s_at_ghost0_is_a_no_op() {
        let mut w = paused(0);
        w.edit().focus_tape(0);
        let (sim, prev, focus, since) = (
            w.sim.clone(),
            w.prev().clone(),
            w.focus().clone(),
            w.since(),
        );
        w.edit().key(KeyCode::KeyS, false);
        assert_eq!(w.view().ghosts(), 0);
        assert_eq!(*w.ghost(), None);
        assert_eq!(
            (
                w.sim,
                w.viewer.prev().clone(),
                w.viewer.focus().clone(),
                w.viewer.since()
            ),
            (sim, prev, focus, since)
        );
    }

    #[test]
    fn the_overlap_scene_refuses_the_first_drop_and_lands_the_second() {
        let w = played("overlap", 70);
        assert_eq!(
            w.sim.glyphs[0],
            Some(bonder(Hex::new(-3, 0), Direction::East))
        );
        let w = played("overlap", 130);
        assert_eq!(
            w.sim.glyphs[0],
            Some(bonder(Hex::new(-1, 0), Direction::East))
        );
        assert_eq!(w.sim.glyphs.len(), 2);
    }

    #[test]
    fn the_base_scene_refuses_the_first_drop_and_lands_the_second() {
        let w = played("base", 70);
        assert_eq!(w.sim.arms[0].pivot, Hex::new(2, 0));
        let w = played("base", 130);
        assert_eq!(w.sim.arms[0].pivot, ORIGIN);
        assert_eq!(
            w.sim.glyphs[0],
            Some(bonder(Hex::new(-2, 0), Direction::East))
        );
    }

    #[test]
    fn nothing_in_a_shipped_layout_shares_a_cell_but_an_atom_on_a_glyph() {
        let scenes = shot::scenes::SCENES
            .iter()
            .map(|name| (name.to_string(), shot::scenes::scene(name, 0).0.sim));
        let sims = [sim::layout(), sim::start(), sim::preloaded()];
        let named = ["layout", "start", "preloaded"]
            .iter()
            .map(|n| n.to_string())
            .zip(sims);
        let fixtures = Machine::ALL
            .into_iter()
            .map(|m| (format!("{m:?} fixture"), fixture(m).sim));
        for (name, sim) in scenes.chain(named).chain(fixtures) {
            for id in sim.ids() {
                for cell in sim.stands(id) {
                    for other in sim.on(cell) {
                        assert!(
                            other == id || id.may_share(other),
                            "{name}: {id:?} shares {cell:?} with {other:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn the_exact_inventory_fragment_fills_every_entry_clears_itself_and_changes_nothing_else() {
        let mut sim = sim::preloaded();
        for (i, item) in palette().enumerate() {
            sim.inventory.set_cap(item, i as i32 % 5);
            let cap = sim.inventory.cap(item).unwrap();
            for _ in 1..cap {
                sim.receive(item);
            }
        }
        let before = sim.clone();
        let mut world = World::new(sim);
        let mut location = INVENTORY_TOKEN.to_owned();
        let fragment = location.clone();

        consume_inventory_fragment(&mut world, &fragment, |_| location.clear());
        assert!(location.is_empty());
        let mut without_inventory = world.sim.clone();
        without_inventory.inventory = before.inventory;
        assert_eq!(without_inventory, before);
        for item in palette() {
            assert_eq!(
                world.sim.inventory.count(item),
                world.sim.inventory.cap(item)
            );
        }

        let mut world = World::new(before.clone());
        let mut location = format!("{INVENTORY_TOKEN}x");
        let fragment = location.clone();
        consume_inventory_fragment(&mut world, &fragment, |_| location.clear());
        assert_eq!(location, format!("{INVENTORY_TOKEN}x"));
        assert_eq!(world.sim, before);
    }

    #[test]
    fn every_display_site_uses_one_renderer_and_exposes_all_four_instruction_symbol_corners() {
        let _render = render_test::lock();
        let dir =
            std::env::temp_dir().join(format!("ziral-instruction-sites-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = shot::still("instruction-sites-manual", dir.clone(), 1);
        lit_plugin(&mut app);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(false));
        let probe = seen.clone();
        app.add_systems(
            Last,
            move |symbols: InstructionSymbols,
                  kiln: Res<Kiln>,
                  materials: Res<Assets<ColorMaterial>>,
                  manual: Single<&Node, With<Manual>>| {
                let mut ui = Vec::new();
                let mut cards = Vec::new();
                for (symbol, image, material) in &symbols {
                    let skin = look::symbol(symbol.instr());
                    match (symbol, image, material) {
                        (InstructionSymbol::Ui(instr), Some(image), None) => {
                            assert_eq!(kiln.image(skin), image.image);
                            ui.push(*instr);
                        }
                        (InstructionSymbol::Card(instr), None, Some(material)) => {
                            assert_eq!(kiln.skin(skin), &material.0);
                            assert_eq!(
                                materials.get(&material.0).unwrap().alpha_mode,
                                AlphaMode2d::Blend
                            );
                            cards.push(*instr);
                        }
                        _ => panic!("an instruction symbol has zero or two draw surfaces"),
                    }
                }
                let count =
                    |shown: &[Instr], instr| shown.iter().filter(|shown| **shown == instr).count();
                if ui.len() == 40 && cards.len() == 2 && manual.display == Display::Flex {
                    for key in KEYS {
                        assert_eq!(
                            count(&ui, key.instr),
                            3 + usize::from(key.instr == Instr::Wait)
                        );
                    }
                    assert_eq!(count(&cards, Instr::Grab), 1);
                    assert_eq!(count(&cards, Instr::Rot(Spin::Cw)), 1);
                    *probe.lock().unwrap() = true;
                }
            },
        );
        assert_eq!(app.run(), bevy::app::AppExit::Success);
        let manual = image::load_from_memory(&std::fs::read(dir.join("00000.png")).unwrap())
            .unwrap()
            .into_rgba8();
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(*seen.lock().unwrap());

        let dir =
            std::env::temp_dir().join(format!("ziral-instruction-corners-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = shot::still("instruction-sites", dir.clone(), 1);
        lit_plugin(&mut app);
        assert_eq!(app.run(), bevy::app::AppExit::Success);
        let frame = image::load_from_memory(&std::fs::read(dir.join("00000.png")).unwrap())
            .unwrap()
            .into_rgba8();
        std::fs::remove_dir_all(&dir).unwrap();

        let strip = [[107, 79, 58]; 4];
        let clay = [[216, 195, 165]; 4];
        assert_surface_at_corners(
            &frame,
            "palette",
            [(229, 12), (254, 12), (229, 37), (254, 37)],
            strip,
        );
        assert_surface_at_corners(
            &frame,
            "tape",
            [(461, 642), (486, 642), (461, 667), (486, 667)],
            strip,
        );
        assert_surface_at_corners(
            &frame,
            "shortage",
            [(1174, 523), (1199, 523), (1174, 548), (1199, 548)],
            strip,
        );
        assert_surface_at_corners(
            &frame,
            "hover card",
            [(20, 55), (45, 55), (20, 80), (45, 80)],
            clay,
        );
        assert_surface_at_corners(
            &frame,
            "pinned card",
            [(773, 175), (798, 175), (773, 200), (798, 200)],
            clay,
        );
        assert_surface_at_corners(
            &manual,
            "manual",
            [(371, 70), (453, 70), (371, 152), (453, 152)],
            [
                [196, 170, 133],
                [218, 185, 128],
                [225, 207, 169],
                [100, 67, 23],
            ],
        );
    }

    fn card_fills(machine: Machine, ticks: u64) -> Vec<(Vec3, f32)> {
        let _render = render_test::lock();
        let name = look::name(machine);
        let dir =
            std::env::temp_dir().join(format!("ziral-card-{name}-{ticks}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = shot::still(&format!("card:{name}"), dir.clone(), 1);
        lit_plugin(&mut app);
        app.world_mut()
            .resource_mut::<Game>()
            .set_play(Play::at(machine, ticks));
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let probe = seen.clone();
        app.add_systems(
            Last,
            move |fills: Query<(&RenderLayers, &Transform), With<Fill>>,
                  cameras: Query<(&CardCamera, &Camera)>| {
                let Some((_, camera)) =
                    cameras.iter().find(|(kind, _)| **kind == CardCamera::Hover)
                else {
                    return;
                };
                if !camera.is_active {
                    return;
                }
                let viewport = camera.viewport.as_ref().unwrap();
                let size = viewport.physical_size.as_vec2() - card_size(Item::Machine(machine));
                assert!(size.abs().max_element() <= 1.0, "{size}");
                *probe.lock().unwrap() = fills
                    .iter()
                    .filter(|(l, _)| **l == CARD)
                    .map(|(_, t)| (t.translation - card_slot_at(0).extend(0.0), t.scale.x))
                    .collect();
            },
        );
        assert_eq!(app.run(), bevy::app::AppExit::Success);
        std::fs::remove_dir_all(&dir).unwrap();
        seen.lock().unwrap().clone()
    }

    fn bars(sim: &Sim) -> usize {
        sim.bonds
            .iter()
            .map(|bond| match look::bond(bond.kind).shape {
                Shape::Bars(n) => n,
                _ => unreachable!(),
            })
            .sum()
    }

    #[test]
    fn the_source_card_plays_its_fixture_from_an_empty_outlet_to_one_centre_atom() {
        let source = Machine::Glyph(GlyphKind::Source);
        let card = layout(source.into());
        let beads = |tick| {
            card_fills(source, tick)
                .into_iter()
                .filter(|(at, _)| (at.z - (layer::BEAD + layer::LIFT)).abs() < 1e-3)
                .map(|(at, scale)| (at.truncate(), scale))
                .collect::<Vec<_>>()
        };
        assert!(beads(0).is_empty());
        assert_eq!(beads(1), [(card.field.unwrap() + px(ORIGIN), HEX * 0.4)]);
        let fixture = fixture(source);
        assert_eq!(fixture.ticks, 1);
        assert!((fixture.done)(&fixture.sim.replay(1)));
    }

    #[test]
    fn the_card_draws_the_picture_the_recipe_and_the_fixture_at_tick_t_as_the_sim_has_it() {
        let bonder = Machine::Glyph(GlyphKind::Bonder);
        for (machine, t) in [
            (bonder, 0),
            (bonder, 4),
            (bonder, 9),
            (Machine::Glyph(GlyphKind::Resonator), 0),
            (Machine::Glyph(GlyphKind::Resonator), 1),
            (Machine::Arm(ArmLength::One), 2),
            (Machine::Arm(ArmLength::Two), 2),
            (Machine::Arm(ArmLength::Three), 2),
        ] {
            let fills = card_fills(machine, t);
            let f = fixture(machine);
            let sim = f.sim.replay(t);
            let card = layout(machine.into());
            let recipe = machine.recipe().unwrap().sim();
            let at = |z: f32| {
                fills
                    .iter()
                    .filter(|(p, _)| (p.z - z).abs() < 1e-3)
                    .map(|(p, s)| (p.truncate(), *s))
                    .collect::<Vec<_>>()
            };
            let name = format!("{machine:?} at {t}");
            assert_eq!(
                at(layer::LIFT).len(),
                playfield(machine).len(),
                "{name} tiles"
            );
            assert_eq!(
                fills
                    .iter()
                    .filter(
                        |(p, _)| (layer::GLYPHS + layer::LIFT..layer::BOND + layer::LIFT)
                            .contains(&p.z)
                    )
                    .count(),
                sim.glyphs.iter().flatten().count(),
                "{name} glyphs"
            );
            assert_eq!(
                at(layer::BOND + layer::LIFT).len(),
                bars(&sim),
                "{name} bonds"
            );
            let beads = at(layer::BEAD + layer::LIFT);
            let atoms: Vec<Vec2> = sim
                .atoms
                .iter()
                .flatten()
                .map(|a| card.field.unwrap() + px(a.pos))
                .collect();
            assert_eq!(beads.len(), atoms.len(), "{name} beads");
            for atom in &atoms {
                assert!(
                    beads
                        .iter()
                        .any(|(p, s)| p.distance(*atom) < 1e-3 && *s == HEX * 0.4),
                    "{name}: no bead at {atom}"
                );
            }
            let arms: Vec<(Vec2, f32)> = fills
                .iter()
                .filter(|(p, _)| {
                    (layer::ARMS.start + layer::LIFT..layer::ARMS.end + layer::LIFT).contains(&p.z)
                })
                .map(|(p, s)| (p.truncate(), *s))
                .collect();
            assert_eq!(arms.len(), sim.arms.len(), "{name} arms");
            for arm in &sim.arms {
                let quad = quad(arm.machine());
                let angle = (px(arm.hand()) - px(arm.pivot)).to_angle();
                let centre = card.field.unwrap()
                    + px(arm.pivot)
                    + Vec2::from_angle(angle).rotate(quad.centre);
                assert!(
                    arms.iter().any(|(p, _)| p.distance(centre) < 1e-3),
                    "{name}: no arm at {centre}"
                );
            }
            let recipe_beads: Vec<Vec2> = at(layer::z(layer::CARD, 4, 5))
                .iter()
                .map(|(p, _)| *p)
                .collect();
            assert_eq!(
                recipe_beads.len(),
                recipe.atoms.len(),
                "{name} recipe beads"
            );
            assert_eq!(
                at(layer::z(layer::CARD, 3, 5)).len(),
                bars(&recipe),
                "{name} recipe bars"
            );
            assert_eq!(
                fills.len(),
                3 + 2 * bars(&recipe)
                    + 2 * recipe.atoms.len()
                    + playfield(machine).len()
                    + sim.glyphs.iter().flatten().count()
                    + 2 * bars(&sim)
                    + 2 * atoms.len()
                    + sim.arms.len(),
                "{name}: something else on the card"
            );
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
    fn right_drags_pin_several_inventory_cards_and_z_removes_only_the_focused_card() {
        let mut world = Game::new(Sim::empty());
        let viewport = Viewport {
            cam: Vec2::ZERO,
            size: Vec2::new(1280.0, 720.0),
            scale: 1.0,
        };
        for (item, pointer) in [
            (Machine::Glyph(GlyphKind::Bonder).into(), Vec2::splat(20.0)),
            (Machine::Arm(ArmLength::One).into(), Vec2::splat(60.0)),
        ] {
            session::Input::Pin(item, viewport.world(pointer), MouseButton::Right)
                .apply(&mut world);
            assert!(matches!(world.card_drag(), Some(CardDrag::New { .. })));
            session::Input::EndCard(false).apply(&mut world);
        }
        assert_eq!(world.pinned().len(), 2);
        assert_ne!(
            card_slot(world.pinned()[0].item),
            card_slot(world.pinned()[1].item)
        );
        let kept = world.pinned()[0].id;
        assert_eq!(*world.focus(), Some(Focus::Card(world.pinned()[1].id)));
        world.key(KeyCode::KeyZ, false);
        assert_eq!(
            world
                .pinned()
                .iter()
                .map(|card| card.id)
                .collect::<Vec<_>>(),
            [kept]
        );
        assert_eq!(*world.focus(), None);
    }

    #[derive(Clone)]
    struct Shown {
        card: Option<(Pinned, bevy::camera::Viewport)>,
        board: Vec3,
    }

    fn regrab_frames() -> &'static [Shown] {
        static FRAMES: std::sync::OnceLock<Vec<Shown>> = std::sync::OnceLock::new();
        FRAMES.get_or_init(|| {
            let _render = render_test::lock();
            let dir =
                std::env::temp_dir().join(format!("ziral-card-regrab-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let mut app = shot::still("card-regrab", dir.clone(), 1);
            lit_plugin(&mut app);
            let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
            let probe = seen.clone();
            app.add_systems(
                Last,
                move |world: Res<Game>,
                      cameras: Query<(&CardCamera, &Camera)>,
                      board: Single<&Transform, With<IsDefaultUiCamera>>| {
                    let pins: Vec<&Camera> = cameras
                        .iter()
                        .filter(|(kind, _)| matches!(kind, CardCamera::Pin(_)))
                        .map(|(_, camera)| camera)
                        .collect();
                    assert!(pins.len() <= world.pinned().len());
                    let card = world.pinned().first().and_then(|card| {
                        let (_, camera) = cameras
                            .iter()
                            .find(|(kind, _)| **kind == CardCamera::Pin(card.id))?;
                        Some((card.clone(), camera.viewport.clone()?))
                    });
                    probe.lock().unwrap().push(Shown {
                        card,
                        board: board.translation,
                    });
                },
            );
            assert_eq!(app.run(), bevy::app::AppExit::Success);
            std::fs::remove_dir_all(&dir).unwrap();
            let frames = seen.lock().unwrap().clone();
            assert!(frames.iter().filter(|shown| shown.card.is_some()).count() > 60);
            frames
        })
    }

    #[test]
    fn a_pinned_card_camera_frames_the_card_at_its_size_on_screen_through_the_wheel() {
        let size = card_size(Machine::Glyph(GlyphKind::Bonder).into());
        let mut largest = 1.0f32;
        for (frame, shown) in regrab_frames().iter().enumerate() {
            let Some((card, camera)) = shown.card.as_ref() else {
                continue;
            };
            let board = Viewport {
                cam: shown.board.truncate(),
                size: Vec2::new(1280.0, 720.0),
                scale: MICRO_SCALE,
            };
            let (at, _) = card.screen_rect(&board);
            assert_eq!(
                camera.physical_position,
                at.round().as_uvec2(),
                "frame {frame}: {card:?} {:?}",
                shown.board
            );
            let min = at.max(Vec2::ZERO).round();
            let max = (at + size * card.scale)
                .min(Vec2::new(1280.0, 720.0))
                .round();
            assert_eq!(camera.physical_size, (max - min).max(Vec2::ONE).as_uvec2());
            largest = largest.max(card.scale);
        }
        assert!(largest > 2.0, "{largest}");
    }

    #[test]
    fn a_right_drag_begun_on_a_pinned_card_moves_the_card_and_leaves_the_board_camera() {
        let frames = regrab_frames();
        let board = frames[0].board;
        assert!(
            frames.iter().all(|shown| shown.board == board),
            "{:?}",
            frames.iter().map(|shown| shown.board).collect::<Vec<_>>()
        );
        let cards: Vec<&Pinned> = frames
            .iter()
            .filter_map(|shown| shown.card.as_ref().map(|(card, _)| card))
            .collect();
        let last = cards[cards.len() - 1];
        let grown = cards.iter().find(|card| card.scale == last.scale).unwrap();
        let moved = last.anchor - grown.anchor;
        let screen = Vec2::splat(20.0) + shot::scenes::REGRAB_STEP * 10.0;
        let expected = Vec2::new(screen.x, -screen.y) * MICRO_SCALE;
        assert!((moved - expected).abs().max_element() < 1e-3, "{moved}");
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

    #[test]
    fn hover_and_pinned_cards_share_the_clay_surface_and_a_pin_has_no_corner_handle() {
        let _render = render_test::lock();
        let dir = std::env::temp_dir().join(format!("ziral-card-handle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = shot::still("cards", dir.clone(), 1);
        lit_plugin(&mut app);
        let seen = std::sync::Arc::new(std::sync::Mutex::new(None));
        let probe = seen.clone();
        app.add_systems(
            Last,
            move |cards: Query<Option<&Children>, With<PinnedCard>>,
                  kiln: Res<Kiln>,
                  materials: Res<Assets<ColorMaterial>>| {
                if !cards.is_empty() {
                    let color = materials.get(&kiln.card[0]).unwrap().color;
                    *probe.lock().unwrap() = Some((
                        color == Glaze::Clay.color(),
                        cards.iter().all(|children| children.is_none()),
                    ));
                }
            },
        );
        assert_eq!(app.run(), bevy::app::AppExit::Success);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(*seen.lock().unwrap(), Some((true, true)));
    }

    #[test]
    fn an_atom_drag_at_ghost_n_is_refused_and_both_frames_are_unchanged_while_the_step_keys_wait() {
        let mut w = paused(6);
        let ghost0 = w.sim.clone();
        let ghost6 = w.shown().clone();
        let carried = ghost6
            .atoms
            .iter()
            .flatten()
            .map(|a| a.pos)
            .find(|c| ghost0.atom_at(*c).is_none())
            .unwrap();
        let id = Id::Atom(ghost6.atom_at(carried).unwrap());
        w.pick(Vec::new());
        w.finish_motion();
        lift_at(&mut w, carried);
        assert!(matches!(held(&w).2, Back::Pick { pick, .. } if pick == [id]));
        assert_eq!(w.sim, ghost0);
        assert_eq!(w.shown().atom_at(carried), None);
        for key in [KeyCode::KeyS, KeyCode::KeyG, KeyCode::Space] {
            w.edit().key(key, false);
        }
        assert_eq!(w.view().ghosts(), 6);
        w.set_pointer(Some(px(Hex::new(5, 5))));
        w.edit().release(Some(Hex::new(5, 5)));
        assert_eq!(w.sim, ghost0);
        assert_eq!(*w.shown(), ghost6);
        assert_eq!(*w.focus(), picked(&[id]));
    }

    fn played(name: &str, frames: u32) -> World {
        let (world, _, script, warm) = shot::scenes::scene(name, 0);
        let mut w = Game::from_world(world);
        let mut gestures = Gestures::default();
        let mut viewport = Viewport {
            cam: px(FOCUS),
            size: Vec2::new(1280.0, 720.0),
            scale: MICRO_SCALE,
        };
        for frame in 1..=frames {
            w.elapse(1.0 / 60.0);
            if w.running() && w.since() >= w.period() {
                w.restart_motion();
                w.edit().step();
            }
            for (at, act) in &script {
                if *at != frame {
                    continue;
                }
                let Some(action) = act.perform(&mut w, &viewport, &mut gestures) else {
                    continue;
                };
                use shot::scenes::WindowAct;
                match action {
                    WindowAct::Down(key) => w.overworld.edit().key(key, false),
                    WindowAct::PanBoard(delta) => viewport.cam += delta,
                    WindowAct::ZoomBoard(notches) => viewport.scroll(viewport.size / 2.0, notches),
                    WindowAct::Up(_)
                    | WindowAct::CursorOnCard(_, _)
                    | WindowAct::Nudge(_)
                    | WindowAct::Mouse(_, _) => {}
                    WindowAct::PressInventory(_) | WindowAct::EndCard => {
                        panic!("inventory interaction requires a window")
                    }
                }
            }
            if frame == warm {
                w.set_running(true);
                w.restart_motion();
            }
        }
        w.overworld
    }

    #[test]
    fn the_hand_scene_crafts_one_arm_by_hand_with_no_arm_on_the_board() {
        let w = played("hand", 300);
        assert!(w.sim.arms.is_empty());
        assert_eq!(count(&w, Machine::Arm(ArmLength::One)), 1, "{:?}", w.sim);
        assert_eq!(*w.focus(), None);
        assert!(atoms(&w).is_empty());
    }

    #[test]
    fn the_craft_scene_crafts_the_first_bonder_by_hand_from_the_t0_board_then_places_it() {
        let bonder = Machine::Glyph(GlyphKind::Bonder);
        let w = played("craft", 189);
        assert_eq!(count(&w, bonder), 1, "{:?}", w.sim);
        assert_eq!(w.sim.glyphs.len(), 3);
        let w = played("craft", 240);
        assert_eq!(count(&w, bonder), 0);
        assert_eq!(w.sim.glyphs[3].unwrap().kind, GlyphKind::Bonder);
        assert_eq!(w.sim.glyphs[3].unwrap().at, Hex::new(-2, -3));
    }

    #[test]
    fn g_steps_forward_with_empty_or_full_inventory_without_changing_it() {
        for full in [false, true] {
            let mut w = paused(0);
            w.sim.inventory = sim::Inventory::EMPTY;
            if full {
                w.sim.fill_inventory();
            }
            let inventory = w.sim.inventory;
            for _ in 0..8 {
                w.edit().key(KeyCode::KeyG, false);
            }
            assert_eq!(w.view().ghosts(), 8);
            assert_eq!(w.sim.inventory, inventory);
            assert_eq!(*w.shown(), w.sim.replay(8));
        }
    }

    #[test]
    fn s_steps_back_with_empty_or_full_inventory_without_changing_it() {
        for full in [false, true] {
            let mut w = paused(0);
            w.edit().resim(8);
            w.sim.inventory = sim::Inventory::EMPTY;
            if full {
                w.sim.fill_inventory();
            }
            let inventory = w.sim.inventory;
            for expected in (0..8).rev() {
                w.edit().key(KeyCode::KeyS, false);
                assert_eq!(w.view().ghosts(), expected);
            }
            w.edit().key(KeyCode::KeyS, false);
            assert_eq!(w.view().ghosts(), 0);
            assert_eq!(w.sim.inventory, inventory);
        }
    }

    #[test]
    fn a_refused_insert_at_ghost_n_leaves_ghost0_and_the_ghost_as_they_were() {
        let mut w = paused(2);
        w.sim.inventory = sim::Inventory::EMPTY;
        let (ghost0, ghost2) = (w.sim.clone(), w.shown().clone());
        w.edit().focus_tape(0);
        w.edit().key(KeyCode::KeyF, false);
        assert_eq!((&w.sim, w.shown()), (&ghost0, &ghost2));
        stocked(&mut w, Item::Token(Instr::Grab), 1);
        w.edit().key(KeyCode::KeyF, false);
        assert_eq!(count(&w, Item::Token(Instr::Grab)), 0);
        assert_eq!(*w.shown(), w.sim.replay(2));
        assert_ne!(*w.shown(), ghost2);
    }

    #[test]
    fn the_refusal_line_shows_each_shortfall_as_beads_and_writes_nothing() {
        let _render = render_test::lock();
        let (mut w, text) = copied();
        for item in [SECOND, ARM, GRAB] {
            stocked(&mut w, item, 1);
        }
        pasted(&mut w, &text, Hex::new(0, 6));
        assert_eq!(
            w.refused().as_ref().map(|r| r.short.clone()),
            Some(vec![short(BONDER, 0, 1), short(GRAB, 1, 2)])
        );
        let dir = std::env::temp_dir().join(format!("ziral-refusal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut app = shot::still("wide", dir.clone(), 1);
        lit_plugin(&mut app);
        app.insert_resource(Game::from_world(w));
        let seen = std::sync::Arc::new(std::sync::Mutex::new((0, 0, Vec::new())));
        let probe = seen.clone();
        app.add_systems(
            Last,
            move |texts: Query<&Text>,
                  line: Single<&Children, With<Refusal>>,
                  rows: Query<&Children>,
                  borders: Query<&BorderColor>| {
                let beads = line
                    .iter()
                    .filter_map(|child| rows.get(child).ok())
                    .map(|row| {
                        let mut children = row.iter();
                        let stock = children.next().unwrap();
                        assert_eq!(children.next(), None);
                        let rings = rows.get(stock).unwrap();
                        let filled = rings
                            .iter()
                            .filter(|ring| {
                                borders
                                    .get(*ring)
                                    .is_ok_and(|border| *border == BorderColor::all(IVORY))
                            })
                            .count();
                        (filled, rings.len())
                    })
                    .collect::<Vec<_>>();
                let written = line
                    .iter()
                    .flat_map(|child| {
                        std::iter::once(child).chain(rows.get(child).into_iter().flatten().copied())
                    })
                    .filter(|e| texts.get(*e).is_ok())
                    .count();
                *probe.lock().unwrap() = (written, line.len(), beads);
            },
        );
        assert_eq!(app.run(), bevy::app::AppExit::Success);
        std::fs::remove_dir_all(&dir).unwrap();
        let (written, children, beads) = seen.lock().unwrap().clone();
        assert_eq!((written, children), (0, 4));
        assert_eq!(beads, vec![(0, 1), (1, 2)]);
    }

    #[test]
    fn the_refuse_scene_refuses_its_first_paste_and_pays_for_its_second_after_a_delete() {
        let w = played("refuse", 120);
        assert_eq!(
            w.sim.glyphs,
            vec![Some(bonder(Hex::new(-2, 0), Direction::East))]
        );
        assert_eq!(w.sim.arms.len(), 1);
        assert_eq!((count(&w, ARM), count(&w, GRAB)), (1, 1));
        assert_eq!(
            *w.refused(),
            Some(Refused {
                at: Hex::new(2, -4),
                short: vec![short(BONDER, 0, 1)],
            })
        );
        let w = played("refuse", 160);
        assert_eq!(*w.refused(), None);
        let w = played("refuse", 200);
        assert_eq!(w.sim.glyphs, vec![None]);
        assert_eq!(count(&w, BONDER), 1);
        let w = played("refuse", 240);
        assert_eq!(*w.refused(), None);
        assert_eq!(
            w.sim.glyphs,
            vec![Some(bonder(Hex::new(2, -1), Direction::SouthWest))]
        );
        assert_eq!(w.sim.arms.len(), 2);
        assert_eq!(w.sim.arms[1].tape, vec![Instr::Grab]);
        assert_eq!(
            (count(&w, BONDER), count(&w, ARM), count(&w, GRAB)),
            (0, 0, 0)
        );
    }

    #[test]
    fn every_card_fits_between_its_slot_and_the_next() {
        for item in palette().map(card_item) {
            assert!(card_size(item).x < CARD_PITCH, "{item:?}");
        }
    }
}
