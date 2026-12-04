//! Velocity arrow + draggable tip, trajectory prediction, circularize and mass-scaling hotkeys.
use super::{AutoPaused, Gesture, InteractSet};
use crate::camera::CameraInputBlocked;
use crate::coords::{from_render, to_render};
use crate::sim::{RenderOrigin, Selected, SimSet, SimState, TimeWarp};
use crate::ui::{UiHasKeyboard, UiHasPointer};
use bevy::prelude::*;
use physics::kepler::Frame;
use physics::{BodyId, BodyKind, DVec3, G, StepConfig, YEAR, kepler};

pub const PX_MIN: f32 = 40.0;
pub const PX_MAX: f32 = 200.0;
const LOG_MIN: f64 = 2.0; // 100 m/s
const LOG_SPAN: f64 = 3.5; // up to ~316 km/s
const HANDLE_PX: f32 = 8.0;
const GRAB_PX: f32 = 10.0;
const SAMPLES: usize = 400;
/// Predictions cheaper than this many physics substeps are recomputed every frame.
const PER_FRAME_BUDGET: u32 = 6000;
/// Curve subdivisions per predicted-path sample interval.
const HERMITE_SUBDIV: usize = 8;

/// Gizmo group drawn on top of everything (interaction overlays).
#[derive(Default, Reflect, GizmoConfigGroup)]
pub struct AimGizmos;

/// On-screen arrow length (px) for a relative speed (m/s): logarithmic, clamped to 40..200 px.
pub fn arrow_px(speed: f64) -> f32 {
    let s = ((speed.max(1.0).log10() - LOG_MIN) / LOG_SPAN).clamp(0.0, 1.0) as f32;
    PX_MIN + (PX_MAX - PX_MIN) * s
}

/// Inverse of `arrow_px`.
pub fn speed_from_px(px: f32) -> f64 {
    let s = ((px - PX_MIN) / (PX_MAX - PX_MIN)).clamp(0.0, 1.0) as f64;
    10f64.powf(LOG_MIN + LOG_SPAN * s)
}

/// Set a body's mass keeping its density; stars get main-sequence luminosity/temperature/radius.
pub fn set_mass(b: &mut physics::Body, mass: f64) {
    let mass = mass.max(1.0);
    if b.is_star() {
        let (l, r, t) = kepler::main_sequence(mass);
        b.kind = BodyKind::Star { temp_k: t, luminosity_w: l };
        b.radius = r;
    } else {
        b.radius *= (mass / b.mass).cbrt();
    }
    b.mass = mass;
}

/// Centre the body's own Keplerian orbit is measured about: (pos, vel, mass). A binary member
/// orbits its partner; anything else orbits the frame (body or barycentre).
pub fn orbit_centre(frame: &Frame, b: &physics::Body, bodies: &[physics::Body]) -> (DVec3, DVec3, f64) {
    if frame.contains(b.id)
        && let Some(p) = frame.members.iter().find(|m| **m != b.id).and_then(|m| bodies.iter().find(|o| o.id == *m))
    {
        return (p.pos, p.vel, p.mass);
    }
    (frame.pos, frame.vel, frame.mass)
}

/// Set the body's velocity to a circular orbit around its reference frame.
pub fn circularize(sim: &mut SimState, id: BodyId) {
    let Some(b) = sim.system.get(id) else { return };
    let Some(f) = sim.system.reference_frame(b.pos, Some(id)) else { return };
    let (cp, cv, cm) = orbit_centre(&f, b, &sim.system.bodies);
    let v = cv + kepler::circular_velocity(b.pos - cp, cm, b.mass);
    if let Some(b) = sim.system.get_mut(id) {
        b.vel = v;
    }
}

/// Camera geometry for converting pixels to world sizes.
pub struct View {
    pub pos: Vec3,
    pub rot: Quat,
    pub fov: f32,
    pub height: f32,
}

impl View {
    pub fn new(gt: &GlobalTransform, proj: &Projection, window: &Window) -> Self {
        let fov = match proj {
            Projection::Perspective(p) => p.fov,
            _ => std::f32::consts::FRAC_PI_4,
        };
        let (_, rot, pos) = gt.to_scale_rotation_translation();
        Self { pos, rot, fov, height: window.height().max(1.0) }
    }

    /// World units per screen pixel at point `p`.
    pub fn px_world(&self, p: Vec3) -> f32 {
        let depth = (p - self.pos).dot(self.rot * Vec3::NEG_Z).max(1e-6);
        2.0 * (self.fov * 0.5).tan() * depth / self.height
    }

    pub fn forward(&self) -> Vec3 {
        self.rot * Vec3::NEG_Z
    }
}

