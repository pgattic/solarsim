//! Procedural planet surfaces: `ExtendedMaterial<StandardMaterial, PlanetExt>` on the unit sphere,
//! plus axial tilt / spin of every body root.
use bevy::{
    pbr::{ExtendedMaterial, MaterialExtension},
    prelude::*,
    render::render_resource::*,
    shader::ShaderRef,
};
use physics::BodyKind;

use super::UnitSphere;
use super::eclipse::{EclipseData, EclipseSet, EclipseU};
use crate::coords::{METERS_PER_UNIT, to_render};
use crate::sim::{BodyLink, RenderOrigin, SimSet, SimState};
use physics::BodyId;

const SHADER: &str = "shaders/planet.wesl";

/// Lumens per watt used for star lights (see CLAUDE.md).
pub const LUMENS_PER_WATT: f64 = 93.0;

pub type PlanetMaterial = ExtendedMaterial<StandardMaterial, PlanetExt>;

#[derive(Asset, AsBindGroup, Reflect, Debug, Clone, Default)]
pub struct PlanetExt {
    #[uniform(100)]
    pub c0: Vec4,
    #[uniform(100)]
    pub c1: Vec4,
    #[uniform(100)]
    pub c2: Vec4,
    /// kind (0 rocky, 1 gas, 2 icy), seed, style id, cloud/animation phase.
    #[uniform(100)]
    pub info: Vec4,
    /// Nearest star render position, illuminance (lux) at the body.
    #[uniform(100)]
    pub sun: Vec4,
    /// Body centre (render space), radius (render units).
    #[uniform(100)]
    pub center: Vec4,
    /// Rows of the world -> object rotation.
    #[uniform(100)]
    pub rot0: Vec4,
    #[uniform(100)]
    pub rot1: Vec4,
    #[uniform(100)]
    pub rot2: Vec4,
    /// Ring inner / outer radius (render units, true), seed, enabled.
    #[uniform(100)]
    pub ring: Vec4,
    #[uniform(101)]
    pub eclipse: EclipseU,
}

impl MaterialExtension for PlanetExt {
    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }
}

/// Marks the child entity that carries the planet surface mesh.
#[derive(Component)]
pub struct PlanetSurface(pub BodyId);

pub struct PlanetPlugin;

impl Plugin for PlanetPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<PlanetMaterial>::default())
            .add_observer(attach_planet)
            .add_systems(Update, spin_bodies.after(SimSet::Sync))
            .add_systems(PostUpdate, update_planet_uniforms.after(TransformSystems::Propagate).after(EclipseSet));
    }
}

fn hash(seed: u32) -> f32 {
    let mut h = seed.wrapping_mul(0x9E37_79B1) ^ 0x85EB_CA6B;
    h ^= h >> 15;
    h = h.wrapping_mul(0x2C1B_3C6D);
    h ^= h >> 12;
    h = h.wrapping_mul(0x297A_2D39);
    h ^= h >> 15;
    (h as f64 / u32::MAX as f64) as f32
}

fn hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    let k = |n: f32| {
        let k = (n + h * 6.0) % 6.0;
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [k(5.0), k(3.0), k(1.0)]
}

fn derived_palette(kind: BodyKind, seed: u32) -> [[f32; 3]; 3] {
    let (h1, h2, h3) = (hash(seed), hash(seed ^ 0xA5A5), hash(seed ^ 0x5A5A));
    match kind {
        BodyKind::GasGiant => {
            let hue = h1;
            [hsv(hue, 0.25 + 0.3 * h2, 0.75), hsv(hue + 0.05 * h3, 0.5 + 0.2 * h2, 0.45), hsv(hue - 0.03, 0.15, 0.9)]
        }
        BodyKind::Icy => {
            let hue = 0.5 + 0.2 * h1;
            [hsv(hue, 0.08, 0.85), hsv(hue + 0.1, 0.25 + 0.2 * h2, 0.45), hsv(hue, 0.04, 0.95)]
        }
        _ => {
            let hue = 0.04 + 0.12 * h1;
            let v = 0.2 + 0.3 * h2;
            [hsv(hue, 0.5 * h3, v * 0.6), hsv(hue + 0.02, 0.4 * h3, v), hsv(hue, 0.15, 0.8)]
        }
    }
}

fn style_id(name: &str) -> f32 {
    match name {
        "Earth" => 1.0,
        "Mars" => 2.0,
        "Moon" => 3.0,
        "Venus" => 4.0,
        "Jupiter" => 5.0,
        "Saturn" => 6.0,
        "Uranus" => 7.0,
        "Neptune" => 8.0,
        "Io" => 9.0,
        "Europa" => 10.0,
        "Ganymede" => 11.0,
        "Callisto" => 12.0,
        "Titan" => 13.0,
        "Pluto" => 14.0,
        "Mercury" => 15.0,
        _ => 0.0,
    }
}

