//! Palette, tape, manual and card cameras.
use ziral_sim::sim;
use ziral_sim::sim::Direction;
use ziral_visual::*;

use bevy::camera::{RenderTarget, ScalingMode};
use bevy::color::Mix;
use bevy::prelude::*;
use bevy::ui::IsDefaultUiCamera;
use bevy::window::PrimaryWindow;
use look::{Glaze, MANUAL};
use sim::{Id, Instr, Item, Spin};
use ziral_editor::card::{CARD_BORDER_PX, CARD_PAD, SYMBOL_PX, card_size, palette};
use ziral_editor::edit::{Focus, Refused};
use ziral_editor::game::{Game, WorldAccess};
use ziral_editor::geometry::{HEX, px};
const STRIP_ROWS: usize = 8;

const MANUAL_PX: f32 = 1024.0;
const MANUAL_SYMBOL_PX: f32 = 128.0;
pub const CURSOR_PX: f32 = 2.0;

const MARK_PX: f32 = 6.0;
const TALLY_PX: f32 = 26.0;
const PIP_RING_PX: f32 = 2.75;
const PALETTE_GAP_PX: f32 = 8.0;
const PALETTE_ROW_GAP_PX: f32 = 6.0;
const PALETTE_ROW_PAD_X: f32 = 8.0;
const BORDER_PX: f32 = 1.0;
pub const PALETTE_WIDTH: f32 = 3.0
    * (PALETTE_PX + PALETTE_ROW_GAP_PX + TALLY_PX + 2.0 * (PALETTE_ROW_PAD_X + BORDER_PX))
    + 2.0 * PALETTE_GAP_PX;

/// Mix brass toward clay by the given fraction.
pub fn brass(lift: f32) -> Color {
    Glaze::Brass.color().mix(&Glaze::Clay.color(), lift)
}

fn strip(lit: bool) -> Color {
    if lit { brass(0.3) } else { brass(0.0) }
}

#[derive(Clone, Copy, Component)]
pub struct PaletteRow(pub Item);

const MANUAL_SLOTS: [(Instr, f32, f32); 13] = [
    (Instr::Grab, 96.0, 64.0),
    (Instr::Drop, 544.0, 64.0),
    (Instr::Rot(Spin::Ccw), 96.0, 200.0),
    (Instr::Rot(Spin::Cw), 544.0, 200.0),
    (Instr::Pivot(Spin::Ccw), 96.0, 336.0),
    (Instr::Pivot(Spin::Cw), 544.0, 336.0),
    (Instr::Wait, 96.0, 472.0),
    (Instr::Move(Direction::NorthEast), 96.0, 608.0),
    (Instr::Move(Direction::NorthWest), 544.0, 608.0),
    (Instr::Move(Direction::East), 96.0, 744.0),
    (Instr::Move(Direction::West), 544.0, 744.0),
    (Instr::Move(Direction::SouthEast), 96.0, 880.0),
    (Instr::Move(Direction::SouthWest), 544.0, 880.0),
];

#[derive(Clone, Copy, Component)]
pub enum SaveAction {
    Export,
    Import,
}

#[derive(Clone, Copy, Component, PartialEq, Eq)]
pub enum CardCamera {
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TapeLine {
    arm: usize,
    pub tape: Vec<Instr>,
    pc: usize,
    pub cursor: Option<usize>,
}

#[derive(Component)]
pub struct TapeRow {
    slot: usize,
    pub line: Option<TapeLine>,
}

impl TapeRow {
    pub fn arm(&self) -> Option<usize> {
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

fn picture(entry: &mut ChildSpawnerCommands, pictures: &Pictures, item: Item) {
    let (square, field) = picture_square(item);
    match item {
        Item::Machine(machine) => {
            let skin = look::machine(machine).skin;
            entry.spawn((ImageNode::new(pictures.image(skin)), square, field));
        }
        Item::Atom(kind) => {
            entry.spawn((pictures.atom(kind), square, field));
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
pub struct Refusal {
    shown: Option<Refused>,
}

fn refusal(
    mut commands: Commands,
    pictures: Res<Pictures>,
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
    let Some(refused) = world.refused() else {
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
                picture(line, &pictures, short.item);
                line.spawn(row(2.0))
                    .with_children(|marks| stock(marks, short.have, short.need));
            }
        });
}

#[derive(Component)]
pub struct Manual;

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
pub struct Marks(pub u64);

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
        let cap = if world.palette_hover() == Some(tally.item) {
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

#[derive(Clone, Copy, Component)]
pub struct PinnedCard(u64);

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
    let hover = world.hover().map(|item| {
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
        .pinned()
        .iter()
        .enumerate()
        .map(|(index, card)| {
            let focused = *world.focus() == Some(Focus::Card(card.id));
            let rank = if focused { world.pinned().len() } else { index };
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
        let focused = *world.focus() == Some(Focus::Card(shown.0));
        *border = BorderColor::all(if focused { IVORY } else { brass(0.5) });
        z.0 = if focused { 3 } else { 2 };
    }
}

/// Spawn the persistent interface once the image handles are available.
pub fn spawn_ui(mut commands: Commands, pictures: Res<Pictures>) {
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
                ImageNode::new(pictures.image(MANUAL)),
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
                                picture(entry, &pictures, item);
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

/// Snapshot of an existing arm, with the program counter wrapped to its tape.
pub fn tape_line(world: &impl WorldAccess, i: usize) -> TapeLine {
    let arm = &world.shown().arms[i];
    let cursor = match world.focus() {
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

/// Rebuild only tape rows whose contents or selection changed.
pub fn tapes(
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
    if marks.0 != world.view().ghosts() {
        marks.0 = world.view().ghosts();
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

/// Refresh HUD contents after edits, before the world is painted.
pub fn panels() -> bevy::ecs::schedule::ScheduleConfigs<bevy::ecs::system::ScheduleSystem> {
    (tapes, tally, refusal).chain()
}

/// Position overlays before resolving the symbols spawned by either painter.
pub fn overlays() -> bevy::ecs::schedule::ScheduleConfigs<bevy::ecs::system::ScheduleSystem> {
    (card, manual).chain()
}
#[cfg(test)]
mod tests {
    use super::*;
    use sim::{ArmLength, AtomKind, Machine};
    use ziral_editor::game::Crossing;
    #[test]
    fn portal_encounter_palette_hides_locked_rows_and_counts_and_restores_them_outside() {
        let base = Item::Atom(AtomKind::Base);
        let amber = Item::Atom(AtomKind::Amber);
        let mut sim = sim::start();
        sim.receive(base);
        let mut game = Game::new(sim);
        game.cross(Crossing::Enter(0));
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
        app.world_mut().resource_mut::<Game>().cross(Crossing::Exit);
        app.update();
        assert_eq!(
            app.world().get::<Node>(count).unwrap().display,
            Display::Flex
        );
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
    fn every_count_has_one_fixed_concentric_ring_footprint() {
        assert_eq!(TALLY_PX, 26.0);
        for (k, diameter, inset) in [
            (0, 2.75, (26.0 - 2.75) / 2.0),
            (3, 11.0, 7.5),
            (8, 24.75, 0.625),
        ] {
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
                Val::Px((26.0 - 2.75) / 2.0),
                Val::Px((26.0 - 2.75) / 2.0),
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
            at: Vec2::new(1280.0 - 0.25, 40.0),
            ..outside
        };
        rounded_outside.aim(
            (UVec2::new(1280, 720), 1.0),
            (&mut camera, &mut projection, &mut transform),
        );
        assert!(!camera.is_active);
        assert!(camera.viewport.is_none());
    }
}
