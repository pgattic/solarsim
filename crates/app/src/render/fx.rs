//! Collision effects: flash sphere, shockwave ring, debris sparks and a decaying PointLight,
//! anchored to the merged body (`Collided::survivor`). Timed in real seconds.
use super::UnitSphere;
use crate::coords::to_render;
use crate::sim::{Collided, RenderOrigin, SimSet, SimState};
use bevy::{
    light::NotShadowCaster,
    prelude::*,
    reflect::TypePath,
    render::render_resource::AsBindGroup,
    shader::ShaderRef,
};
use physics::{BodyId, DVec3};

const LIFETIME_S: f32 = 1.2;
const SPARKS: usize = 60;

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct FxMaterial {
    #[uniform(0)]
    color: Vec4,
    #[uniform(1)]
    params: Vec4,
}

impl Material for FxMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/fx.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Add
    }
}

struct Spark {
    dir: Vec3,
    speed: f32,
}

#[derive(Component)]
struct Burst {
    born: f32,
    survivor: BodyId,
    /// Impact point relative to the survivor, metres.
    offset: DVec3,
    /// Last known world position (m), used once the survivor is gone.
    world: DVec3,
    brightness: f32,
    sphere: Handle<FxMaterial>,
    ring: Handle<FxMaterial>,
    ring_quad: Entity,
    sphere_ent: Entity,
    sparks: Vec<Spark>,
    /// Current render radius of the merged body (render units).
    radius: f32,
}

type RootFilter = (Without<Burst>, Without<Camera3d>, With<crate::sim::BodyLink>);
type ChildFilter = (Without<Burst>, Without<Camera3d>, Without<crate::sim::BodyLink>);

pub struct FxPlugin;

impl Plugin for FxPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<FxMaterial>::default())
            .add_systems(Update, (spawn_bursts, update_bursts).chain().after(SimSet::Sync));
    }
}

/// xorshift-style generator returning floats in [0, 1).
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 40) as f32) / (1u64 << 24) as f32
    }
}

#[allow(clippy::too_many_arguments)]
fn spawn_bursts(
    mut commands: Commands,
    mut events: MessageReader<Collided>,
    sim: Res<SimState>,
    origin: Res<RenderOrigin>,
    time: Res<Time<Real>>,
    sphere: Res<UnitSphere>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut mats: ResMut<Assets<FxMaterial>>,
    mut seed: Local<u64>,
) {
    for Collided(ev) in events.read() {
        *seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut rng = Rng(*seed | 1);
        for _ in 0..4 {
            rng.next();
        }
        let survivor_pos = sim.system.get(ev.survivor).map_or(ev.pos, |b| b.pos);
        let brightness = (((ev.energy_j.max(1.0).log10() - 22.0) / 6.0) as f32).clamp(0.25, 2.0);
        let nits = 5.0e4 * brightness;
        let sphere_mat = mats.add(FxMaterial {
            color: Vec4::new(1.0, 0.82, 0.5, 1.0) * Vec4::new(nits, nits, nits, 1.0),
            params: Vec4::ZERO,
        });
        let ring_mat = mats.add(FxMaterial {
            color: Vec4::new(1.0, 0.7, 0.4, 1.0) * Vec4::new(nits * 0.6, nits * 0.6, nits * 0.6, 1.0),
            params: Vec4::new(1.0, 0.125, 0.04, 0.0),
        });
        let pos = to_render(ev.pos, origin.0);
        let sphere_ent = commands
            .spawn((
                Mesh3d(sphere.0.clone()),
                MeshMaterial3d(sphere_mat.clone()),
                Transform::default(),
                NotShadowCaster,
            ))
            .id();
        let ring_quad = commands
            .spawn((
                Mesh3d(meshes.add(Rectangle::new(2.0, 2.0))),
                MeshMaterial3d(ring_mat.clone()),
                Transform::default(),
                NotShadowCaster,
            ))
            .id();
        let light = commands
            .spawn((
                PointLight {
                    color: Color::srgb(1.0, 0.8, 0.55),
                    intensity: 0.0,
                    range: 1.0e9,
                    shadow_maps_enabled: false,
                    ..default()
                },
                Transform::default(),
            ))
            .id();
        let sparks = (0..SPARKS)
            .map(|_| {
                let z = rng.next() * 2.0 - 1.0;
                let a = rng.next() * std::f32::consts::TAU;
                let s = (1.0 - z * z).sqrt();
                Spark { dir: Vec3::new(s * a.cos(), z, s * a.sin()), speed: 1.5 + 4.5 * rng.next() }
            })
            .collect();
        commands
            .spawn((
                Burst {
                    born: time.elapsed_secs(),
                    survivor: ev.survivor,
                    offset: ev.pos - survivor_pos,
                    world: ev.pos,
                    brightness,
                    sphere: sphere_mat,
                    ring: ring_mat,
                    ring_quad,
                    sphere_ent,
                    sparks,
                    radius: 1.0,
                },
                Transform::from_translation(pos),
                Visibility::default(),
            ))
            .add_children(&[sphere_ent, ring_quad, light]);
    }
}

