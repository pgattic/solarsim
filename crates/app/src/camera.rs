//! Orbit camera around `RenderOrigin` (which tracks `Focus`).
use crate::coords::{METERS_PER_UNIT, from_render};
use crate::sim::{Focus, RenderOrigin, SimSet, SimState};
use bevy::{
    camera::Hdr,
    core_pipeline::tonemapping::Tonemapping,
    input::mouse::{AccumulatedMouseMotion, AccumulatedMouseScroll, MouseScrollUnit},
    post_process::bloom::{Bloom, BloomPrefilter},
    prelude::*,
};
use physics::BodyId;

const MAX_DIST_M: f64 = 1.0e13;
const ZOOM_PER_NOTCH: f64 = 1.15;
const EASE_RATE: f64 = 6.0;

/// Orbit state. The camera always looks at the render-space origin.
#[derive(Resource, Debug)]
pub struct OrbitCam {
    pub yaw: f32,
    pub pitch: f32,
    /// Current (smoothed) distance, metres.
    pub distance_m: f64,
    /// Distance being eased towards, metres.
    pub target_distance_m: f64,
}

/// Set to true (e.g. by egui) to make the camera ignore mouse input.
#[derive(Resource, Default)]
#[allow(dead_code)]
pub struct CameraInputBlocked(pub bool);

pub struct CameraPlugin;

impl Plugin for CameraPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(OrbitCam {
            yaw: 0.6,
            pitch: 0.4,
            distance_m: 5.0e7,
            target_distance_m: 5.0e7,
        })
        .init_resource::<CameraInputBlocked>()
        .add_systems(Startup, spawn_camera)
        .add_systems(Update, (cycle_focus, retarget_distance, mouse_input, apply_camera).chain().after(SimSet::Sync).after(crate::interact::InteractSet));
    }
}

fn spawn_camera(mut commands: Commands) {
    commands.spawn((
        Camera3d::default(),
        Camera { clear_color: ClearColorConfig::Custom(Color::BLACK), ..default() },
        Hdr,
        Tonemapping::AgX,
        // Only genuinely bright pixels (the Sun) bloom; lit planets stay below the threshold.
        Bloom {
            intensity: 0.25,
            prefilter: BloomPrefilter { threshold: 1.0, threshold_softness: 0.6 },
            ..Bloom::NATURAL
        },
        // Bevy's perspective projection is infinite reverse-Z; `far` is only nominal.
        Projection::Perspective(PerspectiveProjection { near: 1.0e-3, far: 1.0e9, ..default() }),
        Transform::default(),
    ));
}

fn sorted_ids(sim: &SimState) -> Vec<BodyId> {
    let mut ids: Vec<_> = sim.system.bodies.iter().map(|b| b.id).collect();
    ids.sort();
    ids
}

fn cycle_focus(
    keys: Res<ButtonInput<KeyCode>>,
    kb: Res<crate::ui::UiHasKeyboard>,
    sim: Res<SimState>,
    mut focus: ResMut<Focus>,
) {
    if kb.0 || !keys.just_pressed(KeyCode::Tab) {
        return;
    }
    let ids = sorted_ids(&sim);
    if ids.is_empty() {
        return;
    }
    let next = match *focus {
        Focus::Body(cur) => ids
            .iter()
            .position(|&i| i == cur)
            .map_or(ids[0], |i| ids[(i + 1) % ids.len()]),
        Focus::Free(_) => ids[0],
    };
    *focus = Focus::Body(next);
}

/// On focusing a different body, ease the zoom to ~8x its radius.
fn retarget_distance(
    focus: Res<Focus>,
    sim: Res<SimState>,
    mut cam: ResMut<OrbitCam>,
    mut last: Local<Option<BodyId>>,
) {
    let cur = match *focus {
        Focus::Body(id) => Some(id),
        Focus::Free(_) => None,
    };
    if cur != *last {
        if let Some(b) = cur.and_then(|id| sim.system.get(id)) {
            cam.target_distance_m = (8.0 * b.radius).clamp(2.0 * b.radius, MAX_DIST_M);
        }
        *last = cur;
    }
}

#[allow(clippy::too_many_arguments)]
fn mouse_input(
    blocked: Res<CameraInputBlocked>,
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    scroll: Res<AccumulatedMouseScroll>,
    sim: Res<SimState>,
    origin: Res<RenderOrigin>,
    window: Single<&Window>,
    camera: Single<&Transform, With<Camera3d>>,
    mut cam: ResMut<OrbitCam>,
    mut focus: ResMut<Focus>,
) {
    if blocked.0 {
        return;
    }
    let shift = keys.any_pressed([KeyCode::ShiftLeft, KeyCode::ShiftRight]);
    let pan = buttons.pressed(MouseButton::Middle) || (shift && buttons.pressed(MouseButton::Left));
    let orbit = !pan && (buttons.pressed(MouseButton::Right) || buttons.pressed(MouseButton::Left));
    let d = motion.delta;
    if orbit && d != Vec2::ZERO {
        cam.yaw -= d.x * 0.005;
        let lim = 89f32.to_radians();
        cam.pitch = (cam.pitch + d.y * 0.005).clamp(-lim, lim);
    } else if pan && d != Vec2::ZERO {
        // Approximate world units per pixel at the focus distance (fov 45 degrees).
        let dist_units = (cam.distance_m / METERS_PER_UNIT) as f32;
        let k = 2.0 * (std::f32::consts::FRAC_PI_8).tan() * dist_units / window.height().max(1.0);
        let v = (-camera.right() * d.x + camera.up() * d.y) * k;
        *focus = Focus::Free(origin.0 + from_render(v));
    }
    let lines = match scroll.unit {
        MouseScrollUnit::Line => scroll.delta.y,
        MouseScrollUnit::Pixel => scroll.delta.y / 40.0,
    };
    if lines != 0.0 {
        cam.target_distance_m *= ZOOM_PER_NOTCH.powf(-lines as f64);
    }
    let min = match *focus {
        Focus::Body(id) => sim.system.get(id).map_or(1.0e3, |b| 2.0 * b.radius),
        Focus::Free(_) => 1.0e3,
    };
    cam.target_distance_m = cam.target_distance_m.clamp(min, MAX_DIST_M);
}

fn apply_camera(
    time: Res<Time>,
    mut cam: ResMut<OrbitCam>,
    mut tf: Single<&mut Transform, With<Camera3d>>,
) {
    // Exponential ease in log-space.
    let a = 1.0 - (-EASE_RATE * time.delta_secs_f64()).exp();
    let ratio = (cam.target_distance_m / cam.distance_m).ln();
    cam.distance_m *= (ratio * a).exp();
    let dir = Vec3::new(
        cam.pitch.cos() * cam.yaw.sin(),
        cam.pitch.sin(),
        cam.pitch.cos() * cam.yaw.cos(),
    );
    let d = (cam.distance_m / METERS_PER_UNIT) as f32;
    **tf = Transform::from_translation(dir * d).looking_at(Vec3::ZERO, Vec3::Y);
}
