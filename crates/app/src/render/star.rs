//! Stars: unlit emissive sphere (blackbody colour, limb darkening, granulation, spots), an
//! additive camera-facing corona, and a physically scaled PointLight.
use super::UnitSphere;
use crate::coords::METERS_PER_UNIT;
use crate::sim::{BodyLink, SimSet, SimState};
use bevy::{
    light::NotShadowCaster,
    prelude::*,
    reflect::TypePath,
    render::render_resource::AsBindGroup,
    shader::ShaderRef,
};
use physics::BodyKind;

/// Lumens per watt used for all stars (see CLAUDE.md).
pub const LUMENS_PER_WATT: f64 = 93.0;
/// Corona quad half-size, in star radii.
const CORONA_EXTENT: f32 = 3.0;

pub struct StarPlugin;

impl Plugin for StarPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((MaterialPlugin::<StarMaterial>::default(), MaterialPlugin::<CoronaMaterial>::default()))
            .add_observer(attach_star)
            .add_systems(Update, (update_star_visuals, follow_star_lights).chain().after(SimSet::Sync));
    }
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct StarMaterial {
    #[uniform(0)]
    color: LinearRgba,
    /// x: surface luminance (nits), y: seed.
    #[uniform(1)]
    params: Vec4,
}

impl Material for StarMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/star.wesl".into()
    }
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct CoronaMaterial {
    #[uniform(0)]
    color: LinearRgba,
    /// x: surface luminance (nits), y: seed, z: quad extent in radii.
    #[uniform(1)]
    params: Vec4,
}

impl Material for CoronaMaterial {
    fn vertex_shader() -> ShaderRef {
        "shaders/corona.wesl".into()
    }
    fn fragment_shader() -> ShaderRef {
        "shaders/corona.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Add
    }
}

/// On a star's root entity: handles to what needs refreshing when the star changes.
#[derive(Component)]
struct StarVisual {
    star: Handle<StarMaterial>,
    corona: Handle<CoronaMaterial>,
    light: Entity,
    last: (f64, f64, f64),
}

/// Unscaled light entity that follows its star's root translation.
#[derive(Component)]
struct StarLight(Entity);

/// Blackbody colour in linear sRGB (Tanner Helland fit), normalised to max channel 1.
pub fn blackbody_linear(temp_k: f64) -> LinearRgba {
    let t = (temp_k.clamp(1000.0, 40000.0)) / 100.0;
    let r = if t <= 66.0 { 255.0 } else { 329.698_727_446 * (t - 60.0).powf(-0.133_204_759_2) };
    let g = if t <= 66.0 {
        99.470_802_586_1 * t.ln() - 161.119_568_166_1
    } else {
        288.122_169_528_3 * (t - 60.0).powf(-0.075_514_849_2)
    };
    let b = if t >= 66.0 {
        255.0
    } else if t <= 19.0 {
        0.0
    } else {
        138.517_731_223_1 * (t - 10.0).ln() - 305.044_792_730_7
    };
    let lin = |c: f64| {
        let c = (c / 255.0).clamp(0.0, 1.0);
        if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
    };
    let (r, g, b) = (lin(r), lin(g), lin(b));
    let m = r.max(g).max(b).max(1e-6);
    LinearRgba::rgb((r / m) as f32, (g / m) as f32, (b / m) as f32)
}

/// Surface luminance in nits: L*93 / (4 pi R^2) / pi.
fn surface_nits(lum_w: f64, radius_m: f64) -> f32 {
    (lum_w * LUMENS_PER_WATT / (4.0 * std::f64::consts::PI * radius_m * radius_m) / std::f64::consts::PI) as f32
}

fn light_for(temp: f64, lum: f64, radius_m: f64) -> PointLight {
    PointLight {
        color: Color::LinearRgba(blackbody_linear(temp)),
        intensity: (lum * LUMENS_PER_WATT / (METERS_PER_UNIT * METERS_PER_UNIT)) as f32,
        range: 1.0e9,
        radius: (radius_m / METERS_PER_UNIT) as f32,
        shadow_maps_enabled: false,
        ..default()
    }
}

#[allow(clippy::too_many_arguments)]
fn attach_star(
    on: On<Add<BodyLink>>,
    mut commands: Commands,
    sim: Res<SimState>,
    sphere: Res<UnitSphere>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut stars: ResMut<Assets<StarMaterial>>,
    mut coronas: ResMut<Assets<CoronaMaterial>>,
    links: Query<&BodyLink>,
) {
    let Ok(link) = links.get(on.entity) else { return };
    let Some(body) = sim.system.get(link.0) else { return };
    let BodyKind::Star { temp_k, luminosity_w } = body.kind else { return };
    let color = blackbody_linear(temp_k);
    let nits = surface_nits(luminosity_w, body.radius);
    let seed = (body.color_seed % 1000) as f32;
    let star = stars.add(StarMaterial { color, params: Vec4::new(nits, seed, 0.0, 0.0) });
    let corona = coronas.add(CoronaMaterial { color, params: Vec4::new(nits, seed, CORONA_EXTENT, 0.0) });
    let light = commands
        .spawn((
            StarLight(on.entity),
            light_for(temp_k, luminosity_w, body.radius),
            Transform::default(),
            Name::new(format!("{} light", body.name)),
        ))
        .id();
    commands
        .entity(on.entity)
        .insert(StarVisual { star: star.clone(), corona: corona.clone(), light, last: (temp_k, luminosity_w, body.radius) })
        .with_children(|p| {
            p.spawn((Mesh3d(sphere.0.clone()), MeshMaterial3d(star), NotShadowCaster));
            p.spawn((
                Mesh3d(meshes.add(Rectangle::new(2.0, 2.0))),
                MeshMaterial3d(corona),
                Transform::from_scale(Vec3::splat(CORONA_EXTENT)),
                NotShadowCaster,
            ));
        });
}

/// Refresh materials/light when a star's temperature, luminosity or radius changes (merges).
fn update_star_visuals(
    sim: Res<SimState>,
    mut stars: ResMut<Assets<StarMaterial>>,
    mut coronas: ResMut<Assets<CoronaMaterial>>,
    mut lights: Query<&mut PointLight>,
    mut visuals: Query<(&BodyLink, &mut StarVisual)>,
) {
    for (link, mut vis) in &mut visuals {
        let Some(body) = sim.system.get(link.0) else { continue };
        let BodyKind::Star { temp_k, luminosity_w } = body.kind else { continue };
        let cur = (temp_k, luminosity_w, body.radius);
        if cur == vis.last {
            continue;
        }
        vis.last = cur;
        let color = blackbody_linear(temp_k);
        let nits = surface_nits(luminosity_w, body.radius);
        if let Some(mut m) = stars.get_mut(&vis.star) {
            m.color = color;
            m.params.x = nits;
        }
        if let Some(mut m) = coronas.get_mut(&vis.corona) {
            m.color = color;
            m.params.x = nits;
        }
        if let Ok(mut l) = lights.get_mut(vis.light) {
            *l = light_for(temp_k, luminosity_w, body.radius);
        }
    }
}

fn follow_star_lights(
    mut commands: Commands,
    roots: Query<&Transform, (With<StarVisual>, Without<StarLight>)>,
    mut lights: Query<(Entity, &StarLight, &mut Transform)>,
) {
    for (e, link, mut tf) in &mut lights {
        match roots.get(link.0) {
            Ok(root) => tf.translation = root.translation,
            Err(_) => commands.entity(e).despawn(),
        }
    }
}
