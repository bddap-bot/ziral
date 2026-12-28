#[cfg(not(target_arch = "wasm32"))]
mod analysis;
mod bench;
mod gallery;
mod look;
#[cfg(not(target_arch = "wasm32"))]
mod paint;
mod particles;
mod persist;
mod rig;
mod session;
mod sound;

use ziral_sim::{form, sim};

use bevy::asset::RenderAssetUsages;
use bevy::camera::visibility::RenderLayers;
use bevy::camera::{RenderTarget, ScalingMode};
use bevy::color::{Alpha, Mix};
use bevy::image::Image;
use bevy::input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit};
use bevy::math::Affine2;
use bevy::mesh::MeshVertexBufferLayoutRef;
use bevy::mesh::{Indices, PrimitiveTopology};
use bevy::prelude::*;
use bevy::render::render_resource::TextureFormat;
use bevy::render::render_resource::{
    AsBindGroup, ColorWrites, RenderPipelineDescriptor, SpecializedMeshPipelineError,
};
use bevy::shader::ShaderRef;
use bevy::sprite_render::{AlphaMode2d, Material2d, Material2dKey, Material2dPlugin};
use bevy::ui::IsDefaultUiCamera;
use bevy::window::{CursorLeft, PrimaryWindow};
use form::{Form, Fragment, recipes};
use look::{Finish, Glaze, Look, MANUAL, MachineMark, Shape, Skin};
use sim::{
    Arm, ArmLength, BondKind, DIRS, Glyph, GlyphKind, Hex, Id, Instr, Item, Machine, ORIGIN, Short,
    Sim, Spin, Stall, fixture,
};
use ziral_editor::card::{
    CARD_BORDER_PX, CARD_PAD, ItemTarget, Play, SYMBOL_PX, card_item, card_size, layout, palette,
    picture_side, playfield, recipe_center,
};
use ziral_editor::edit::{
    CardDrag, ClipboardRequest, DRAG_PX, Focus, Pose, Press, Refused, TurnTarget, fresh,
};
use ziral_editor::game::{Game, Location, PortalView, World, WorldAccess};
use ziral_editor::geometry::{
    ATOM_RADIUS, HEX, MICRO_SCALE, OPENING, Opening, Quad, Viewport, aperture, hex_at, px, quad,
    zoomed,
};
use ziral_editor::keys::KEYS;
use ziral_editor::motion::{Frame, RING_CLOSED, RING_OPEN, TICK_MS, phase};
use ziral_editor::{edit, geometry, save};

const FOCUS: Hex = Hex::new(0, -1);
const MAX_GRID_CELLS: f32 = 6000.0;
const STRIP_ROWS: usize = 8;
const LINE_PX: f32 = 3.0;
const MANUAL_PX: f32 = 1024.0;
const MANUAL_SYMBOL_PX: f32 = 128.0;
const CURSOR_PX: f32 = 2.0;
const PALETTE_PX: f32 = 48.0;
const MARK_PX: f32 = 6.0;
const TALLY_PX: f32 = 26.0;
const PIP_RING_PX: f32 = 2.75;
const PALETTE_GAP_PX: f32 = 8.0;
const PALETTE_ROW_GAP_PX: f32 = 6.0;
const PALETTE_ROW_PAD_X: f32 = 8.0;
const BORDER_PX: f32 = 1.0;
const PALETTE_WIDTH: f32 = 3.0
    * (PALETTE_PX + PALETTE_ROW_GAP_PX + TALLY_PX + 2.0 * (PALETTE_ROW_PAD_X + BORDER_PX))
    + 2.0 * PALETTE_GAP_PX;
const CARD: RenderLayers = RenderLayers::layer(1);
const ATOMS: RenderLayers = RenderLayers::layer(2);
const CARD_PITCH: f32 = 1024.0;
const HOVER_SLOT: usize = 0;
const INVENTORY_TOKEN: &str = "5J7bZuSjtiUSsQg-OdG3iiu3";

fn atom_index(kind: sim::AtomKind) -> usize {
    sim::AtomKind::ALL
        .iter()
        .position(|other| *other == kind)
        .unwrap()
}

fn atom_rect(kind: sim::AtomKind) -> Rect {
    let min = Vec2::new(atom_index(kind) as f32 * PALETTE_PX, 0.0);
    Rect::from_corners(min, min + Vec2::splat(PALETTE_PX))
}

fn atom_at(kind: sim::AtomKind) -> Vec2 {
    atom_rect(kind).center() - Vec2::new(sim::AtomKind::ALL.len() as f32, 1.0) * PALETTE_PX / 2.0
}

#[cfg(test)]
mod render_test;

fn brass(lift: f32) -> Color {
    Glaze::Brass.color().mix(&Glaze::Clay.color(), lift)
}

fn strip(lit: bool) -> Color {
    if lit { brass(0.3) } else { brass(0.0) }
}

const IVORY: Color = Glaze::Ivory.color();

#[derive(Clone, Copy, Component)]
struct PaletteRow(Item);

const MANUAL_SLOTS: [(Instr, f32, f32); 13] = [
    (Instr::Grab, 96.0, 64.0),
    (Instr::Drop, 544.0, 64.0),
    (Instr::Rot(Spin::Ccw), 96.0, 200.0),
    (Instr::Rot(Spin::Cw), 544.0, 200.0),
    (Instr::Pivot(Spin::Ccw), 96.0, 336.0),
    (Instr::Pivot(Spin::Cw), 544.0, 336.0),
    (Instr::Wait, 96.0, 472.0),
    (Instr::Move(5), 96.0, 608.0),
    (Instr::Move(4), 544.0, 608.0),
    (Instr::Move(0), 96.0, 744.0),
    (Instr::Move(3), 544.0, 744.0),
    (Instr::Move(1), 96.0, 880.0),
    (Instr::Move(2), 544.0, 880.0),
];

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

#[derive(Clone, Copy, Component)]
enum SaveAction {
    Export,
    Import,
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
        world.clipboard = None;
        return;
    }
    if let Some(request) = world.clipboard.take() {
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
    world.refill();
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

fn corners(center: Vec2, size: f32) -> [Vec2; 7] {
    std::array::from_fn(|k| {
        let a = (30.0 + 60.0 * k as f32).to_radians();
        center + size * Vec2::new(a.cos(), a.sin())
    })
}

fn footprint_edges(cells: &[Hex]) -> Vec<[Vec2; 2]> {
    cells
        .iter()
        .flat_map(|cell| {
            DIRS.iter().filter_map(move |dir| {
                if cells.contains(&(*cell + *dir)) {
                    return None;
                }
                let normal = px(*dir).normalize();
                let tangent = Vec2::new(-normal.y, normal.x);
                let center = px(*cell) + px(*dir) / 2.0;
                Some([center - tangent * HEX / 2.0, center + tangent * HEX / 2.0])
            })
        })
        .collect()
}

fn window_viewport(
    window: &Window,
    transform: &Transform,
    projection: &Projection,
) -> Option<Viewport> {
    viewport(window.size(), transform, projection)
}

fn viewport(size: Vec2, transform: &Transform, projection: &Projection) -> Option<Viewport> {
    let Projection::Orthographic(ortho) = projection else {
        return None;
    };
    Some(Viewport {
        cam: transform.translation.truncate(),
        size,
        scale: ortho.scale,
    })
}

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
        .add_systems(Startup, (listen_fragment, fire_kiln, spawn_ui).chain())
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
                tapes,
                tally,
                refusal,
                board,
                draw,
                card,
                manual,
                render_instruction_symbols,
            )
                .chain(),
        );
    app
}

#[derive(Clone, Copy, Component, PartialEq, Eq)]
enum CardCamera {
    Hover,
    Pin(u64),
}

struct Placement {
    kind: CardCamera,
    item: Item,
    at: Vec2,
    scale: f32,
    order: isize,
}

impl Placement {
    fn aim(
        &self,
        (target, factor): (UVec2, f32),
        (camera, projection, transform): (&mut Camera, &mut Projection, &mut Transform),
    ) {
        let size = card_size(self.item);
        let window = target.as_vec2() / factor;
        let min = self.at.max(Vec2::ZERO);
        let max = (self.at + size * self.scale).min(window);
        let physical_min = (min * factor).round();
        let physical_max = (max * factor).round().min(target.as_vec2());
        if physical_min.cmpge(physical_max).any() {
            camera.is_active = false;
            camera.viewport = None;
            return;
        }
        camera.viewport = Some(bevy::camera::Viewport {
            physical_position: physical_min.as_uvec2(),
            physical_size: (physical_max - physical_min).as_uvec2(),
            ..default()
        });
        camera.order = self.order;
        camera.is_active = true;
        let visible = (max - min) / self.scale;
        *projection = Projection::Orthographic(OrthographicProjection {
            scaling_mode: ScalingMode::Fixed {
                width: visible.x,
                height: visible.y,
            },
            ..OrthographicProjection::default_2d()
        });
        let slot = match self.kind {
            CardCamera::Hover => HOVER_SLOT,
            CardCamera::Pin(_) => card_slot(self.item),
        };
        let from = (min - self.at) / self.scale;
        let to = (max - self.at) / self.scale;
        let offset = Vec2::new(
            (from.x + to.x - size.x) / 2.0,
            (size.y - from.y - to.y) / 2.0,
        );
        transform.translation = (card_slot_at(slot) + offset).extend(0.0);
    }
}

fn card_camera(kind: CardCamera, target: RenderTarget) -> impl Bundle {
    (
        kind,
        Camera2d,
        Camera {
            is_active: false,
            clear_color: ClearColorConfig::None,
            ..default()
        },
        target,
        CARD,
    )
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
    let tick = world.score.take();
    let cue = world.cue.take();
    let actions = std::mem::take(&mut world.actions);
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
        let machine = Machine::Glyph(if entering {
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

fn spawn_camera(mut commands: Commands) {
    let mut projection = OrthographicProjection::default_2d();
    projection.scale = MICRO_SCALE;
    commands.spawn((
        Camera2d,
        IsDefaultUiCamera,
        Projection::Orthographic(projection),
        Transform::from_translation(px(FOCUS).extend(0.0)),
    ));
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct TapeLine {
    arm: usize,
    tape: Vec<Instr>,
    pc: usize,
    cursor: Option<usize>,
}

#[derive(Component)]
struct TapeRow {
    slot: usize,
    line: Option<TapeLine>,
}

impl TapeRow {
    fn arm(&self) -> Option<usize> {
        self.line.as_ref().map(|l| l.arm)
    }
}

fn button(node: Node) -> impl Bundle {
    (Button, plate(node))
}

fn plate(node: Node) -> impl Bundle {
    (
        Node {
            border: UiRect::all(Val::Px(BORDER_PX)),
            ..node
        },
        BorderColor::all(brass(0.5)),
        BackgroundColor(strip(false)),
    )
}
fn row(gap: f32) -> Node {
    Node {
        align_items: AlignItems::Center,
        column_gap: Val::Px(gap),
        ..default()
    }
}

fn picture(entry: &mut ChildSpawnerCommands, kiln: &Kiln, item: Item) {
    let (square, field) = picture_square(item);
    match item {
        Item::Machine(machine) => {
            let skin = look::machine(machine).skin;
            entry.spawn((ImageNode::new(kiln.image(skin)), square, field));
        }
        Item::Atom(kind) => {
            entry.spawn((kiln.atom(kind), square, field));
        }
        Item::Token(instr) => {
            entry.spawn((InstructionSymbol::Ui(instr), square, field));
        }
    }
}

fn picture_square(item: Item) -> (Node, BackgroundColor) {
    let (side, field) = match item {
        Item::Machine(_) => (PALETTE_PX + 2.0 * PALETTE_ROW_PAD_X, brass(0.7)),
        Item::Atom(_) => (PALETTE_PX, Glaze::Ivory.color()),
        Item::Token(_) => (SYMBOL_PX, Color::NONE),
    };
    (
        Node {
            width: Val::Px(side),
            height: Val::Px(side),
            justify_content: JustifyContent::Center,
            align_items: AlignItems::Center,
            border_radius: BorderRadius::MAX,
            ..default()
        },
        BackgroundColor(field),
    )
}

#[derive(Component)]
struct Refusal {
    shown: Option<Refused>,
}

fn refusal(
    mut commands: Commands,
    kiln: Res<Kiln>,
    world: Res<Game>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Transform, &Projection), With<IsDefaultUiCamera>>,
    line: Single<(Entity, &mut Refusal, &mut Node, &mut Visibility)>,
) {
    let (entity, mut line, mut node, mut vis) = line.into_inner();
    let (transform, projection) = camera.into_inner();
    let Some(viewport) = window_viewport(&window, transform, projection) else {
        return;
    };
    let Some(refused) = &world.refused else {
        *vis = Visibility::Hidden;
        return;
    };
    *vis = Visibility::Inherited;
    let at = viewport.screen(px(refused.at)) + Vec2::splat(HEX / viewport.scale);
    node.left = Val::Px(at.x);
    node.top = Val::Px(at.y);
    if line.shown.as_ref() == Some(refused) {
        return;
    }
    line.shown = Some(refused.clone());
    commands
        .entity(entity)
        .despawn_children()
        .with_children(|line| {
            for short in &refused.short {
                picture(line, &kiln, short.item);
                line.spawn(row(2.0))
                    .with_children(|marks| stock(marks, short.have, short.need));
            }
        });
}

#[derive(Clone, Copy, Component, PartialEq, Eq)]
enum InstructionSymbol {
    Ui(Instr),
    Card(Instr),
}

impl InstructionSymbol {
    fn instr(self) -> Instr {
        match self {
            InstructionSymbol::Ui(instr) | InstructionSymbol::Card(instr) => instr,
        }
    }
}

fn render_instruction_symbols(
    mut commands: Commands,
    kiln: Res<Kiln>,
    symbols: Query<(Entity, &InstructionSymbol), Changed<InstructionSymbol>>,
) {
    for (entity, symbol) in &symbols {
        let skin = look::symbol(symbol.instr());
        match symbol {
            InstructionSymbol::Ui(_) => {
                commands
                    .entity(entity)
                    .insert(ImageNode::new(kiln.image(skin)));
            }
            InstructionSymbol::Card(_) => {
                commands.entity(entity).insert((
                    Mesh2d(kiln.bar.clone()),
                    MeshMaterial2d(kiln.skin(skin).clone()),
                ));
            }
        }
    }
}

#[derive(Component)]
struct Manual;

fn manual(keys: Res<ButtonInput<KeyCode>>, mut page: Single<&mut Node, With<Manual>>) {
    let display = if keys.pressed(KeyCode::Tab) {
        Display::Flex
    } else {
        Display::None
    };
    if page.display != display {
        page.display = display;
    }
}

#[derive(Component)]
struct Marks(u64);

fn mark(row: &mut ChildSpawnerCommands, px: f32, gap: f32) {
    row.spawn((
        Node {
            width: Val::Px(px),
            height: Val::Px(px),
            margin: UiRect::left(Val::Px(gap)),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::MAX,
            ..default()
        },
        BackgroundColor(IVORY),
        BorderColor::all(IVORY),
    ));
}

#[derive(Component)]
struct PipStock;

#[derive(Component)]
struct PipRing;

#[derive(Component)]
struct PipArc;

fn ring(parent: &mut ChildSpawnerCommands, k: u32, fill: f32) {
    let (diameter, inset, points, lit) = ring_geometry(k, fill);
    parent.spawn((
        Node {
            position_type: PositionType::Absolute,
            left: Val::Px(inset),
            top: Val::Px(inset),
            width: Val::Px(diameter),
            height: Val::Px(diameter),
            border: UiRect::all(Val::Px(1.0)),
            border_radius: BorderRadius::MAX,
            ..default()
        },
        BorderColor::all(if fill == 1.0 { IVORY } else { brass(0.5) }),
        PipRing,
    ));
    if fill <= 0.0 || fill == 1.0 {
        return;
    }
    let radius = (diameter - 1.0) / 2.0;
    for point in 0..lit {
        let angle =
            std::f32::consts::TAU * point as f32 / points as f32 - std::f32::consts::FRAC_PI_2;
        let dot = 1.0;
        parent.spawn((
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(TALLY_PX / 2.0 + radius * angle.cos() - dot / 2.0),
                top: Val::Px(TALLY_PX / 2.0 + radius * angle.sin() - dot / 2.0),
                width: Val::Px(dot),
                height: Val::Px(dot),
                border_radius: BorderRadius::MAX,
                ..default()
            },
            BackgroundColor(IVORY),
            PipArc,
        ));
    }
}

fn ring_geometry(k: u32, fill: f32) -> (f32, f32, u32, u32) {
    let diameter = PIP_RING_PX * (k + 1) as f32;
    let inset = (TALLY_PX - diameter) / 2.0;
    let points = (std::f32::consts::PI * diameter).ceil() as u32;
    let lit = (points as f32 * fill).round() as u32;
    (diameter, inset, points, lit)
}

fn cursor() -> impl Bundle {
    (
        Node {
            width: Val::Px(CURSOR_PX),
            height: Val::Px(SYMBOL_PX + 2.0 * CURSOR_PX),
            ..default()
        },
        BackgroundColor(IVORY),
    )
}

#[derive(Component)]
struct Palette;

#[derive(Component)]
struct Tally {
    item: Item,
    shown: Option<(u32, u32)>,
}

fn tally(
    mut commands: Commands,
    world: Res<Game>,
    mut rows: Query<(Entity, &mut Tally, &mut Node), Without<PaletteRow>>,
    mut palette_rows: Query<(&PaletteRow, &mut Node)>,
) {
    for (row, mut node) in &mut palette_rows {
        node.display = if !world.inside() || world.view().available(row.0) {
            Display::Flex
        } else {
            Display::None
        };
    }
    for (entity, mut tally, mut node) in &mut rows {
        node.display = if world.inside() {
            Display::None
        } else {
            Display::Flex
        };
        let inventory = &world.sim().inventory;
        let Some(count) = inventory.count(tally.item) else {
            continue;
        };
        let cap = if world.palette_hover == Some(tally.item) {
            inventory.cap(tally.item).unwrap_or(0)
        } else {
            0
        };
        if tally.shown == Some((count, cap)) {
            continue;
        }
        tally.shown = Some((count, cap));
        commands
            .entity(entity)
            .despawn_children()
            .with_children(|row| stock(row, count, cap));
    }
}

fn stock(row: &mut ChildSpawnerCommands, filled: u32, upto: u32) {
    let cap = filled.max(upto).min(sim::MAX_CAP);
    let (full, fraction) = pips(filled, cap);
    let (cap_full, cap_fraction) = pips(cap, cap);
    let slots = cap_full + u32::from(cap_fraction > 0.0);
    row.spawn((
        PipStock,
        Node {
            width: Val::Px(TALLY_PX),
            height: Val::Px(TALLY_PX),
            ..default()
        },
    ))
    .with_children(|rings| {
        for k in 0..slots {
            let fill = if k < full {
                1.0
            } else if k == full {
                fraction
            } else {
                0.0
            };
            ring(rings, k, fill);
        }
    });
}

fn pips(count: u32, cap: u32) -> (u32, f32) {
    let count = count.min(cap);
    if count == 0 {
        return (0, 0.0);
    }
    let full = count.ilog2() + 1;
    let base = 1 << (full - 1);
    (full, (count - base) as f32 / base as f32)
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
        if item != world.palette_hover {
            session.send(&mut world, session::Input::Palette(item));
        }
    }
}

fn card_slot(item: Item) -> usize {
    HOVER_SLOT
        + 1
        + palette()
            .map(card_item)
            .position(|entry| entry == item)
            .unwrap()
}

fn card_slot_at(slot: usize) -> Vec2 {
    Vec2::new(slot as f32 * CARD_PITCH, 0.0)
}

#[derive(Clone, Copy, Component)]
struct PinnedCard(u64);

type CardCameras<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static CardCamera,
        &'static mut Camera,
        &'static mut Projection,
        &'static mut Transform,
    ),
>;

type BoardCamera<'w, 's> = Single<
    'w,
    's,
    (
        &'static Camera,
        &'static RenderTarget,
        &'static Transform,
        &'static Projection,
    ),
    (With<IsDefaultUiCamera>, Without<CardCamera>),
>;

type PinnedNodes<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PinnedCard,
        &'static mut Node,
        &'static mut BorderColor,
        &'static mut GlobalZIndex,
    ),
>;

fn card(
    mut commands: Commands,
    world: Res<Game>,
    board: BoardCamera,
    column: Single<(&ComputedNode, &UiGlobalTransform), With<Palette>>,
    mut cameras: CardCameras,
    mut nodes: PinnedNodes,
) {
    let (board, target, transform, projection) = board.into_inner();
    let (Some(physical), Some(factor)) = (
        board
            .physical_target_size()
            .filter(|size| size.cmpgt(UVec2::ZERO).all()),
        board.target_scaling_factor(),
    ) else {
        return;
    };
    let window = physical.as_vec2() / factor;
    let Some(viewport) = self::viewport(window, transform, projection) else {
        return;
    };
    let hover = world.hover.map(|item| {
        let (column, transform) = column.into_inner();
        let size = card_size(item);
        let top_left = (transform.translation - column.size() / 2.0) / factor;
        let scale = (window / size).min_element().min(1.0);
        let at = Vec2::new(top_left.x, top_left.y - CARD_PAD - size.y * scale)
            .clamp(Vec2::ZERO, (window - size * scale).max(Vec2::ZERO));
        Placement {
            kind: CardCamera::Hover,
            item,
            at,
            scale,
            order: 1,
        }
    });
    let pins: Vec<(u64, Placement)> = world
        .pinned
        .iter()
        .enumerate()
        .map(|(index, card)| {
            let focused = world.focus == Some(Focus::Card(card.id));
            let rank = if focused { world.pinned.len() } else { index };
            let (at, size) = card.screen_rect(&viewport);
            let placed = Placement {
                kind: CardCamera::Pin(card.id),
                item: card.item,
                at,
                scale: size.x / card_size(card.item).x,
                order: 2 + rank as isize,
            };
            (card.id, placed)
        })
        .collect();
    let placed_pin = |id: u64| pins.iter().find(|(pin, _)| *pin == id).map(|(_, p)| p);

    for (entity, kind, mut camera, mut projection, mut transform) in &mut cameras {
        let placed = match kind {
            CardCamera::Hover => hover.as_ref(),
            CardCamera::Pin(id) => placed_pin(*id),
        };
        match (placed, kind) {
            (Some(placed), _) => placed.aim(
                (physical, factor),
                (&mut camera, &mut projection, &mut transform),
            ),
            (None, CardCamera::Hover) => {
                camera.is_active = false;
                camera.viewport = None;
            }
            (None, CardCamera::Pin(_)) => commands.entity(entity).despawn(),
        }
    }
    if !cameras
        .iter()
        .any(|(_, kind, ..)| *kind == CardCamera::Hover)
    {
        commands.spawn(card_camera(CardCamera::Hover, target.clone()));
    }
    for (id, _) in &pins {
        if !cameras
            .iter()
            .any(|(_, kind, ..)| *kind == CardCamera::Pin(*id))
        {
            commands.spawn(card_camera(CardCamera::Pin(*id), target.clone()));
        }
        if !nodes.iter().any(|(_, shown, ..)| shown.0 == *id) {
            commands.spawn((
                PinnedCard(*id),
                Node {
                    position_type: PositionType::Absolute,
                    border: UiRect::all(Val::Px(CARD_BORDER_PX)),
                    ..default()
                },
                BorderColor::all(brass(0.5)),
                GlobalZIndex(2),
            ));
        }
    }
    for (entity, shown, mut node, mut border, mut z) in &mut nodes {
        let Some(placed) = placed_pin(shown.0) else {
            commands.entity(entity).despawn();
            continue;
        };
        let size = card_size(placed.item) * placed.scale;
        node.left = Val::Px(placed.at.x - CARD_BORDER_PX);
        node.top = Val::Px(placed.at.y - CARD_BORDER_PX);
        node.width = Val::Px(size.x + 2.0 * CARD_BORDER_PX);
        node.height = Val::Px(size.y + 2.0 * CARD_BORDER_PX);
        let focused = world.focus == Some(Focus::Card(shown.0));
        *border = BorderColor::all(if focused { IVORY } else { brass(0.5) });
        z.0 = if focused { 3 } else { 2 };
    }
}

