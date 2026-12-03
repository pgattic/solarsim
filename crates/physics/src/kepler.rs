//! Orbital elements <-> state vectors, circular orbits, dominant attractor.
use crate::body::{Body, BodyId};
use crate::{G, SOLAR_LUMINOSITY, SOLAR_MASS, SOLAR_RADIUS};
use glam::{DQuat, DVec3};

/// Classical elements. Angles in radians, a in metres. Reference plane = ecliptic (XY), +Z = ecliptic north.
#[derive(Clone, Copy, Debug)]
pub struct Elements {
    pub a: f64,
    pub e: f64,
    pub i: f64,
    /// Longitude of ascending node Ω.
    pub lan: f64,
    /// Argument of periapsis ω.
    pub arg_pe: f64,
    /// Mean anomaly at epoch M0.
    pub mean_anomaly: f64,
}

/// Position and velocity relative to the parent, given mu = G*(M_parent + m).
pub fn elements_to_state(el: &Elements, mu: f64) -> (DVec3, DVec3) {
    let e = el.e.clamp(0.0, 0.999_999);
    let m = el.mean_anomaly.rem_euclid(std::f64::consts::TAU);
    let mut ea = if e < 0.8 { m } else { std::f64::consts::PI };
    for _ in 0..50 {
        let f = ea - e * ea.sin() - m;
        let d = f / (1.0 - e * ea.cos());
        ea -= d;
        if d.abs() < 1e-14 {
            break;
        }
    }
    let (s, c) = ea.sin_cos();
    let b = (1.0 - e * e).sqrt();
    let r = el.a * (1.0 - e * c);
    let pos_p = DVec3::new(el.a * (c - e), el.a * b * s, 0.0);
    let k = (mu * el.a).sqrt() / r;
    let vel_p = DVec3::new(-k * s, k * b * c, 0.0);
    let q = DQuat::from_rotation_z(el.lan) * DQuat::from_rotation_x(el.i) * DQuat::from_rotation_z(el.arg_pe);
    (q * pos_p, q * vel_p)
}

/// Velocity (relative to parent) for a circular prograde orbit (counter-clockwise about +Z)
/// at offset `rel_pos`, around a parent of mass `parent_mass` (body mass `m`).
pub fn circular_velocity(rel_pos: DVec3, parent_mass: f64, m: f64) -> DVec3 {
    let r = rel_pos.length();
    if r == 0.0 || !r.is_finite() {
        return DVec3::ZERO;
    }
    let speed = (G * (parent_mass + m) / r).sqrt();
    let mut dir = DVec3::Z.cross(rel_pos);
    if dir.length() < 1e-9 * r {
        // Position (anti)parallel to +Z: pick any tangent, +Y for +Z, -Y for -Z.
        dir = DVec3::Y * rel_pos.z.signum();
    }
    dir.normalize() * speed
}

/// Body that should be treated as the "parent" of a test particle at `pos`: the body whose
/// Hill sphere contains pos (innermost such sphere wins; the dominant mass has an infinite one),
/// falling back to the body with the largest m/r^2.
pub fn dominant_attractor(bodies: &[Body], pos: DVec3, exclude: Option<BodyId>) -> Option<BodyId> {
    let mut best_hill: Option<(BodyId, f64)> = None;
    let mut best_pull: Option<(BodyId, f64)> = None;
    for (i, b) in bodies.iter().enumerate() {
        if Some(b.id) == exclude {
            continue;
        }
        let r2 = (pos - b.pos).length_squared().max(1.0);
        let pull = b.mass / r2;
        if best_pull.is_none_or(|(_, p)| pull > p) {
            best_pull = Some((b.id, pull));
        }
        // Hill radius about the body's own strongest heavier attractor.
        let mut parent: Option<(f64, f64)> = None; // (pull, distance*cbrt(1/(3M)))
        for (j, p) in bodies.iter().enumerate() {
            if j == i || p.mass <= b.mass {
                continue;
            }
            let d = (p.pos - b.pos).length();
            let pl = p.mass / (d * d).max(1.0);
            if parent.is_none_or(|(q, _)| pl > q) {
                parent = Some((pl, d * (b.mass / (3.0 * p.mass)).cbrt()));
            }
        }
        let hill = parent.map_or(f64::INFINITY, |(_, h)| h);
        if r2.sqrt() < hill && best_hill.is_none_or(|(_, h)| hill < h) {
            best_hill = Some((b.id, hill));
        }
    }
    best_hill.or(best_pull).map(|(id, _)| id)
}

/// Main-sequence estimates for a star of mass m (kg): (luminosity W, radius m, temperature K).
/// L ~ M^3.5 (piecewise ok), R ~ M^0.8, T from Stefan–Boltzmann.
pub fn main_sequence(mass: f64) -> (f64, f64, f64) {
    const SIGMA: f64 = 5.670_374_419e-8;
    let ms = (mass / SOLAR_MASS).max(1e-3);
    let l_rel = if ms < 0.43 {
        0.23 * ms.powf(2.3)
    } else if ms <= 2.0 {
        ms.powi(4)
    } else {
        1.4 * ms.powf(3.5)
    };
    let l = l_rel * SOLAR_LUMINOSITY;
    let r = SOLAR_RADIUS * ms.powf(0.8);
    let t = (l / (4.0 * std::f64::consts::PI * r * r * SIGMA)).powf(0.25);
    (l, r, t)
}
