//! Initial conditions. Positions/velocities in the barycentric frame (total momentum = 0).
use crate::body::{Body, BodyKind, Visual};
use crate::kepler::{self, Elements};
use crate::{System, AU, DAY, G, SOLAR_LUMINOSITY, SOLAR_MASS, SOLAR_RADIUS, SOLAR_TEMP_K};
use glam::DVec3;

const DEG: f64 = std::f64::consts::PI / 180.0;

/// Static description of one body. Elements are (a [m], e, i, Ω, ω, M) with angles in degrees.
struct Spec {
    name: &'static str,
    kind: BodyKind,
    mass: f64,
    radius: f64,
    /// Name of parent body (None = heliocentric Sun-relative).
    parent: &'static str,
    el: [f64; 6],
    palette: &'static [[f32; 3]],
    atmosphere: Option<([f32; 3], f32)>,
    rings: Option<(f64, f64)>,
    tilt_deg: f64,
    rot_s: f64,
}

/// Planet elements from J2000 table: a (AU), e, I, L, ϖ, Ω (deg) -> (a_m, e, i, Ω, ω, M).
fn planet_el(a_au: f64, e: f64, i: f64, l: f64, varpi: f64, node: f64) -> [f64; 6] {
    [a_au * AU, e, i, node, varpi - node, l - varpi]
}

fn shift_to_barycentre(sys: &mut System) {
    let m: f64 = sys.bodies.iter().map(|b| b.mass).sum();
    let p: DVec3 = sys.bodies.iter().map(|b| b.pos * b.mass).sum::<DVec3>() / m;
    let v: DVec3 = sys.bodies.iter().map(|b| b.vel * b.mass).sum::<DVec3>() / m;
    for b in &mut sys.bodies {
        b.pos -= p;
        b.vel -= v;
    }
}