fn spawn_ui(mut commands: Commands, kiln: Res<Kiln>) {
    commands
        .spawn((
            Manual,
            Node {
                position_type: PositionType::Absolute,
                left: Val::ZERO,
                right: Val::ZERO,
                top: Val::ZERO,
                bottom: Val::ZERO,
                display: Display::None,
                justify_content: JustifyContent::Center,
                align_items: AlignItems::Center,
                ..default()
            },
            GlobalZIndex(1),
        ))
        .with_children(|page| {
            page.spawn((
                ImageNode::new(kiln.image(MANUAL)),
                Node {
                    position_type: PositionType::Relative,
                    width: Val::VMin(92.0),
                    height: Val::VMin(92.0),
                    ..default()
                },
            ))
            .with_children(|manual| {
                for (instr, left, top) in MANUAL_SLOTS {
                    manual.spawn((
                        InstructionSymbol::Ui(instr),
                        Node {
                            position_type: PositionType::Absolute,
                            left: Val::Percent(100.0 * left / MANUAL_PX),
                            top: Val::Percent(100.0 * top / MANUAL_PX),
                            width: Val::Percent(100.0 * MANUAL_SYMBOL_PX / MANUAL_PX),
                            height: Val::Percent(100.0 * MANUAL_SYMBOL_PX / MANUAL_PX),
                            ..default()
                        },
                    ));
                }
            });
        });
    let (machines, consumables): (Vec<Item>, Vec<Item>) =
        palette().partition(|item| matches!(item, Item::Machine(_)));
    commands
        .spawn((
            Palette,
            Node {
                position_type: PositionType::Absolute,
                left: Val::Px(8.0),
                bottom: Val::Px(8.0),
                align_items: AlignItems::FlexEnd,
                ..row(PALETTE_GAP_PX)
            },
        ))
        .with_children(|palette| {
            let split = machines.len().div_ceil(2);
            for items in [&machines[..split], &machines[split..], &consumables[..]] {
                palette
                    .spawn(Node {
                        flex_direction: FlexDirection::Column,
                        row_gap: Val::Px(1.0),
                        ..default()
                    })
                    .with_children(|col| {
                        for &item in items {
                            col.spawn((
                                PaletteRow(item),
                                button(Node {
                                    padding: UiRect::axes(
                                        Val::Px(if matches!(item, Item::Machine(_)) {
                                            0.0
                                        } else {
                                            PALETTE_ROW_PAD_X
                                        }),
                                        Val::Px(2.0),
                                    ),
                                    ..row(PALETTE_ROW_GAP_PX)
                                }),
                            ))
                            .with_children(|entry| {
                                picture(entry, &kiln, item);
                                entry.spawn((
                                    Tally { item, shown: None },
                                    Node {
                                        width: Val::Px(TALLY_PX),
                                        ..default()
                                    },
                                ));
                            });
                        }
                    });
            }
        });
    commands.spawn((
        Refusal { shown: None },
        plate(Node {
            position_type: PositionType::Absolute,
            padding: UiRect::axes(Val::Px(8.0), Val::Px(2.0)),
            ..row(6.0)
        }),
        Visibility::Hidden,
        GlobalZIndex(1),
    ));
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            left: Val::Px(8.0),
            top: Val::Px(8.0),
            ..row(6.0)
        })
        .with_children(|row| {
            for (action, up) in [(SaveAction::Export, false), (SaveAction::Import, true)] {
                row.spawn((
                    action,
                    button(Node {
                        width: Val::Px(34.0),
                        height: Val::Px(34.0),
                        justify_content: JustifyContent::Center,
                        align_items: AlignItems::Center,
                        ..default()
                    }),
                ))
                .with_children(|button| save_icon(button, up));
            }
        });
    commands
        .spawn(Node {
            position_type: PositionType::Absolute,
            left: Val::Px(PALETTE_WIDTH + 16.0),
            right: Val::Px(8.0),
            bottom: Val::Px(8.0),
            flex_direction: FlexDirection::Column,
            row_gap: Val::Px(2.0),
            ..default()
        })
        .with_children(|col| {
            col.spawn((
                Marks(0),
                Node {
                    flex_wrap: FlexWrap::Wrap,
                    ..row(3.0)
                },
            ));
            for slot in 0..STRIP_ROWS {
                col.spawn((
                    TapeRow { slot, line: None },
                    button(Node {
                        padding: UiRect::axes(Val::Px(6.0), Val::Px(1.0)),
                        ..row(4.0)
                    }),
                    Visibility::Hidden,
                ));
            }
        });
}

fn save_icon(button: &mut ChildSpawnerCommands, up: bool) {
    let edge = if up { Val::Px(5.0) } else { Val::Auto };
    let opposite = if up { Val::Auto } else { Val::Px(5.0) };
    button
        .spawn(Node {
            position_type: PositionType::Relative,
            width: Val::Px(18.0),
            height: Val::Px(22.0),
            ..default()
        })
        .with_children(|icon| {
            icon.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(8.0),
                    top: edge,
                    bottom: opposite,
                    width: Val::Px(2.0),
                    height: Val::Px(12.0),
                    ..default()
                },
                BackgroundColor(IVORY),
            ));
            icon.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(4.0),
                    top: if up { Val::Px(5.0) } else { Val::Px(15.0) },
                    width: Val::Px(10.0),
                    height: Val::Px(2.0),
                    ..default()
                },
                BackgroundColor(IVORY),
            ));
            icon.spawn((
                Node {
                    position_type: PositionType::Absolute,
                    left: Val::Px(2.0),
                    bottom: Val::Px(1.0),
                    width: Val::Px(14.0),
                    height: Val::Px(5.0),
                    border: UiRect::axes(Val::Px(2.0), Val::Px(2.0)),
                    ..default()
                },
                BorderColor::all(IVORY),
            ));
        });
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

type ViewInput<'w> = (
    Res<'w, ButtonInput<MouseButton>>,
    Res<'w, AccumulatedMouseScroll>,
    Res<'w, AccumulatedMouseMotion>,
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
    let (buttons, scroll, motion) = input;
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
        let panel = world.palette_hover.is_some()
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
        && let Some(item) = world.palette_hover
        && notches.round() != 0.0
    {
        session.send(
            &mut world,
            session::Input::Cap(item, notches.round() as i32),
        );
    }
    if scroll.delta.y != 0.0
        && (session.replaying() || world.palette_hover.is_none())
        && let Some(c) = window.cursor_position()
    {
        let card = if !session.replaying()
            && let Some(id) = world.card_at(c, &viewport)
        {
            let pinned = world.pinned.iter().find(|card| card.id == id).unwrap();
            let scale = zoomed(pinned.scale, notches).clamp(0.05, 8.0);
            session.send(&mut world, session::Input::ScaleCard(id, scale));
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
        *right_pan = world.card_drag.is_none()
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
        let pan = Vec2::new(-motion.delta.x, motion.delta.y);
        transform.translation += (pan * ortho.scale).extend(0.0);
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
    fn update(&mut self, candidate: Option<(Item, Vec2, Vec2)>, now: f64) -> Option<Item> {
        if self.candidate != candidate {
            self.candidate = candidate;
            self.since = now;
        }
        candidate
            .filter(|_| now - self.since >= 0.8)
            .map(|(item, _, _)| item)
    }
}

fn edit(
    mut world: ResMut<Game>,
    mut session: ResMut<session::Session>,
    locals: (Local<Option<Vec2>>, Local<HoverPause>),
    input: (
        Res<ButtonInput<KeyCode>>,
        Res<ButtonInput<MouseButton>>,
        Res<Time>,
    ),
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Transform, &Projection), With<IsDefaultUiCamera>>,
    edit_ui: EditUi,
) {
    let (keys, buttons, time) = input;
    let (mut drag_start, mut hover_pause) = locals;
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
    let covered = screen.is_some_and(|point| world.card_at(point, &viewport).is_some());
    let physical = screen.map(|point| point * window.scale_factor());
    let inventory_at = physical
        .filter(|_| !covered && !keys.pressed(KeyCode::Tab))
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
    let over_ui = over_panel || covered || target.is_some();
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
    world.pointer = point;
    world.over_ui = over_ui;
    let at = point.map(hex_at);
    if buttons.get_just_pressed().next().is_some() {
        *drag_start = screen;
    }
    for button in buttons.get_just_pressed() {
        session.send(&mut world, session::Input::Button(*button, true));
    }
    for button in buttons.get_just_released() {
        session.send(&mut world, session::Input::Button(*button, false));
    }
    for key in keys.get_just_released() {
        session.send(&mut world, session::Input::KeyUp(*key));
    }

    for button in [MouseButton::Left, MouseButton::Right] {
        if buttons.just_pressed(button)
            && world.card_drag.is_none()
            && let Some(pointer) = screen
        {
            if let Some(target) = target {
                session.send(&mut world, target.press(viewport.world(pointer), button));
            } else if let Some(id) = world.card_at(pointer, &viewport) {
                session.send(
                    &mut world,
                    session::Input::Card(id, viewport.world(pointer), button),
                );
            }
        }
    }
    if buttons.just_pressed(MouseButton::Left) && target.is_none() && !covered {
        let pressed = ui.iter().find(|(_, _, i)| **i == Interaction::Pressed);
        if let Some((_, Some(row), _)) = pressed {
            if let Some(arm) = row.arm().filter(|a| *a < world.shown().arms.len()) {
                let cursor = world.shown().arms[arm].tape.len();
                session.send(&mut world, session::Input::Tape { arm, cursor });
            }
        } else if !over_ui && let (Some(c), Some(p)) = (screen, world.pointer) {
            *drag_start = Some(c);
            let frame = Frame::between(&world.prev, world.shown(), world.phase());
            let target = world.hit(p, &frame);
            session.send(&mut world, session::Input::Press { point: p, target });
        }
    }
    if (buttons.pressed(MouseButton::Left) || buttons.pressed(MouseButton::Right))
        && let Some(c) = screen
    {
        if world.card_drag.is_some() {
            let point = viewport.world(c);
            if !matches!(world.card_drag, Some(CardDrag::Move { moved: false, .. }) if *drag_start == screen)
            {
                session.send(&mut world, session::Input::MoveCard(point));
            }
        } else if drag_start.is_some_and(|start| start.distance(c) > DRAG_PX) {
            session.send(&mut world, session::Input::Drag);
            *drag_start = None;
        }
    }
    if world
        .card_drag
        .is_some_and(|drag| buttons.just_released(drag.button()))
    {
        if let Some(point) = point
            && !matches!(world.card_drag, Some(CardDrag::Move { moved: false, .. }) if *drag_start == screen)
        {
            session.send(&mut world, session::Input::MoveCard(point));
        }
        session.send(&mut world, session::Input::EndCard(over_panel));
    } else if buttons.just_released(MouseButton::Left) && world.card_drag.is_none() {
        let valid = !over_ui && screen.is_some();
        session.send(&mut world, session::Input::Release(at.filter(|_| valid)));
        *drag_start = None;
    }

    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let mut pressed: Vec<KeyCode> = keys.get_just_pressed().copied().collect();
    pressed.sort_unstable();
    for key in pressed {
        session.send(&mut world, session::Input::Key(key, shift));
    }
    let busy = force
        || buttons.get_pressed().next().is_some()
        || keys.get_pressed().next().is_some()
        || world.down.is_some()
        || world.holding()
        || world.card_drag.is_some();
    let candidate = screen
        .zip(point)
        .filter(|_| !busy && !over_ui)
        .and_then(|(screen, point)| {
            let frame = Frame::between(&world.prev, world.shown(), world.phase());
            world
                .target_item(point, &frame)
                .map(|item| (item, screen, point))
        });
    let paused = hover_pause.update(candidate, time.elapsed_secs_f64());
    let item = if busy {
        None
    } else {
        target.map(|target| target.item).or(paused)
    };
    if screen.is_some() && world.hover != item.map(card_item) {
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

fn tape_line(world: &impl WorldAccess, i: usize) -> TapeLine {
    let arm = &world.shown().arms[i];
    let cursor = match &world.focus {
        Some(Focus::Tape { arm, cursor }) if *arm == i => Some(*cursor),
        _ => None,
    };
    TapeLine {
        arm: i,
        tape: arm.tape.clone(),
        pc: if arm.tape.is_empty() {
            0
        } else {
            arm.pc % arm.tape.len()
        },
        cursor,
    }
}

fn tapes(
    mut commands: Commands,
    world: Res<Game>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Transform, &Projection), With<IsDefaultUiCamera>>,
    mut rows: Query<(Entity, &mut TapeRow, &mut Visibility, &mut BackgroundColor)>,
    marks: Single<(Entity, &mut Marks)>,
) {
    let (transform, projection) = camera.into_inner();
    let Some(viewport) = window_viewport(&window, transform, projection) else {
        return;
    };
    let (entity, mut marks) = marks.into_inner();
    if marks.0 != world.ghosts() {
        marks.0 = world.ghosts();
        commands
            .entity(entity)
            .despawn_children()
            .with_children(|strip| {
                for k in 0..marks.0 {
                    let gap = if k > 0 && k.is_multiple_of(5) {
                        MARK_PX
                    } else {
                        0.0
                    };
                    mark(strip, MARK_PX, gap);
                }
            });
    }
    let listed: Vec<usize> = world
        .shown()
        .arms
        .iter()
        .enumerate()
        .filter(|(_, a)| viewport.shows(px(a.pivot)))
        .map(|(i, _)| i)
        .take(STRIP_ROWS)
        .collect();
    for (entity, mut row, mut vis, mut bg) in &mut rows {
        let Some(arm) = listed.get(row.slot).copied() else {
            *vis = Visibility::Hidden;
            row.line = None;
            continue;
        };
        *vis = Visibility::Inherited;
        bg.0 = strip(world.picks(Id::Arm(arm)));
        let line = tape_line(&*world, arm);
        if row.line.as_ref() == Some(&line) {
            continue;
        }
        commands
            .entity(entity)
            .despawn_children()
            .with_children(|strip| {
                for (k, instr) in line.tape.iter().enumerate() {
                    if line.cursor == Some(k) {
                        strip.spawn(cursor());
                    }
                    strip.spawn((
                        InstructionSymbol::Ui(*instr),
                        Node {
                            width: Val::Px(SYMBOL_PX),
                            height: Val::Px(SYMBOL_PX),
                            ..default()
                        },
                        Outline {
                            width: Val::Px(CURSOR_PX),
                            offset: Val::ZERO,
                            color: if k == line.pc { IVORY } else { Color::NONE },
                        },
                    ));
                }
                if line.cursor.is_some_and(|c| c >= line.tape.len()) {
                    strip.spawn(cursor());
                }
            });
        row.line = Some(line);
    }
}

#[derive(Component)]
struct Fill;

#[derive(Component)]
enum Board {
    Cell(Hex),
    Slab,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tiling {
    Cells { r0: i32, r1: i32, x0: i32, x1: i32 },
    Slab(IVec2, IVec2),
}

impl Tiling {
    fn cover(lo: Vec2, hi: Vec2) -> Tiling {
        let (col, row) = (HEX * 3f32.sqrt(), HEX * 1.5);
        Tiling::Cells {
            r0: (lo.y / row).floor() as i32 - 1,
            r1: (hi.y / row).ceil() as i32 + 1,
            x0: (lo.x / col).floor() as i32,
            x1: (hi.x / col).ceil() as i32,
        }
    }

    fn columns(r: i32, x0: i32, x1: i32) -> std::ops::RangeInclusive<i32> {
        x0 - r.div_euclid(2) - 2..=x1 - r.div_euclid(2) + 2
    }

    fn contains(self, h: Hex) -> bool {
        match self {
            Tiling::Cells { r0, r1, x0, x1 } => {
                (r0..=r1).contains(&h.r) && Self::columns(h.r, x0, x1).contains(&h.q)
            }
            Tiling::Slab(..) => false,
        }
    }

    fn cells(self) -> Vec<Hex> {
        let Tiling::Cells { r0, r1, x0, x1 } = self else {
            return Vec::new();
        };
        (r0..=r1)
            .flat_map(|r| Self::columns(r, x0, x1).map(move |q| Hex::new(q, r)))
            .collect()
    }

    fn relay(
        self,
        old: Option<Tiling>,
        laid: impl IntoIterator<Item = (Entity, Option<Hex>)>,
    ) -> (Vec<Entity>, Vec<Hex>) {
        let gone = laid
            .into_iter()
            .filter(|(_, h)| !h.is_some_and(|h| old.is_some() && self.contains(h)))
            .map(|(e, _)| e)
            .collect();
        let new = self
            .cells()
            .into_iter()
            .filter(|h| !old.is_some_and(|old| old.contains(*h)))
            .collect();
        (gone, new)
    }
}

fn portal_floor(view: &PortalView) -> Vec<(Skin, Mesh)> {
    let (lo, hi) = (view.center - view.side / 2.0, view.center + view.side / 2.0);
    let faces: Vec<(Hex, Vec<Vec2>)> = Tiling::cover(lo, hi)
        .cells()
        .into_iter()
        .filter_map(|h| {
            let mut face = corners(px(h), HEX)[..6].to_vec();
            for (normal, bound) in [
                (Vec2::X, hi.x),
                (Vec2::NEG_X, -lo.x),
                (Vec2::Y, hi.y),
                (Vec2::NEG_Y, -lo.y),
            ] {
                let past = |v: Vec2| v.dot(normal) - bound;
                face = face
                    .iter()
                    .zip(face.iter().cycle().skip(1))
                    .flat_map(|(&a, &b)| {
                        let (pa, pb) = (past(a), past(b));
                        [
                            (pa <= 0.0).then_some(a),
                            (pa * pb < 0.0).then(|| a.lerp(b, pa / (pa - pb))),
                        ]
                    })
                    .flatten()
                    .collect();
            }
            (face.len() >= 3).then_some((h, face))
        })
        .collect();
    look::ETHEREAL
        .into_iter()
        .filter_map(|skin| {
            let (mut positions, mut uvs, mut indices) = (Vec::new(), Vec::new(), Vec::new());
            for (h, face) in faces.iter().filter(|(h, _)| look::tile(*h, true) == skin) {
                let first = positions.len() as u32;
                indices
                    .extend((2..face.len() as u32).flat_map(|k| [first, first + k - 1, first + k]));
                for v in face {
                    let local = (*v - px(*h)) / HEX;
                    positions.push((*v - view.center).extend(0.0).to_array());
                    uvs.push([0.5 + local.x / 2.0, 0.5 - local.y / 2.0]);
                }
            }
            (!positions.is_empty()).then(|| {
                let mesh = Mesh::new(
                    PrimitiveTopology::TriangleList,
                    RenderAssetUsages::default(),
                )
                .with_inserted_attribute(
                    Mesh::ATTRIBUTE_NORMAL,
                    vec![[0.0, 0.0, 1.0]; positions.len()],
                )
                .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, positions)
                .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uvs)
                .with_inserted_indices(Indices::U32(indices));
                (skin, mesh)
            })
        })
        .collect()
}

fn responses<'a>(
    frame: &'a Frame,
    machine: Machine,
    index: usize,
) -> impl Iterator<Item = (&'a sim::TickEvent, f32)> + Clone {
    frame
        .responses
        .iter()
        .filter(move |(event, _)| rig::activation(machine).matches(event, index))
        .map(|(event, elapsed)| (event, elapsed / (TICK_MS / 1000.0)))
}

const BOND_WIDTH: f32 = 0.12;
const BOND_CASING: f32 = 0.2;
const BOND_SPREAD: f32 = 0.16;
const BOND_PX: f32 = 3.0;
const CASING: Color = Color::srgb_u8(0x0A, 0x08, 0x06);

#[derive(Resource)]
struct Kiln {
    circle: Handle<Mesh>,
    hexagon: Handle<Mesh>,
    bar: Handle<Mesh>,
    bond: Handle<Mesh>,
    rim: Handle<Mesh>,
    tiled: Option<(Tiling, bool)>,
    glaze: [Handle<ColorMaterial>; Glaze::ALL.len()],
    patina: Handle<ColorMaterial>,
    casing: [Handle<ColorMaterial>; 2],
    card: [Handle<ColorMaterial>; 2],
    atoms: Handle<Image>,
    skins: Vec<(Skin, Handle<Image>, [Handle<ColorMaterial>; 2])>,
    lit: Vec<(Skin, [Handle<Lit>; 4])>,
    clip: (Handle<Mesh>, Handle<Clip>),
}

