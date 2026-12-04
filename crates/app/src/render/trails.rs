//! Orbit trails drawn with gizmos. Histories are kept in f64 world coordinates with sim
//! timestamps and converted to render space every frame (floating origin).
//!
//! Default frame is `RelativeToParent`: each sample also stores the body's offset from its
//! dominant attractor, and the trail is drawn around the attractor's *current* position, so a
//! moon traces a closed ellipse around its planet and a planet one around the Sun.
use crate::coords::to_render;
use crate::sim::{BodyRemoved, Focus, RenderOrigin, Selected, SimSet, SimState};
use bevy::prelude::*;
use physics::{BodyId, DVec3, G};
use std::collections::{HashMap, VecDeque};

const MAX_POINTS: usize = 600;
/// Minimum arc (radians) around the dominant attractor between samples (~1 deg).
const MIN_ARC: f64 = std::f64::consts::PI / 180.0;
/// Trails keep roughly this many orbital periods of history.
const HISTORY_PERIODS: f64 = 1.05;
const HEAD_ALPHA: f32 = 0.42;
const HEAD_ALPHA_SELECTED: f32 = 0.85;
/// Hide trails whose whole screen extent is below this many pixels.
const MIN_EXTENT_PX: f32 = 6.0;
/// Hide a trail in parent-relative mode when its orbit radius on screen is below this.
const MIN_ORBIT_PX: f32 = 8.0;

#[derive(GizmoConfigGroup, Default, Reflect)]
pub struct TrailGizmos;

#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum TrailFrame {
    /// Drawn around the body's dominant attractor's current position.
    #[default]
    RelativeToParent,
    Inertial,
    RelativeToFocus,
}

#[derive(Clone, Copy)]
struct Sample {
    /// Sim time, s.
    t: f64,
    /// World position, m.
    abs: DVec3,
    /// Offset from the dominant attractor at that time, m.
    rel: DVec3,
}

#[derive(Default)]
struct Trail {
    pts: VecDeque<Sample>,
    /// Identity (member ids) of the reference frame the samples are relative to.
    frame: Option<Vec<BodyId>>,
}

impl Trail {
    fn push(&mut self, s: Sample) {
        if self.pts.len() >= MAX_POINTS {
            self.pts.pop_front();
        }
        self.pts.push_back(s);
    }

    /// Absolute position at sim time `t`, linearly interpolated; None when outside the history.
    fn at(&self, t: f64) -> Option<DVec3> {
        let i = self.pts.partition_point(|s| s.t < t);
        if i == 0 {
            return self.pts.front().filter(|s| s.t == t).map(|s| s.abs);
        }
        let (a, b) = (self.pts.get(i - 1)?, self.pts.get(i)?);
        let f = if b.t > a.t { (t - a.t) / (b.t - a.t) } else { 0.0 };
        Some(a.abs.lerp(b.abs, f))
    }
}

#[derive(Resource, Default)]
struct Trails {
    map: HashMap<BodyId, Trail>,
    last_focus: Option<BodyId>,
}

pub struct TrailsPlugin;

impl Plugin for TrailsPlugin {
    fn build(&self, app: &mut App) {
        app.init_gizmo_group::<TrailGizmos>()
            .init_resource::<TrailFrame>()
            .init_resource::<Trails>()
            .add_systems(Startup, configure_gizmos)
            .add_systems(Update, (toggle_frame, sample.after(SimSet::Step)).chain())
            .add_systems(Update, draw.after(SimSet::Sync).after(sample));
    }
}

fn configure_gizmos(mut store: ResMut<GizmoConfigStore>) {
    let (cfg, _) = store.config_mut::<TrailGizmos>();
    cfg.line.width = 1.2;
}

fn toggle_frame(
    keys: Res<ButtonInput<KeyCode>>,
    kb: Res<crate::ui::UiHasKeyboard>,
    mut frame: ResMut<TrailFrame>,
) {
    if !kb.0 && keys.just_pressed(KeyCode::KeyT) {
        *frame = match *frame {
            TrailFrame::RelativeToParent => TrailFrame::Inertial,
            TrailFrame::Inertial => TrailFrame::RelativeToFocus,
            TrailFrame::RelativeToFocus => TrailFrame::RelativeToParent,
        };
    }
}

