#[cfg(not(target_arch = "wasm32"))]
mod analysis;
mod bench;
mod gallery;
mod input;
mod persist;
#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
mod reload;
mod session;
mod sound;

use ziral_sim::{form, sim};
use ziral_ui::*;
use ziral_visual::*;
use ziral_world::*;

use bevy::prelude::*;
use bevy::ui::IsDefaultUiCamera;
use bevy::window::PrimaryWindow;
use form::Fragment;
use input::{Controls, edit, hover, view};
use sim::{
    Arm, ArmLength, DIRS, Direction, Glyph, GlyphKind, Hex, Instr, Item, Machine, ORIGIN, Sim,
};
use ziral_editor::{
    card::card_item,
    edit::ClipboardRequest,
    game::{Crossing, Game, PortalView, World, WorldAccess},
    geometry::{MICRO_SCALE, Viewport, hex_at, px},
    gesture::Gestures,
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
mod shot;

#[cfg(test)]
mod tests;
