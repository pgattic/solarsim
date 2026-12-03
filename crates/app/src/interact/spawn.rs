//! Placement tool: `N` toggles, 1-5 choose kind, click to place, drag for a slingshot velocity.
use super::velocity::{AimGizmos, View, ray_plane};
use super::{Gesture, InteractSet, PlaceKind};
use crate::camera::CameraInputBlocked;
use crate::coords::{from_render, to_render};
use crate::sim::{BodyAdded, RenderOrigin, Selected, SimSet, SimState};
use crate::ui::{UiHasKeyboard, UiHasPointer};
use bevy::prelude::*;
use physics::{Body, BodyKind, DVec3, SOLAR_MASS, kepler};

/// (mass kg, radius m) defaults for each placement kind.
pub fn defaults(kind: PlaceKind) -> (f64, f64) {
    match kind {
        PlaceKind::Star => (SOLAR_MASS, kepler::main_sequence(SOLAR_MASS).1),
        PlaceKind::GasGiant => (1.89813e27, 6.9911e7),
        PlaceKind::Rocky => (5.9722e24, 6.371e6),
        PlaceKind::Moon => (7.342e22, 1.7374e6),
        PlaceKind::Asteroid => (1.0e18, 5.0e4),
    }
}

pub fn kind_label(kind: PlaceKind) -> &'static str {
    match kind {
        PlaceKind::Star => "Star",
        PlaceKind::GasGiant => "Gas giant",
        PlaceKind::Rocky => "Rocky",
        PlaceKind::Moon => "Moon",
        PlaceKind::Asteroid => "Asteroid",
    }
}

fn make_body(kind: PlaceKind, pos: DVec3, vel: DVec3, seed: u32) -> Body {
    let (mass, radius) = defaults(kind);
    let mut b = Body::new("Body", kind.kind(), mass, radius, pos, vel);
    b.color_seed = seed;
    b.visual.rotation_period_s = 86_400.0;
    match kind {
        PlaceKind::Star => {
            let (l, _, t) = kepler::main_sequence(mass);
            b.kind = BodyKind::Star { temp_k: t, luminosity_w: l };
            b.visual.rotation_period_s = 25.0 * 86_400.0;
        }
        PlaceKind::GasGiant => {
            b.visual.atmosphere = Some(([0.8, 0.65, 0.5], 0.02));
            b.visual.rotation_period_s = 36_000.0;
        }
        PlaceKind::Rocky => b.visual.atmosphere = Some(([0.4, 0.6, 1.0], 0.01)),
        PlaceKind::Moon | PlaceKind::Asteroid => {}
    }
    b
}

fn random_seed(n: u32) -> u32 {
    let t = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(12345, |d| d.subsec_nanos());
    (t ^ n.wrapping_mul(2_654_435_761)).wrapping_mul(2_246_822_519)
}

#[derive(Default)]
struct Drag {
    start_hit: Vec3,
    start_px: Vec2,
}

pub struct SpawnPlugin;

impl Plugin for SpawnPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, placement.in_set(InteractSet).after(SimSet::Sync));
    }
}

