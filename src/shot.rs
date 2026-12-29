//! Fixed-step capture, sound proofs and scripted input.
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
            .disable::<bevy::audio::AudioPlugin>()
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