fn attach_planet(
    add: On<Add<BodyLink>>,
    links: Query<&BodyLink>,
    mut commands: Commands,
    sim: Res<SimState>,
    sphere: Res<UnitSphere>,
    mut materials: ResMut<Assets<PlanetMaterial>>,
) {
    let Ok(link) = links.get(add.entity) else { return };
    let Some(body) = sim.system.get(link.0) else { return };
    if body.is_star() {
        return;
    }
    let pal = if body.visual.palette.is_empty() {
        derived_palette(body.kind, body.color_seed)
    } else {
        let p = &body.visual.palette;
        [p[0], *p.get(1).unwrap_or(&p[0]), *p.get(2).unwrap_or(p.get(1).unwrap_or(&p[0]))]
    };
    let v4 = |c: [f32; 3]| Vec4::new(c[0], c[1], c[2], 1.0);
    let kind = match body.kind {
        BodyKind::GasGiant => 1.0,
        BodyKind::Icy => 2.0,
        _ => 0.0,
    };
    let seed = (body.color_seed % 9973) as f32 * 0.137;
    let mat = materials.add(PlanetMaterial {
        base: StandardMaterial {
            base_color: Color::WHITE,
            perceptual_roughness: 0.8,
            reflectance: 0.35,
            ..default()
        },
        extension: PlanetExt {
            c0: v4(pal[0]),
            c1: v4(pal[1]),
            c2: v4(pal[2]),
            info: Vec4::new(kind, seed, style_id(&body.name), 0.0),
            ring: body.visual.rings.map_or(Vec4::ZERO, |(i, o)| {
                let u = METERS_PER_UNIT as f32;
                Vec4::new(i as f32 / u, o as f32 / u, (body.color_seed % 97) as f32, 1.0)
            }),
            ..default()
        },
    });
    commands.entity(add.entity).with_children(|p| {
        p.spawn((PlanetSurface(link.0), Mesh3d(sphere.0.clone()), MeshMaterial3d(mat), Transform::default()));
    });
}

/// Axial tilt about render X (ecliptic north is render +Y), then spin about the tilted axis.
fn spin_bodies(sim: Res<SimState>, mut bodies: Query<(&BodyLink, &mut Transform)>) {
    let t = sim.system.time_s;
    for (link, mut tf) in &mut bodies {
        let Some(b) = sim.system.get(link.0) else { continue };
        let p = b.visual.rotation_period_s;
        let phase = if p != 0.0 { (t / p).rem_euclid(1.0) } else { 0.0 };
        tf.rotation = Quat::from_rotation_x(b.visual.axial_tilt as f32)
            * Quat::from_rotation_y((phase * std::f64::consts::TAU) as f32);
    }
}

fn update_planet_uniforms(
    sim: Res<SimState>,
    origin: Res<RenderOrigin>,
    eclipses: Res<EclipseData>,
    surfaces: Query<(&PlanetSurface, &GlobalTransform, &MeshMaterial3d<PlanetMaterial>)>,
    mut materials: ResMut<Assets<PlanetMaterial>>,
) {
    for (surf, gt, handle) in &surfaces {
        let Some(mut m) = materials.get_mut(&handle.0) else { continue };
        let (scale, rot, pos) = gt.to_scale_rotation_translation();
        let sun = star_light(&sim, origin.0, pos);
        let e = &mut m.extension;
        e.sun = sun.unwrap_or(Vec4::ZERO);
        e.eclipse = eclipses.0.get(&surf.0).copied().unwrap_or_default();
        e.center = pos.extend(scale.x);
        let inv = Mat3::from_quat(rot).transpose();
        let true_r = sim.system.get(surf.0).map_or(1.0, |b| (b.radius / METERS_PER_UNIT) as f32).max(1e-9);
        e.rot0 = inv.row(0).extend(scale.x / true_r); // w: inflation ratio k
        e.rot1 = inv.row(1).extend(0.0);
        e.rot2 = inv.row(2).extend(0.0);
        // Cloud drift relative to the surface (about 3% of a rotation per day).
        let days = sim.system.time_s / 86400.0;
        e.info.w = ((days * 0.03).rem_euclid(1.0) * std::f64::consts::TAU) as f32;
    }
}

/// Nearest star as (render position xyz, illuminance in lux w) seen from `pos`.
pub fn star_light(sim: &SimState, origin: physics::DVec3, pos: Vec3) -> Option<Vec4> {
    let mut best: Option<(f32, Vec3, f64)> = None;
    for b in &sim.system.bodies {
        if let BodyKind::Star { luminosity_w, .. } = b.kind {
            let sp = to_render(b.pos, origin);
            let d = sp.distance(pos);
            if best.is_none_or(|(bd, ..)| d < bd) {
                best = Some((d, sp, luminosity_w));
            }
        }
    }
    best.map(|(d, sp, l)| {
        let lumens = l * LUMENS_PER_WATT / (METERS_PER_UNIT * METERS_PER_UNIT);
        let lux = lumens / (4.0 * std::f64::consts::PI * (d as f64).powi(2).max(1e-6));
        sp.extend(lux as f32)
    })
}