#[allow(clippy::too_many_arguments)]
fn placement(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    ui: Res<UiHasPointer>,
    kb: Res<UiHasKeyboard>,
    origin: Res<RenderOrigin>,
    mut gesture: ResMut<Gesture>,
    mut sim: ResMut<SimState>,
    mut selected: ResMut<Selected>,
    mut added: MessageWriter<BodyAdded>,
    mut blocked: ResMut<CameraInputBlocked>,
    window: Single<&Window>,
    cam: Single<(&Camera, &GlobalTransform, &Projection), With<Camera3d>>,
    mut gizmos: Gizmos<AimGizmos>,
    mut drag: Local<Option<Drag>>,
    mut counter: Local<u32>,
) {
    if !kb.0 && keys.just_pressed(KeyCode::KeyN) {
        match *gesture {
            Gesture::Idle => *gesture = Gesture::Placing(PlaceKind::Rocky),
            Gesture::Placing(_) => *gesture = Gesture::Idle,
            _ => {}
        }
        *drag = None;
    }
    let Gesture::Placing(mut kind) = *gesture else {
        *drag = None;
        return;
    };
    if !kb.0 {
        for (key, k) in [
            (KeyCode::Digit1, PlaceKind::Star),
            (KeyCode::Digit2, PlaceKind::GasGiant),
            (KeyCode::Digit3, PlaceKind::Rocky),
            (KeyCode::Digit4, PlaceKind::Moon),
            (KeyCode::Digit5, PlaceKind::Asteroid),
        ] {
            if keys.just_pressed(key) {
                kind = k;
            }
        }
        if keys.just_pressed(KeyCode::Escape) {
            *gesture = Gesture::Idle;
            *drag = None;
            return;
        }
    }
    *gesture = Gesture::Placing(kind);

    let (camera, gt, proj) = *cam;
    let view = View::new(gt, proj, &window);
    let ground = |c: Vec2| camera.viewport_to_world(gt, c).ok().and_then(|r| ray_plane(r, Vec3::ZERO, Vec3::Y));

    if buttons.just_pressed(MouseButton::Left)
        && !ui.0
        && let Some(c) = window.cursor_position()
        && let Some(h) = ground(c)
    {
        *drag = Some(Drag { start_hit: h, start_px: c });
    }
    if drag.is_some() {
        blocked.0 = true;
    }
    let hover = if ui.0 { None } else { window.cursor_position().and_then(ground) };
    let Some(anchor) = drag.as_ref().map(|d| d.start_hit).or(hover) else { return };

    // Ghost + predicted circular orbit.
    let world = origin.0 + from_render(anchor);
    let (mass, radius) = defaults(kind);
    let ghost_r = ((radius / crate::coords::METERS_PER_UNIT) as f32).max(8.0 * view.px_world(anchor));
    let ghost = Color::srgba(0.6, 0.85, 1.0, 0.5);
    gizmos.sphere(Isometry3d::from_translation(anchor), ghost_r, ghost).resolution(16);
    let mut circ = DVec3::ZERO;
    let mut att_vel = DVec3::ZERO;
    if let Some(a) = sim.system.dominant_attractor(world, None).and_then(|a| sim.system.get(a)) {
        circ = kepler::circular_velocity(world - a.pos, a.mass, mass);
        att_vel = a.vel;
        let ar = to_render(a.pos, origin.0);
        let radius = Vec2::new(anchor.x - ar.x, anchor.z - ar.z).length();
        gizmos
            .circle(
                Isometry3d::new(Vec3::new(ar.x, anchor.y, ar.z), Quat::from_rotation_arc(Vec3::Z, Vec3::Y)),
                radius,
                Color::srgba(0.6, 0.85, 1.0, 0.35),
            )
            .resolution(128);
    }

    // Slingshot while dragging.
    let mut extra = DVec3::ZERO;
    if let Some(d) = drag.as_ref()
        && buttons.pressed(MouseButton::Left)
        && let Some(c) = window.cursor_position()
        && let Some(h) = ground(c)
    {
        let px = c.distance(d.start_px);
        if px > 5.0 && (h - d.start_hit).length() > 0.0 {
            let dir = from_render(h - d.start_hit).normalize();
            extra = dir * circ.length() * (px.min(400.0) as f64 / 100.0);
            gizmos.arrow(d.start_hit, h, Color::srgb(1.0, 0.55, 0.12));
        }
    }

    if buttons.just_released(MouseButton::Left) && drag.take().is_some() {
        *counter += 1;
        let id = sim.system.add(make_body(kind, world, att_vel + circ + extra, random_seed(*counter)));
        if let Some(nb) = sim.system.get_mut(id) {
            nb.name = format!("Body {}", id.0 + 1);
        }
        added.write(BodyAdded(id));
        selected.0 = Some(id);
    }
}