/// Intersect a ray with the plane through `p0` with normal `n`.
pub fn ray_plane(ray: Ray3d, p0: Vec3, n: Vec3) -> Option<Vec3> {
    let d = ray.direction.as_vec3();
    let denom = n.dot(d);
    if denom.abs() < 1e-4 {
        return None;
    }
    let t = n.dot(p0 - ray.origin) / denom;
    (t > 0.0).then(|| ray.origin + d * t)
}

/// Velocity being aimed (relative to the attractor) while `Gesture::AimingVelocity`.
#[derive(Resource, Default)]
pub struct Aim {
    pub rel_vel: Option<DVec3>,
}

#[derive(Resource, Default)]
struct Prediction {
    body: Option<BodyId>,
    frame: Option<Frame>,
    /// (position, velocity) relative to the frame, and the duration of the segment ending here.
    points: Vec<(DVec3, DVec3, f64)>,
    hit: Option<DVec3>,
    timer: f32,
    /// Sim time the prediction was computed at (recompute whenever it changes).
    computed_at: f64,
    /// Index of the sample interval containing `computed_at`; samples are aligned to multiples of
    /// the step in absolute sim time so the dash pattern stays fixed along the orbit.
    first_interval: i64,
    /// Physics substeps the last prediction took (cost estimate).
    cost: u32,
}

pub struct VelocityPlugin;

impl Plugin for VelocityPlugin {
    fn build(&self, app: &mut App) {
        app.init_gizmo_group::<AimGizmos>()
            .init_resource::<Aim>()
            .init_resource::<Prediction>()
            .add_systems(Startup, |mut store: ResMut<GizmoConfigStore>| {
                let (cfg, _) = store.config_mut::<AimGizmos>();
                cfg.line.width = 2.0;
                cfg.depth_bias = -1.0;
            })
            .add_systems(
                Update,
                (velocity_input, predict, draw_prediction)
                    .chain()
                    .in_set(InteractSet)
                    .after(SimSet::Sync),
            );
    }
}

fn orange(a: f32) -> Color {
    Color::srgba(1.0, 0.55, 0.12, a)
}

#[allow(clippy::too_many_arguments)]
fn velocity_input(
    keys: Res<ButtonInput<KeyCode>>,
    buttons: Res<ButtonInput<MouseButton>>,
    ui: Res<UiHasPointer>,
    kb: Res<UiHasKeyboard>,
    selected: Res<Selected>,
    origin: Res<RenderOrigin>,
    mut sim: ResMut<SimState>,
    mut warp: ResMut<TimeWarp>,
    mut auto: ResMut<AutoPaused>,
    mut gesture: ResMut<Gesture>,
    mut aim: ResMut<Aim>,
    mut blocked: ResMut<CameraInputBlocked>,
    window: Single<&Window>,
    cam: Single<(&Camera, &GlobalTransform, &Projection), With<Camera3d>>,
    mut gizmos: Gizmos<AimGizmos>,
) {
    let end_aim = |gesture: &mut Gesture, aim: &mut Aim, warp: &mut TimeWarp, auto: &mut AutoPaused| {
        if *gesture == Gesture::AimingVelocity {
            *gesture = Gesture::Idle;
        }
        aim.rel_vel = None;
        if auto.0 {
            warp.paused = false;
            auto.0 = false;
        }
    };
    let Some(id) = selected.0 else {
        end_aim(&mut gesture, &mut aim, &mut warp, &mut auto);
        return;
    };
    let Some(b) = sim.system.get(id) else {
        end_aim(&mut gesture, &mut aim, &mut warp, &mut auto);
        return;
    };
    let Some(frame) = sim.system.reference_frame(b.pos, Some(id)) else {
        return;
    };
    let (att_vel, body_pos) = (frame.vel, b.pos);
    let rel_vel = b.vel - frame.vel;

    let ctrl = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
    if !kb.0 && !ctrl {
        if keys.just_pressed(KeyCode::KeyC) {
            circularize(&mut sim, id);
            return;
        }
        let up = keys.any_just_pressed([KeyCode::Equal, KeyCode::NumpadAdd]);
        let down = keys.any_just_pressed([KeyCode::Minus, KeyCode::NumpadSubtract]);
        if up || down {
            if let Some(b) = sim.system.get_mut(id) {
                let m = b.mass * if up { 1.5 } else { 1.0 / 1.5 };
                set_mass(b, m);
            }
            return;
        }
    }

    let (camera, gt, proj) = *cam;
    let view = View::new(gt, proj, &window);
    let body_r = to_render(body_pos, origin.0);
    let k_body = view.px_world(body_r);

    let aiming = *gesture == Gesture::AimingVelocity;
    let cursor = window.cursor_position();

    // Update the aimed velocity while dragging.
    if aiming {
        blocked.0 = true;
        if !buttons.pressed(MouseButton::Left) {
            if let Some(v) = aim.rel_vel
                && let Some(b) = sim.system.get_mut(id)
            {
                b.vel = att_vel + v;
            }
            end_aim(&mut gesture, &mut aim, &mut warp, &mut auto);
        } else if let Some(c) = cursor
            && let Ok(ray) = camera.viewport_to_world(gt, c)
        {
            let n = if ctrl { Vec3::Y } else { view.forward() };
            if let Some(hit) = ray_plane(ray, body_r, n) {
                let off = hit - body_r;
                if off.length() > 1e-9 {
                    let px = (off.length() / k_body).clamp(PX_MIN, PX_MAX);
                    let dir = from_render(off).normalize();
                    aim.rel_vel = Some(dir * speed_from_px(px));
                }
            }
        }
    }

    // Arrow geometry (current or pending velocity).
    let shown = if *gesture == Gesture::AimingVelocity { aim.rel_vel.unwrap_or(rel_vel) } else { rel_vel };
    let mut dir = to_render(shown, DVec3::ZERO).normalize_or_zero();
    if dir == Vec3::ZERO {
        dir = view.rot * Vec3::X;
    }
    let px = arrow_px(shown.length());
    let tip = body_r + dir * px * k_body;
    let aiming = *gesture == Gesture::AimingVelocity;
    let col = orange(if aiming { 1.0 } else { 0.85 });
    gizmos.arrow(body_r, tip, col);
    let hr = HANDLE_PX * view.px_world(tip);
    gizmos.circle(Isometry3d::new(tip, view.rot), hr, col).resolution(24);
    if aiming {
        gizmos.circle(Isometry3d::new(tip, view.rot), hr * 0.5, col).resolution(16);
    }

    // Grab the handle.
    if *gesture == Gesture::Idle
        && !ui.0
        && buttons.just_pressed(MouseButton::Left)
        && let Some(c) = cursor
        && let Ok(tip_px) = camera.world_to_viewport(gt, tip)
        && tip_px.distance(c) <= GRAB_PX
    {
        *gesture = Gesture::AimingVelocity;
        aim.rel_vel = Some(rel_vel);
        blocked.0 = true;
        if !warp.paused {
            warp.paused = true;
            auto.0 = true;
        }
    }
}

