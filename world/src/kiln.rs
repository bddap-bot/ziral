//! Meshes and materials shared across frames.
use super::*;
#[derive(Resource)]
pub struct Kiln {
    pub(super) circle: Handle<Mesh>,
    pub(super) hexagon: Handle<Mesh>,
    pub bar: Handle<Mesh>,
    pub(super) bond: Handle<Mesh>,
    pub(super) rim: Handle<Mesh>,
    glaze: [Handle<ColorMaterial>; Glaze::ALL.len()],
    pub patina: Handle<ColorMaterial>,
    pub(super) casing: [Handle<ColorMaterial>; 2],
    pub card: [Handle<ColorMaterial>; 2],
    pictures: Pictures,
    skins: Vec<(Skin, [Handle<ColorMaterial>; 2])>,
    lit: Vec<(Skin, [Handle<Lit>; 4])>,
    pub clip: (Handle<Mesh>, Handle<Clip>),
}

#[derive(Asset, TypePath, AsBindGroup, Clone)]
pub struct Lit {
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
pub struct Clip {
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

/// Register shaders with the same embedded paths in play and capture apps.
pub fn lit_plugin(app: &mut App) {
    bevy::asset::embedded_asset!(app, "lit.wgsl");
    bevy::asset::embedded_asset!(app, "clip.wgsl");
    app.add_plugins((
        Material2dPlugin::<Lit>::default(),
        Material2dPlugin::<Clip>::default(),
    ));
}

impl Kiln {
    /// Replace a full mip chain without invalidating any existing entity handles.
    #[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
    pub fn replace(
        &self,
        skin: Skin,
        image: Image,
        images: &mut Assets<Image>,
        materials: &mut Assets<ColorMaterial>,
        lits: &mut Assets<Lit>,
    ) {
        // The materials bind a GPU texture view, which a new upload replaces.
        let handle = self.image(skin);
        let pair = self.fired(skin);
        images.insert(handle.id(), image).unwrap();
        for material in pair {
            materials.get_mut(material).unwrap().texture = Some(handle.clone());
        }
        if let Some((_, levels)) = self.lit.iter().find(|(s, _)| *s == skin) {
            for material in levels {
                lits.get_mut(material).unwrap().albedo = handle.clone();
            }
        }
    }

    /// Opaque and blended variants, including duplicates for alpha sprites.
    pub fn skin_materials(&self) -> impl Iterator<Item = &Handle<ColorMaterial>> {
        self.skins.iter().flat_map(|(_, pair)| pair)
    }

    pub fn material(&self, glaze: Glaze) -> &Handle<ColorMaterial> {
        &self.glaze[glaze as usize]
    }

    /// Normal and portal-blended materials for a catalog skin, in that order.
    pub fn fired(&self, skin: Skin) -> &[Handle<ColorMaterial>; 2] {
        self.skins
            .iter()
            .find(|(s, _)| *s == skin)
            .map(|(_, m)| m)
            .unwrap_or_else(|| panic!("{skin:?} was never fired"))
    }

    pub fn skin(&self, skin: Skin) -> &Handle<ColorMaterial> {
        &self.fired(skin)[0]
    }

    pub fn image(&self, skin: Skin) -> Handle<Image> {
        self.pictures.image(skin)
    }

    pub fn lit(&self, skin: Skin, energy: sim::ActivationEnergy) -> &Handle<Lit> {
        self.lit
            .iter()
            .find(|(s, _)| *s == skin)
            .map(|(_, lit)| &lit[energy.level()])
            .unwrap_or_else(|| panic!("{skin:?} has no material"))
    }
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

/// Prepare native debug textures while the window and adapter are opening.
#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
#[derive(Resource)]
pub struct Preload(Option<std::thread::JoinHandle<Vec<(Skin, Image)>>>);

#[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
impl Default for Preload {
    fn default() -> Self {
        Self(Some(std::thread::spawn(|| look::prepared().collect())))
    }
}

/// Build the shared pictures and world materials before spawning any UI.
pub fn fire_kiln(
    In(border): In<Color>,
    mut commands: Commands,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    (mut lits, mut clips): (ResMut<Assets<Lit>>, ResMut<Assets<Clip>>),
    mut images: ResMut<Assets<Image>>,
    #[cfg(all(debug_assertions, not(target_arch = "wasm32")))] preload: Option<ResMut<Preload>>,
) {
    #[cfg(all(debug_assertions, not(target_arch = "wasm32")))]
    let prepared = match preload.and_then(|mut job| job.0.take()) {
        Some(job) => job.join().unwrap(),
        None => look::prepared().collect(),
    }
    .into_iter();
    #[cfg(any(not(debug_assertions), target_arch = "wasm32"))]
    let prepared = look::prepared();
    let skins: Vec<_> = prepared
        .map(|(skin, image)| {
            let crop = if skin.finish == Finish::Grouted {
                *look::ring().end()
            } else {
                1.0
            };
            let texture = images.add(image);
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
    let atoms = images.add(Image::new_target_texture(
        PALETTE_PX as u32 * sim::AtomKind::ALL.len() as u32,
        PALETTE_PX as u32,
        TextureFormat::Rgba8UnormSrgb,
        None,
    ));
    let pictures = Pictures::new(
        atoms.clone(),
        skins
            .iter()
            .map(|(skin, handle, _)| (*skin, handle.clone())),
    );
    commands.insert_resource(pictures.clone());
    let lit = Machine::ALL
        .into_iter()
        .map(|item| {
            let skin = look::machine(item).skin;
            let lit = std::array::from_fn(|level| {
                lits.add(Lit {
                    albedo: pictures.image(skin),
                    response: response(level),
                })
            });
            (skin, lit)
        })
        .collect();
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
        glaze: Glaze::ALL.map(|g| materials.add(g.color())),
        patina: materials.add(Glaze::Brass.color().with_alpha(0.5)),
        casing: [AlphaMode2d::Opaque, AlphaMode2d::Blend].map(|alpha_mode| {
            materials.add(ColorMaterial {
                color: CASING,
                alpha_mode,
                ..default()
            })
        }),
        card: [Glaze::Clay.color(), border].map(|c| materials.add(c)),
        pictures,
        skins: skins.into_iter().map(|(s, _, m)| (s, m)).collect(),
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_material_response_colour_is_linear_amber() {
        let srgb = Glaze::Amber.color().to_srgba();
        let expected =
            [srgb.red, srgb.green, srgb.blue].map(|c| look::to_linear((c * 255.0).round() as u8));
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
}