#[allow(clippy::too_many_arguments)]
fn update_bursts(
    mut commands: Commands,
    time: Res<Time<Real>>,
    sim: Res<SimState>,
    origin: Res<RenderOrigin>,
    camera: Query<&Transform, (With<Camera3d>, Without<Burst>)>,
    roots: Query<&Transform, RootFilter>,
    mut bursts: Query<(Entity, &mut Burst, &mut Transform, &Children)>,
    mut tfs: Query<&mut Transform, ChildFilter>,
    mut lights: Query<&mut PointLight>,
    mut mats: ResMut<Assets<FxMaterial>>,
    mut gizmos: Gizmos,
) {
    let cam_rot = camera.single().map(|t| t.rotation).unwrap_or_default();
    for (e, mut b, mut tf, children) in &mut bursts {
        let t = time.elapsed_secs() - b.born;
        if t >= LIFETIME_S {
            commands.entity(e).despawn();
            continue;
        }
        let u = t / LIFETIME_S;
        if let Some(body) = sim.system.get(b.survivor) {
            b.world = body.pos + b.offset;
        }
        if let Some(root) = sim.entities.get(&b.survivor).and_then(|e| roots.get(*e).ok()) {
            b.radius = root.scale.x;
        }
        let pos = to_render(b.world, origin.0);
        tf.translation = pos;
        let r = b.radius;
        let fade = (1.0 - u) * (1.0 - u);
        if let Ok(mut s) = tfs.get_mut(b.sphere_ent) {
            s.scale = Vec3::splat(r * (1.0 + 2.0 * u));
        }
        if let Ok(mut q) = tfs.get_mut(b.ring_quad) {
            q.rotation = cam_rot;
            q.scale = Vec3::splat(r * 8.0);
        }
        if let Some(mut m) = mats.get_mut(&b.sphere) {
            m.color.w = fade;
        }
        let ease = 1.0 - (1.0 - u) * (1.0 - u);
        if let Some(mut m) = mats.get_mut(&b.ring) {
            m.color.w = (1.0 - u).powf(1.5);
            m.params.y = (1.0 + 7.0 * ease) / 8.0;
        }
        for c in children.iter() {
            if let Ok(mut l) = lights.get_mut(c) {
                l.intensity = 2.0e7 * r * r * b.brightness * fade;
            }
        }
        // Debris: drag-slowed streaks.
        for s in &b.sparks {
            let k = 2.0;
            let dist = s.speed * r * (1.0 - (-k * t).exp()) / k;
            let head = pos + s.dir * (r + dist);
            let tail = head - s.dir * (s.speed * r * 0.05 * (-k * t).exp());
            let heat = 1.0 - u;
            gizmos.line(tail, head, LinearRgba::new(1.0, 0.45 + 0.4 * heat, 0.15 + 0.5 * heat * heat, heat.sqrt()));
        }
    }
}