/// Sun, Mercury..Neptune, Moon, Io, Europa, Ganymede, Callisto, Titan, Pluto (J2000 elements,
/// mean anomalies at J2000). Includes Visual hints (palettes, atmospheres for Venus/Earth/Mars/
/// Titan/gas giants, Saturn's rings 7.0e7..1.4e8 m, axial tilts, rotation periods).
/// Note: tilts > 90 deg (Venus, Uranus, Pluto) carry retrogradeness in the tilt, so their
/// rotation periods are positive.
pub fn solar_system() -> System {
    let rock = BodyKind::Rocky;
    let gas = BodyKind::GasGiant;
    let icy = BodyKind::Icy;
    let sun = BodyKind::Star { temp_k: SOLAR_TEMP_K, luminosity_w: SOLAR_LUMINOSITY };
    let specs = [
        Spec { name: "Sun", kind: sun, mass: SOLAR_MASS, radius: SOLAR_RADIUS, parent: "", el: [0.0; 6],
            palette: &[[1.0, 0.7, 0.3], [1.0, 0.9, 0.6]], atmosphere: None, rings: None,
            tilt_deg: 7.25, rot_s: 25.05 * DAY },
        Spec { name: "Mercury", kind: rock, mass: 3.3011e23, radius: 2.4397e6, parent: "Sun",
            el: planet_el(0.38709927, 0.20563593, 7.00497902, 252.25032350, 77.45779628, 48.33076593),
            palette: &[[0.18, 0.17, 0.16], [0.3, 0.28, 0.26], [0.1, 0.1, 0.1]], atmosphere: None, rings: None,
            tilt_deg: 0.034, rot_s: 58.646 * DAY },
        Spec { name: "Venus", kind: rock, mass: 4.8675e24, radius: 6.0518e6, parent: "Sun",
            el: planet_el(0.72333566, 0.00677672, 3.39467605, 181.97909950, 131.60246718, 76.67984255),
            palette: &[[0.8, 0.65, 0.3], [0.9, 0.78, 0.45], [0.7, 0.5, 0.25]],
            atmosphere: Some(([0.9, 0.7, 0.3], 0.03)), rings: None, tilt_deg: 177.36, rot_s: 243.02 * DAY },
        Spec { name: "Earth", kind: rock, mass: 5.97217e24, radius: 6.371e6, parent: "Sun",
            el: planet_el(1.00000261, 0.01671123, 0.0, 100.46457166, 102.93768193, 0.0),
            palette: &[[0.02, 0.12, 0.45], [0.08, 0.25, 0.06], [0.9, 0.9, 0.95]],
            atmosphere: Some(([0.15, 0.35, 1.0], 0.02)), rings: None, tilt_deg: 23.44, rot_s: 86164.1 },
        Spec { name: "Mars", kind: rock, mass: 6.4171e23, radius: 3.3895e6, parent: "Sun",
            el: planet_el(1.52371034, 0.09339410, 1.84969142, -4.55343205, -23.94362959, 49.55953891),
            palette: &[[0.5, 0.18, 0.07], [0.35, 0.12, 0.06], [0.7, 0.4, 0.25]],
            atmosphere: Some(([0.7, 0.4, 0.25], 0.008)), rings: None, tilt_deg: 25.19, rot_s: 88642.7 },
        Spec { name: "Jupiter", kind: gas, mass: 1.89813e27, radius: 6.9911e7, parent: "Sun",
            el: planet_el(5.20288700, 0.04838624, 1.30439695, 34.39644051, 14.72847983, 100.47390909),
            palette: &[[0.75, 0.6, 0.4], [0.6, 0.3, 0.12], [0.35, 0.2, 0.12]],
            atmosphere: Some(([0.8, 0.65, 0.5], 0.02)), rings: None, tilt_deg: 3.13, rot_s: 35730.0 },
        Spec { name: "Saturn", kind: gas, mass: 5.6834e26, radius: 5.8232e7, parent: "Sun",
            el: planet_el(9.53667594, 0.05386179, 2.48599187, 49.95424423, 92.59887831, 113.66242448),
            palette: &[[0.75, 0.62, 0.35], [0.6, 0.47, 0.25], [0.85, 0.75, 0.5]],
            atmosphere: Some(([0.8, 0.7, 0.45], 0.02)), rings: Some((7.0e7, 1.4e8)), tilt_deg: 26.73, rot_s: 38362.0 },
        Spec { name: "Uranus", kind: gas, mass: 8.6810e25, radius: 2.5362e7, parent: "Sun",
            el: planet_el(19.18916464, 0.04725744, 0.77263783, 313.23810451, 170.95427630, 74.01692503),
            palette: &[[0.3, 0.7, 0.8], [0.4, 0.8, 0.9], [0.2, 0.55, 0.7]],
            atmosphere: Some(([0.3, 0.7, 0.85], 0.03)), rings: None, tilt_deg: 97.77, rot_s: 62064.0 },
        Spec { name: "Neptune", kind: gas, mass: 1.02413e26, radius: 2.4622e7, parent: "Sun",
            el: planet_el(30.06992276, 0.00859048, 1.77004347, -55.12002969, 44.96476227, 131.78422574),
            palette: &[[0.03, 0.1, 0.6], [0.05, 0.2, 0.8], [0.02, 0.06, 0.4]],
            atmosphere: Some(([0.1, 0.25, 0.9], 0.03)), rings: None, tilt_deg: 28.32, rot_s: 57996.0 },
        Spec { name: "Pluto", kind: icy, mass: 1.303e22, radius: 1.1883e6, parent: "Sun",
            el: planet_el(39.48211675, 0.24882730, 17.14001206, 238.92903833, 224.06891629, 110.30393684),
            palette: &[[0.5, 0.38, 0.28], [0.7, 0.6, 0.5], [0.3, 0.2, 0.15]], atmosphere: None, rings: None,
            tilt_deg: 122.5, rot_s: 6.387 * DAY },
        Spec { name: "Moon", kind: rock, mass: 7.342e22, radius: 1.7374e6, parent: "Earth",
            el: [3.844e8, 0.0549, 5.145, 125.08, 318.15, 135.27],
            palette: &[[0.2, 0.2, 0.2], [0.35, 0.35, 0.34], [0.1, 0.1, 0.1]], atmosphere: None, rings: None,
            tilt_deg: 6.68, rot_s: 27.3217 * DAY },
        Spec { name: "Io", kind: rock, mass: 8.9319e22, radius: 1.8216e6, parent: "Jupiter",
            el: [4.217e8, 0.0041, 0.04, 0.0, 0.0, 0.0],
            palette: &[[0.7, 0.6, 0.15], [0.8, 0.4, 0.1], [0.9, 0.85, 0.5]], atmosphere: None, rings: None,
            tilt_deg: 0.0, rot_s: 1.769 * DAY },
        Spec { name: "Europa", kind: icy, mass: 4.7998e22, radius: 1.5608e6, parent: "Jupiter",
            el: [6.711e8, 0.0094, 0.47, 0.0, 0.0, 120.0],
            palette: &[[0.7, 0.65, 0.55], [0.5, 0.3, 0.2], [0.8, 0.8, 0.75]], atmosphere: None, rings: None,
            tilt_deg: 0.1, rot_s: 3.551 * DAY },
        Spec { name: "Ganymede", kind: icy, mass: 1.4819e23, radius: 2.6341e6, parent: "Jupiter",
            el: [1.0704e9, 0.0013, 0.2, 0.0, 0.0, 240.0],
            palette: &[[0.3, 0.27, 0.24], [0.45, 0.4, 0.35], [0.2, 0.18, 0.16]], atmosphere: None, rings: None,
            tilt_deg: 0.2, rot_s: 7.155 * DAY },
        Spec { name: "Callisto", kind: icy, mass: 1.0759e23, radius: 2.4103e6, parent: "Jupiter",
            el: [1.8827e9, 0.0074, 0.19, 0.0, 0.0, 60.0],
            palette: &[[0.15, 0.12, 0.1], [0.25, 0.2, 0.16], [0.35, 0.3, 0.25]], atmosphere: None, rings: None,
            tilt_deg: 0.0, rot_s: 16.689 * DAY },
        Spec { name: "Titan", kind: icy, mass: 1.3452e23, radius: 2.5747e6, parent: "Saturn",
            el: [1.2219e9, 0.0288, 28.05, 169.5, 180.0, 30.0],
            palette: &[[0.7, 0.45, 0.1], [0.8, 0.55, 0.15], [0.5, 0.3, 0.08]],
            atmosphere: Some(([0.9, 0.5, 0.1], 0.04)), rings: None, tilt_deg: 0.3, rot_s: 15.945 * DAY },
    ];

    let mut sys = System::new();
    // (name, absolute pos, absolute vel, mass) for already-placed bodies.
    let mut placed: Vec<(&str, DVec3, DVec3, f64)> = Vec::new();
    for (idx, s) in specs.iter().enumerate() {
        let (pos, vel) = if s.parent.is_empty() {
            (DVec3::ZERO, DVec3::ZERO)
        } else {
            let (_, pp, pv, pm) = *placed.iter().find(|p| p.0 == s.parent).expect("parent placed first");
            let el = Elements {
                a: s.el[0],
                e: s.el[1],
                i: s.el[2] * DEG,
                lan: s.el[3] * DEG,
                arg_pe: s.el[4] * DEG,
                mean_anomaly: s.el[5] * DEG,
            };
            let (rp, rv) = kepler::elements_to_state(&el, G * (pm + s.mass));
            (pp + rp, pv + rv)
        };
        placed.push((s.name, pos, vel, s.mass));
        let mut b = Body::new(s.name, s.kind, s.mass, s.radius, pos, vel);
        b.color_seed = (idx as u32 + 1).wrapping_mul(2_654_435_761);
        b.visual = Visual {
            palette: s.palette.to_vec(),
            atmosphere: s.atmosphere,
            rings: s.rings,
            axial_tilt: s.tilt_deg * DEG,
            rotation_period_s: s.rot_s,
        };
        sys.add(b);
    }
    shift_to_barycentre(&mut sys);
    sys
}