fn focus_body(focus: &Focus, frame: TrailFrame) -> Option<BodyId> {
    match (frame, focus) {
        (TrailFrame::RelativeToFocus, Focus::Body(id)) => Some(*id),
        _ => None,
    }
}

fn sample(
    sim: Res<SimState>,
    focus: Res<Focus>,
    frame: Res<TrailFrame>,
    mut removed: MessageReader<BodyRemoved>,
    mut trails: ResMut<Trails>,
) {
    for BodyRemoved(id) in removed.read() {
        trails.map.remove(id);
    }
    // Focus-relative drawing is only valid for histories recorded against one focus.
    let rel_focus = focus_body(&focus, *frame);
    if trails.last_focus != rel_focus {
        trails.map.clear();
        trails.last_focus = rel_focus;
    }
    let t = sim.system.time_s;
    let mut any = false;
    for b in &sim.system.bodies {
        // A heavier single body counts as a parent (the Sun must not orbit Jupiter); a binary
        // frame always counts, including for its own members (each orbits the barycentre).
        let fr = sim.system.reference_frame(b.pos, Some(b.id)).filter(|f| f.contains(b.id) || f.mass > b.mass);
        let fr_id = fr.as_ref().map(|f| f.members.clone());
        let rel = fr.as_ref().map_or(b.pos, |f| b.pos - f.pos);
        let trail = trails.map.entry(b.id).or_default();
        if trail.frame != fr_id {
            trail.pts.clear();
            trail.frame = fr_id;
        }
        let sample = Sample { t, abs: b.pos, rel };
        let Some(&last) = trail.pts.back() else {
            trail.push(sample);
            any = true;
            continue;
        };
        let arc = if last.rel.length_squared() > 0.0 && rel.length_squared() > 0.0 {
            last.rel.angle_between(rel)
        } else {
            0.0
        };
        let period = fr.as_ref().map_or(f64::INFINITY, |f| {
            let (cp, _, cm) = crate::interact::velocity::orbit_centre(f, b, &sim.system.bodies);
            let r = (b.pos - cp).length().max(1.0);
            std::f64::consts::TAU * (r * r * r / (G * (cm + b.mass))).sqrt()
        });
        if arc >= MIN_ARC || (t - last.t) >= period / 360.0 {
            trail.push(sample);
            any = true;
        }
        // Keep about one orbit of history so the ellipse closes without smearing.
        while let Some(front) = trail.pts.front() {
            if t - front.t > period * HISTORY_PERIODS && trail.pts.len() > 8 {
                trail.pts.pop_front();
            } else {
                break;
            }
        }
    }
    // In focus-relative mode the focus body is sampled whenever anything is, so it can be
    // interpolated at every other body's timestamp.
    if any
        && let Some(fid) = rel_focus
        && let Some(fb) = sim.system.get(fid)
        && let Some(trail) = trails.map.get_mut(&fid)
        && let Some(&last) = trail.pts.back()
        && last.t < t
    {
        trail.push(Sample { t, abs: fb.pos, rel: last.rel });
    }
}

fn body_colour(sim: &SimState, id: BodyId) -> Vec3 {
    let Some(b) = sim.system.get(id) else { return Vec3::ONE };
    if b.is_star() {
        return Vec3::new(1.0, 0.95, 0.85);
    }
    let c = b.visual.palette.first().map_or(Vec3::splat(0.7), |c| Vec3::from(*c));
    // Keep trails readable against black: normalise brightness, keep most of the hue.
    let m = c.max_element().max(1e-3);
    (c / m * 0.95).lerp(Vec3::ONE, 0.12)
}

