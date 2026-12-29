//! Board, portal and preview drawing.
mod kiln;
pub use kiln::*;
pub mod particles;
pub mod rig;
use ziral_sim::{form, sim};
use ziral_visual::*;

use bevy::asset::RenderAssetUsages;
use bevy::camera::RenderTarget;
use bevy::camera::visibility::RenderLayers;
use bevy::color::Alpha;
use bevy::image::Image;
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
use bevy::window::PrimaryWindow;
use form::Form;
use look::{Finish, Glaze, Look, MachineMark, Shape, Skin};
use sim::{ArmLength, BondKind, DIRS, Hex, Id, Instr, Item, Machine, ORIGIN, Sim, Stall, fixture};
use ziral_editor::card::{Play, layout, picture_side, playfield, recipe_center};
use ziral_editor::edit::{Focus, Pose, Press, TurnTarget};
use ziral_editor::game::{Game, PortalView, WorldAccess};
use ziral_editor::geometry;
use ziral_editor::geometry::{
    ATOM_RADIUS, HEX, OPENING, Opening, Quad, aperture, hex_at, px, quad,
};
use ziral_editor::motion::{Frame, RING_CLOSED, RING_OPEN, TICK_MS, phase};
const MAX_GRID_CELLS: f32 = 6000.0;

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

/// Bind exactly one display surface to each new or changed instruction.
pub fn render_instruction_symbols(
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
pub struct Fill;

#[derive(Component)]
pub enum Board {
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

/// Matching events with elapsed time in simulation ticks.
pub fn responses<'a>(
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

const BOND_CASING: f32 = 0.2;
const BOND_SPREAD: f32 = 0.16;
const BOND_PX: f32 = 3.0;

fn dilation(pulse: f32) -> f32 {
    rig::entry(Machine::Portal)
        .motion
        .map_or(1.0, |motion| motion.scale(pulse))
}

fn unworn<M: std::fmt::Debug>(look: Look<M>) -> ! {
    panic!("nothing draws {look:?}")
}

#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct CardGizmos;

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
        &self.kiln.fired(skin)[self.clipped()]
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

pub mod layer {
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
    kiln: Res<Kiln>,
    mut tiled: Local<Option<(Tiling, bool)>>,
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
    if *tiled == Some((tiling, inside)) {
        return;
    }
    let kept = tiled.filter(|(_, was)| *was == inside).map(|(old, _)| old);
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
    *tiled = Some((tiling, inside));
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
    let mut f = Frame::between(world.prev(), world.shown(), board_phase);
    f.responses = world.responses();
    let events = world
        .events()
        .last()
        .map_or(&[][..], |tick| tick.events.as_slice());
    scene(
        &mut p,
        &f,
        0.0,
        events,
        board_phase,
        true,
        world.view().board_turn_pose(),
    );
    if world.down().is_none()
        && !world.holding()
        && !world.over_ui()
        && let Some(target) = world
            .pointer()
            .and_then(|point| world.view().hit(point, &f))
    {
        match target {
            Id::Atom(i) => {
                if let Some(at) = f.atoms.get(i).copied().flatten() {
                    p.ring(at, ATOM_RADIUS + LINE_PX);
                }
            }
            Id::Portal(_) | Id::Arm(_) | Id::Glyph(_) => p.footprint(&world.view().cells(target)),
        }
    }
    for id in world.shown().ids() {
        if !matches!(id, Id::Atom(_)) && world.picks(id) {
            p.footprint(&world.view().cells(id));
        }
    }
    for (i, at) in f.atoms.iter().enumerate() {
        if let Some(at) = at
            && world.picks(Id::Atom(i))
        {
            p.outline(*at, HEX * 0.9);
        }
    }
    if let Some(pointer) = world.pointer() {
        if let Some(Focus::Hold { set, .. }) = world.focus() {
            let grab = hex_at(pointer);
            for id in world.sim().blocked(set, grab, &[]) {
                for cell in world.sim().stands(id) {
                    p.outline(px(cell), HEX * 0.9);
                }
            }
            let poses = world.view().facing_poses(TurnTarget::Held, pointer);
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
        if let Some(Press::Marquee { from }) = world.down() {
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
    if let Some(item) = world.hover() {
        rendered_card(&mut p, item, world.play(), HOVER_SLOT, &*world);
    }
    for (index, card) in world.pinned().iter().enumerate() {
        if world.pinned()[..index]
            .iter()
            .any(|shown| shown.item == card.item)
        {
            continue;
        }
        let play = match card.item {
            Item::Machine(machine) => world
                .pinned_play()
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
        Frame::between(prev, sim, phase(play.since, world.period(), world.motion()))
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
            play.map_or(1.0, |play| {
                phase(play.since, world.period(), world.motion())
            }),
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

/// Maintain the board before painting the scene and card previews.
pub fn drawing() -> bevy::ecs::schedule::ScheduleConfigs<bevy::ecs::system::ScheduleSystem> {
    (board, draw).chain()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ops::Add;
    use ziral_editor::geometry::footprint;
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
}
