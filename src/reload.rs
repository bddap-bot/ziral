//! Native play only. Keep the same asset IDs so existing entities see edits.
use super::*;
use bevy::render::render_resource::TextureUsages;
use bevy::time::common_conditions::on_real_timer;
use bevy::{shader::ShaderRef, sprite_render::Material2d};
use look::{Finish, Skin};
use std::{
    fs,
    path::PathBuf,
    time::{Duration, SystemTime},
};

struct File {
    path: PathBuf,
    modified: SystemTime,
}

impl File {
    fn new(path: impl AsRef<std::path::Path>) -> Self {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path);
        let modified = path
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        Self { path, modified }
    }

    fn changed(&mut self) -> bool {
        // A save can briefly remove the old file before installing the new one.
        let Ok(time) = self.path.metadata().and_then(|m| m.modified()) else {
            return false;
        };
        if time == self.modified {
            return false;
        }
        self.modified = time;
        true
    }

    fn text(&self) -> String {
        fs::read_to_string(&self.path).unwrap_or_else(|e| panic!("{}: {e}", self.path.display()))
    }
}

fn texture(skin: Skin) -> File {
    File::new(format!("art/{}.png", skin.name))
}

#[derive(Resource)]
struct Sources {
    shaders: [(File, ShaderRef); 2],
    zoom: File,
    controls: File,
    grout: File,
    textures: Vec<(File, Skin)>,
}

pub(super) fn plugin(app: &mut App) {
    let controls = File::new("src/controls.toml");
    app.insert_resource(read_controls(&controls.text()))
        .insert_resource(Sources {
            controls,
            shaders: [
                (File::new("world/src/lit.wgsl"), Lit::fragment_shader()),
                (File::new("world/src/clip.wgsl"), Clip::fragment_shader()),
            ],
            zoom: File::new("src/zoom.txt"),
            grout: texture(look::GROUT),
            textures: look::skins().map(|s| (texture(s), s)).collect(),
        })
        .add_systems(
            PreUpdate,
            (reload, reload_textures).run_if(on_real_timer(Duration::from_millis(100))),
        );
}

fn read_controls(text: &str) -> Controls {
    let values: Controls = toml::from_str(text).expect("invalid controls.toml");
    assert!(
        values.pan_speed.is_finite() && values.pan_speed > 0.0,
        "pan_speed must be positive"
    );
    assert!(
        values.hover_seconds.is_finite() && values.hover_seconds >= 0.0,
        "hover_seconds must be nonnegative"
    );
    values
}

fn reload(
    mut controls: ResMut<Controls>,
    mut sources: ResMut<Sources>,
    server: Res<AssetServer>,
    mut shaders: ResMut<Assets<Shader>>,
    mut camera: Single<&mut Projection, With<IsDefaultUiCamera>>,
) {
    if sources.controls.changed() {
        *controls = read_controls(&sources.controls.text());
    }
    if sources.zoom.changed()
        && let Projection::Orthographic(ortho) = &mut **camera
    {
        ortho.scale = view_scale(&sources.zoom.text());
    }
    for (file, shader) in &mut sources.shaders {
        let ShaderRef::Path(path) = shader else {
            unreachable!()
        };
        if file.changed() {
            let handle = server.load::<Shader>(path.clone());
            shaders
                .insert(
                    handle.id(),
                    Shader::from_wgsl(file.text(), path.to_string()),
                )
                .unwrap();
        }
    }
}

fn reload_textures(
    mut sources: ResMut<Sources>,
    kiln: Res<Kiln>,
    mut images: ResMut<Assets<Image>>,
    mut materials: ResMut<Assets<ColorMaterial>>,
    mut lits: ResMut<Assets<Lit>>,
) {
    let Sources {
        grout: template,
        textures,
        ..
    } = &mut *sources;
    let regrout = template.changed();
    let mut grout = None;
    for (file, skin) in textures {
        if file.changed() || (regrout && skin.finish == Finish::Grouted) {
            let image = replacement(file, *skin, || {
                grout.get_or_insert_with(|| {
                    look::GROUT.decode_png(&fs::read(&template.path).unwrap())
                })
            });
            kiln.replace(*skin, image, &mut images, &mut materials, &mut lits);
        }
    }
}

fn replacement<'a>(file: &File, skin: Skin, grout: impl FnOnce() -> &'a Image) -> Image {
    let png = fs::read(&file.path).unwrap_or_else(|e| panic!("{skin:?}: {e}"));
    let mut image = look::prepare(skin, skin.decode_png(&png), grout);
    // In-place writes update only mip zero. Request a full upload.
    image
        .texture_descriptor
        .usage
        .remove(TextureUsages::COPY_DST);
    image
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::input::HoverPause;
    use ziral_editor::geometry::HEX;

    #[test]
    fn a_replacement_uploads_the_same_mips_as_startup() {
        let skin = look::TILES[0];
        let mut file = texture(skin);
        file.modified = SystemTime::UNIX_EPOCH;
        assert!(file.changed());
        assert!(!file.changed());
        let grout = look::GROUT.decode();
        let image = replacement(&file, skin, || &grout);
        let original = look::prepare(skin, skin.decode(), || &grout);
        assert!(image.texture_descriptor.mip_level_count > 1);
        assert!(
            !image
                .texture_descriptor
                .usage
                .contains(TextureUsages::COPY_DST)
        );
        assert_eq!(image.data, original.data);
    }

    #[test]
    fn a_controls_edit_changes_the_pan_distance_and_pending_hover() {
        let controls = read_controls("pan_speed = 1.5\nhover_seconds = 0.25");
        assert_eq!(
            controls.pan(Vec2::new(2.0, -1.0), 2.0),
            Vec2::new(-6.0, -3.0)
        );
        let item = Item::Machine(Machine::Portal);
        let target = Some((item, Vec2::ZERO, Vec2::ZERO));
        let mut pause = HoverPause::default();
        assert_eq!(
            pause.update(target, 0.0, Controls::STANDARD.hover_seconds),
            None
        );
        assert_eq!(
            pause.update(target, 0.25, controls.hover_seconds),
            Some(item)
        );
    }

    #[test]
    fn zoom_multiplies_the_projected_cell_size() {
        assert_eq!(HEX / view_scale("1.1\n"), 1.1 * HEX / MICRO_SCALE);
    }
}