#[allow(clippy::too_many_arguments)]
fn draw(
    sim: Res<SimState>,
    focus: Res<Focus>,
    selected: Res<Selected>,
    frame: Res<TrailFrame>,
    origin: Res<RenderOrigin>,
    cam_tf: Single<&Transform, With<Camera3d>>,
    window: Single<&Window>,
    trails: Res<Trails>,
    mut gizmos: Gizmos<TrailGizmos>,
) {
    let rel_focus = focus_body(&focus, *frame);
    let focus_now = rel_focus.and_then(|id| sim.system.get(id)).map(|b| (b.id, b.pos));
    let focus_trail = rel_focus.and_then(|id| trails.map.get(&id));
    let focused = match *focus {
        Focus::Body(id) => Some(id),
        Focus::Free(_) => None,
    };
    // World units per screen pixel at distance d (fov 45 degrees).
    let px_k = 2.0 * (std::f32::consts::FRAC_PI_8).tan() / window.height().max(1.0);
    // Subtle "+" at each binary barycentre.
    if *frame == TrailFrame::RelativeToParent && focus_now.is_none() {
        let mut seen: Vec<&Vec<BodyId>> = Vec::new();
        for ids in trails.map.values().filter_map(|t| t.frame.as_ref()).filter(|ids| ids.len() == 2) {
            if seen.contains(&ids) {
                continue;
            }
            seen.push(ids);
            if let Some(f) = frame_now(&sim, ids) {
                let p = to_render(f.pos, origin.0);
                let s = 5.0 * px_k * p.distance(cam_tf.translation).max(1e-6);
                let (r, u) = (cam_tf.right() * s, cam_tf.up() * s);
                let grey = Color::srgba(0.6, 0.6, 0.65, 0.4);
                gizmos.line(p - r, p + r, grey);
                gizmos.line(p - u, p + u, grey);
            }
        }
    }
    let mut pts: Vec<Vec3> = Vec::with_capacity(MAX_POINTS + 1);
    for b in &sim.system.bodies {
        let Some(trail) = trails.map.get(&b.id) else { continue };
        pts.clear();
        let mut orbit_r = 0.0f32;
        match (focus_now, focus_trail, *frame) {
            (Some((fid, fpos)), Some(ft), _) => {
                if fid == b.id {
                    continue;
                }
                for s in &trail.pts {
                    if let Some(fp) = ft.at(s.t) {
                        pts.push(to_render(s.abs - fp + fpos, origin.0));
                    }
                }
                pts.push(to_render(b.pos, origin.0));
            }
            (_, _, TrailFrame::RelativeToParent) => {
                let fr = trail.frame.as_deref().and_then(|ids| frame_now(&sim, ids));
                let base = fr.as_ref().map_or(DVec3::ZERO, |f| f.pos);
                let mut max_rel = 0.0f64;
                pts.extend(trail.pts.iter().map(|s| {
                    max_rel = max_rel.max(s.rel.length());
                    to_render(base + s.rel, origin.0)
                }));
                pts.push(to_render(b.pos, origin.0));
                orbit_r = (max_rel / crate::coords::METERS_PER_UNIT) as f32;
            }
            _ => {
                pts.extend(trail.pts.iter().map(|s| to_render(s.abs, origin.0)));
                pts.push(to_render(b.pos, origin.0));
            }
        }
        if pts.len() < 2 {
            continue;
        }
        let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for p in &pts {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        let head = *pts.last().unwrap_or(&Vec3::ZERO);
        let per_px = px_k * head.distance(cam_tf.translation).max(1e-6);
        if (hi - lo).length() < MIN_EXTENT_PX * per_px {
            continue;
        }
        if *frame == TrailFrame::RelativeToParent && (trail.frame.is_none() || orbit_r < MIN_ORBIT_PX * per_px) {
            continue;
        }
        let c = body_colour(&sim, b.id);
        let hot = selected.0 == Some(b.id) || focused == Some(b.id);
        let a0 = if hot { HEAD_ALPHA_SELECTED } else { HEAD_ALPHA };
        let n = pts.len() as f32 - 1.0;
        gizmos.linestrip_gradient(pts.iter().enumerate().map(|(i, p)| {
            let f = i as f32 / n;
            (*p, LinearRgba::new(c.x, c.y, c.z, a0 * f.powf(1.6)))
        }));
    }
}

/// Current state of the frame with the given member ids.
fn frame_now(sim: &SimState, ids: &[BodyId]) -> Option<physics::kepler::Frame> {
    physics::kepler::Frame { members: ids.to_vec(), mass: 0.0, pos: DVec3::ZERO, vel: DVec3::ZERO }.refresh(&sim.system.bodies)
}
