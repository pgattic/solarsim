//! Floating origin. Physics frame: ecliptic XY plane, +Z = ecliptic north, metres.
//! Bevy frame: Y-up, right-handed. Mapping: render = (x, z, -y) / METERS_PER_UNIT, relative to RenderOrigin.
use bevy::prelude::*;
use crate::sim::{BodyLink, Focus, RenderOrigin, SimSet, SimState};
use physics::DVec3;

pub const METERS_PER_UNIT: f64 = 1.0e6;

/// World (physics, metres) -> render space (f32 units) relative to `origin`.
pub fn to_render(world: DVec3, origin: DVec3) -> Vec3 {
    let d = (world - origin) / METERS_PER_UNIT;
    Vec3::new(d.x as f32, d.z as f32, -d.y as f32)
}

/// Render-space direction/offset -> physics-frame offset in metres (inverse of the axis mapping).
pub fn from_render(v: Vec3) -> DVec3 {
    DVec3::new(v.x as f64, -v.z as f64, v.y as f64) * METERS_PER_UNIT
}

/// Seconds to ease the origin after a focus change.
const EASE_S: f64 = 0.6;
/// Minimum on-screen size as a fraction of distance to the camera.
const INFLATION: f32 = 0.004;

/// Render radius (render units) of a body: true size, but never smaller than ~a few pixels.
#[allow(dead_code)]
pub fn render_radius(true_radius_m: f64, dist_to_cam_units: f32) -> f32 {
    ((true_radius_m / METERS_PER_UNIT) as f32).max(INFLATION * dist_to_cam_units)
}

/// Like `render_radius`, but an inflated body never looks bigger than a quarter of the distance
/// to its nearest neighbour (`nearest_units`), and never smaller than its true radius.
pub fn render_radius_capped(true_radius_m: f64, dist_to_cam_units: f32, nearest_units: f32) -> f32 {
    let truth = (true_radius_m / METERS_PER_UNIT) as f32;
    truth.max((INFLATION * dist_to_cam_units).min(0.25 * nearest_units))
}

pub struct CoordsPlugin;

impl Plugin for CoordsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (update_origin, sync_transforms).chain().in_set(SimSet::Sync));
    }
}

#[derive(Default)]
struct Ease {
    last: Option<Focus>,
    from: DVec3,
    t: f64,
}

fn update_origin(
    time: Res<Time>,
    focus: Res<Focus>,
    sim: Res<SimState>,
    mut origin: ResMut<RenderOrigin>,
    mut ease: Local<Ease>,
) {
    let target = match *focus {
        Focus::Body(id) => sim.system.get(id).map(|b| b.pos).unwrap_or(origin.0),
        Focus::Free(p) => p,
    };
    match (ease.last, *focus) {
        (None, _) => ease.t = EASE_S,
        // Panning between free points: follow exactly.
        (Some(Focus::Free(_)), Focus::Free(_)) => ease.t = EASE_S,
        (Some(a), b) if a != b => {
            ease.from = origin.0;
            ease.t = 0.0;
        }
        _ => {}
    }
    ease.last = Some(*focus);
    ease.t += time.delta_secs_f64();
    if ease.t >= EASE_S {
        origin.0 = target;
    } else {
        let x = ease.t / EASE_S;
        origin.0 = ease.from.lerp(target, x * x * (3.0 - 2.0 * x));
    }
}

fn sync_transforms(
    sim: Res<SimState>,
    origin: Res<RenderOrigin>,
    camera: Query<&Transform, (With<Camera3d>, Without<BodyLink>)>,
    mut bodies: Query<(&BodyLink, &mut Transform)>,
) {
    let cam_pos = camera.single().map(|t| t.translation).unwrap_or(Vec3::ZERO);
    let positions: Vec<Vec3> = sim.system.bodies.iter().map(|b| to_render(b.pos, origin.0)).collect();
    for (link, mut tf) in &mut bodies {
        let Some(i) = sim.system.bodies.iter().position(|b| b.id == link.0) else { continue };
        let b = &sim.system.bodies[i];
        let p = positions[i];
        // Cap only against bodies at least as massive: a moon is capped by its planet,
        // but a planet is not shrunk by its own moons (it may visually cover them when far).
        let nearest = positions
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i && sim.system.bodies[*j].mass >= b.mass)
            .map(|(_, q)| q.distance(p))
            .fold(f32::INFINITY, f32::min);
        tf.translation = p;
        tf.scale = Vec3::splat(render_radius_capped(b.radius, p.distance(cam_pos), nearest));
    }
}