/// Two Sun-like-ish stars (1.1 and 0.9 Msun) on an eccentric 1.5 AU binary orbit with
/// two circumbinary planets at ~4 and ~6 AU.
pub fn binary_star() -> System {
    let (m1, m2) = (1.1 * SOLAR_MASS, 0.9 * SOLAR_MASS);
    let mt = m1 + m2;
    let mut sys = System::new();
    let el = Elements { a: 1.5 * AU, e: 0.1, i: 0.0, lan: 0.0, arg_pe: 0.0, mean_anomaly: 0.0 };
    let (rp, rv) = kepler::elements_to_state(&el, G * mt);
    for (k, (name, m, f, seed)) in [("Star A", m1, -m2 / mt, 11u32), ("Star B", m2, m1 / mt, 22)].into_iter().enumerate() {
        let (l, r, t) = kepler::main_sequence(m);
        let mut b = Body::new(name, BodyKind::Star { temp_k: t, luminosity_w: l }, m, r, rp * f, rv * f);
        b.color_seed = seed;
        b.visual.axial_tilt = 0.1 * k as f64;
        b.visual.rotation_period_s = 25.0 * DAY;
        sys.add(b);
    }
    let planets = [("Circum I", 4.4, 1.89813e27, 6.9911e7, 33u32, 0.0), ("Circum II", 6.2, 5.6834e26, 5.8232e7, 44, 2.0)];
    for (name, a_au, m, r, seed, phase) in planets {
        let phase: f64 = phase;
        let pos = DVec3::new(phase.cos(), phase.sin(), 0.0) * a_au * AU;
        let vel = kepler::circular_velocity(pos, mt, m);
        let mut b = Body::new(name, BodyKind::GasGiant, m, r, pos, vel);
        b.color_seed = seed;
        b.visual.rotation_period_s = 36000.0;
        sys.add(b);
    }
    shift_to_barycentre(&mut sys);
    sys
}
