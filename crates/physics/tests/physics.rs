use glam::DVec3;
use physics::{collision, kepler, presets, Body, BodyKind, System, AU, DAY, G, SOLAR_MASS};

fn sun_earth() -> System {
    let mut s = System::new();
    let me = 5.97217e24;
    s.add(Body::new("Sun", BodyKind::Rocky, SOLAR_MASS, 6.957e8, DVec3::ZERO, DVec3::ZERO));
    let p = DVec3::new(AU, 0.0, 0.0);
    s.add(Body::new("Earth", BodyKind::Rocky, me, 6.371e6, p, kepler::circular_velocity(p, SOLAR_MASS, me)));
    s
}

#[test]
fn energy_conserved_100_orbits() {
    let mut s = sun_earth();
    let e0 = s.total_energy();
    for _ in 0..(100.0 * 365.25) as usize {
        s.step(DAY);
    }
    let e1 = s.total_energy();
    assert!(((e1 - e0) / e0).abs() < 1e-6, "drift {}", (e1 - e0) / e0);
}

#[test]
fn orbital_period() {
    let mut s = sun_earth();
    let mut crossings = Vec::new();
    let mut prev = s.bodies[1].pos.y - s.bodies[0].pos.y;
    let mut t = 0.0;
    while crossings.len() < 11 {
        s.step(3600.0);
        t += 3600.0;
        let y = s.bodies[1].pos.y - s.bodies[0].pos.y;
        if prev < 0.0 && y >= 0.0 {
            crossings.push(t - 3600.0 * y / (y - prev));
        }
        prev = y;
    }
    let period = (crossings[10] - crossings[0]) / 10.0 / DAY;
    assert!((period - 365.256).abs() / 365.256 < 1e-3, "period {period}");
}

#[test]
fn merge_conserves() {
    let mut a = Body::new("a", BodyKind::Rocky, 3e24, 6e6, DVec3::new(1e7, 2e7, 0.0), DVec3::new(1e3, -2e3, 5e2));
    let b = Body::new("b", BodyKind::Icy, 1e24, 3e6, DVec3::new(-4e7, 1e6, 3e6), DVec3::new(-7e3, 4e3, 1e3));
    let (m0, p0) = (a.mass + b.mass, a.vel * a.mass + b.vel * b.mass);
    let ev = collision::merge(&mut a, &b);
    assert!(((a.mass - m0) / m0).abs() < 1e-12);
    let p1 = a.vel * a.mass;
    assert!((p1 - p0).length() / p0.length() < 1e-12);
    assert!(ev.energy_j > 0.0);
}

#[test]
fn no_tunnelling() {
    let mut s = System::new();
    let m = 1e24;
    s.add(Body::new("a", BodyKind::Rocky, m, 1e6, DVec3::new(-2e9, 0.0, 0.0), DVec3::new(5e4, 0.0, 0.0)));
    s.add(Body::new("b", BodyKind::Rocky, m, 1e6, DVec3::new(2e9, 0.0, 0.0), DVec3::new(-5e4, 0.0, 0.0)));
    let rep = s.step(DAY);
    assert_eq!(s.bodies.len(), 1);
    assert_eq!(rep.collisions.len(), 1);
    assert_eq!(rep.removed.len(), 1);
    assert!(!rep.throttled);
}

#[test]
fn solar_system_year() {
    let mut s = presets::solar_system();
    assert_eq!(s.bodies.len(), 16);
    let mom = s.total_momentum().length();
    let scale: f64 = s.bodies.iter().map(|b| b.mass * b.vel.length()).sum();
    assert!(mom / scale < 1e-9);
    let sun = s.bodies.iter().find(|b| b.name == "Sun").unwrap().id;
    let earth = s.bodies.iter().find(|b| b.name == "Earth").unwrap().id;
    let moon = s.bodies.iter().find(|b| b.name == "Moon").unwrap().id;
    for _ in 0..8766 {
        let rep = s.step(3600.0);
        assert!(rep.collisions.is_empty() && !rep.throttled);
        let (se, sm) = (s.get(sun).unwrap().pos, s.get(moon).unwrap().pos);
        let e = s.get(earth).unwrap().pos;
        let d = (e - se).length() / AU;
        assert!((0.98..1.02).contains(&d), "earth at {d} AU");
        assert!((sm - e).length() < 5e8);
    }
    let _ = G;
}

fn frame_names(s: &System, name: &str) -> Vec<String> {
    let b = s.bodies.iter().find(|b| b.name == name).unwrap();
    let f = s.reference_frame(b.pos, Some(b.id)).unwrap();
    f.members.iter().map(|id| s.get(*id).unwrap().name.clone()).collect()
}

#[test]
fn frames_solar_system() {
    let s = presets::solar_system();
    assert_eq!(frame_names(&s, "Earth"), ["Sun"]);
    assert_eq!(frame_names(&s, "Moon"), ["Earth"]);
    assert_eq!(frame_names(&s, "Io"), ["Jupiter"]);
}

#[test]
fn frames_binary_star() {
    let mut s = presets::binary_star();
    for n in ["Star A", "Star B", "Circum I", "Circum II"] {
        let mut f = frame_names(&s, n);
        f.sort();
        assert_eq!(f, ["Star A", "Star B"], "{n}");
    }
    let f = s.reference_frame(s.bodies[2].pos, Some(s.bodies[2].id)).unwrap();
    for _ in 0..30 {
        s.step(DAY);
    }
    let g = f.refresh(&s.bodies).unwrap();
    assert_eq!(g.members, f.members);
    assert!(g.contains(f.members[0]));
    assert!(g.pos.length() < 1e9, "barycentre should stay put");
}