impl Kiln {
    fn atom(&self, kind: sim::AtomKind) -> ImageNode {
        ImageNode {
            image: self.atoms.clone(),
            rect: Some(atom_rect(kind)),
            ..default()
        }
    }
}

#[derive(Asset, TypePath, AsBindGroup, Clone)]
struct Lit {
    #[texture(1)]
    #[sampler(2)]
    albedo: Handle<Image>,
    #[uniform(3)]
    response: Vec4,
}

impl Material2d for Lit {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(
            bevy::asset::AssetPath::from_path_buf(bevy::asset::embedded_path!("lit.wgsl"))
                .with_source("embedded"),
        )
    }

    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }
}

#[derive(Asset, TypePath, AsBindGroup, Clone)]
struct Clip {
    #[uniform(0)]
    opening: Vec4,
    #[uniform(1)]
    bite: Vec4,
}

impl Clip {
    fn of(opening: Opening) -> Self {
        Clip {
            opening: opening
                .centre
                .extend(opening.radius + opening.rim / 2.0)
                .extend(0.0),
            bite: opening
                .bite
                .extend(opening.bite_radius - opening.rim / 2.0)
                .extend(0.0),
        }
    }
}

impl Material2d for Clip {
    fn fragment_shader() -> ShaderRef {
        ShaderRef::Path(
            bevy::asset::AssetPath::from_path_buf(bevy::asset::embedded_path!("clip.wgsl"))
                .with_source("embedded"),
        )
    }

    fn alpha_mode(&self) -> AlphaMode2d {
        AlphaMode2d::Blend
    }

    fn depth_bias(&self) -> f32 {
        -2.0 * layer::CLIP
    }

    fn specialize(
        descriptor: &mut RenderPipelineDescriptor,
        _: &MeshVertexBufferLayoutRef,
        _: Material2dKey<Self>,
    ) -> Result<(), SpecializedMeshPipelineError> {
        if let Some(depth) = &mut descriptor.depth_stencil {
            depth.depth_write_enabled = Some(true);
        }
        for target in descriptor
            .fragment
            .iter_mut()
            .flat_map(|f| f.targets.iter_mut().flatten())
        {
            target.write_mask = ColorWrites::empty();
        }
        Ok(())
    }
}

fn lit_plugin(app: &mut App) {
    bevy::asset::embedded_asset!(app, "lit.wgsl");
    bevy::asset::embedded_asset!(app, "clip.wgsl");
    app.add_plugins((
        Material2dPlugin::<Lit>::default(),
        Material2dPlugin::<Clip>::default(),
    ));
}

impl Kiln {
    fn material(&self, glaze: Glaze) -> &Handle<ColorMaterial> {
        &self.glaze[glaze as usize]
    }

    fn fired(&self, skin: Skin) -> &(Skin, Handle<Image>, [Handle<ColorMaterial>; 2]) {
        self.skins
            .iter()
            .find(|(s, _, _)| *s == skin)
            .unwrap_or_else(|| panic!("{skin:?} was never fired"))
    }

    fn skin(&self, skin: Skin) -> &Handle<ColorMaterial> {
        &self.fired(skin).2[0]
    }

    fn image(&self, skin: Skin) -> Handle<Image> {
        self.fired(skin).1.clone()
    }

    fn lit(&self, skin: Skin, energy: sim::ActivationEnergy) -> &Handle<Lit> {
        self.lit
            .iter()
            .find(|(s, _)| *s == skin)
            .map(|(_, lit)| &lit[energy.level()])
            .unwrap_or_else(|| panic!("{skin:?} has no material"))
    }
}

fn to_linear(byte: u8) -> f32 {
    let c = f32::from(byte) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(linear: f32) -> u8 {
    let c = if linear <= 0.003_130_8 {
        linear * 12.92
    } else {
        1.055 * linear.powf(1.0 / 2.4) - 0.055
    };
    (c * 255.0).round() as u8
}

fn fire(mut image: Image, skin: Skin) -> Image {
    assert_eq!(
        image.texture_descriptor.format,
        TextureFormat::Rgba8UnormSrgb,
        "{skin:?} must decode to rgba8"
    );
    let linear: [f32; 256] = std::array::from_fn(|b| to_linear(b as u8));
    let (mut w, mut h) = (image.width() as usize, image.height() as usize);
    let mut data = image
        .data
        .take()
        .expect("a decoded image carries its pixels");
    let mut start = 0;
    let mut levels = 1;
    while w > 1 && h > 1 {
        let (nw, nh) = (w / 2, h / 2);
        let level = &data[start..start + w * h * 4];
        let mut next = Vec::with_capacity(nw * nh * 4);
        for y in 0..nh {
            for x in 0..nw {
                for c in 0..4 {
                    let at = |dx: usize, dy: usize| level[((2 * y + dy) * w + 2 * x + dx) * 4 + c];
                    let four = [at(0, 0), at(1, 0), at(0, 1), at(1, 1)];
                    next.push(if c == 3 {
                        (four.iter().map(|a| u32::from(*a)).sum::<u32>() / 4) as u8
                    } else {
                        to_srgb(four.iter().map(|a| linear[usize::from(*a)]).sum::<f32>() / 4.0)
                    });
                }
            }
        }
        start += w * h * 4;
        data.extend_from_slice(&next);
        (w, h) = (nw, nh);
        levels += 1;
    }
    image.data = Some(data);
    image.texture_descriptor.mip_level_count = levels;
    image
}

fn response(level: usize) -> Vec4 {
    let amber = Glaze::Amber.color().to_linear();
    Vec4::new(
        level as f32 / sim::ActivationEnergy::FULL.level() as f32,
        amber.red,
        amber.green,
        amber.blue,
    )
}

fn fire_kiln(
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut lits: ResMut<Assets<Lit>>,
    mut clips: ResMut<Assets<Clip>>,
    mut images: ResMut<Assets<Image>>,
) {
    let grout = look::GROUT.decode();
    let skins: Vec<(Skin, Handle<Image>, [Handle<ColorMaterial>; 2])> = look::skins()
        .map(|skin| {
            let mut image = skin.decode();
            let crop = match skin.finish {
                Finish::Grouted => {
                    look::grout(&mut image, &grout);
                    *look::ring().end()
                }
                _ => 1.0,
            };
            let texture = images.add(fire(image, skin));
            let alpha_mode = if skin.finish == Finish::Sprite {
                AlphaMode2d::Blend
            } else {
                AlphaMode2d::Opaque
            };
            let uv_transform = Affine2::from_scale_angle_translation(
                Vec2::splat(crop),
                0.0,
                Vec2::splat(0.5 * (1.0 - crop)),
            );
            let mut fire = |alpha_mode| {
                materials.add(ColorMaterial {
                    color: Color::WHITE,
                    alpha_mode,
                    texture: Some(texture.clone()),
                    uv_transform,
                })
            };
            let fired = fire(alpha_mode);
            let blended = match alpha_mode {
                AlphaMode2d::Blend => fired.clone(),
                _ => fire(AlphaMode2d::Blend),
            };
            (skin, texture, [fired, blended])
        })
        .collect();
    let image = |skin: Skin| {
        skins
            .iter()
            .find(|(s, _, _)| *s == skin)
            .map(|(_, image, _)| image.clone())
            .unwrap_or_else(|| panic!("{skin:?} was never fired"))
    };
    let lit = Machine::ALL
        .into_iter()
        .map(|item| {
            let skin = look::machine(item).skin;
            let lit = std::array::from_fn(|level| {
                lits.add(Lit {
                    albedo: image(skin),
                    response: response(level),
                })
            });
            (skin, lit)
        })
        .collect();
    let atoms = images.add(Image::new_target_texture(
        PALETTE_PX as u32 * sim::AtomKind::ALL.len() as u32,
        PALETTE_PX as u32,
        TextureFormat::Rgba8UnormSrgb,
        None,
    ));
    commands.spawn((
        Camera2d,
        Camera {
            order: -1,
            clear_color: ClearColorConfig::Custom(Color::NONE),
            ..default()
        },
        RenderTarget::Image(atoms.clone().into()),
        ATOMS,
    ));
    commands.insert_resource(Kiln {
        circle: meshes.add(Circle::new(1.0)),
        hexagon: meshes.add(RegularPolygon::new(1.0, 6)),
        bar: meshes.add(
            Rectangle::new(1.0, 1.0)
                .mesh()
                .build()
                .with_inserted_attribute(Mesh::ATTRIBUTE_TANGENT, vec![[1.0, 0.0, 0.0, 1.0]; 4]),
        ),
        bond: meshes.add(band(BOND_WIDTH / 3f32.sqrt())),
        rim: meshes.add(Annulus::new(0.85, 1.0)),
        tiled: None,
        glaze: Glaze::ALL.map(|g| materials.add(g.color())),
        patina: materials.add(Glaze::Brass.color().with_alpha(0.5)),
        casing: [AlphaMode2d::Opaque, AlphaMode2d::Blend].map(|alpha_mode| {
            materials.add(ColorMaterial {
                color: CASING,
                alpha_mode,
                ..default()
            })
        }),
        card: [Glaze::Clay.color(), brass(0.5)].map(|c| materials.add(c)),
        atoms,
        skins,
        lit,
        clip: (meshes.add(clip_quad()), clips.add(Clip::of(OPENING))),
    });
}

fn clip_quad() -> Mesh {
    let Quad { centre, side } = aperture();
    let corners = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]]
        .map(|[x, y]| Vec2::new(x, y) * side / 2.0);
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_POSITION,
        corners.map(|v| v.extend(0.0).to_array()).to_vec(),
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_UV_0,
        corners.map(|v| (v + centre).to_array()).to_vec(),
    )
    .with_inserted_indices(Indices::U32(vec![0, 1, 2, 0, 2, 3]))
}

fn band(aspect: f32) -> Mesh {
    let v = aspect / 2.0;
    Mesh::new(
        PrimitiveTopology::TriangleList,
        RenderAssetUsages::default(),
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_POSITION,
        vec![
            [-0.5, -0.5, 0.0],
            [0.5, -0.5, 0.0],
            [0.5, 0.5, 0.0],
            [-0.5, 0.5, 0.0],
        ],
    )
    .with_inserted_attribute(
        Mesh::ATTRIBUTE_UV_0,
        vec![
            [0.0, 0.5 + v],
            [1.0, 0.5 + v],
            [1.0, 0.5 - v],
            [0.0, 0.5 - v],
        ],
    )
    .with_inserted_indices(Indices::U32(vec![0, 1, 2, 0, 2, 3]))
}

fn dilation(pulse: f32) -> f32 {
    rig::entry(Machine::Portal)
        .motion
        .map_or(1.0, |motion| motion.scale(pulse))
}

fn unworn<M: std::fmt::Debug>(look: Look<M>) -> ! {
    panic!("nothing draws {look:?}")
}

#[derive(Default, Reflect, GizmoConfigGroup)]
struct CardGizmos;

fn tile(kiln: &Kiln, h: Hex, inside: bool) -> (Mesh2d, MeshMaterial2d<ColorMaterial>, Transform) {
    (
        Mesh2d(kiln.hexagon.clone()),
        MeshMaterial2d(kiln.skin(look::tile(h, inside)).clone()),
        Transform {
            translation: px(h).extend(0.0),
            rotation: Quat::IDENTITY,
            scale: Vec3::splat(HEX),
        },
    )
}

enum Ink {
    Color(Handle<Mesh>, Handle<ColorMaterial>),
    Lit(Handle<Mesh>, Handle<Lit>),
    Sprite(Sprite),
    Symbol(Instr),
    Clip(Handle<Mesh>, Handle<Clip>),
}

impl Ink {
    const POOLS: usize = 5;

    fn pool(&self) -> usize {
        match self {
            Ink::Color(..) => 0,
            Ink::Lit(..) => 1,
            Ink::Sprite(_) => 2,
            Ink::Symbol(_) => 3,
            Ink::Clip(..) => 4,
        }
    }
}

struct Stroke {
    ink: Ink,
    layers: RenderLayers,
    transform: Transform,
}

trait Pigment: Material2d {
    fn ink(mesh: Handle<Mesh>, material: Handle<Self>) -> Ink;
}

impl Pigment for ColorMaterial {
    fn ink(mesh: Handle<Mesh>, material: Handle<Self>) -> Ink {
        Ink::Color(mesh, material)
    }
}

impl Pigment for Lit {
    fn ink(mesh: Handle<Mesh>, material: Handle<Self>) -> Ink {
        Ink::Lit(mesh, material)
    }
}

struct Painter<'a, 'gw, 'gs, G: GizmoConfigGroup = DefaultGizmoConfigGroup> {
    gizmos: &'a mut Gizmos<'gw, 'gs, G>,
    strokes: &'a mut Vec<Stroke>,
    floor: &'a mut dyn FnMut(PortalView) -> Vec<(Skin, Handle<Mesh>)>,
    kiln: &'a Kiln,
    layers: RenderLayers,
    shift: Vec2,
    scale: f32,
    pixel: f32,
    depth: Depth,
}

#[derive(Clone, Copy)]
struct Depth {
    base: f32,
    span: f32,
}

impl Depth {
    const FLAT: Depth = Depth {
        base: 0.0,
        span: 1.0,
    };
}

impl<'a, G: GizmoConfigGroup> Painter<'a, '_, '_, G> {
    fn clipped(&self) -> usize {
        usize::from(self.depth.span < Depth::FLAT.span)
    }

    fn skin(&self, skin: Skin) -> &'a Handle<ColorMaterial> {
        &self.kiln.fired(skin).2[self.clipped()]
    }

    fn push(&mut self, mut stroke: Stroke) {
        let z = &mut stroke.transform.translation.z;
        *z = self.depth.base + *z * self.depth.span;
        self.strokes.push(stroke);
    }

    fn shifted(&mut self, by: Vec2, draw: impl FnOnce(&mut Self)) {
        let was = self.shift;
        self.shift += by * self.scale;
        draw(self);
        self.shift = was;
    }

    fn tile(&mut self, h: Hex, z: f32) {
        let (mesh, material, mut transform) = tile(self.kiln, h, false);
        transform.translation =
            (transform.translation.truncate() * self.scale + self.shift).extend(z);
        transform.scale *= self.scale;
        self.push(Stroke {
            ink: Ink::Color(mesh.0, material.0),
            layers: self.layers.clone(),
            transform,
        });
    }

    fn interior(&mut self, sim: &Sim, frame: Vec2, scale: f32, under: f32, pulse: f32) {
        let fit = PortalView::of(sim);
        let kiln = self.kiln;
        let zoom = scale / fit.scale();
        let rim = zoom * dilation(pulse);
        self.push(Stroke {
            ink: Ink::Clip(kiln.clip.0.clone(), kiln.clip.1.clone()),
            layers: self.layers.clone(),
            transform: Transform {
                translation: ((frame + aperture().centre * rim) * self.scale + self.shift)
                    .extend(under - layer::INTERIOR + layer::CLIP),
                rotation: Quat::IDENTITY,
                scale: Vec2::splat(rim * self.scale).extend(1.0),
            },
        });
        let at = frame + aperture().centre * zoom;
        let (shift, old_scale, depth) = (self.shift, self.scale, self.depth);
        self.depth = Depth {
            base: depth.base + (under - layer::INTERIOR) * depth.span,
            span: depth.span * layer::INTERIOR / layer::SCENE,
        };
        for (skin, floor) in (self.floor)(fit) {
            self.fill(&floor, self.skin(skin), at, 0.0, Vec2::splat(scale), 0.0);
        }
        self.shift += (at - fit.center * scale) * self.scale;
        self.scale *= scale;
        scene(
            self,
            &Frame::between(sim, sim, 1.0),
            0.0,
            &[],
            1.0,
            false,
            None,
        );
        (self.shift, self.scale, self.depth) = (shift, old_scale, depth);
    }

    fn outline(&mut self, at: Vec2, size: f32) {
        self.gizmos.linestrip_2d(
            corners(at * self.scale + self.shift, size * self.scale),
            IVORY,
        );
    }

    fn footprint(&mut self, cells: &[Hex]) {
        for [a, b] in footprint_edges(cells) {
            self.gizmos.line_2d(
                a * self.scale + self.shift,
                b * self.scale + self.shift,
                IVORY,
            );
        }
    }

    fn ring(&mut self, at: Vec2, r: f32) {
        self.gizmos
            .circle_2d(at * self.scale + self.shift, r * self.scale, IVORY);
    }

    fn fill<M: Pigment>(
        &mut self,
        mesh: &Handle<Mesh>,
        material: &Handle<M>,
        at: Vec2,
        angle: f32,
        scale: Vec2,
        z: f32,
    ) {
        self.push(Stroke {
            ink: M::ink(mesh.clone(), material.clone()),
            layers: self.layers.clone(),
            transform: Transform {
                translation: (at * self.scale + self.shift).extend(z),
                rotation: Quat::from_rotation_z(angle),
                scale: (scale * self.scale).extend(1.0),
            },
        });
    }

    fn instruction(&mut self, instr: Instr, at: Vec2, side: f32, z: f32) {
        self.push(Stroke {
            ink: Ink::Symbol(instr),
            layers: self.layers.clone(),
            transform: Transform {
                translation: (at * self.scale + self.shift).extend(z),
                scale: Vec3::splat(side * self.scale),
                ..default()
            },
        });
    }

    fn stamp(
        &mut self,
        mesh: &Handle<Mesh>,
        material: &Handle<ColorMaterial>,
        at: Vec2,
        r: f32,
        z: f32,
    ) {
        self.fill(mesh, material, at, 0.0, Vec2::splat(r), z);
    }

    fn bar(
        &mut self,
        mesh: &Handle<Mesh>,
        material: &Handle<ColorMaterial>,
        a: Vec2,
        b: Vec2,
        width: f32,
        z: f32,
    ) {
        let d = b - a;
        let scale = Vec2::new(d.length(), width);
        self.fill(mesh, material, (a + b) / 2.0, d.to_angle(), scale, z);
    }

    fn bead(&mut self, at: Vec2, look: Look<()>, z: f32) {
        let kiln = self.kiln;
        let (skin, patina) = (self.skin(look.skin), &kiln.patina);
        self.stamp(&kiln.circle, skin, at, ATOM_RADIUS, z);
        self.stamp(&kiln.rim, patina, at, ATOM_RADIUS, z + layer::RIM);
    }

    fn bond(&mut self, a: Vec2, c: Vec2, kind: BondKind, z: f32) {
        let look = look::bond(kind);
        let Shape::Bars(n) = look.shape else {
            unworn(look)
        };
        let kiln = self.kiln;
        let material = self.skin(look.skin);
        let casing = HEX * BOND_CASING;
        let grow = (BOND_PX * self.pixel / (self.scale * casing)).clamp(1.0, ATOM_RADIUS / casing);
        let side = (c - a).perp().normalize_or_zero() * HEX * BOND_SPREAD * grow;
        for k in 0..n {
            let off = side * (2.0 * k as f32 - (n as f32 - 1.0));
            let (a, c) = (a + off, c + off);
            self.bar(
                &kiln.bar,
                &kiln.casing[self.clipped()],
                a,
                c,
                casing * grow,
                z,
            );
            self.bar(
                &kiln.bond,
                material,
                a,
                c,
                HEX * BOND_WIDTH * grow,
                z + layer::CORE,
            );
        }
    }

    fn horseshoe(&mut self, at: Vec2, r: f32, toward: Vec2, glaze: Glaze) {
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
        let turn = toward.to_angle() - (FRAC_PI_2 + 3.0 * FRAC_PI_4);
        let iso = Isometry2d::new(at * self.scale + self.shift, Rot2::radians(turn));
        let color = glaze.color();
        self.gizmos
            .arc_2d(iso, 3.0 * FRAC_PI_2, r * self.scale, color);
    }

    fn rig(
        &mut self,
        item: Machine,
        origin: Vec2,
        angle: f32,
        z: f32,
        response: (bool, f32, sim::ActivationEnergy),
    ) {
        let quad = quad(item);
        let kiln = self.kiln;
        let pulse = rig::pulse(response.0, response.1);
        let look = look::machine(item);
        let scale = rig::entry(item)
            .motion
            .map_or(1.0, |motion| motion.scale(pulse));
        let centre = origin + Vec2::from_angle(angle).rotate(quad.centre);
        self.fill(
            &kiln.bar,
            kiln.lit(look.skin, response.2),
            centre,
            angle,
            quad.size() * scale,
            z,
        );
    }

    fn arm(
        &mut self,
        item: Machine,
        pivot: Vec2,
        hand: Vec2,
        ring: f32,
        z: f32,
        motion: (bool, f32, sim::ActivationEnergy),
    ) {
        self.rig(item, pivot, (hand - pivot).to_angle(), z, motion);
        let look = look::machine(item);
        match look.marking {
            MachineMark::Hand(glaze) => self.horseshoe(hand, HEX * ring, pivot - hand, glaze),
            _ => unworn(look),
        };
    }

    fn machine(
        &mut self,
        item: Machine,
        at: Vec2,
        angle: f32,
        z: f32,
        response: (bool, f32, sim::ActivationEnergy),
    ) {
        let look = look::machine(item);
        match (item, look.marking) {
            (Machine::Arm(length), MachineMark::Hand(_)) => {
                let hand =
                    at + Vec2::from_angle(angle) * px(DIRS[0]).length() * length.cells() as f32;
                self.arm(item, at, hand, RING_OPEN, z, response);
            }
            (Machine::Portal, MachineMark::Sprite) => {
                self.portal(at, z, rig::pulse(response.0, response.1));
            }
            (Machine::Glyph(_), MachineMark::Sprite) => {
                self.rig(item, at, angle, z, response);
            }
            _ => unworn(look),
        }
    }

    fn portal(&mut self, at: Vec2, z: f32, pulse: f32) {
        let look = look::machine(Machine::Portal);
        let scale = dilation(pulse);
        self.push(Stroke {
            ink: Ink::Sprite(Sprite {
                image: self.kiln.image(look.skin),
                custom_size: Some(quad(Machine::Portal).size() * self.scale * scale),
                ..default()
            }),
            layers: self.layers.clone(),
            transform: Transform::from_translation((at * self.scale + self.shift).extend(z)),
        });
    }

    fn particles(
        &mut self,
        machine: Machine,
        index: usize,
        events: &[sim::TickEvent],
        state: (Vec2, sim::ActivationEnergy, f32, std::ops::Range<f32>),
    ) {
        let (at, energy, phase, z) = state;
        let Some((emitter, count)) = particles::burst(machine, index, energy, events) else {
            return;
        };
        let z = match emitter.layer {
            particles::Layer::Behind => z.start,
            particles::Layer::On => z.end,
        };
        let glaze = match emitter.look {
            particles::Look::Spark => Glaze::Amber,
            particles::Look::Steam => Glaze::Ivory,
            particles::Look::Dust => Glaze::Clay,
        };
        let age = (sim::ActivationEnergy::FULL.level() - energy.level()) as f32 + phase;
        for i in 0..count {
            let seed = (index as u32).wrapping_mul(31).wrapping_add(i as u32 * 17);
            let angle = seed as f32 * 2.399_963;
            let distance = HEX * (0.18 + 0.13 * age + 0.035 * i as f32);
            let position = at + Vec2::from_angle(angle) * distance;
            let radius = HEX * (0.045 + 0.012 * ((seed % 3) as f32));
            self.fill(
                &self.kiln.circle,
                self.kiln.material(glaze),
                position,
                0.0,
                Vec2::splat(radius),
                z,
            );
        }
    }
}