/// Estimated time horizon (s) for one and a half orbits, or a capped estimate if unbound.
fn horizon(r: f64, rel_vel: DVec3, mu: f64) -> f64 {
    let v = rel_vel.length().max(1.0);
    let eps = 0.5 * v * v - mu / r;
    if eps < 0.0 {
        let a = -mu / (2.0 * eps);
        // Just under one orbit: longer horizons lap back past the body and draw a second,
        // slightly offset line through it.
        (0.97 * std::f64::consts::TAU * (a * a * a / mu).sqrt()).clamp(60.0, 400.0 * YEAR)
    } else {
        (10.0 * r / v).clamp(60.0, 30.0 * YEAR)
    }
}

fn predict(
    time: Res<Time>,
    selected: Res<Selected>,
    sim: Res<SimState>,
    aim: Res<Aim>,
    mut pred: ResMut<Prediction>,
) {
    let Some(id) = selected.0 else {
        pred.body = None;
        pred.points.clear();
        pred.hit = None;
        return;
    };
    let aiming = aim.rel_vel.is_some();
    pred.timer += time.delta_secs();
    // Recompute every frame while sim time advances: a stale path starts where the body *was*,
    // and at high warp the body visibly slides off it between refreshes. When paused, refresh
    // occasionally to pick up edits (mass changes etc.).
    let time_moved = sim.system.time_s != pred.computed_at;
    // Expensive predictions (outer planets: long horizons) fall back to 10 Hz.
    let cheap = pred.cost < PER_FRAME_BUDGET;
    let due = if time_moved { cheap || pred.timer >= 0.1 } else { pred.timer >= 0.25 };
    if !aiming && !due && pred.body == Some(id) {
        return;
    }
    pred.computed_at = sim.system.time_s;
    pred.timer = 0.0;
    pred.body = Some(id);
    pred.points.clear();
    pred.hit = None;
    pred.frame = None;
    let Some(b) = sim.system.get(id) else { return };
    let Some(frame) = sim.system.reference_frame(b.pos, Some(id)) else {
        return;
    };
    let rel_vel = aim.rel_vel.unwrap_or(b.vel - frame.vel);
    let new_vel = frame.vel + rel_vel;
    let (cp, cv, cm) = orbit_centre(&frame, b, &sim.system.bodies);
    let r = (b.pos - cp).length().max(1.0);
    let mu = G * (cm + b.mass);
    // Quantize the step (1/8-octave bins) so tiny orbit perturbations don't shift the
    // time-aligned dash pattern from frame to frame.
    let raw_dt = horizon(r, new_vel - cv, mu) / SAMPLES as f64;
    let dt = ((raw_dt.log2() * 8.0).round() / 8.0).exp2();

    let mut sys = sim.system.clone();
    sys.bodies.retain(|o| o.id == id || frame.contains(o.id) || o.mass > 1e-6 * frame.mass);
    sys.config = StepConfig { eta: 0.03, max_substeps: 400 };
    if let Some(sb) = sys.get_mut(id) {
        sb.vel = new_vel;
    }
    pred.points.push((b.pos - frame.pos, new_vel - frame.vel, 0.0));
    // Align sample times to multiples of `dt` in absolute sim time (first step is partial).
    let t0 = sim.system.time_s;
    pred.first_interval = (t0 / dt).floor() as i64;
    let mut cost = 0u32;
    let mut first = dt - t0.rem_euclid(dt);
    if first < 1e-3 * dt {
        first += dt;
    }
    for i in 0..SAMPLES {
        let h = if i == 0 { first } else { dt };
        let report = sys.step(h);
        cost += report.substeps;
        let f_now = frame.refresh(&sys.bodies);
        if let Some(ev) = report.collisions.iter().find(|e| e.survivor == id || e.absorbed == id) {
            pred.hit = Some(ev.pos - f_now.as_ref().map_or(ev.pos, |f| f.pos));
            break;
        }
        let (Some(sb), Some(fr)) = (sys.get(id), f_now) else { break };
        pred.points.push((sb.pos - fr.pos, sb.vel - fr.vel, report.advanced_s));
        if report.throttled {
            break;
        }
    }
    pred.frame = Some(frame);
    pred.cost = cost;
}

