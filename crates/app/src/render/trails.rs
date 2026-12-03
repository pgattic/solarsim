//! Orbit trails drawn with gizmos. Histories are kept in f64 world coordinates with sim
//! timestamps and converted to render space every frame (floating origin).
use crate::coords::to_render;
use crate::camera::OrbitCam;
use crate::sim::{BodyRemoved, Focus, RenderOrigin, SimSet, SimState};
use bevy::prelude::*;
use physics::{BodyId, DVec3, G};
use std::collections::{HashMap, VecDeque};

const MAX_POINTS: usize = 720;
/// Minimum arc (radians) around the dominant attractor between samples (~0.8 deg).
const MIN_ARC: f64 = 0.8 * std::f64::consts::PI / 180.0;
const HEAD_ALPHA: f32 = 0.5;
/// Hide trails whose whole extent is below this many minimum-body-radii (0.004 * cam distance).
const MIN_EXTENT_RADII: f32 = 3.0;
const INFLATION: f32 = 0.004;

#[derive(GizmoConfigGroup, Default, Reflect)]
pub struct TrailGizmos;

#[derive(Resource, Default, Clone, Copy, PartialEq, Eq, Debug)]
pub enum TrailFrame {
    #[default]
    Inertial,
    RelativeToFocus,
}

#[derive(Default)]
struct Trail {
    /// (sim time s, world position m)
    pts: VecDeque<(f64, DVec3)>,
    /// Offset from the dominant attractor at the last sample, for the arc test.
    last_rel: DVec3,
}

impl Trail {
    fn push(&mut self, t: f64, p: DVec3, rel: DVec3) {
        if self.pts.len() >= MAX_POINTS {
            self.pts.pop_front();
        }
        self.pts.push_back((t, p));
        self.last_rel = rel;
    }

    /// Position at sim time `t`, linearly interpolated; None when outside the history.
    fn at(&self, t: f64) -> Option<DVec3> {
        let i = self.pts.partition_point(|&(pt, _)| pt < t);
        if i == 0 {
            return self.pts.front().filter(|&&(pt, _)| pt == t).map(|&(_, p)| p);
        }
        let (t1, p1) = *self.pts.get(i)?;
        let (t0, p0) = self.pts[i - 1];
        let f = if t1 > t0 { (t - t0) / (t1 - t0) } else { 0.0 };
        Some(p0.lerp(p1, f))
    }
}

#[derive(Resource, Default)]
struct Trails {
    map: HashMap<BodyId, Trail>,
    last_focus: Option<BodyId>,
    last_frame: TrailFrame,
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
    cfg.line.width = 1.5;
}

fn toggle_frame(
    keys: Res<ButtonInput<KeyCode>>,
    kb: Res<crate::ui::UiHasKeyboard>,
    mut frame: ResMut<TrailFrame>,
) {
    if !kb.0 && keys.just_pressed(KeyCode::KeyT) {
        *frame = match *frame {
            TrailFrame::Inertial => TrailFrame::RelativeToFocus,
            TrailFrame::RelativeToFocus => TrailFrame::Inertial,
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
    let rel_focus = focus_body(&focus, *frame);
    if trails.last_frame != *frame || trails.last_focus != rel_focus {
        trails.map.clear();
        trails.last_frame = *frame;
        trails.last_focus = rel_focus;
    }
    let t = sim.system.time_s;
    let mut any = false;
    for b in &sim.system.bodies {
        let attr = sim.system.dominant_attractor(b.pos, Some(b.id)).and_then(|id| sim.system.get(id));
        let rel = attr.map_or(b.pos, |a| b.pos - a.pos);
        let trail = trails.map.entry(b.id).or_default();
        let Some(&(t_last, _)) = trail.pts.back() else {
            trail.push(t, b.pos, rel);
            any = true;
            continue;
        };
        let arc = if trail.last_rel.length_squared() > 0.0 && rel.length_squared() > 0.0 {
            trail.last_rel.angle_between(rel)
        } else {
            0.0
        };
        let period = attr.map_or(f64::INFINITY, |a| {
            let r = rel.length().max(1.0);
            std::f64::consts::TAU * (r * r * r / (G * (a.mass + b.mass))).sqrt()
        });
        if arc >= MIN_ARC || (t - t_last) >= period / 400.0 {
            trail.push(t, b.pos, rel);
            any = true;
        }
    }
    // In relative mode the focus body is sampled whenever anything is, so it can be
    // interpolated at every other body's timestamp.
    if any
        && let Some(fid) = rel_focus
        && let Some(fb) = sim.system.get(fid)
        && let Some(trail) = trails.map.get_mut(&fid)
        && trail.pts.back().is_none_or(|&(lt, _)| lt < t)
    {
        let rel = trail.last_rel;
        trail.push(t, fb.pos, rel);
    }
}

fn body_colour(sim: &SimState, id: BodyId) -> Vec3 {
    let Some(b) = sim.system.get(id) else { return Vec3::ONE };
    if b.is_star() {
        return Vec3::new(1.0, 0.95, 0.85);
    }
    let c = b.visual.palette.first().map_or(Vec3::splat(0.7), |c| Vec3::from(*c));
    // Keep trails readable against black: normalise brightness and desaturate slightly.
    let m = c.max_element().max(1e-3);
    (c / m * 0.9).lerp(Vec3::ONE, 0.25)
}

fn draw(
    sim: Res<SimState>,
    focus: Res<Focus>,
    frame: Res<TrailFrame>,
    origin: Res<RenderOrigin>,
    cam: Res<OrbitCam>,
    trails: Res<Trails>,
    mut gizmos: Gizmos<TrailGizmos>,
) {
    let rel_focus = focus_body(&focus, *frame);
    let focus_now = rel_focus.and_then(|id| sim.system.get(id)).map(|b| (b.id, b.pos));
    let focus_trail = rel_focus.and_then(|id| trails.map.get(&id));
    let cam_units = (cam.distance_m / crate::coords::METERS_PER_UNIT) as f32;
    let min_extent = MIN_EXTENT_RADII * INFLATION * cam_units;
    let mut pts: Vec<Vec3> = Vec::with_capacity(MAX_POINTS + 1);
    for b in &sim.system.bodies {
        let Some(trail) = trails.map.get(&b.id) else { continue };
        pts.clear();
        match (focus_now, focus_trail) {
            (Some((fid, fpos)), Some(ft)) => {
                if fid == b.id {
                    continue;
                }
                for &(t, p) in &trail.pts {
                    if let Some(fp) = ft.at(t) {
                        pts.push(to_render(p - fp + fpos, origin.0));
                    }
                }
                pts.push(to_render(b.pos, origin.0));
            }
            _ => {
                pts.extend(trail.pts.iter().map(|&(_, p)| to_render(p, origin.0)));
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
        if (hi - lo).length() < min_extent {
            continue;
        }
        let c = body_colour(&sim, b.id);
        let n = pts.len() as f32 - 1.0;
        gizmos.linestrip_gradient(pts.iter().enumerate().map(|(i, p)| {
            let f = i as f32 / n;
            (*p, LinearRgba::new(c.x, c.y, c.z, HEAD_ALPHA * f * f.sqrt()))
        }));
    }
}
