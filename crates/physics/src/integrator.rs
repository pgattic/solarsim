//! Yoshida 4th-order symplectic integrator with adaptive global substeps.
use crate::{collision, Body, StepReport, System, G};
use glam::DVec3;
use rayon::prelude::*;

const PAR_THRESHOLD: usize = 64;
const MIN_DT: f64 = 1e-2;
const MAX_DT: f64 = 1e7;

/// Fill `acc[i]` with gravitational acceleration on body i (direct O(N^2), no softening).
/// Use rayon when bodies.len() > 64.
pub fn accelerations(bodies: &[Body], acc: &mut Vec<DVec3>) {
    let n = bodies.len();
    acc.clear();
    acc.resize(n, DVec3::ZERO);
    let one = |i: usize| -> DVec3 {
        let pi = bodies[i].pos;
        let mut a = DVec3::ZERO;
        for (j, bj) in bodies.iter().enumerate() {
            if j == i {
                continue;
            }
            let d = bj.pos - pi;
            let r2 = d.length_squared();
            if r2 > 0.0 {
                a += d * (G * bj.mass / (r2 * r2.sqrt()));
            }
        }
        a
    };
    if n > PAR_THRESHOLD {
        acc.par_iter_mut().enumerate().for_each(|(i, a)| *a = one(i));
    } else {
        for (i, a) in acc.iter_mut().enumerate() {
            *a = one(i);
        }
    }
}

/// Adaptive substep: eta * min over pairs of min( sqrt(r^3 / G(mi+mj)), r / |v_rel| ).
pub fn adaptive_dt(bodies: &[Body], eta: f64) -> f64 {
    let mut best = f64::INFINITY;
    for (i, a) in bodies.iter().enumerate() {
        for b in &bodies[i + 1..] {
            let r = (b.pos - a.pos).length();
            let m = a.mass + b.mass;
            if m > 0.0 {
                best = best.min((r * r * r / (G * m)).sqrt());
            }
            let v = (b.vel - a.vel).length();
            if v > 0.0 {
                best = best.min(r / v);
            }
        }
    }
    let dt = eta * best;
    if dt.is_nan() {
        return MIN_DT;
    }
    dt.clamp(MIN_DT, MAX_DT)
}

fn drift(bodies: &mut [Body], h: f64) {
    for b in bodies {
        b.pos += b.vel * h;
    }
}

fn kick(bodies: &mut [Body], acc: &[DVec3], h: f64) {
    for (b, a) in bodies.iter_mut().zip(acc) {
        b.vel += *a * h;
    }
}

fn yoshida4(bodies: &mut [Body], acc: &mut Vec<DVec3>, h: f64) {
    let cbrt2 = 2f64.cbrt();
    let w1 = 1.0 / (2.0 - cbrt2);
    let w0 = -cbrt2 / (2.0 - cbrt2);
    let c = [w1 / 2.0, (w0 + w1) / 2.0, (w0 + w1) / 2.0, w1 / 2.0];
    let d = [w1, w0, w1];
    for k in 0..3 {
        drift(bodies, c[k] * h);
        accelerations(bodies, acc);
        kick(bodies, acc, d[k] * h);
    }
    drift(bodies, c[3] * h);
}

/// Advance `sys` by `dt` (dt >= 0). Each substep: pick h = min(adaptive_dt, remaining),
/// check collisions over h (collision::resolve), then Yoshida-4 drift/kick sequence.
pub fn step(sys: &mut System, dt: f64) -> StepReport {
    let mut rep = StepReport::default();
    if dt.is_nan() || dt <= 0.0 {
        return rep;
    }
    let mut remaining = dt;
    let mut acc: Vec<DVec3> = Vec::with_capacity(sys.bodies.len());
    while remaining > 0.0 {
        if rep.substeps >= sys.config.max_substeps {
            rep.throttled = true;
            break;
        }
        let h = if sys.bodies.len() < 2 {
            remaining
        } else {
            adaptive_dt(&sys.bodies, sys.config.eta).min(remaining)
        };
        if sys.bodies.len() >= 2 {
            for ev in collision::resolve(&mut sys.bodies, h) {
                rep.removed.push(ev.absorbed);
                rep.collisions.push(ev);
            }
        }
        yoshida4(&mut sys.bodies, &mut acc, h);
        sys.time_s += h;
        rep.advanced_s += h;
        rep.substeps += 1;
        remaining = if h >= remaining { 0.0 } else { remaining - h };
    }
    rep
}

pub fn total_energy(bodies: &[Body]) -> f64 {
    let mut e = 0.0;
    for (i, a) in bodies.iter().enumerate() {
        e += 0.5 * a.mass * a.vel.length_squared();
        for b in &bodies[i + 1..] {
            let r = (b.pos - a.pos).length();
            if r > 0.0 {
                e -= G * a.mass * b.mass / r;
            }
        }
    }
    e
}