mod layer {
    use std::ops::Range;

    pub const GLYPHS: f32 = 0.1;
    pub const BOND: f32 = 0.2;
    pub const ARMS: Range<f32> = 0.28..0.38;
    pub const BEAD: f32 = 0.4;
    pub const RIM: f32 = 0.02;
    pub const CORE: f32 = 0.01;
    pub const HELD: Range<f32> = 0.44..0.5;
    pub const CARD: Range<f32> = 0.6..0.7;
    pub const LIFT: f32 = 0.8;
    pub const INTERIOR: f32 = 0.004;
    pub const CLIP: f32 = LIFT * INTERIOR / SCENE;
    pub const SCENE: f32 = 1.0;

    pub fn glyph(kind: crate::sim::GlyphKind, i: usize, n: usize, lift: f32) -> f32 {
        let kinds = crate::sim::GlyphKind::ALL;
        let rank = kinds.iter().position(|k| *k == kind).unwrap();
        let step = (BOND - GLYPHS) / kinds.len() as f32;
        GLYPHS + lift + (rank as f32 + i as f32 / n as f32) * step
    }

    pub fn z(band: Range<f32>, i: usize, n: usize) -> f32 {
        band.start + (band.end - band.start) * (i as f32 / n as f32)
    }
}

fn board(
    mut commands: Commands,
    mut kiln: ResMut<Kiln>,
    window: Single<&Window, With<PrimaryWindow>>,
    camera: Single<(&Transform, &Projection), With<IsDefaultUiCamera>>,
    laid: Query<(Entity, &Board)>,
    world: Res<Game>,
) {
    let (transform, projection) = camera.into_inner();
    let Some(v) = window_viewport(&window, transform, projection) else {
        return;
    };
    let col = HEX * 3f32.sqrt();
    let row = HEX * 1.5;
    let (lo, hi) = (v.cam - v.half(), v.cam + v.half());
    let span = hi - lo;
    let tiling = if (span.x / col) * (span.y / row) < MAX_GRID_CELLS {
        Tiling::cover(lo, hi)
    } else {
        Tiling::Slab(lo.floor().as_ivec2(), hi.ceil().as_ivec2())
    };
    let inside = world.inside();
    if kiln.tiled == Some((tiling, inside)) {
        return;
    }
    let kept = kiln
        .tiled
        .filter(|(_, was)| *was == inside)
        .map(|(old, _)| old);
    let cells = laid.iter().map(|(e, laid)| match laid {
        Board::Cell(h) => (e, Some(*h)),
        Board::Slab => (e, None),
    });
    let (gone, new) = tiling.relay(kept, cells);
    for e in gone {
        commands.entity(e).despawn();
    }
    for h in new {
        commands.spawn((Board::Cell(h), tile(&kiln, h, inside)));
    }
    if let Tiling::Slab(lo, hi) = tiling {
        let (lo, hi) = (lo.as_vec2(), hi.as_vec2());
        commands.spawn((
            Board::Slab,
            Mesh2d(kiln.bar.clone()),
            MeshMaterial2d(
                kiln.material(if inside { Glaze::Plum } else { Glaze::Clay })
                    .clone(),
            ),
            Transform {
                translation: ((lo + hi) / 2.0).extend(0.0),
                scale: (hi - lo).extend(1.0),
                ..default()
            },
        ));
    }
    kiln.tiled = Some((tiling, inside));
}

type Placed<'w, 's> = (
    Local<'s, Canvas>,
    ResMut<'w, Assets<Mesh>>,
    Query<
        'w,
        's,
        (&'static mut Transform, &'static mut RenderLayers),
        (With<Fill>, Without<Camera>),
    >,
    Query<
        'w,
        's,
        (
            &'static mut Mesh2d,
            &'static mut MeshMaterial2d<ColorMaterial>,
        ),
        (
            With<Fill>,
            Without<InstructionSymbol>,
            Without<MeshMaterial2d<Lit>>,
        ),
    >,
    Query<
        'w,
        's,
        (&'static mut Mesh2d, &'static mut MeshMaterial2d<Lit>),
        (With<Fill>, Without<MeshMaterial2d<ColorMaterial>>),
    >,
    Query<'w, 's, &'static mut Sprite, With<Fill>>,
    Query<'w, 's, &'static mut InstructionSymbol, With<Fill>>,
);

#[derive(Default)]
struct Canvas {
    pools: [Vec<Entity>; Ink::POOLS],
    kept: std::collections::HashMap<[u32; 3], Vec<(Skin, Handle<Mesh>)>>,
    drawn: std::collections::HashMap<[u32; 3], Vec<(Skin, Handle<Mesh>)>>,
}

impl Canvas {
    fn floor(&mut self, meshes: &mut Assets<Mesh>, fit: PortalView) -> Vec<(Skin, Handle<Mesh>)> {
        let key = [fit.center.x, fit.center.y, fit.side].map(f32::to_bits);
        let Self { kept, drawn, .. } = self;
        drawn
            .entry(key)
            .or_insert_with(|| {
                kept.remove(&key).unwrap_or_else(|| {
                    portal_floor(&fit)
                        .into_iter()
                        .map(|(skin, mesh)| (skin, meshes.add(mesh)))
                        .collect()
                })
            })
            .clone()
    }

    fn commit(mut strokes: Vec<Stroke>, commands: &mut Commands, placed: &mut Placed) {
        strokes.sort_by(|a, b| {
            a.transform
                .translation
                .z
                .total_cmp(&b.transform.translation.z)
        });
        let mut previous = f32::NEG_INFINITY;
        for stroke in &mut strokes {
            let z = &mut stroke.transform.translation.z;
            *z = z.max(previous.next_up());
            previous = *z;
        }
        let (canvas, _, spots, colors, lits, sprites, symbols) = placed;
        let mut used = [0; Ink::POOLS];
        for Stroke {
            ink,
            layers,
            transform,
        } in strokes
        {
            let kind = ink.pool();
            let pool = &mut canvas.pools[kind];
            while pool.get(used[kind]).is_some_and(|e| !spots.contains(*e)) {
                pool.remove(used[kind]);
            }
            let Some(&e) = pool.get(used[kind]) else {
                let spawned = match ink {
                    Ink::Color(mesh, material) => commands.spawn((
                        Fill,
                        layers,
                        Mesh2d(mesh),
                        MeshMaterial2d(material),
                        transform,
                    )),
                    Ink::Lit(mesh, material) => commands.spawn((
                        Fill,
                        layers,
                        Mesh2d(mesh),
                        MeshMaterial2d(material),
                        transform,
                    )),
                    Ink::Sprite(sprite) => commands.spawn((Fill, layers, sprite, transform)),
                    Ink::Symbol(instr) => {
                        commands.spawn((Fill, layers, InstructionSymbol::Card(instr), transform))
                    }
                    Ink::Clip(mesh, material) => commands.spawn((
                        Fill,
                        layers,
                        Mesh2d(mesh),
                        MeshMaterial2d(material),
                        transform,
                    )),
                };
                pool.push(spawned.id());
                used[kind] += 1;
                continue;
            };
            used[kind] += 1;
            let (mut at, mut on) = spots.get_mut(e).unwrap();
            at.set_if_neq(transform);
            on.set_if_neq(layers);
            match ink {
                Ink::Color(mesh, material) => {
                    let (mut shape, mut paint) = colors.get_mut(e).unwrap();
                    shape.set_if_neq(Mesh2d(mesh));
                    if paint.0 != material {
                        paint.0 = material;
                    }
                }
                Ink::Lit(mesh, material) => {
                    let (mut shape, mut paint) = lits.get_mut(e).unwrap();
                    shape.set_if_neq(Mesh2d(mesh));
                    if paint.0 != material {
                        paint.0 = material;
                    }
                }
                Ink::Sprite(sprite) => *sprites.get_mut(e).unwrap() = sprite,
                Ink::Symbol(instr) => {
                    symbols
                        .get_mut(e)
                        .unwrap()
                        .set_if_neq(InstructionSymbol::Card(instr));
                }
                Ink::Clip(..) => {}
            }
        }
        for (pool, used) in canvas.pools.iter_mut().zip(used) {
            for e in pool.drain(used..) {
                commands.entity(e).try_despawn();
            }
        }
        canvas.kept = std::mem::take(&mut canvas.drawn);
    }
}

fn draw(
    world: Res<Game>,
    mut gizmos: Gizmos,
    mut card_gizmos: Gizmos<CardGizmos>,
    mut commands: Commands,
    kiln: Res<Kiln>,
    camera: Single<&Projection, With<IsDefaultUiCamera>>,
    mut placed: Placed,
) {
    let Projection::Orthographic(ortho) = *camera else {
        return;
    };
    let mut strokes = Vec::new();
    let (canvas, meshes, ..) = &mut placed;
    let mut floor = |fit| canvas.floor(meshes, fit);
    let mut p = Painter {
        gizmos: &mut gizmos,
        strokes: &mut strokes,
        floor: &mut floor,
        kiln: &kiln,
        layers: RenderLayers::default(),
        shift: Vec2::ZERO,
        scale: 1.0,
        pixel: ortho.scale,
        depth: Depth::FLAT,
    };
    let board_phase = world.board_phase();
    let mut f = Frame::between(&world.prev, world.shown(), board_phase);
    f.responses = &world.responses;
    let events = world
        .events
        .last()
        .map_or(&[][..], |tick| tick.events.as_slice());
    scene(
        &mut p,
        &f,
        0.0,
        events,
        board_phase,
        true,
        world.board_turn_pose(),
    );
    if world.down.is_none()
        && !world.holding()
        && !world.over_ui
        && let Some(target) = world.pointer.and_then(|point| world.hit(point, &f))
    {
        match target {
            Id::Atom(i) => {
                if let Some(at) = f.atoms.get(i).copied().flatten() {
                    p.ring(at, ATOM_RADIUS + LINE_PX);
                }
            }
            Id::Portal(_) | Id::Arm(_) | Id::Glyph(_) => p.footprint(&world.cells(target)),
        }
    }
    for id in world.shown().ids() {
        if !matches!(id, Id::Atom(_)) && world.picks(id) {
            p.footprint(&world.cells(id));
        }
    }
    for (i, at) in f.atoms.iter().enumerate() {
        if let Some(at) = at
            && world.picks(Id::Atom(i))
        {
            p.outline(*at, HEX * 0.9);
        }
    }
    if let Some(pointer) = world.pointer {
        if let Some(Focus::Hold { set, .. }) = &world.focus {
            let grab = hex_at(pointer);
            for id in world.sim().blocked(set, grab, &[]) {
                for cell in world.sim().stands(id) {
                    p.outline(px(cell), HEX * 0.9);
                }
            }
            let poses = world.facing_poses(TurnTarget::Held, pointer);
            let mut beads = vec![None; set.atoms.len()];
            for (i, pose) in poses.iter().enumerate() {
                let machine = match pose.id {
                    Id::Atom(a) => {
                        beads[a] = Some(pose.at);
                        continue;
                    }
                    Id::Portal(k) => {
                        let interior = &set.portals[k].as_ref().unwrap().sim;
                        p.interior(
                            interior,
                            pose.at,
                            PortalView::of(interior).scale(),
                            layer::HELD.start,
                            0.0,
                        );
                        Machine::Portal
                    }
                    Id::Arm(k) => set.arms[k].machine(),
                    Id::Glyph(k) => Machine::Glyph(set.glyphs[k].unwrap().kind),
                };
                p.machine(
                    machine,
                    pose.at,
                    pose.angle,
                    layer::z(layer::HELD, i, poses.len()),
                    (false, 1.0, sim::ActivationEnergy::default()),
                );
            }
            for bond in &set.bonds {
                if let (Some(a), Some(b)) = (beads[bond.a], beads[bond.b]) {
                    p.bond(a, b, bond.kind, layer::z(layer::HELD, 0, 2));
                }
            }
            for (atom, at) in set.atoms.iter().zip(&beads) {
                if let (Some(atom), Some(at)) = (atom, at) {
                    p.bead(*at, look::atom(atom.kind), layer::z(layer::HELD, 1, 2));
                }
            }
            if set.atom_at(ORIGIN).is_some() {
                let look = look::machine(Machine::Arm(ArmLength::One));
                let MachineMark::Hand(glaze) = look.marking else {
                    unworn(look)
                };
                p.horseshoe(pointer, HEX * RING_CLOSED, Vec2::Y, glaze);
            }
        }
        if let Some(Press::Marquee { from }) = world.down {
            let centre = Isometry2d::from_translation((from + pointer) / 2.0);
            p.gizmos.rect_2d(centre, (pointer - from).abs(), IVORY);
        }
    }
    for kind in sim::AtomKind::ALL {
        let mut preview = Painter {
            gizmos: &mut gizmos,
            strokes: &mut strokes,
            floor: &mut floor,
            kiln: &kiln,
            layers: ATOMS,
            shift: atom_at(kind),
            scale: 1.0,
            pixel: 0.0,
            depth: Depth::FLAT,
        };
        preview.bead(Vec2::ZERO, look::atom(kind), layer::BEAD);
    }
    let mut p = Painter {
        gizmos: &mut card_gizmos,
        strokes: &mut strokes,
        floor: &mut floor,
        kiln: &kiln,
        layers: CARD,
        shift: Vec2::ZERO,
        scale: 1.0,
        pixel: 0.0,
        depth: Depth::FLAT,
    };
    if let Some(item) = world.hover {
        rendered_card(&mut p, item, world.play.as_ref(), HOVER_SLOT, &*world);
    }
    for (index, card) in world.pinned.iter().enumerate() {
        if world.pinned[..index]
            .iter()
            .any(|shown| shown.item == card.item)
        {
            continue;
        }
        let play = match card.item {
            Item::Machine(machine) => world
                .pinned_play
                .iter()
                .find(|play| play.machine == machine),
            _ => None,
        };
        rendered_card(&mut p, card.item, play, card_slot(card.item), &*world);
    }
    Canvas::commit(strokes, &mut commands, &mut placed);
}

fn rendered_card<G: GizmoConfigGroup>(
    p: &mut Painter<G>,
    item: Item,
    play: Option<&Play>,
    slot: usize,
    world: &impl WorldAccess,
) {
    let sims = play.map(|play| (play, play.sims()));
    let frame = sims.as_ref().map(|(play, (prev, sim))| {
        Frame::between(prev, sim, phase(play.since, world.period, world.motion))
    });
    let events = play.and_then(|play| {
        let shown = play.at.min(play.events.len() as u64);
        shown
            .checked_sub(1)
            .and_then(|index| play.events.get(index as usize))
    });
    p.shifted(card_slot_at(slot), |p| {
        hover_card(
            p,
            item,
            frame.as_ref(),
            events.map_or(&[][..], |tick| tick.events.as_slice()),
            play.map_or(1.0, |play| phase(play.since, world.period, world.motion)),
        );
    });
}

fn scene<G: GizmoConfigGroup>(
    p: &mut Painter<G>,
    f: &Frame,
    lift: f32,
    events: &[sim::TickEvent],
    phase: f32,
    particles: bool,
    turn: Option<Pose>,
) {
    for (index, portal) in f.sim.portals.iter().enumerate() {
        let Some(portal) = portal else { continue };
        let responses = responses(f, Machine::Portal, index);
        let pulse = responses
            .clone()
            .map(|(_, phase)| rig::pulse(true, phase))
            .sum();
        p.portal(
            px(portal.at),
            layer::z(
                layer::GLYPHS - layer::INTERIOR + lift..layer::GLYPHS + lift,
                index,
                f.sim.portals.len(),
            ),
            pulse,
        );
        for (event, phase) in responses.filter(|_| particles) {
            p.particles(
                Machine::Portal,
                index,
                std::slice::from_ref(event),
                (
                    px(portal.at),
                    sim::ActivationEnergy::FULL,
                    phase,
                    layer::GLYPHS + lift..layer::LIFT + lift,
                ),
            );
        }
        p.interior(
            &portal.sim,
            px(portal.at),
            PortalView::of(&portal.sim).scale(),
            layer::GLYPHS - layer::INTERIOR + lift,
            pulse,
        );
    }
    for (index, glyph) in f.sim.glyphs.iter().enumerate() {
        let Some(g) = glyph else { continue };
        let item = Machine::Glyph(g.kind);
        let fired = events
            .iter()
            .any(|event| rig::activation(item).matches(event, index));
        let (at, angle) = turn
            .filter(|pose| pose.id == Id::Glyph(index))
            .map_or((px(g.at), geometry::facing(g.dir)), |pose| {
                (pose.at, pose.angle)
            });
        p.machine(
            item,
            at,
            angle,
            layer::glyph(g.kind, index, f.sim.glyphs.len(), lift),
            (fired, phase, g.energy),
        );
        if particles {
            p.particles(
                item,
                index,
                events,
                (
                    px(g.at),
                    g.energy,
                    phase,
                    (layer::GLYPHS - 0.01 + lift)..(layer::GLYPHS + 0.01 + lift),
                ),
            );
        }
    }
    for b in &f.sim.bonds {
        let (Some(a), Some(c)) = (f.atoms[b.a], f.atoms[b.b]) else {
            continue;
        };
        p.bond(a, c, b.kind, layer::BOND + lift);
    }
    for (at, atom) in f.atoms.iter().zip(&f.sim.atoms) {
        if let (Some(at), Some(atom)) = (at, atom) {
            p.bead(*at, look::atom(atom.kind), layer::BEAD + lift);
        }
    }
    for (i, arm) in f.arms.iter().enumerate() {
        let item = f.sim.arms[i].machine();
        let z = layer::z(
            layer::ARMS.start + lift..layer::ARMS.end + lift,
            i,
            f.arms.len(),
        );
        let fired = events
            .iter()
            .any(|event| rig::activation(item).matches(event, i));
        let (pivot, hand) =
            turn.filter(|pose| pose.id == Id::Arm(i))
                .map_or((arm.pivot, arm.hand), |pose| {
                    (
                        pose.at,
                        pose.at
                            + Vec2::from_angle(pose.angle)
                                * px(DIRS[0]).length()
                                * f.sim.arms[i].length.cells() as f32,
                    )
                });
        p.arm(
            item,
            pivot,
            hand,
            arm.ring,
            z,
            (fired, phase, f.sim.arms[i].energy),
        );
        if particles {
            p.particles(
                item,
                i,
                events,
                (
                    arm.pivot,
                    f.sim.arms[i].energy,
                    phase,
                    (layer::ARMS.start - 0.01 + lift)..(layer::ARMS.end + 0.01 + lift),
                ),
            );
        }
        let stall = f.sim.arms[i].stall;
        if stall.is_some() {
            p.ring(arm.pivot, HEX * 0.5);
        }
        if let Some(Stall::Hand(j)) = stall {
            p.ring(f.arms[j].hand, HEX * 0.65);
        }
    }
}

fn hover_card<G: GizmoConfigGroup>(
    p: &mut Painter<G>,
    item: Item,
    play: Option<&Frame>,
    events: &[sim::TickEvent],
    phase: f32,
) {
    let kiln = p.kiln;
    let card = layout(item);
    let z = |k: usize| layer::z(layer::CARD, k, 5);
    p.fill(
        &kiln.bar,
        &kiln.card[1],
        Vec2::ZERO,
        0.0,
        card.size + 2.0,
        z(0),
    );
    p.fill(&kiln.bar, &kiln.card[0], Vec2::ZERO, 0.0, card.size, z(1));
    let at = card.picture;
    match item {
        Item::Machine(Machine::Portal) => p.machine(
            Machine::Portal,
            at,
            0.0,
            layer::z(z(2)..z(3), 0, 1),
            (false, 1.0, sim::ActivationEnergy::default()),
        ),
        Item::Machine(machine) => p.rig(
            machine,
            at - quad(machine).centre,
            0.0,
            layer::z(z(2)..z(3), 0, 1),
            (false, 1.0, sim::ActivationEnergy::default()),
        ),
        Item::Atom(_) => unreachable!("an atom resolves to its route before painting"),
        Item::Token(instr) => p.instruction(instr, at, picture_side(item), z(2)),
    }
    if let Some(recipe) = item.recipe() {
        compound(p, card.recipe, recipe);
    }
    let (Item::Machine(machine), Some(field), Some(f)) = (item, card.field, play) else {
        return;
    };
    p.shifted(field, |p| {
        if machine == Machine::Portal {
            let portal = f.sim.portals[0].as_ref().unwrap();
            let fit = PortalView::of(&portal.sim);
            let progress = f.tick / fixture(machine).ticks as f32;
            let scale = fit.scale().powf(1.0 - progress.clamp(0.0, 1.0));
            let old_scale = p.scale;
            let zoom = scale / fit.scale();
            let at = aperture().centre * (1.0 - zoom);
            p.scale *= zoom;
            p.machine(
                machine,
                at / zoom,
                0.0,
                layer::z(layer::LIFT + layer::GLYPHS..layer::LIFT + layer::BOND, 0, 1),
                (false, 1.0, sim::ActivationEnergy::default()),
            );
            p.scale = old_scale;
            p.interior(&portal.sim, at, scale, layer::LIFT + layer::GLYPHS, 0.0);
            return;
        }
        for h in playfield(machine) {
            p.tile(h, layer::LIFT);
        }
        scene(p, f, layer::LIFT, events, phase, false, None);
    });
}

