//! Shared images, render layers and coordinates for the board and UI.
pub mod look;
use bevy::camera::visibility::RenderLayers;
use bevy::prelude::*;
use look::{Glaze, Skin};
use ziral_editor::card::{card_item, palette};
use ziral_editor::geometry::Viewport;
use ziral_sim::sim::{self, Instr, Item};
pub const PALETTE_PX: f32 = 48.0;

pub const CARD: RenderLayers = RenderLayers::layer(1);
pub const ATOMS: RenderLayers = RenderLayers::layer(2);
pub const CARD_PITCH: f32 = 1024.0;
pub const HOVER_SLOT: usize = 0;

pub fn atom_index(kind: sim::AtomKind) -> usize {
    sim::AtomKind::ALL
        .iter()
        .position(|other| *other == kind)
        .unwrap()
}

fn atom_rect(kind: sim::AtomKind) -> Rect {
    let min = Vec2::new(atom_index(kind) as f32 * PALETTE_PX, 0.0);
    Rect::from_corners(min, min + Vec2::splat(PALETTE_PX))
}

/// Center of the atom in the atlas camera’s coordinate system.
pub fn atom_at(kind: sim::AtomKind) -> Vec2 {
    atom_rect(kind).center() - Vec2::new(sim::AtomKind::ALL.len() as f32, 1.0) * PALETTE_PX / 2.0
}

pub const IVORY: Color = Glaze::Ivory.color();

pub fn window_viewport(
    window: &Window,
    transform: &Transform,
    projection: &Projection,
) -> Option<Viewport> {
    viewport(window.size(), transform, projection)
}

/// Perspective cameras cannot represent an editor viewport.
pub fn viewport(size: Vec2, transform: &Transform, projection: &Projection) -> Option<Viewport> {
    let Projection::Orthographic(ortho) = projection else {
        return None;
    };
    Some(Viewport {
        cam: transform.translation.truncate(),
        size,
        scale: ortho.scale,
    })
}

#[derive(Clone, Copy, Component, PartialEq, Eq)]
pub enum InstructionSymbol {
    Ui(Instr),
    Card(Instr),
}

impl InstructionSymbol {
    pub fn instr(self) -> Instr {
        match self {
            InstructionSymbol::Ui(instr) | InstructionSymbol::Card(instr) => instr,
        }
    }
}

/// Each inventory item has one persistent slot after the hover preview.
pub fn card_slot(item: Item) -> usize {
    HOVER_SLOT
        + 1
        + palette()
            .map(card_item)
            .position(|entry| entry == item)
            .unwrap()
}

pub fn card_slot_at(slot: usize) -> Vec2 {
    Vec2::new(slot as f32 * CARD_PITCH, 0.0)
}

pub const BOND_WIDTH: f32 = 0.12;

pub const CASING: Color = Color::srgb_u8(0x0A, 0x08, 0x06);

/// Startup assigns one handle per skin. Reloads retain those handles.
#[derive(Resource, Clone)]
pub struct Pictures {
    atoms: Handle<Image>,
    skins: std::sync::Arc<[(Skin, Handle<Image>)]>,
}
impl Pictures {
    pub fn new(atoms: Handle<Image>, skins: impl Iterator<Item = (Skin, Handle<Image>)>) -> Self {
        Self {
            atoms,
            skins: skins.collect(),
        }
    }
    /// Panics if the skin was omitted from the catalog.
    pub fn image(&self, skin: Skin) -> Handle<Image> {
        self.skins
            .iter()
            .find(|(s, _)| *s == skin)
            .unwrap_or_else(|| panic!("{skin:?} was never fired"))
            .1
            .clone()
    }
    pub fn atom(&self, kind: sim::AtomKind) -> ImageNode {
        ImageNode {
            image: self.atoms.clone(),
            rect: Some(atom_rect(kind)),
            ..default()
        }
    }
}
pub const LINE_PX: f32 = 3.0;
