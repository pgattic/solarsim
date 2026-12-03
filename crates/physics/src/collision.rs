//! Swept-sphere collision detection and perfectly inelastic merging.
use crate::body::{Body, BodyId, BodyKind};
use crate::kepler;
use glam::DVec3;

#[derive(Clone, Debug)]
pub struct CollisionEvent {
    pub survivor: BodyId,
    pub absorbed: BodyId,
    /// Merged body's position at impact, m.
    pub pos: DVec3,
    /// Kinetic energy lost in the merge, J (drives FX intensity).
    pub energy_j: f64,
    /// Radius of the merged body, m.
    pub radius: f64,
}

/// Earliest time t in [0, dt] at which spheres a and b touch, assuming linear motion
/// over the interval. None if they don't touch. Already-overlapping => Some(0.0).
pub fn sweep_contact(a: &Body, b: &Body, dt: f64) -> Option<f64> {
    let dp = b.pos - a.pos;
    let dv = b.vel - a.vel;
    let r = a.radius + b.radius;
    let c = dp.length_squared() - r * r;
    if c <= 0.0 {
        return Some(0.0);
    }
    let qa = dv.length_squared();
    let qb = dp.dot(dv);
    if qa == 0.0 || qb >= 0.0 {
        return None;
    }
    let disc = qb * qb - qa * c;
    if disc < 0.0 {
        return None;
    }
    // Numerically stable smaller root of qa t^2 + 2 qb t + c = 0 (qb < 0).
    let t = c / (-qb + disc.sqrt());
    (t <= dt).then_some(t.max(0.0))
}

/// Merge `b` into `a` in place (a survives, keeps the heavier body's id/name/kind/visual —
/// the caller passes the heavier one as `a`). Conserves mass and momentum; position is the
/// mass-weighted centre; radius = cbrt(ra^3 + rb^3). Star luminosity: recompute from
/// mass via main-sequence relation if either was a star. Returns the event.
pub fn merge(a: &mut Body, b: &Body) -> CollisionEvent {
    let m = a.mass + b.mass;
    let pos = (a.pos * a.mass + b.pos * b.mass) / m;
    let vel = (a.vel * a.mass + b.vel * b.mass) / m;
    let mu = a.mass * b.mass / m;
    let energy_j = 0.5 * mu * (a.vel - b.vel).length_squared();
    let either_star = a.is_star() || b.is_star();
    a.mass = m;
    a.pos = pos;
    a.vel = vel;
    a.radius = (a.radius.powi(3) + b.radius.powi(3)).cbrt();
    if either_star {
        let (l, _, t) = kepler::main_sequence(m);
        a.kind = BodyKind::Star { temp_k: t, luminosity_w: l };
    }
    CollisionEvent { survivor: a.id, absorbed: b.id, pos, energy_j, radius: a.radius }
}

/// Detect all contacts among `bodies` within the next `dt` and merge them (repeat until no
/// overlaps remain; handle chains of 3+). Returns events; removed ids go in each event's `absorbed`.
pub fn resolve(bodies: &mut Vec<Body>, dt: f64) -> Vec<CollisionEvent> {
    let mut events = Vec::new();
    loop {
        let mut hit: Option<(usize, usize, f64)> = None;
        for i in 0..bodies.len() {
            for j in i + 1..bodies.len() {
                if let Some(t) = sweep_contact(&bodies[i], &bodies[j], dt)
                    && hit.is_none_or(|(_, _, bt)| t < bt)
                {
                    hit = Some((i, j, t));
                }
            }
        }
        let Some((i, j, _)) = hit else { break };
        let (keep, gone) = if bodies[j].mass > bodies[i].mass { (j, i) } else { (i, j) };
        let absorbed = bodies.remove(gone);
        let keep = if gone < keep { keep - 1 } else { keep };
        events.push(merge(&mut bodies[keep], &absorbed));
    }
    events
}