fn compound<G: GizmoConfigGroup>(p: &mut Painter<G>, centre: Vec2, form: &Form) {
    let z = |k: usize| layer::z(layer::CARD, k, 5);
    let set = form.sim();
    let centroid = recipe_center(form);
    let at = |id: usize| centre - centroid + px(set.atoms[id].unwrap().pos);
    for b in &set.bonds {
        p.bond(at(b.a), at(b.b), b.kind, z(3));
    }
    for (id, atom) in set.atoms.iter().enumerate() {
        if let Some(atom) = atom {
            p.bead(at(id), look::atom(atom.kind), z(4));
        }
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

    use sim::{Atom, AtomKind, Bond};
    use std::path::PathBuf;
    use std::time::Duration;

    const WIDE_SCALE: f32 = 1.5;
    pub const REGRAB_STEP: Vec2 = Vec2::new(-18.0, -6.0);

    const WARM: u32 = 24;
    const FRAME: Duration = Duration::from_nanos(16_666_667);

    #[derive(Clone, Copy)]
    pub enum Act {
        Down(KeyCode),
        Up(KeyCode),
        Press(Hex),
        PressPoint(Vec2),
        Drag(Hex),
        DragPoint(Vec2),
        Release(Hex),
        Lift(Machine),
        Paste(&'static str),
        BeginPin(Item, Vec2),
        MoveCard(usize, Vec2),
        WheelCard(usize, f32),
        FocusCard(usize),
        CursorOnCard(usize, Vec2),
        PressInventory(Item),
        EndCard,
        Nudge(Vec2),
        Mouse(MouseButton, ButtonState),
        PanBoard(Vec2),
        ZoomBoard(f32),
    }

    impl Act {
        pub(super) fn card(self, world: &mut impl WorldAccess, viewport: &Viewport) -> bool {
            match self {
                Act::BeginPin(item, pointer) => {
                    world.pin_at(item, viewport.world(pointer), MouseButton::Right)
                }
                Act::MoveCard(index, delta) => {
                    if let Some(card) = world.pinned.get(index) {
                        let id = card.id;
                        let pointer = viewport.screen(card.anchor);
                        world.card_press(id, pointer, MouseButton::Left);
                        world.end_card_drag(Some(pointer + delta), viewport);
                    }
                }
                Act::WheelCard(index, notches) => {
                    if let Some(card) = world.pinned.get(index) {
                        let pointer = viewport.screen(card.anchor);
                        world.resize_card(pointer, notches, viewport);
                    }
                }
                Act::FocusCard(index) => {
                    if let Some(card) = world.pinned.get(index) {
                        world.focus = Some(Focus::Card(card.id));
                    }
                }
                _ => return false,
            }
            true
        }
    }

    fn tap(frame: u32, key: KeyCode) -> [(u32, Act); 2] {
        [(frame, Act::Down(key)), (frame + 1, Act::Up(key))]
    }

    fn carry(f0: u32, path: &[(i32, i32)], turn: Option<usize>) -> Vec<(u32, Act)> {
        let cell = |k: usize| Hex::new(path[k].0, path[k].1);
        let mut acts = vec![(f0, Act::Press(cell(0)))];
        for k in 1..path.len() {
            acts.push((f0 + 6 * k as u32, Act::Drag(cell(k))));
        }
        let last = f0 + 6 * (path.len() as u32 - 1);
        if let Some(k) = turn {
            acts.extend(tap(f0 + 6 * k as u32 + 3, KeyCode::KeyD));
        }
        acts.push((last + 6, Act::Release(cell(path.len() - 1))));
        acts
    }

    pub const SCENES: [&str; 63] = [
        "portal-copy-109",
        "portal",
        "source-upgrade",
        "micro",
        "tab-held",
        "tab-released",
        "texture-micro",
        "texture-wide",
        "wide",
        "board",
        "bonders",
        "focus",
        "write",
        "hand",
        "start",
        "craft",
        "copy",
        "clipboard-103",
        "walk",
        "ghost",
        "hold",
        "select",
        "output",
        "bonding",
        "amber-chain-97",
        "chorus",
        "rotation",
        "delete",
        "overlap",
        "refuse",
        "pivot",
        "twohands",
        "heldeat",
        "heldout",
        "caught",
        "grabnothing",
        "dropfirst",
        "grabfirst",
        "base",
        "converters",
        "resonator",
        "resonator-sheet",
        "fuse-feed",
        "converter-sheet",
        "reification",
        "rig",
        "particles",
        "sound",
        "cards",
        "card-wheel",
        "card-regrab",
        "inventory-drags",
        "instruction-sites",
        "instruction-sites-manual",
        "token-recipes",
        "machine-drag-88",
        "atom-machine-pick-92",
        "atom-card-94",
        "machine-turn-89",
        "pinned-world-93",
        "arm-local-move-81",
        "arm-lengths-102",
        "exponential-pips-83",
    ];

    fn typed(keys: &[(KeyCode, bool)]) -> Vec<(u32, Act)> {
        let mut script = Vec::new();
        let mut frame = 2;
        for (key, shift) in keys {
            if *shift {
                script.push((frame, Act::Down(KeyCode::ShiftLeft)));
                frame += 1;
            }
            script.extend(tap(frame, *key));
            frame += 2;
            if *shift {
                script.push((frame, Act::Up(KeyCode::ShiftLeft)));
                frame += 1;
            }
        }
        script
    }

    pub(crate) const SHOT_PX: UVec2 = UVec2::new(1280, 720);

    #[derive(Clone, Copy)]
    pub enum Frame {
        Micro,
        Wide,
    }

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

    fn second_bond(extra: &[Hex]) -> (Sim, Vec<usize>) {
        let glyph = Glyph::new(GlyphKind::SecondBond, Hex::new(1, -1), 0);
        let mut sim = Sim::empty();
        sim.glyphs.push(Some(glyph));
        let ids: Vec<usize> = extra
            .iter()
            .copied()
            .chain(glyph.slots())
            .map(|pos| {
                sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos,
                })
            })
            .collect();
        let bonded: Vec<usize> = glyph
            .slots()
            .skip(1)
            .map(|at| sim.atom_at(at).unwrap())
            .collect();
        sim.bonds.push(Bond {
            a: bonded[0],
            b: bonded[1],
            kind: BondKind::Single,
        });
        (sim, ids)
    }

    fn phased(copies: &[(Hex, u64)]) -> Sim {
        let mut world = Sim::empty();
        for (at, ticks) in copies {
            let mut one = sim::fixture(Machine::Glyph(GlyphKind::Bonder)).sim;
            for _ in 0..*ticks {
                one.step();
            }
            world.place(&one, *at);
        }
        world
    }

    pub fn scene(name: &str, ticks: u64) -> (World, Frame, Vec<(u32, Act)>, u32) {
        use KeyCode::*;
        let mut world = World::new(sim::preloaded());
        world.viewer.running = false;
        world.pointer = Some(px(Hex::new(3, -3)));
        let mut keys = Vec::new();
        let mut script = Vec::new();
        let mut frame = Frame::Micro;
        assert!(
            name.contains(':') || SCENES.contains(&name),
            "unknown scene {name}"
        );
        match name {
            "portal-copy-109" => {
                world.sim = Sim::empty();
                let mut portal = sim::Portal::new(Hex::new(-3, 0));
                portal.sim = "B0,2 A1,2 0,2-1,2\narm 1 0,0 0 FwR 1"
                    .parse::<Fragment>()
                    .unwrap()
                    .into_sim();
                for item in portal.sim.bill() {
                    world.sim.receive(item);
                }
                world.sim.portals.push(Some(portal));
                script.push((42, Act::Press(Hex::new(-3, 0))));
                script.push((48, Act::Release(Hex::new(-3, 0))));
                script.extend(tap(96, KeyV));
                script.push((108, Act::Press(Hex::new(1, 0))));
                script.push((114, Act::Release(Hex::new(1, 0))));
            }
            "portal-palette:108" => {
                world.sim = fixture(Machine::Glyph(GlyphKind::Converter(AtomKind::Amber))).sim;
                let mut portal = sim::Portal::new(FOCUS);
                portal.sim = fixture(Machine::Arm(ArmLength::One)).sim;
                world.sim.portals.push(Some(portal));
                world.period = f32::INFINITY;
                world.pointer = None;
                script.push((2, Act::ZoomBoard(20.0)));
            }
            "portal" => {
                world.sim = sim::start();
                world.sim.arms.push(Arm::new(
                    ArmLength::One,
                    Hex::new(-6, -3),
                    0,
                    vec![Instr::Move(0), Instr::Wait],
                ));
                world.running = true;
                world.pointer = None;
                script.push((70, Act::PanBoard(px(sim::START_PORTAL) - px(FOCUS))));
                for frame in (80..=132).step_by(2) {
                    script.push((frame, Act::ZoomBoard(0.8)));
                }
                script.extend(tap(160, KeyG));
                script.extend(tap(200, KeyG));
                script.extend(tap(230, KeyS));
                for frame in (260..=312).step_by(2) {
                    script.push((frame, Act::ZoomBoard(-0.8)));
                }
                script.push((322, Act::PanBoard(px(FOCUS) - px(sim::START_PORTAL))));
            }
            name if name.starts_with("housing:") => {
                world.sim = Sim::empty();
                world.set_hover(None);
                match look::named(&name[8..]) {
                    Machine::Portal => world.sim.portals.push(Some(sim::Portal::new(FOCUS))),
                    Machine::Glyph(kind) => world.sim.glyphs.push(Some(Glyph::new(kind, FOCUS, 0))),
                    Machine::Arm(length) => {
                        world.sim.arms.push(Arm::new(length, FOCUS, 0, Vec::new()))
                    }
                }
                world.period = f32::INFINITY;
            }
            "source-upgrade" => {
                world.sim = Sim::empty();
                let source = Hex::new(-3, 0);
                world
                    .sim
                    .glyphs
                    .push(Some(Glyph::new(GlyphKind::Source, source, 0)));
                let home = Hex::new(3, -1);
                world.sim.place(&form::source_upgrade().sim(), home);
                let grab = home + form::source_upgrade().atoms()[0].0;
                script.push((24, Act::Press(grab)));
                script.push((36, Act::Drag(Hex::new(1, 0))));
                script.push((48, Act::Drag(source)));
                script.push((60, Act::Release(source)));
                script.extend(tap(100, Space));
            }
            "micro" => world.focus_tape(0),
            "token-recipes" => {
                world.sim = Sim::empty();
                world.set_hover(None);
                let viewport = Viewport {
                    cam: px(FOCUS),
                    size: SHOT_PX.as_vec2(),
                    scale: MICRO_SCALE,
                };
                for (index, key) in KEYS.iter().enumerate() {
                    let col = index % 4;
                    let row = index / 4;
                    let screen = Vec2::new(320.0 + col as f32 * 220.0, 90.0 + row as f32 * 155.0);
                    world.pin_world(Item::Token(key.instr), viewport.world(screen));
                }
            }
            "exponential-pips-83" => {
                world.sim = Sim::empty();
                let counts = [0, 1, 2, 3, 4, 5, 7, 8];
                for (item, count) in palette().zip(counts.into_iter().cycle()) {
                    world.sim.inventory.set_cap(item, -1);
                    for _ in 0..count {
                        world.sim.receive(item);
                    }
                }
                world.palette_hover = palette().nth(7);
            }
            "pinned-world-93" => {
                world.hover = None;
                world.pin_world(
                    Machine::Glyph(GlyphKind::Bonder).into(),
                    px(Hex::new(-3, 1)),
                );
                world.pin_world(Machine::Arm(ArmLength::One).into(), px(Hex::new(4, -2)));
                for step in 0..20 {
                    script.push((28 + step * 2, Act::PanBoard(Vec2::new(2.0, -1.0))));
                }
                for step in 0..12 {
                    script.push((72 + step * 2, Act::ZoomBoard(0.5)));
                    script.push((102 + step * 2, Act::ZoomBoard(-0.5)));
                }
            }
            "instruction-sites" | "instruction-sites-manual" => {
                world.sim = Sim::empty();
                world.sim.arms.push(Arm::new(
                    ArmLength::One,
                    Hex::new(3, -3),
                    0,
                    KEYS.map(|key| key.instr).to_vec(),
                ));
                world.focus_tape(0);
                world.set_hover(Some(Item::Token(Instr::Grab)));
                let viewport = Viewport {
                    cam: px(FOCUS),
                    size: SHOT_PX.as_vec2(),
                    scale: MICRO_SCALE,
                };
                let item = Item::Token(Instr::Rot(Spin::Cw));
                let center = Vec2::new(760.0, 120.0) + card_size(item) / 2.0;
                world.pin_world(item, viewport.world(center));
                world.refused = Some(Refused {
                    at: Hex::new(8, -3),
                    short: vec![Short {
                        item: Item::Token(Instr::Wait),
                        have: 0,
                        need: 1,
                    }],
                });
                if name == "instruction-sites-manual" {
                    script.push((2, Act::Down(Tab)));
                }
            }
            "card-regrab" => {
                world.set_hover(None);
                let bonder: Item = Machine::Glyph(GlyphKind::Bonder).into();
                script.push((4, Act::BeginPin(bonder, Vec2::new(90.0, 610.0))));
                for step in 0..10 {
                    script.push((6 + step * 2, Act::MoveCard(0, Vec2::new(24.0, -22.0))));
                }
                for step in 0..20 {
                    script.push((28 + step * 2, Act::WheelCard(0, 0.25)));
                }
                script.push((70, Act::CursorOnCard(0, Vec2::splat(20.0))));
                script.push((72, Act::Mouse(MouseButton::Right, ButtonState::Pressed)));
                for step in 1..=10 {
                    script.push((74 + step * 2, Act::Nudge(REGRAB_STEP)));
                }
                script.push((96, Act::Mouse(MouseButton::Right, ButtonState::Released)));
            }
            "atom-card-94" => {
                world.sim = Sim::empty();
                world.sim.spawn(Atom {
                    kind: AtomKind::Amber,
                    pos: ORIGIN,
                });
                let centre = SHOT_PX.as_vec2() / 2.0;
                let cursor = centre + (px(ORIGIN) - px(FOCUS)) * Vec2::new(1.0, -1.0) / MICRO_SCALE;
                script.push((1, Act::Nudge(cursor)));
                script.push((96, Act::PressInventory(Item::Atom(AtomKind::Amber))));
                for step in 1..=10 {
                    script.push((96 + step * 2, Act::Nudge(Vec2::new(44.0, -26.0))));
                }
                script.push((120, Act::EndCard));
            }
            "inventory-drags" => {
                let empty = Item::from(Machine::Glyph(GlyphKind::Bonder));
                let one = Item::from(Machine::Glyph(GlyphKind::SecondBond));
                world.sim = Sim::empty();
                world.sim.receive(one);
                script.push((26, Act::PressInventory(empty)));
                for step in 1..=10 {
                    script.push((26 + step * 2, Act::Nudge(Vec2::new(45.0, -28.0))));
                }
                script.push((50, Act::EndCard));
                script.push((70, Act::PressInventory(one)));
                for step in 1..=10 {
                    script.push((70 + step * 2, Act::Nudge(Vec2::new(80.0, 25.0))));
                }
                script.push((94, Act::EndCard));
            }
            "cards" | "card-wheel" => {
                world.set_hover(None);
                script.push((
                    4,
                    Act::BeginPin(
                        Machine::Glyph(GlyphKind::Bonder).into(),
                        Vec2::new(90.0, 610.0),
                    ),
                ));
                for step in 0..10 {
                    script.push((6 + step * 2, Act::MoveCard(0, Vec2::new(24.0, -22.0))));
                }
                if name == "card-wheel" {
                    for step in 0..10 {
                        script.push((36 + step * 2, Act::WheelCard(0, 0.25)));
                    }
                    for step in 0..10 {
                        script.push((76 + step * 2, Act::WheelCard(0, -0.25)));
                    }
                    return (world, frame, script, WARM);
                }
                script.push((
                    32,
                    Act::BeginPin(Machine::Arm(ArmLength::One).into(), Vec2::new(90.0, 610.0)),
                ));
                for step in 0..10 {
                    script.push((34 + step * 2, Act::MoveCard(1, Vec2::new(38.0, -9.0))));
                }
                for step in 0..10 {
                    script.push((62 + step * 2, Act::WheelCard(1, 0.25)));
                }
                script.push((92, Act::FocusCard(0)));
                script.extend(tap(100, KeyZ));
            }
            "tab-held" => script.push((2, Act::Down(Tab))),
            "tab-released" => keys = vec![(Tab, false)],
            "texture-micro" => {
                let mut sim = Sim::empty();
                let mut arm = Arm::new(ArmLength::One, Hex::new(-1, 0), 0, Vec::new());
                arm.holding = true;
                sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: arm.hand(),
                });
                sim.arms.push(arm);
                sim.glyphs
                    .push(Some(Glyph::new(GlyphKind::Bonder, Hex::new(0, 0), 0)));
                world.sim = sim;
                world.focus_tape(0);
            }
            "texture-wide" => {
                let mut sim = Sim::empty();
                for (k, pivot) in sim::PLACEMENTS.into_iter().enumerate() {
                    let dir = k % 6;
                    let away = DIRS[(dir + 2) % 6];
                    let mut arm = Arm::new(ArmLength::One, pivot, dir, Vec::new());
                    arm.holding = true;
                    sim.spawn(Atom {
                        kind: AtomKind::Base,
                        pos: arm.hand(),
                    });
                    sim.arms.push(arm);
                    sim.glyphs.push(Some(Glyph {
                        kind: GlyphKind::ALL[k % GlyphKind::ALL.len()],
                        at: pivot + Hex::new(away.q * 5, away.r * 5),
                        dir,
                        energy: sim::ActivationEnergy::default(),
                    }));
                }
                world.sim = sim;
                frame = Frame::Wide;
            }
            "source-ring:near" | "source-ring:far" => {
                world.sim = Sim::empty();
                for (dir, at) in DIRS.into_iter().enumerate() {
                    world.sim.glyphs.push(Some(Glyph::new(
                        GlyphKind::Bonder,
                        FOCUS + at.scale(if dir == 0 { 1 } else { 2 }),
                        dir,
                    )));
                }
                world
                    .sim
                    .glyphs
                    .insert(3, Some(Glyph::new(GlyphKind::Source, FOCUS, 0)));
                world.sim.glyphs.insert(2, None);
                world.pointer = None;
                if name == "source-ring:far" {
                    frame = Frame::Wide;
                }
            }
            "wide" => frame = Frame::Wide,
            "board" => world.sim = Sim::empty(),
            "bonders" => world.sim = phased(&[(Hex::new(-7, 0), 16), (Hex::new(7, 0), 18)]),
            "focus" => {
                world.sim = Sim::empty();
                world.sim.arms.push(Arm::new(
                    ArmLength::One,
                    Hex::new(3, -3),
                    0,
                    KEYS.map(|key| key.instr).to_vec(),
                ));
                world.focus_tape(world.sim.arms.len() - 1);
            }
            "write" => {
                let arm = Hex::new(-2, 0);
                world.sim = Sim::empty();
                world
                    .sim
                    .arms
                    .push(Arm::new(ArmLength::One, arm, 0, Vec::new()));
                world.sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: arm + DIRS[0],
                });
                world.sim.receive(Item::Token(Instr::Grab));
                script.extend(tap(30, Space));
                script.push((54, Act::Press(arm)));
                script.push((60, Act::Release(arm)));
                script.extend(tap(96, KeyF));
                script.extend(tap(132, KeyG));
            }
            "hand" => {
                let mut sim = Sim::empty();
                sim.glyphs.push(Some(Glyph::new(
                    GlyphKind::Output(sim::Tier::One),
                    ORIGIN,
                    0,
                )));
                let recipe = Item::Machine(Machine::Arm(ArmLength::One))
                    .recipe()
                    .unwrap();
                let centre = recipe.centre(sim::Tier::One.radius()).unwrap();
                sim.place(&recipe.sim(), Hex::new(-4, 0) - centre);
                world.sim = sim;
                script.extend(carry(
                    20,
                    &[(-4, 0), (-3, 0), (-2, 0), (-1, 0), (0, 0)],
                    None,
                ));
            }
            "start" => world.sim = sim::start(),
            "clipboard-103" => {
                let text = "B0,3 A1,3 0,3-1,3\narm 1 2,0 1 FwR 1\nbonder 0,2 4";
                let set = text.parse::<Fragment>().unwrap().into_sim();
                let mut sim = Sim::empty();
                for item in set.bill() {
                    sim.receive(item);
                }
                world.sim = sim;
                world.running = false;
                script.push((2, Act::Paste(text)));
                script.push((4, Act::Press(Hex::new(-1, -1))));
            }
            "resonator" => {
                world.sim = sim::fixture(Machine::Glyph(GlyphKind::Resonator)).sim;
                world.sim.atoms[1].as_mut().unwrap().pos = Hex::new(3, 0);
                script.extend(carry(48, &[(3, 0), (2, 0), (1, 0)], None));
            }
            "resonator-sheet" => {
                let mut sim = Sim::empty();
                sim.glyphs
                    .push(Some(Glyph::new(GlyphKind::Resonator, Hex::new(-3, 0), 0)));
                let input = sim::fixture(Machine::Glyph(GlyphKind::Resonator)).sim;
                sim.place(&input, ORIGIN);
                sim.place(&input.replay(1), Hex::new(3, 0));
                world.sim = sim;
                world.period = f32::INFINITY;
            }
            "fuse-feed" => {
                use Instr::{Drop, Grab, Move, Rot, Wait};
                let (cw, ccw) = (Rot(Spin::Cw), Rot(Spin::Ccw));
                let ember = Hex::new(5, 0);
                let mut sim = Sim::empty();
                sim.glyphs.push(Some(Glyph::new(GlyphKind::Fuse, ember, 0)));
                let chain: Vec<usize> = (ember.q - sim::FUSE_LENGTH as i32 - 1..ember.q)
                    .rev()
                    .map(|q| {
                        sim.spawn(Atom {
                            kind: AtomKind::Base,
                            pos: Hex::new(q, 0),
                        })
                    })
                    .collect();
                for pair in chain.windows(2) {
                    sim.bonds.push(sim::Bond {
                        a: pair[0],
                        b: pair[1],
                        kind: sim::BondKind::Single,
                    });
                }
                let cradle = ember + DIRS[1];
                for pos in [cradle, cradle + DIRS[2]] {
                    sim.spawn(Atom {
                        kind: AtomKind::Cobalt,
                        pos,
                    });
                }
                let mut push = vec![Grab, Move(1), Drop, Move(4)];
                push.resize(12, Wait);
                sim.arms
                    .push(Arm::new(ArmLength::One, Hex::new(0, -1), 5, push));
                let mut feed = vec![Wait, Wait, Grab, cw, Drop, ccw, ccw, Grab, cw, Drop];
                feed.resize(64, Wait);
                sim.arms
                    .push(Arm::new(ArmLength::One, cradle - DIRS[4], 4, feed));
                world.sim = sim;
            }
            "converters" => {
                let mut sim = Sim::empty();
                sim.place(
                    &sim::fixture(Machine::Glyph(GlyphKind::Converter(AtomKind::Amber))).sim,
                    Hex::new(-4, 0),
                );
                sim.place(
                    &sim::fixture(Machine::Glyph(GlyphKind::Resonator)).sim,
                    Hex::new(0, 0),
                );
                sim.place(
                    &sim::fixture(Machine::Glyph(GlyphKind::Converter(AtomKind::Cobalt))).sim,
                    Hex::new(4, 0),
                );
                world.sim = sim;
            }
            "rig" | "particles" => {
                let mut sim = Sim::empty();
                let bonder = Glyph::new(GlyphKind::Bonder, Hex::new(-2, 0), 0);
                sim.glyphs.push(Some(bonder));
                for pos in bonder.slots() {
                    sim.spawn(Atom {
                        kind: AtomKind::Base,
                        pos,
                    });
                }
                let (applicator, _) = second_bond(&[]);
                sim.place(&applicator, Hex::new(3, 0));
                sim.glyphs
                    .push(Some(Glyph::new(GlyphKind::Source, Hex::new(-5, 1), 0)));
                if name == "particles" {
                    sim.arms.push(Arm::new(
                        ArmLength::One,
                        Hex::new(0, 3),
                        0,
                        vec![Instr::Grab],
                    ));
                }
                world.sim = sim;
                world.prev = world.sim.clone();
                world.period = TICK_MS / 1000.0;
            }
            "sound" => {
                let mut sim = Sim::empty();
                sim.place(
                    &sim::fixture(Machine::Glyph(GlyphKind::Bonder)).sim,
                    Hex::new(-8, 0),
                );
                let shared = Hex::new(8, 0);
                let left = Arm::new(
                    ArmLength::One,
                    Hex::new(7, 0),
                    0,
                    vec![Instr::Grab, Instr::Drop],
                );
                let mut right = Arm::new(
                    ArmLength::One,
                    Hex::new(9, 0),
                    3,
                    vec![Instr::Drop, Instr::Grab],
                );
                right.holding = true;
                sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: shared,
                });
                sim.arms.push(left);
                sim.arms.push(right);
                world.sim = sim;
                world.prev = world.sim.clone();
                world.period = TICK_MS / 1000.0;
            }
            "converter-sheet" => {
                let mut sim = Sim::empty();
                for (kind, at) in [
                    (AtomKind::Base, Hex::new(-3, -1)),
                    (AtomKind::Amber, Hex::new(-1, -1)),
                    (AtomKind::Plum, Hex::new(1, -1)),
                    (AtomKind::Cobalt, Hex::new(3, -1)),
                ] {
                    sim.spawn(Atom { kind, pos: at });
                }
                sim.glyphs.push(Some(Glyph::new(
                    GlyphKind::Converter(AtomKind::Amber),
                    Hex::new(-1, 1),
                    0,
                )));
                sim.glyphs
                    .push(Some(Glyph::new(GlyphKind::Resonator, Hex::new(1, 1), 0)));
                sim.glyphs.push(Some(Glyph::new(
                    GlyphKind::Converter(AtomKind::Cobalt),
                    Hex::new(4, 1),
                    0,
                )));
                world.sim = sim;
                world.period = f32::INFINITY;
            }
            "craft" | "copy" => {
                let mut sim = sim::start();
                sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: Hex::new(-4, 1),
                });
                world.sim = sim;
                script.extend(carry(20, &[(-4, 1), (-3, 1), (-2, 1), (-1, 1)], None));
                script.extend(carry(
                    56,
                    &[(-4, 1), (-3, 1), (-2, 1), (-1, 1), (0, 1)],
                    None,
                ));
                if name == "craft" {
                    script.extend(carry(110, &[(-1, 1), (0, 0), (1, -1), (1, -2)], None));
                    let bonder = Machine::Glyph(GlyphKind::Bonder);
                    script.push((190, Act::Lift(bonder)));
                    script.push((196, Act::Drag(Hex::new(-3, -3))));
                    script.push((202, Act::Drag(Hex::new(-2, -3))));
                    script.push((214, Act::Release(Hex::new(-2, -3))));
                } else {
                    script.extend(carry(
                        110,
                        &[(-1, 1), (-2, 0), (-3, -1), (-3, -2), (-3, -3)],
                        None,
                    ));
                    script.push((160, Act::Press(Hex::new(-5, -2))));
                    script.push((166, Act::Drag(Hex::new(-4, -3))));
                    script.push((178, Act::Drag(Hex::new(-2, -4))));
                    script.push((184, Act::Release(Hex::new(-2, -4))));
                    script.extend(tap(200, KeyCode::KeyC));
                }
            }
            name if name.starts_with("card:") => {
                let machine = look::named(&name[5..]);
                world.sim = Sim::empty();
                world.period = f32::INFINITY;
                world.motion = 0.0;
                world.set_hover(Some(Item::Machine(machine)));
                world.play = Some(Play::at(machine, ticks));
            }
            "walk" | "ghost" => {
                let mut sim = Sim::empty();
                let mut arm = Arm::new(
                    ArmLength::One,
                    Hex::new(-4, 0),
                    0,
                    [0, 0, 0, 2, 2, 3, 4, 4].map(Instr::Move).to_vec(),
                );
                arm.holding = true;
                sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: arm.hand(),
                });
                sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: ORIGIN,
                });
                sim.arms.push(arm);
                sim.arms.push(Arm::new(
                    ArmLength::One,
                    Hex::new(1, -1),
                    4,
                    vec![
                        Instr::Wait,
                        Instr::Wait,
                        Instr::Wait,
                        Instr::Grab,
                        Instr::Rot(Spin::Cw),
                        Instr::Wait,
                        Instr::Wait,
                        Instr::Rot(Spin::Ccw),
                        Instr::Drop,
                        Instr::Wait,
                        Instr::Wait,
                    ],
                ));
                world.sim = sim;
                world.focus_tape(0);
                if name == "ghost" {
                    script.extend(tap(60, Space));
                    script.extend(tap(84, KeyG));
                    script.extend(tap(108, KeyG));
                    script.extend(tap(132, KeyS));
                }
            }
            "arm-local-move-81" => {
                let tape = [0, 0, 1, 2, 3, 3, 4, 5].map(Instr::Move).to_vec();
                let mut blueprint = Sim::empty();
                blueprint
                    .arms
                    .push(Arm::new(ArmLength::One, ORIGIN, 0, tape));
                let mut rotated = blueprint.clone();
                edit::turn(&mut rotated, Spin::Cw);
                edit::turn(&mut rotated, Spin::Cw);
                let mut sim = Sim::empty();
                sim.place(&blueprint, Hex::new(-4, 1));
                sim.place(&rotated, Hex::new(4, -1));
                world.sim = sim;
                world.focus_tape(0);
            }
            "arm-lengths-102" => {
                let mut sim = Sim::empty();
                let tape = vec![Instr::Grab, Instr::Rot(Spin::Cw), Instr::Drop];
                for (length, pivot) in ArmLength::ALL.into_iter().zip([
                    Hex::new(-4, -3),
                    Hex::new(-4, 0),
                    Hex::new(-4, 3),
                ]) {
                    let arm = Arm::new(length, pivot, 0, tape.clone());
                    sim.spawn(Atom {
                        kind: AtomKind::Base,
                        pos: arm.hand(),
                    });
                    sim.arms.push(arm);
                }
                world.sim = sim;
                world.focus_tape(0);
            }
            "hold" => {
                world.lift(fresh(Item::Machine(Machine::Glyph(GlyphKind::Bonder))));
                keys = vec![(KeyD, false); 2];
            }
            "select" => {
                let walk = |f0: u32, cells: &[(i32, i32)], act: fn(Hex) -> Act| {
                    cells
                        .iter()
                        .enumerate()
                        .map(|(k, (q, r))| (f0 + 6 * k as u32, act(Hex::new(*q, *r))))
                        .collect::<Vec<_>>()
                };
                script = [(16, Act::Press(Hex::new(-3, -3)))].to_vec();
                script.extend(walk(
                    22,
                    &[(-2, -2), (-1, -1), (0, 0), (1, 1), (2, 2)],
                    Act::Drag,
                ));
                script.push((54, Act::Release(Hex::new(2, 2))));
                script.push((70, Act::Press(Hex::new(0, 0))));
                script.extend(walk(
                    76,
                    &[(1, -1), (2, -1), (3, -2), (4, -2), (5, -2)],
                    Act::Drag,
                ));
                script.extend(tap(114, KeyD));
                script.extend(tap(132, KeyD));
                script.push((152, Act::Release(Hex::new(5, -2))));
            }
            "machine-drag-88" => {
                let from = Hex::new(-3, 0);
                let to = Hex::new(3, 0);
                world.sim = Sim::empty();
                world
                    .sim
                    .glyphs
                    .push(Some(Glyph::new(GlyphKind::Bonder, from, 0)));
                world
                    .sim
                    .glyphs
                    .push(Some(Glyph::new(GlyphKind::SecondBond, Hex::new(0, 3), 1)));
                script.push((20, Act::Press(from)));
                for step in 0..=120 {
                    let point = px(from).lerp(px(to), step as f32 / 120.0);
                    script.push((21 + step, Act::DragPoint(point)));
                }
                script.push((151, Act::Release(to)));
            }
            "atom-machine-pick-92" => {
                world.sim = Sim::empty();
                world
                    .sim
                    .glyphs
                    .push(Some(Glyph::new(GlyphKind::Bonder, ORIGIN, 0)));
                world.sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: ORIGIN,
                });
                world.pointer = Some(px(ORIGIN));
                script.push((20, Act::Press(ORIGIN)));
                for step in 0..=40 {
                    let point = px(ORIGIN).lerp(px(Hex::new(-3, 0)), step as f32 / 40.0);
                    script.push((21 + step, Act::DragPoint(point)));
                }
                for step in 0..=40 {
                    let point = px(Hex::new(-3, 0)).lerp(px(ORIGIN), step as f32 / 40.0);
                    script.push((62 + step, Act::DragPoint(point)));
                }
                script.push((103, Act::Release(ORIGIN)));
                let beside = px(ORIGIN) + Vec2::new(ATOM_RADIUS + 4.0, 0.0);
                script.push((120, Act::DragPoint(beside)));
                script.push((132, Act::PressPoint(beside)));
                script.push((140, Act::DragPoint(beside + Vec2::new(DRAG_PX * 2.0, 0.0))));
                for step in 0..=60 {
                    let point = beside.lerp(px(Hex::new(3, 0)), step as f32 / 60.0);
                    script.push((141 + step, Act::DragPoint(point)));
                }
                script.push((202, Act::Release(Hex::new(3, 0))));
            }
            "machine-turn-89" => {
                world.sim = Sim::empty();
                world
                    .sim
                    .glyphs
                    .push(Some(Glyph::new(GlyphKind::Bonder, FOCUS, 0)));
                world.focus = Some(Focus::Pick(vec![Id::Glyph(0)]));
                for frame in [20, 32, 44, 56, 68, 80] {
                    script.extend(tap(frame, KeyD));
                }
            }
            "output" => {
                let mut sim = Sim::empty();
                for (k, (_, recipe)) in recipes().iter().take(3).enumerate() {
                    let at = Hex::new(k as i32 * 4 - 4, -1);
                    sim.glyphs.push(Some(Glyph {
                        kind: GlyphKind::Output(sim::Tier::One),
                        at,
                        dir: k,
                        energy: sim::ActivationEnergy::default(),
                    }));
                    sim.place(&recipe.sim(), at - recipe.centre(1).unwrap());
                }
                world.sim = sim;
            }
            "bonding" => {
                let (mut sim, _) = second_bond(&[]);
                sim.arms.push(Arm::new(
                    ArmLength::One,
                    Hex::new(1, 0),
                    1,
                    vec![Instr::Grab, Instr::Wait],
                ));
                world.sim = sim;
                world.focus_tape(0);
            }
            "amber-chain-97" => {
                let forms = ["A0,0", "B0,0 B0,1 B0,2 0,0-0,1 0,1=0,2"]
                    .map(|text| text.parse::<Form>().unwrap());
                let amber = forms[0].sim();
                let mut sim = forms[1].sim();
                let base = sim
                    .atoms
                    .iter()
                    .enumerate()
                    .find(|(id, _)| {
                        sim.bonds
                            .iter()
                            .filter(|bond| bond.a == *id || bond.b == *id)
                            .count()
                            == 1
                    })
                    .map(|(_, atom)| atom.unwrap().pos)
                    .unwrap();
                let (dir, amber_at) = DIRS
                    .iter()
                    .enumerate()
                    .map(|(dir, step)| (dir, base + *step))
                    .find(|(_, at)| sim.atom_at(*at).is_none())
                    .unwrap();
                sim.place(&amber, amber_at);
                sim.glyphs
                    .push(Some(Glyph::new(GlyphKind::Bonder, base, dir)));
                world.sim = sim;
            }
            "chorus" => {
                let mut sim = Sim::empty();
                for q in [-8, -4, 0, 4, 8] {
                    let mut arm = Arm::new(
                        ArmLength::One,
                        Hex::new(q, -1),
                        2,
                        vec![Instr::Rot(Spin::Cw)],
                    );
                    arm.holding = true;
                    sim.spawn(Atom {
                        kind: AtomKind::Base,
                        pos: arm.hand(),
                    });
                    sim.arms.push(arm);
                }
                world.sim = sim;
            }
            "rotation" => {
                let mut sim = Sim::empty();
                for (q, dir) in [(-4, 0), (4, 2)] {
                    let pivot = Hex::new(q, 0);
                    let mut arm = Arm::new(ArmLength::One, pivot, dir, Vec::new());
                    arm.holding = true;
                    sim.spawn(Atom {
                        kind: AtomKind::Base,
                        pos: arm.hand(),
                    });
                    sim.arms.push(arm);
                    let glyph = Glyph {
                        kind: GlyphKind::Bonder,
                        at: Hex::new(q, 2),
                        dir,
                        energy: sim::ActivationEnergy::default(),
                    };
                    sim.glyphs.push(Some(glyph));
                    let ends: Vec<usize> = glyph
                        .slots()
                        .map(|pos| {
                            sim.spawn(Atom {
                                kind: AtomKind::Base,
                                pos,
                            })
                        })
                        .collect();
                    sim.bonds.push(Bond {
                        a: ends[0],
                        b: ends[1],
                        kind: BondKind::Single,
                    });
                }
                world.sim = sim;
            }
            "delete" => {
                let mut sim = Sim::empty();
                let chain: Vec<usize> = [DIRS[3], ORIGIN, DIRS[0]]
                    .iter()
                    .map(|pos| {
                        sim.spawn(Atom {
                            kind: AtomKind::Base,
                            pos: *pos,
                        })
                    })
                    .collect();
                for pair in chain.windows(2) {
                    sim.bonds.push(Bond {
                        a: pair[0],
                        b: pair[1],
                        kind: BondKind::Single,
                    });
                }
                world.sim = sim;
                script.extend(tap(30, Space));
                script.push((54, Act::Press(ORIGIN)));
                script.push((60, Act::Release(ORIGIN)));
                script.extend(tap(96, KeyZ));
            }
            "overlap" => {
                let mut sim = Sim::empty();
                sim.glyphs
                    .push(Some(Glyph::new(GlyphKind::Bonder, Hex::new(-3, 0), 0)));
                sim.glyphs
                    .push(Some(Glyph::new(GlyphKind::SecondBond, Hex::new(1, 0), 1)));
                world.sim = sim;
                script.extend(carry(30, &[(-3, 0), (-2, 0), (-1, 0), (0, 0)], None));
                script.extend(carry(96, &[(-3, 0), (-2, 0), (-1, 0)], None));
            }
            "base" => {
                let mut sim = Sim::empty();
                sim.glyphs
                    .push(Some(Glyph::new(GlyphKind::Bonder, Hex::new(-2, 0), 0)));
                sim.arms
                    .push(Arm::new(ArmLength::One, Hex::new(2, 0), 0, Vec::new()));
                world.sim = sim;
                script.extend(carry(30, &[(2, 0), (1, 0), (0, 0), (-1, 0)], None));
                script.extend(carry(96, &[(2, 0), (1, 0), (0, 0)], None));
            }
            "refuse" => {
                let mut sim = Sim::empty();
                sim.glyphs
                    .push(Some(Glyph::new(GlyphKind::Bonder, Hex::new(-2, 0), 0)));
                sim.arms.push(Arm::new(
                    ArmLength::One,
                    Hex::new(1, 0),
                    0,
                    vec![Instr::Grab],
                ));
                sim.receive(Item::Machine(Machine::Arm(ArmLength::One)));
                sim.receive(Item::Token(Instr::Grab));
                world.sim = sim;
                script.extend(tap(20, Space));
                script.push((30, Act::Press(Hex::new(-5, -3))));
                script.push((36, Act::Drag(Hex::new(0, 1))));
                script.push((42, Act::Drag(Hex::new(4, 3))));
                script.push((48, Act::Release(Hex::new(4, 3))));
                script.push((72, Act::Paste("arm 1 0,0 2 F 0\nbonder 0,3 2")));
                script.push((96, Act::Press(Hex::new(2, -4))));
                script.push((150, Act::Press(Hex::new(-2, 0))));
                script.extend(tap(168, KeyZ));
                script.push((192, Act::Paste("arm 1 0,0 2 F 0\nbonder 0,3 2")));
                script.push((216, Act::Press(Hex::new(2, -4))));
            }
            "reification" => {
                let machine = Machine::Glyph(GlyphKind::Reification);
                let form = machine.recipe().unwrap();
                let centre = form.centre(sim::Tier::Two.radius()).unwrap();
                let mut sim = Sim::empty();
                sim.place(&form.sim(), Hex::new(-4, 0) - centre);
                let centre_atom = sim.atom_at(Hex::new(-4, 0)).unwrap();
                sim.atoms[centre_atom].as_mut().unwrap().kind = AtomKind::Amber;
                sim.glyphs
                    .push(Some(Glyph::new(GlyphKind::Reification, Hex::new(-4, 0), 0)));
                sim.receive(Item::Atom(AtomKind::Base));
                sim.receive(Item::Atom(AtomKind::Base));
                world.sim = sim;
                script.push((52, Act::Paste("B0,0 B1,0 0,0-1,0")));
                script.push((58, Act::Press(Hex::new(3, 0))));
            }
            "pivot" => {
                let mut sim = Sim::empty();
                let mut arm = Arm::new(
                    ArmLength::One,
                    Hex::new(0, 0),
                    0,
                    vec![
                        Instr::Rot(Spin::Ccw),
                        Instr::Pivot(Spin::Cw),
                        Instr::Pivot(Spin::Cw),
                        Instr::Rot(Spin::Cw),
                    ],
                );
                arm.holding = true;
                let a = sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: arm.hand(),
                });
                let b = sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: arm.hand() + DIRS[0],
                });
                sim.bonds.push(Bond {
                    a,
                    b,
                    kind: BondKind::Single,
                });
                sim.arms.push(arm);
                world.sim = sim;
            }
            "twohands" => {
                let mut sim = Sim::empty();
                sim.arms.push(Arm::new(
                    ArmLength::One,
                    Hex::new(0, 0),
                    0,
                    vec![Instr::Grab, Instr::Rot(Spin::Cw)],
                ));
                sim.arms.push(Arm::new(
                    ArmLength::One,
                    Hex::new(2, -2),
                    4,
                    vec![Instr::Grab, Instr::Wait],
                ));
                let a = sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: Hex::new(1, 0),
                });
                let b = sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: Hex::new(1, -1),
                });
                sim.bonds.push(Bond {
                    a,
                    b,
                    kind: BondKind::Single,
                });
                world.sim = sim;
                world.focus_tape(0);
            }
            "heldeat" => {
                let (mut sim, _) = second_bond(&[Hex::new(0, 0)]);
                let mut eaten = Arm::new(
                    ArmLength::One,
                    Hex::new(0, -1),
                    0,
                    vec![
                        Instr::Wait,
                        Instr::Wait,
                        Instr::Wait,
                        Instr::Rot(Spin::Ccw),
                        Instr::Wait,
                    ],
                );
                eaten.holding = true;
                sim.arms.push(eaten);
                sim.arms.push(Arm::new(
                    ArmLength::One,
                    Hex::new(1, 0),
                    3,
                    vec![Instr::Grab, Instr::Rot(Spin::Ccw), Instr::Drop, Instr::Wait],
                ));
                world.sim = sim;
                world.focus_tape(0);
            }
            "heldout" => {
                let mut sim = Sim::empty();
                sim.glyphs.push(Some(Glyph::new(
                    GlyphKind::Output(sim::Tier::One),
                    Hex::new(2, -1),
                    0,
                )));
                let a = sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: Hex::new(1, -1),
                });
                let b = sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: Hex::new(2, -1),
                });
                sim.bonds.push(Bond {
                    a,
                    b,
                    kind: BondKind::Double,
                });
                let mut arm = Arm::new(ArmLength::One, Hex::new(0, -1), 0, vec![Instr::Wait]);
                arm.holding = true;
                sim.arms.push(arm);
                world.sim = sim;
                world.focus_tape(0);
            }
            "caught" => {
                let mut sim = Sim::empty();
                sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: Hex::new(3, -1),
                });
                let mut closed = Arm::new(ArmLength::One, Hex::new(0, 0), 0, vec![Instr::Wait]);
                closed.holding = true;
                sim.arms.push(closed);
                sim.arms.push(Arm::new(
                    ArmLength::One,
                    Hex::new(2, 0),
                    1,
                    vec![
                        Instr::Grab,
                        Instr::Rot(Spin::Cw),
                        Instr::Rot(Spin::Cw),
                        Instr::Rot(Spin::Cw),
                    ],
                ));
                world.sim = sim;
                world.focus_tape(1);
            }
            "grabnothing" => {
                let mut sim = Sim::empty();
                sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: Hex::new(2, -1),
                });
                sim.arms.push(Arm::new(
                    ArmLength::One,
                    Hex::new(0, 0),
                    0,
                    vec![Instr::Grab, Instr::Wait, Instr::Rot(Spin::Cw), Instr::Wait],
                ));
                sim.arms.push(Arm::new(
                    ArmLength::One,
                    Hex::new(2, 0),
                    2,
                    vec![Instr::Grab, Instr::Rot(Spin::Cw), Instr::Drop, Instr::Wait],
                ));
                world.sim = sim;
                world.focus_tape(0);
            }
            "dropfirst" | "grabfirst" => {
                let mut sim = Sim::empty();
                sim.spawn(Atom {
                    kind: AtomKind::Base,
                    pos: Hex::new(1, -1),
                });
                let dropper = Arm::new(
                    ArmLength::One,
                    Hex::new(1, 0),
                    2,
                    vec![Instr::Grab, Instr::Drop, Instr::Wait],
                );
                let grabber = Arm::new(
                    ArmLength::One,
                    Hex::new(1, -2),
                    5,
                    vec![Instr::Wait, Instr::Grab, Instr::Wait],
                );
                let dropper_first = name == "dropfirst";
                sim.arms = if dropper_first {
                    vec![dropper, grabber]
                } else {
                    vec![grabber, dropper]
                };
                world.sim = sim;
                world.focus_tape(usize::from(dropper_first));
            }
            other => panic!("unknown scene {other}"),
        }
        world.sim = world.sim.replay(ticks);
        world.viewer.prev = world.sim.clone();
        let typed = typed(&keys);
        let warm = typed
            .last()
            .map_or(WARM, |(frame, _)| (frame + 2).max(WARM));
        script.extend(typed);
        (world, frame, script, warm)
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
            world.period = tick_ms / 1000.0;
            world.motion = motion;
            (play * world.period / FRAME.as_secs_f32()).round() as u32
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
        world.viewer.period = f32::INFINITY;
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
        let (mut keyboard, mut mouse, mut motion, mut inventory, mut buttons, board) = input;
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
            if act.card(&mut *world, &viewport) {
                continue;
            }
            match act {
                Act::Down(code) => {
                    keyboard.write(key(code, ButtonState::Pressed, window));
                }
                Act::Up(code) => {
                    keyboard.write(key(code, ButtonState::Released, window));
                }
                Act::Press(cell) => {
                    world.pointer = Some(px(cell));
                    world.press(px(cell), px(cell));
                }
                Act::PressPoint(point) => {
                    world.pointer = Some(point);
                    world.press(point, point);
                }
                Act::Drag(cell) => {
                    world.pointer = Some(px(cell));
                    world.drag(px(cell));
                }
                Act::DragPoint(point) => {
                    world.pointer = Some(point);
                    world.drag(point);
                }
                Act::Release(cell) => {
                    world.pointer = Some(px(cell));
                    world.release(Some(cell));
                }
                Act::Lift(item) => world.lift_inventory(item.into()),
                Act::Paste(text) => {
                    world.paste_text(text);
                }
                Act::CursorOnCard(index, offset) => {
                    let card = &world.pinned[index];
                    primary.set_cursor_position(Some(viewport.screen(card.anchor) + offset));
                }
                Act::PressInventory(item) => {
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
                Act::Nudge(delta) => {
                    for (_, _, mut interaction) in &mut inventory {
                        *interaction = Interaction::None;
                    }
                    let from = primary.cursor_position().unwrap_or_default();
                    primary.set_cursor_position(Some(from + delta));
                    motion.write(MouseMotion { delta });
                }
                Act::Mouse(button, state) => {
                    mouse.write(MouseButtonInput {
                        button,
                        state,
                        window,
                    });
                }
                Act::EndCard => {
                    buttons.release(MouseButton::Left);
                }
                Act::PanBoard(delta) => {
                    board_transform.translation += delta.extend(0.0);
                }
                Act::ZoomBoard(notches) => {
                    let mut viewport =
                        window_viewport(&primary, &board_transform, &board_projection).unwrap();
                    let centre = viewport.size / 2.0;
                    if let Some(destination) = world.zoom(&mut viewport, centre, notches, true) {
                        world.enter(destination);
                        world.reframe(&mut viewport);
                    }
                    let Projection::Orthographic(ortho) = &mut *board_projection else {
                        unreachable!()
                    };
                    ortho.scale = viewport.scale;
                    board_transform.translation = viewport.cam.extend(0.0);
                }
                Act::BeginPin(_, _)
                | Act::MoveCard(_, _)
                | Act::WheelCard(_, _)
                | Act::FocusCard(_) => unreachable!(),
            }
        }
        let warm = shot.warm;
        if shot.frames == warm && shot.clip.is_some() {
            world.running = true;
            world.since = 0.0;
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
            world.running = true;
            world.since = world.period;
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
    use sim::AtomKind;
    use std::ops::Add;
    use ziral_editor::edit::{Back, Pinned, held_poses};
    use ziral_editor::geometry::footprint;
    use ziral_editor::testing::*;

    #[test]
    fn a_pan_relays_only_the_cells_entering_and_leaving_the_view() {
        let mut ids = bevy::ecs::world::World::new();
        let old = Tiling::Cells {
            r0: -3,
            r1: 4,
            x0: -5,
            x1: 6,
        };
        let laid: Vec<(Entity, Option<Hex>)> = old
            .cells()
            .into_iter()
            .map(|h| (ids.spawn_empty().id(), Some(h)))
            .collect();
        let panned = Tiling::Cells {
            r0: -3,
            r1: 4,
            x0: -4,
            x1: 7,
        };
        let (gone, new) = panned.relay(Some(old), laid.clone());
        assert_eq!((gone.len(), new.len()), (8, 8));
        let mut after: Vec<Hex> = laid
            .iter()
            .filter(|(e, _)| !gone.contains(e))
            .filter_map(|(_, h)| *h)
            .chain(new)
            .collect();
        let mut want = panned.cells();
        after.sort_by_key(|h| (h.r, h.q));
        want.sort_by_key(|h| (h.r, h.q));
        assert_eq!(after, want);
        let (gone, new) = panned.relay(None, laid.clone());
        assert_eq!((gone.len(), new.len()), (laid.len(), want.len()));
        let slab = ids.spawn_empty().id();
        let (gone, new) = Tiling::Slab(IVec2::ZERO, IVec2::ONE)
            .relay(Some(old), laid.iter().copied().chain([(slab, None)]));
        assert_eq!((gone.len(), new.len()), (laid.len() + 1, 0));
    }

    #[test]
    fn portal_copy_drives_its_instrument_motion_and_emitter_once_per_click_across_ticks() {
        let mut game = portal_copy_game();
        let at = game.portal(0).at;
        let pickup = sound::ActionCue::of(sound::Action::Pickup, &game.portal(0).sim);
        for _ in 0..2 {
            game.press(px(at), px(at));
            game.release(Some(at));
            game.key(KeyCode::Escape, false);
            game.release(Some(at));
        }
        assert_eq!(game.actions, [pickup; 2]);
        game.advance(0.2);
        game.overworld.edit().step();
        let tick = game.score.take().unwrap();
        let hits = sound::score(&tick);
        assert_eq!(hits.len(), 2);
        assert!(hits.iter().all(|hit| hit.machine == Machine::Portal
            && hit.at == at
            && hit.instrument == sound::instrument(Machine::Portal)));
        assert_eq!(game.responses.len(), 2);
        let mut frame = Frame::settled(game.sim());
        frame.responses = &game.responses;
        let answers = responses(&frame, Machine::Portal, 0);
        assert_eq!(answers.clone().count(), 2);
        let pulse: f32 = answers.map(|(_, phase)| rig::pulse(true, phase)).sum();
        assert!(pulse > 1.99);
        assert_eq!(responses(&frame, Machine::Portal, 1).count(), 0);
        let (event, elapsed) = &game.responses[0];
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
        assert!(game.responses.is_empty());
        assert!(sound::score(&game.score.take().unwrap()).is_empty());
        game.enter(Some(0));
        game.advance(0.4);
        game.advance(0.4);
        assert!(game.overworld.score.is_none());
    }

    #[test]
    fn portal_copy_ignores_drags_and_cancelled_presses_and_empty_contents_clear_the_clipboard() {
        let mut game = portal_copy_game();
        let at = game.portal(0).at;
        game.press(px(at), px(at));
        game.release(None);
        assert!(game.clipboard.is_none());
        game.press(px(at), px(at));
        game.drag(px(at) + Vec2::splat(DRAG_PX * 2.0));
        game.release(Some(Hex::new(-3, 0)));
        assert!(game.clipboard.is_none());
        assert!(game.responses.is_empty());
        assert!(game.score.is_none());
        let at = game.portal(0).at;
        assert_eq!(at, Hex::new(-3, 0));
        game.overworld.sim.portals[0].as_mut().unwrap().sim = Sim::empty();
        game.press(px(at), px(at));
        game.release(Some(at));
        assert!(
            matches!(game.clipboard.take(), Some(ClipboardRequest::Write(text)) if text.is_empty())
        );
        assert_eq!(sound::score(&game.score.take().unwrap()).len(), 1);
        let mut session = session::Session::new(&game.state());
        session.paste(&mut game, "");
        assert!(!game.holding());
    }

    #[test]
    fn portal_encounter_palette_hides_locked_rows_and_counts_and_restores_them_outside() {
        let base = Item::Atom(AtomKind::Base);
        let amber = Item::Atom(AtomKind::Amber);
        let mut sim = sim::start();
        sim.receive(base);
        let mut game = Game::new(sim);
        game.enter(Some(0));
        let mut app = App::new();
        app.insert_resource(game).add_systems(Update, tally);
        let visible = app
            .world_mut()
            .spawn((PaletteRow(base), Node::default()))
            .id();
        let locked = app
            .world_mut()
            .spawn((PaletteRow(amber), Node::default()))
            .id();
        let count = app
            .world_mut()
            .spawn((
                Tally {
                    item: base,
                    shown: None,
                },
                Node::default(),
            ))
            .id();
        app.update();
        assert_eq!(
            app.world().get::<Node>(visible).unwrap().display,
            Display::Flex
        );
        assert_eq!(
            app.world().get::<Node>(locked).unwrap().display,
            Display::None
        );
        assert_eq!(
            app.world().get::<Node>(count).unwrap().display,
            Display::None
        );
        app.world_mut()
            .resource_mut::<Game>()
            .overworld
            .sim
            .receive(amber);
        app.update();
        assert_eq!(
            app.world().get::<Node>(locked).unwrap().display,
            Display::Flex
        );
        app.world_mut().resource_mut::<Game>().enter(None);
        app.update();
        assert_eq!(
            app.world().get::<Node>(count).unwrap().display,
            Display::Flex
        );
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
                app.world_mut().resource_mut::<Game>().enter(Some(0));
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
                                && material.0 == kiln.fired(look::atom(atom.kind).skin).2[1]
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
    fn portal_floor_covers_its_window_with_the_boards_tile_mapping() {
        use bevy::mesh::VertexAttributeValues::Float32x2;
        let hexagon = RegularPolygon::new(1.0, 6).mesh().build();
        let corners = hexagon.attribute(Mesh::ATTRIBUTE_POSITION).unwrap();
        let Some(Float32x2(corner_uvs)) = hexagon.attribute(Mesh::ATTRIBUTE_UV_0) else {
            panic!("the board's tile carries uvs")
        };
        let corner = |k: usize| {
            (
                Vec2::from_slice(&corners.as_float3().unwrap()[k]),
                Vec2::from(corner_uvs[k]),
            )
        };
        let ((p0, u0), (p1, u1), (p2, u2)) = (corner(0), corner(1), corner(2));
        let map = Mat2::from_cols(u1 - u0, u2 - u0) * Mat2::from_cols(p1 - p0, p2 - p0).inverse();
        let mut tall = Sim::empty();
        for pos in [ORIGIN, Hex::new(0, 4)] {
            tall.spawn(sim::Atom {
                kind: sim::AtomKind::Base,
                pos,
            });
        }
        for sim in [
            Sim::empty(),
            fixture(Machine::Arm(ArmLength::One)).sim,
            tall,
        ] {
            let fit = PortalView::of(&sim);
            let layout = |mesh: &Mesh| {
                mesh.attributes()
                    .map(|(attribute, _)| attribute.id)
                    .collect::<Vec<_>>()
            };
            let mut area = 0.0;
            for (skin, floor) in portal_floor(&fit) {
                assert_eq!(
                    layout(&floor),
                    layout(&hexagon),
                    "the floor is laid like a tile"
                );
                let positions = floor
                    .attribute(Mesh::ATTRIBUTE_POSITION)
                    .unwrap()
                    .as_float3()
                    .unwrap();
                let Some(Float32x2(uvs)) = floor.attribute(Mesh::ATTRIBUTE_UV_0) else {
                    panic!("the floor carries uvs")
                };
                let indices: Vec<usize> = floor.indices().unwrap().iter().collect();
                for triangle in indices.chunks(3) {
                    let [a, b, c] = [0, 1, 2].map(|k| Vec2::from_slice(&positions[triangle[k]]));
                    area += (b - a).perp_dot(c - a).abs() / 2.0;
                    let cell = hex_at(fit.center + (a + b + c) / 3.0);
                    assert_eq!(skin, look::tile(cell, true), "{cell:?} wears its own tile");
                    for &i in triangle {
                        let at = Vec2::from_slice(&positions[i]);
                        assert!(
                            at.abs().max_element() <= fit.side / 2.0 + 1e-3,
                            "{at} lies outside the window"
                        );
                        let local = (fit.center + at - px(cell)) / HEX;
                        assert!(
                            Vec2::from(uvs[i]).distance(u0 + map * (local - p0)) < 1e-4,
                            "{at} samples its tile off the board's mapping"
                        );
                    }
                }
            }
            assert!(
                (area - fit.side * fit.side).abs() < 1e-3 * fit.side * fit.side,
                "the floor covers {area} of a {} window",
                fit.side * fit.side
            );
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
        game.overworld.prev.portals = game.overworld.sim.portals.clone();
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
                        .is_ok_and(|m| look::ETHEREAL.iter().any(|skin| m.0 == kiln.fired(*skin).2[1]))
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
            session::Input::Focus(Some(0)),
            session::Input::Frame(0.4),
            session::Input::Key(KeyCode::KeyG, false),
            session::Input::Tape { arm: 0, cursor: 3 },
            session::Input::Key(KeyCode::KeyZ, false),
            session::Input::Focus(None),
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
                game.enter(Some(0));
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
        game.enter(Some(0));
        game.key(KeyCode::KeyG, false);
        let mut session = session::Session::new(&game.state());
        session.send(&mut game, session::Input::Refill);
        assert_eq!(game.ghosts(), 1);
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
                        assert!(game.enter(Some(0)));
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
            let mut w = lone(vec![Glyph::new(GlyphKind::Source, ORIGIN, 0)], vec![]);
            let home = Hex::new(8, 0);
            let set = form::source_upgrade().sim();
            w.sim.place(&set, home);
            if blocked {
                w.sim
                    .arms
                    .push(Arm::new(ArmLength::One, DIRS[0], 0, vec![]));
            }
            let before = serde_json::to_vec(&w.sim).unwrap();
            let id = w
                .sim
                .atom_at(home.add(form::source_upgrade().atoms()[0].0))
                .unwrap();
            let cell = w.sim.atoms[id].unwrap().pos;
            lift_at(&mut w, cell);
            w.release(Some(ORIGIN));
            if blocked {
                assert_eq!(serde_json::to_vec(&w.sim).unwrap(), before);
                assert!(w.score.is_none());
            } else {
                assert_eq!(w.sim.glyphs[0].unwrap().kind, GlyphKind::SourceTwo);
                assert_eq!(w.sim.atoms.iter().flatten().count(), 0);
                let tick = w.score.take().unwrap();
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
                w.release(Some(ORIGIN));
                assert!(w.score.is_none());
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
                let n = world.ghosts();
                assert_eq!(marks.0.0, n);
                assert_eq!(marks.1.map_or(0, |children| children.len()), n as usize);
                for material in kiln.skins.iter().flat_map(|(_, _, fired)| fired) {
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

    #[test]
    fn the_material_response_colour_is_linear_amber() {
        let srgb = Glaze::Amber.color().to_srgba();
        let expected =
            [srgb.red, srgb.green, srgb.blue].map(|c| to_linear((c * 255.0).round() as u8));
        let full = response(sim::ActivationEnergy::FULL.level());
        assert_eq!(full.x, 1.0);
        assert_eq!(response(0).x, 0.0);
        for (actual, expected) in [full.y, full.z, full.w].into_iter().zip(expected) {
            assert!(
                (actual - expected).abs() < 0.00001,
                "{actual} vs {expected}"
            );
        }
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
            let (world, ..) = shot::scene(view, 0);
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
        let expected = look::tests::grout_color().to_srgba();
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
    fn every_machine_outline_encloses_all_its_tiles_without_internal_edges() {
        for machine in Machine::ALL {
            for dir in 0..6 {
                let cells: Vec<_> = footprint(machine)
                    .into_iter()
                    .map(|cell| cell.at.turned(dir).add(Hex::new(7, -4)))
                    .collect();
                let edges = footprint_edges(&cells);
                let area: f32 = edges.iter().map(|[a, b]| a.perp_dot(*b) / 2.0).sum();
                let expected = cells.len() as f32 * 3.0 * 3f32.sqrt() * HEX * HEX / 2.0;
                assert!((area - expected).abs() < 0.1, "{machine:?} {dir}");
                for [a, b] in &edges {
                    assert!((a.distance(*b) - HEX).abs() < 0.001);
                    assert_eq!(
                        edges
                            .iter()
                            .filter(|[next, _]| next.distance(*b) < 0.001)
                            .count(),
                        1,
                        "{machine:?} {dir}"
                    );
                    let midpoint = (*a + *b) / 2.0;
                    let inward = Vec2::new(a.y - b.y, b.x - a.x).normalize();
                    assert!(cells.contains(&hex_at(midpoint + inward)));
                    assert!(!cells.contains(&hex_at(midpoint - inward)));
                }
            }
        }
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
                    world.running = false;
                    world.refill();
                    match (case / 2) % 3 {
                        0 => {
                            world.sim.arms.push(Arm::new(ArmLength::One, ORIGIN, 0, tape));
                            world.prev = world.sim.clone();
                            world.pick(vec![Id::Arm(0)]);
                        }
                        1 => {
                            world.lift_inventory(Item::Machine(Machine::Arm(ArmLength::One)));
                            world.release(Some(ORIGIN));
                            world.sim.arms[0].tape = tape;
                            world.prev = world.sim.clone();
                        }
                        _ => {
                            let mut set = Sim::empty();
                            set.arms.push(Arm::new(ArmLength::One, ORIGIN, 0, tape));
                            assert!(world.paste_text(&Fragment::of(&set).unwrap().to_string()));
                            world.release(Some(ORIGIN));
                        }
                    }
                    assert_eq!(world.focus, Some(Focus::Pick(vec![Id::Arm(0)])));
                    *game = Game::from_world(world);
                    let (mut transform, mut projection) = camera.into_inner();
                    transform.translation = Vec3::ZERO;
                    let Projection::Orthographic(ortho) = &mut *projection else { unreachable!() };
                    ortho.scale = [0.1, 0.5, 4.0][case / 6];
                } else if step == 2 {
                    game.press(px(ORIGIN), px(ORIGIN));
                    game.release(Some(ORIGIN));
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
                    game.focus.clone(),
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
        let (mut world, _, _, _) = shot::scene("walk", 0);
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
        assert_eq!(w.focus, picked(&[Id::Atom(1)]));
        assert_eq!(atoms(&w).len(), 3);
        let w = played("delete", 100);
        assert_eq!(w.focus, None);
        assert_eq!(atoms(&w), vec![DIRS[3], DIRS[0]]);
        assert!(w.sim.bonds.is_empty());
        assert!(!w.running);
    }

    fn paused(n: usize) -> World {
        let (mut w, _, _, _) = shot::scene("walk", 2);
        stock_consumables(&mut w);
        for _ in 0..n {
            w.key(KeyCode::KeyG, false);
        }
        w
    }

    #[test]
    fn n_presses_of_g_show_one_replay_of_n_ticks_from_ghost0_and_leave_it_untouched() {
        let w = paused(0);
        let ghost0 = w.sim.clone();
        let w = paused(5);
        let (_, expected_events) = w.sim.replayed(5);
        assert_eq!(w.ghosts(), 5);
        assert_eq!(w.sim, ghost0);
        assert_eq!(*w.shown(), w.sim.replay(5));
        assert_eq!(w.prev, w.sim.replay(4));
        assert_eq!(w.events, expected_events);
        assert_ne!(*w.shown(), ghost0);
        assert_eq!(w.since, 0.0);
    }

    #[test]
    fn a_tape_edit_at_n_re_sims_to_the_ghost_n_of_stepping_from_scratch_with_that_tape() {
        let mut w = paused(3);
        w.focus_tape(0);
        w.key(KeyCode::Home, false);
        w.key(KeyCode::KeyD, false);
        assert_eq!(w.sim.arms[0].tape[0], Instr::Rot(Spin::Cw));
        let mut scratch = paused(3);
        scratch.sim.arms[0].tape.insert(0, Instr::Rot(Spin::Cw));
        scratch.sim = after_spending(&scratch.sim, Item::Token(Instr::Rot(Spin::Cw)), 1);
        assert_eq!(w.sim, scratch.sim);
        scratch.resim(3);
        assert_eq!(w.ghosts(), 3);
        assert_eq!(*w.shown(), *scratch.shown());
        assert_eq!(*w.shown(), w.sim.replay(3));
        assert_eq!(w.prev, *w.shown());
        assert_eq!(w.focus, Some(Focus::Tape { arm: 0, cursor: 1 }));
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
        w.press(beside, beside);
        w.drag(beside + Vec2::new(DRAG_PX * 2.0, 0.0));
        let to = pivot.add(Hex::new(3, 0));
        w.pointer = Some(px(to));
        w.release(Some(to));
        assert_eq!(w.focus, picked(&[Id::Arm(0)]));
        w.key(KeyCode::KeyD, false);
        w.key(KeyCode::KeyC, false);
        w.key(KeyCode::KeyX, false);
        w.key(KeyCode::KeyZ, false);
        w.lift(fresh(Item::Machine(Machine::Arm(ArmLength::One))));
        w.place(Some(Hex::new(5, 5)));
        assert_eq!(w.sim, ghost0);
        assert_eq!(*w.shown(), ghost4);
        assert_eq!(w.focus, None);
        assert_eq!(w.refused, None);
    }

    #[test]
    fn z_on_an_arm_held_at_a_ghost_frame_keeps_it_out_of_the_world_and_in_the_hand() {
        let mut w = paused(4);
        let pivot = w.shown().arms[0].pivot;
        let start = px(pivot) + Vec2::new(ATOM_RADIUS + 4.0, 0.0);
        w.press(start, start);
        let pointer = start + Vec2::new(DRAG_PX * 2.0, 0.0);
        w.pointer = Some(pointer);
        w.drag(pointer);
        let before = w.focus.clone();
        w.key(KeyCode::KeyZ, false);
        assert_eq!(w.focus, before);
        let Some(Focus::Hold { set, .. }) = &w.focus else {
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
        w.press(px(pivot), px(pivot));
        let pointer = px(pivot) + Vec2::new(DRAG_PX * 2.0, 0.0);
        w.pointer = Some(pointer);
        w.drag(pointer);
        assert!(
            matches!(&w.focus, Some(Focus::Hold { set, .. }) if set.arms.len() == 1 && set.atoms.iter().flatten().count() == 1)
        );
        let item = Item::Machine(Machine::Glyph(GlyphKind::Bonder));
        let (sim, ghost, focus, running, since) = (
            w.sim.clone(),
            w.ghost.clone(),
            w.focus.clone(),
            w.running,
            w.since,
        );
        w.key(KeyCode::KeyG, false);
        w.key(KeyCode::KeyS, false);
        w.key(KeyCode::Space, false);
        w.set_cap(item, 1);
        w.advance(w.period);
        assert_eq!(
            (
                w.sim,
                w.viewer.ghost,
                w.viewer.focus,
                w.viewer.running,
                w.viewer.since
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
        w.lift(fresh(Item::Machine(Machine::Glyph(GlyphKind::Bonder))));
        w.place(Some(at));
        let placed = Some(bonder(at, 0));
        assert_eq!(w.sim.glyphs.last().copied(), Some(placed));
        assert_eq!(w.shown().glyphs.last().copied(), Some(placed));
        assert_eq!(w.ghosts(), 2);
        assert_eq!(*w.shown(), w.sim.replay(2));
        assert_eq!(w.sim.arms, ghost0.arms);
        assert_eq!(w.focus, picked(&[Id::Glyph(0)]));
        w.key(KeyCode::KeyZ, false);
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

        w.focus_tape(0);
        w.key(KeyCode::ArrowLeft, false);
        w.key(KeyCode::KeyF, false);
        let focus = w.focus.clone();
        let tape = w.sim.arms[0].tape.clone();
        w.key(KeyCode::KeyG, false);
        w.key(KeyCode::KeyG, false);
        w.key(KeyCode::KeyS, false);
        assert_eq!(w.ghosts(), 1);
        assert_eq!(w.sim.arms[0].tape, tape);
        assert_eq!(w.shown().arms[0].tape, tape);
        assert_eq!(w.focus, focus);
    }

    #[test]
    fn s_at_ghost0_is_a_no_op() {
        let mut w = paused(0);
        w.focus_tape(0);
        let (sim, prev, focus, since) = (w.sim.clone(), w.prev.clone(), w.focus.clone(), w.since);
        w.key(KeyCode::KeyS, false);
        assert_eq!(w.ghosts(), 0);
        assert_eq!(w.ghost, None);
        assert_eq!(
            (w.sim, w.viewer.prev, w.viewer.focus, w.viewer.since),
            (sim, prev, focus, since)
        );
    }

    #[test]
    fn the_overlap_scene_refuses_the_first_drop_and_lands_the_second() {
        let w = played("overlap", 70);
        assert_eq!(w.sim.glyphs[0], Some(bonder(Hex::new(-3, 0), 0)));
        let w = played("overlap", 130);
        assert_eq!(w.sim.glyphs[0], Some(bonder(Hex::new(-1, 0), 0)));
        assert_eq!(w.sim.glyphs.len(), 2);
    }

    #[test]
    fn the_base_scene_refuses_the_first_drop_and_lands_the_second() {
        let w = played("base", 70);
        assert_eq!(w.sim.arms[0].pivot, Hex::new(2, 0));
        let w = played("base", 130);
        assert_eq!(w.sim.arms[0].pivot, ORIGIN);
        assert_eq!(w.sim.glyphs[0], Some(bonder(Hex::new(-2, 0), 0)));
    }

    #[test]
    fn nothing_in_a_shipped_layout_shares_a_cell_but_an_atom_on_a_glyph() {
        let scenes = shot::SCENES
            .iter()
            .map(|name| (name.to_string(), shot::scene(name, 0).0.sim));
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
    fn counts_at_cap_eight_have_their_exponential_full_pips_and_fraction() {
        let expected = [
            (0, (0, 0.0)),
            (1, (1, 0.0)),
            (2, (2, 0.0)),
            (3, (2, 0.5)),
            (4, (3, 0.0)),
            (5, (3, 0.25)),
            (7, (3, 0.75)),
            (8, (4, 0.0)),
        ];
        for (count, representation) in expected {
            assert_eq!(pips(count, 8), representation);
        }
    }

    #[test]
    fn coplanar_strokes_keep_painter_order_when_the_canvas_recycles_entities() {
        let mut app = App::new();
        app.init_resource::<Assets<Mesh>>();
        app.add_systems(
            Update,
            |mut commands: Commands, mut placed: Placed, mut frame: Local<u32>| {
                let depths = [0.2_f32, 0.1, 0.1, 0.1_f32.next_up()];
                let mut strokes: Vec<_> = depths
                    .into_iter()
                    .enumerate()
                    .map(|(i, z)| Stroke {
                        ink: match i {
                            0 => Ink::Color(default(), default()),
                            1 => Ink::Lit(default(), default()),
                            2 => Ink::Sprite(default()),
                            _ => Ink::Symbol(Instr::Wait),
                        },
                        layers: RenderLayers::default(),
                        transform: Transform::from_xyz(i as f32, 0.0, z),
                    })
                    .collect();
                if *frame == 1 {
                    let mut stroke = strokes.remove(1);
                    stroke.transform.translation = Vec3::new(4.0, 0.0, 0.2);
                    strokes = vec![stroke];
                }
                Canvas::commit(strokes, &mut commands, &mut placed);
                *frame += 1;
            },
        );
        for count in [4, 1, 4] {
            app.update();
            let mut placed: Vec<_> = app
                .world_mut()
                .query_filtered::<&Transform, With<Fill>>()
                .iter(app.world())
                .map(|at| (at.translation.x as usize, at.translation.z))
                .collect();
            placed.sort_by_key(|(i, _)| *i);
            assert_eq!(placed.len(), count);
            if count == 1 {
                assert_eq!(placed, [(4, 0.2)]);
            } else {
                assert_eq!(placed[0], (0, 0.2));
                assert_eq!(placed[1], (1, 0.1));
                assert_eq!(placed[2], (2, 0.1_f32.next_up()));
                assert_eq!(placed[3], (3, 0.1_f32.next_up().next_up()));
            }
        }
    }

    #[test]
    fn every_count_has_one_fixed_concentric_ring_footprint() {
        assert_eq!(TALLY_PX, 26.0);
        for (k, diameter, inset) in [(0, 2.75, 11.625), (3, 11.0, 7.5), (8, 24.75, 0.625)] {
            assert_eq!(
                ring_geometry(k, 1.0),
                (
                    diameter,
                    inset,
                    (std::f32::consts::PI * diameter).ceil() as u32,
                    (std::f32::consts::PI * diameter).ceil() as u32
                )
            );
        }
    }

    #[test]
    fn count_three_at_cap_eight_draws_two_whole_rings_a_half_ring_and_one_empty_ring() {
        let mut app = App::new();
        app.add_systems(Startup, |mut commands: Commands| {
            commands.spawn_empty().with_children(|row| stock(row, 3, 8));
        });
        app.update();
        let mut stocks = app.world_mut().query_filtered::<&Node, With<PipStock>>();
        let stock_node = stocks.single(app.world()).unwrap();
        assert_eq!(stock_node.width, Val::Px(26.0));
        assert_eq!(stock_node.height, Val::Px(26.0));
        let mut rings = app
            .world_mut()
            .query_filtered::<(&Node, &BorderColor), With<PipRing>>()
            .iter(app.world())
            .map(|(node, color)| (node.width, node.left, node.top, *color))
            .collect::<Vec<_>>();
        rings.sort_by(|left, right| {
            let Val::Px(left) = left.0 else {
                unreachable!()
            };
            let Val::Px(right) = right.0 else {
                unreachable!()
            };
            left.total_cmp(&right)
        });
        assert_eq!(rings.len(), 4);
        assert_eq!(
            rings[0],
            (
                Val::Px(2.75),
                Val::Px(11.625),
                Val::Px(11.625),
                BorderColor::all(IVORY)
            )
        );
        assert_eq!(rings[1].3, BorderColor::all(IVORY));
        assert_eq!(rings[2].3, BorderColor::all(brass(0.5)));
        assert_eq!(rings[3].3, BorderColor::all(brass(0.5)));
        let arcs = app
            .world_mut()
            .query_filtered::<&Node, With<PipArc>>()
            .iter(app.world())
            .map(|node| {
                let (Val::Px(left), Val::Px(top)) = (node.left, node.top) else {
                    unreachable!()
                };
                Vec2::new(left + 0.5, top + 0.5)
            })
            .collect::<Vec<_>>();
        assert_eq!(arcs.len(), ring_geometry(2, 0.5).3 as usize);
        assert!(arcs.iter().all(|at| {
            let radius = (at.distance(Vec2::splat(TALLY_PX / 2.0)) - 3.625).abs();
            radius < 0.001
        }));
        assert!(arcs.iter().any(|at| at.x > 16.5));
        assert!(arcs.iter().any(|at| at.y > 16.4));

        let mut cap = App::new();
        cap.add_systems(Startup, |mut commands: Commands| {
            commands
                .spawn_empty()
                .with_children(|row| stock(row, sim::MAX_CAP, sim::MAX_CAP));
        });
        cap.update();
        let widths = cap
            .world_mut()
            .query_filtered::<&Node, With<PipRing>>()
            .iter(cap.world())
            .map(|node| node.width)
            .collect::<Vec<_>>();
        assert_eq!(widths.len(), 9);
        assert!(widths.contains(&Val::Px(24.75)));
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
        app.world_mut().resource_mut::<Game>().play = Some(Play::at(machine, ticks));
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
        let item = Item::Machine(Machine::Arm(ArmLength::One));
        let target = Some((item, Vec2::ZERO, Vec2::ZERO));
        assert_eq!(pause.update(target, 1.0), None);
        assert_eq!(pause.update(target, 1.79), None);
        assert_eq!(pause.update(target, 1.81), Some(item));
        for step in 1..20 {
            let moving = Some((item, Vec2::splat(step as f32), Vec2::ZERO));
            assert_eq!(pause.update(moving, 2.0 + step as f64), None);
        }
        assert_eq!(pause.update(target, 30.0), None);
        assert_eq!(pause.update(target, 30.81), Some(item));
        assert_eq!(pause.update(None, 31.0), None);
        assert_eq!(pause.update(None, 40.0), None);
        assert_eq!(pause.update(target, 41.0), None);
        assert_eq!(pause.update(target, 41.81), Some(item));
        let panned = Some((item, Vec2::ZERO, Vec2::ONE));
        assert_eq!(pause.update(panned, 42.0), None);
        assert_eq!(pause.update(panned, 42.81), Some(item));
    }

    #[test]
    fn right_drags_pin_several_inventory_cards_and_z_removes_only_the_focused_card() {
        let mut world = World::new(Sim::empty());
        let viewport = Viewport {
            cam: Vec2::ZERO,
            size: Vec2::new(1280.0, 720.0),
            scale: 1.0,
        };
        for (item, pointer) in [
            (Machine::Glyph(GlyphKind::Bonder).into(), Vec2::splat(20.0)),
            (Machine::Arm(ArmLength::One).into(), Vec2::splat(60.0)),
        ] {
            world.pin_at(item, viewport.world(pointer), MouseButton::Right);
            assert!(matches!(world.card_drag, Some(CardDrag::New { .. })));
            world.end_card_drag(None, &viewport);
        }
        assert_eq!(world.pinned.len(), 2);
        assert_ne!(
            card_slot(world.pinned[0].item),
            card_slot(world.pinned[1].item)
        );
        let kept = world.pinned[0].id;
        assert_eq!(world.focus, Some(Focus::Card(world.pinned[1].id)));
        world.key(KeyCode::KeyZ, false);
        assert_eq!(
            world.pinned.iter().map(|card| card.id).collect::<Vec<_>>(),
            [kept]
        );
        assert_eq!(world.focus, None);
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
                    assert!(pins.len() <= world.pinned.len());
                    let card = world.pinned.first().and_then(|card| {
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
    fn a_card_camera_frames_the_card_in_the_targets_own_pixels() {
        let item = Machine::Arm(ArmLength::One).into();
        let size = card_size(item);
        let mut camera = Camera::default();
        let mut projection = Projection::default();
        let mut transform = Transform::default();
        let placed = Placement {
            kind: CardCamera::Pin(7),
            item,
            at: Vec2::new(100.5, 40.0),
            scale: 0.5,
            order: 2,
        };
        placed.aim(
            (UVec2::new(2560, 1440), 2.0),
            (&mut camera, &mut projection, &mut transform),
        );
        let viewport = camera.viewport.clone().unwrap();
        assert_eq!(viewport.physical_position, UVec2::new(201, 80));
        assert_eq!(
            viewport.physical_size,
            ((Vec2::new(100.5, 40.0) + size * 0.5) * 2.0)
                .round()
                .as_uvec2()
                - UVec2::new(201, 80)
        );
        assert_eq!(
            transform.translation.truncate(),
            card_slot_at(card_slot(item))
        );
        let Projection::Orthographic(ortho) = &projection else {
            panic!()
        };
        assert!(matches!(
            ortho.scaling_mode,
            ScalingMode::Fixed { width, height }
                if (width - size.x).abs() < 1e-5 && (height - size.y).abs() < 1e-5
        ));
        let flush = Placement {
            at: Vec2::new(1280.0, 720.0) - size * 0.5,
            ..placed
        };
        flush.aim(
            (UVec2::new(1280, 720), 1.0),
            (&mut camera, &mut projection, &mut transform),
        );
        let viewport = camera.viewport.clone().unwrap();
        assert!(
            (viewport.physical_position + viewport.physical_size)
                .cmple(UVec2::new(1280, 720))
                .all()
        );
        assert!(camera.is_active);
        let partial = Placement {
            at: Vec2::new(-size.x * 0.25, 40.0),
            ..flush
        };
        partial.aim(
            (UVec2::new(1280, 720), 1.0),
            (&mut camera, &mut projection, &mut transform),
        );
        let viewport = camera.viewport.clone().unwrap();
        assert_eq!(viewport.physical_position.x, 0);
        assert_eq!(viewport.physical_size.x, (size.x * 0.25).round() as u32);
        let Projection::Orthographic(ortho) = &projection else {
            panic!()
        };
        assert!(matches!(
            ortho.scaling_mode,
            ScalingMode::Fixed { width, .. } if (width - size.x / 2.0).abs() < 1e-5
        ));
        let shifted = transform.translation.truncate() - card_slot_at(card_slot(item));
        assert!((shifted.x - size.x / 4.0).abs() < 1e-3, "{shifted}");
        let outside = Placement {
            at: Vec2::new(-size.x, 40.0),
            ..partial
        };
        outside.aim(
            (UVec2::new(1280, 720), 1.0),
            (&mut camera, &mut projection, &mut transform),
        );
        assert!(!camera.is_active);
        assert!(camera.viewport.is_none());
        let rounded_outside = Placement {
            at: Vec2::new(1279.75, 40.0),
            ..outside
        };
        rounded_outside.aim(
            (UVec2::new(1280, 720), 1.0),
            (&mut camera, &mut projection, &mut transform),
        );
        assert!(!camera.is_active);
        assert!(camera.viewport.is_none());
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
        let screen = Vec2::splat(20.0) + shot::REGRAB_STEP * 10.0;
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
        w.focus = None;
        w.since = w.period;
        lift_at(&mut w, carried);
        assert!(matches!(held(&w).2, Back::Pick { pick, .. } if pick == [id]));
        assert_eq!(w.sim, ghost0);
        assert_eq!(w.shown().atom_at(carried), None);
        for key in [KeyCode::KeyS, KeyCode::KeyG, KeyCode::Space] {
            w.key(key, false);
        }
        assert_eq!(w.ghosts(), 6);
        w.pointer = Some(px(Hex::new(5, 5)));
        w.release(Some(Hex::new(5, 5)));
        assert_eq!(w.sim, ghost0);
        assert_eq!(*w.shown(), ghost6);
        assert_eq!(w.focus, picked(&[id]));
    }

    fn played(name: &str, frames: u32) -> World {
        let (mut w, _, script, warm) = shot::scene(name, 0);
        let mut viewport = Viewport {
            cam: px(FOCUS),
            size: Vec2::new(1280.0, 720.0),
            scale: MICRO_SCALE,
        };
        for frame in 1..=frames {
            w.since = (w.since + 1.0 / 60.0).min(w.period);
            if w.running && w.since >= w.period {
                w.since = 0.0;
                w.step();
            }
            for (at, act) in &script {
                if *at != frame {
                    continue;
                }
                if act.card(&mut w, &viewport) {
                    continue;
                }
                match *act {
                    shot::Act::Down(key) => w.key(key, false),
                    shot::Act::Up(_) => {}
                    shot::Act::Press(cell) => {
                        w.pointer = Some(px(cell));
                        w.press(px(cell), px(cell));
                    }
                    shot::Act::PressPoint(point) => {
                        w.pointer = Some(point);
                        w.press(point, point);
                    }
                    shot::Act::Drag(cell) => {
                        w.pointer = Some(px(cell));
                        w.drag(px(cell));
                    }
                    shot::Act::DragPoint(point) => {
                        w.pointer = Some(point);
                        w.drag(point);
                    }
                    shot::Act::Release(cell) => {
                        w.pointer = Some(px(cell));
                        w.release(Some(cell));
                    }
                    shot::Act::Lift(item) => w.lift_inventory(item.into()),
                    shot::Act::Paste(text) => {
                        w.paste_text(text);
                    }
                    shot::Act::CursorOnCard(_, _)
                    | shot::Act::Nudge(_)
                    | shot::Act::Mouse(_, _) => {}
                    shot::Act::PanBoard(delta) => viewport.cam += delta,
                    shot::Act::ZoomBoard(notches) => viewport.scroll(viewport.size / 2.0, notches),
                    shot::Act::BeginPin(_, _)
                    | shot::Act::MoveCard(_, _)
                    | shot::Act::WheelCard(_, _)
                    | shot::Act::FocusCard(_)
                    | shot::Act::PressInventory(_)
                    | shot::Act::EndCard => unreachable!(),
                }
            }
            if frame == warm {
                w.running = true;
                w.since = 0.0;
            }
        }
        w
    }

    #[test]
    fn the_hand_scene_crafts_one_arm_by_hand_with_no_arm_on_the_board() {
        let w = played("hand", 300);
        assert!(w.sim.arms.is_empty());
        assert_eq!(count(&w, Machine::Arm(ArmLength::One)), 1, "{:?}", w.sim);
        assert_eq!(w.focus, None);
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
                w.key(KeyCode::KeyG, false);
            }
            assert_eq!(w.ghosts(), 8);
            assert_eq!(w.sim.inventory, inventory);
            assert_eq!(*w.shown(), w.sim.replay(8));
        }
    }

    #[test]
    fn s_steps_back_with_empty_or_full_inventory_without_changing_it() {
        for full in [false, true] {
            let mut w = paused(0);
            w.resim(8);
            w.sim.inventory = sim::Inventory::EMPTY;
            if full {
                w.sim.fill_inventory();
            }
            let inventory = w.sim.inventory;
            for expected in (0..8).rev() {
                w.key(KeyCode::KeyS, false);
                assert_eq!(w.ghosts(), expected);
            }
            w.key(KeyCode::KeyS, false);
            assert_eq!(w.ghosts(), 0);
            assert_eq!(w.sim.inventory, inventory);
        }
    }

    #[test]
    fn a_refused_insert_at_ghost_n_leaves_ghost0_and_the_ghost_as_they_were() {
        let mut w = paused(2);
        w.sim.inventory = sim::Inventory::EMPTY;
        let (ghost0, ghost2) = (w.sim.clone(), w.shown().clone());
        w.focus_tape(0);
        w.key(KeyCode::KeyF, false);
        assert_eq!((&w.sim, w.shown()), (&ghost0, &ghost2));
        stocked(&mut w, Item::Token(Instr::Grab), 1);
        w.key(KeyCode::KeyF, false);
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
            w.refused.as_ref().map(|r| r.short.clone()),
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
        assert_eq!(w.sim.glyphs, vec![Some(bonder(Hex::new(-2, 0), 0))]);
        assert_eq!(w.sim.arms.len(), 1);
        assert_eq!((count(&w, ARM), count(&w, GRAB)), (1, 1));
        assert_eq!(
            w.refused,
            Some(Refused {
                at: Hex::new(2, -4),
                short: vec![short(BONDER, 0, 1)],
            })
        );
        let w = played("refuse", 160);
        assert_eq!(w.refused, None);
        let w = played("refuse", 200);
        assert_eq!(w.sim.glyphs, vec![None]);
        assert_eq!(count(&w, BONDER), 1);
        let w = played("refuse", 240);
        assert_eq!(w.refused, None);
        assert_eq!(w.sim.glyphs, vec![Some(bonder(Hex::new(2, -1), 2))]);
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
