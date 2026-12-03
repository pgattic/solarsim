//! Analytic eclipse data. Shadow maps are useless at these scales, so each frame we pick, for
//! every non-star body, up to 4 occluders that may overlap the star's disc as seen from it, and
//! hand TRUE geometry (render units, true radii) to the planet / ring / atmosphere shaders, which
//! compute the visible fraction of the star disc per fragment.
use bevy::{prelude::*, render::render_resource::ShaderType};
use physics::{BodyId, BodyKind};
use std::collections::HashMap;

use crate::coords::{METERS_PER_UNIT, to_render};
use crate::sim::{RenderOrigin, SimState};

pub const MAX_OCCLUDERS: usize = 4;

/// Uniform block shared (by layout) with the eclipse code in the three shaders.
#[derive(ShaderType, Reflect, Clone, Copy, Debug, Default)]
pub struct EclipseU {
    /// Star centre (render space), TRUE radius (render units).
    pub star: Vec4,
    /// This body's centre (render space), TRUE radius (render units).
    pub body: Vec4,
    /// Occluder centres (render space), TRUE radii (render units).
    pub occ: [Vec4; MAX_OCCLUDERS],
    /// 1.0 where the occluder has an atmosphere (reddish umbra floor).
    pub occ_atm: Vec4,
    /// x: occluder count.
    pub count: Vec4,
}

#[derive(Resource, Default)]
pub struct EclipseData(pub HashMap<BodyId, EclipseU>);

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct EclipseSet;

pub struct EclipsePlugin;

impl Plugin for EclipsePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<EclipseData>()
            .add_systems(PostUpdate, compute.in_set(EclipseSet).after(TransformSystems::Propagate));
    }
}

/// Picks the star that dominates illumination of `b` and up to 4 occluders for it.
/// Returns (star index, [(body index, angular overlap score)]).
fn occluders(sim: &SimState, bi: usize) -> Option<(usize, Vec<usize>)> {
    let bodies = &sim.system.bodies;
    let b = &bodies[bi];
    let si = bodies
        .iter()
        .enumerate()
        .filter_map(|(i, s)| match s.kind {
            BodyKind::Star { luminosity_w, .. } if i != bi => {
                Some((i, luminosity_w / (s.pos - b.pos).length_squared().max(1.0)))
            }
            _ => None,
        })
        .max_by(|a, c| a.1.total_cmp(&c.1))?
        .0;
    let s = &bodies[si];
    let ds = s.pos - b.pos;
    let dist_s = ds.length();
    let us = ds / dist_s;
    let a_s = (s.radius / dist_s).min(1.0).asin();
    let mut found: Vec<(f64, usize)> = Vec::new();
    for (oi, o) in bodies.iter().enumerate() {
        if oi == bi || oi == si || o.is_star() {
            continue;
        }
        let d = o.pos - b.pos;
        let dist_o = d.length();
        if dist_o >= dist_s || dist_o <= o.radius {
            continue;
        }
        let a_o = (o.radius / dist_o).min(1.0).asin();
        let sep = if d.dot(us) > 0.0 { us.cross(d / dist_o).length().min(1.0).asin() } else { std::f64::consts::PI };
        // The fragment can sit up to one body radius off the centre: widen the cone test.
        let slack = (b.radius / dist_o).min(1.0);
        if sep < a_s + a_o + slack {
            found.push((sep - a_o, oi));
        }
    }
    found.sort_by(|a, c| a.0.total_cmp(&c.0));
    found.truncate(MAX_OCCLUDERS);
    Some((si, found.into_iter().map(|f| f.1).collect()))
}

fn compute(sim: Res<SimState>, origin: Res<RenderOrigin>, mut data: ResMut<EclipseData>) {
    data.0.clear();
    let r = |m: f64| (m / METERS_PER_UNIT) as f32;
    for (bi, b) in sim.system.bodies.iter().enumerate() {
        if b.is_star() {
            continue;
        }
        let Some((si, occ)) = occluders(&sim, bi) else { continue };
        let s = &sim.system.bodies[si];
        let mut u = EclipseU {
            star: to_render(s.pos, origin.0).extend(r(s.radius)),
            body: to_render(b.pos, origin.0).extend(r(b.radius)),
            ..default()
        };
        u.count.x = occ.len() as f32;
        for (k, oi) in occ.into_iter().enumerate() {
            let o = &sim.system.bodies[oi];
            u.occ[k] = to_render(o.pos, origin.0).extend(r(o.radius));
            u.occ_atm[k] = if o.visual.atmosphere.is_some() { 1.0 } else { 0.0 };
        }
        data.0.insert(b.id, u);
    }
}

#[cfg(test)]
mod tests {
    use physics::{DVec3, presets::solar_system};

    /// Finds when `moon`'s shadow axis (from the Sun) passes within `frac` of `planet`'s radius
    /// from its centre, i.e. the shadow lands on the planet's sun-facing disc.
    fn find(moon: &str, planet: &str, frac: f64, step_s: f64, max_s: f64) -> Option<f64> {
        let mut sys = solar_system();
        let id = |sys: &physics::System, n: &str| sys.bodies.iter().find(|b| b.name == n).unwrap().id;
        let (sun, m, p) = (id(&sys, "Sun"), id(&sys, moon), id(&sys, planet));
        let mut t = 0.0;
        while t < max_s {
            let (sp, mp, pp, pr) = {
                let g = |i| sys.get(i).unwrap();
                (g(sun).pos, g(m).pos, g(p).pos, g(p).radius)
            };
            let axis: DVec3 = (mp - sp).normalize();
            let to_p = pp - mp;
            let along = to_p.dot(axis);
            let miss = (to_p - axis * along).length();
            if along > 0.0 && miss < frac * pr {
                return Some(t);
            }
            sys.step(step_s);
            t += step_s;
        }
        None
    }


    /// First time the Moon is within 0.7 Earth radii of the Earth-Sun axis on the night side.
    fn find_lunar(step_s: f64, max_s: f64) -> Option<f64> {
        let mut sys = solar_system();
        let id = |sys: &physics::System, n: &str| sys.bodies.iter().find(|b| b.name == n).unwrap().id;
        let (sun, m, e) = (id(&sys, "Sun"), id(&sys, "Moon"), id(&sys, "Earth"));
        let mut t = 0.0;
        while t < max_s {
            let g = |i| sys.get(i).unwrap();
            let axis = (g(e).pos - g(sun).pos).normalize();
            let rel = g(m).pos - g(e).pos;
            let along = rel.dot(axis);
            if along > 0.0 && (rel - axis * along).length() < 0.7 * g(e).radius {
                return Some(t);
            }
            sys.step(step_s);
            t += step_s;
        }
        None
    }
    #[test]
    fn find_eclipses() {
        let io = find("Io", "Jupiter", 0.4, 600.0, 10.0 * 86400.0);
        let moon = find("Moon", "Earth", 0.9, 1800.0, 900.0 * 86400.0);
        let lunar = find_lunar(1800.0, 900.0 * 86400.0);
        println!("ECLIPSE io_on_jupiter t={io:?} moon_on_earth t={moon:?} lunar t={lunar:?}");
        assert!(io.is_some());
    }
}