fn draw_prediction(
    pred: Res<Prediction>,
    sim: Res<SimState>,
    origin: Res<RenderOrigin>,
    window: Single<&Window>,
    cam: Single<(&GlobalTransform, &Projection), With<Camera3d>>,
    mut gizmos: Gizmos<AimGizmos>,
) {
    let Some(f) = pred.frame.as_ref().and_then(|f| f.refresh(&sim.system.bodies)) else { return };
    if pred.points.len() < 2 {
        return;
    }
    let col = Color::srgba(0.75, 0.95, 1.0, 0.6);
    // Each sample interval is drawn as a cubic Hermite curve through the sampled positions and
    // velocities (in f64, relative to the live frame), so the path stays on the true orbit even
    // when zoomed far in — straight chords between samples cut inside the curve.
    // Dash parity follows absolute sim-time intervals, so dashes don't flicker as the start moves.
    for (i, w) in pred.points.windows(2).enumerate() {
        if (pred.first_interval + i as i64).rem_euclid(2) != 0 {
            continue;
        }
        let ((p0, v0, _), (p1, v1, h)) = (w[0], w[1]);
        let at = |s: f64| {
            let (s2, s3) = (s * s, s * s * s);
            let p = p0 * (2.0 * s3 - 3.0 * s2 + 1.0)
                + v0 * (h * (s3 - 2.0 * s2 + s))
                + p1 * (-2.0 * s3 + 3.0 * s2)
                + v1 * (h * (s3 - s2));
            to_render(f.pos + p, origin.0)
        };
        let pts: Vec<Vec3> = (0..=HERMITE_SUBDIV).map(|k| at(k as f64 / HERMITE_SUBDIV as f64)).collect();
        gizmos.linestrip(pts, col);
    }
    if let Some(h) = pred.hit {
        let (gt, proj) = *cam;
        let view = View::new(gt, proj, &window);
        let p = to_render(f.pos + h, origin.0);
        let s = 6.0 * view.px_world(p);
        let (r, u) = (view.rot * Vec3::X * s, view.rot * Vec3::Y * s);
        let red = Color::srgb(1.0, 0.15, 0.1);
        gizmos.line(p - r - u, p + r + u, red);
        gizmos.line(p - r + u, p + r - u, red);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_scaling_inverts() {
        for v in [1.0e3, 1.0e4, 3.0e4, 1.0e5] {
            let px = arrow_px(v);
            assert!((PX_MIN..=PX_MAX).contains(&px));
            let back = speed_from_px(px);
            assert!((back / v - 1.0).abs() < 1e-3, "{v} -> {px} -> {back}");
        }
        assert_eq!(arrow_px(0.0), PX_MIN);
        assert_eq!(arrow_px(1e12), PX_MAX);
    }

    #[test]
    fn mass_scaling_keeps_density() {
        let mut b = physics::Body::new("x", BodyKind::Rocky, 1e24, 6e6, DVec3::ZERO, DVec3::ZERO);
        let d = b.density();
        set_mass(&mut b, 1.5e24);
        assert!((b.density() / d - 1.0).abs() < 1e-9);
    }
}
