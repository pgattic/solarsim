//! Procedural HDR starfield cubemap (stars + faint Milky Way), generated on the CPU at startup
//! and attached to the camera as a `Skybox`.
use bevy::{
    asset::RenderAssetUsages,
    camera::Exposure,
    light::Skybox,
    prelude::*,
    render::render_resource::{
        Extent3d, TextureDimension, TextureFormat, TextureViewDescriptor, TextureViewDimension,
    },
};

const FACE_SIZE: usize = 1024;
const STAR_COUNT: usize = 11000;
/// Overall brightness scale (see `update_brightness`).
const SKY_K: f32 = 4.0;

#[derive(Resource)]
struct SkyCubemap(Handle<Image>);

pub struct SkyboxPlugin;

impl Plugin for SkyboxPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, build_cubemap)
            .add_systems(Update, (attach_skybox, update_brightness).chain());
    }
}

fn build_cubemap(mut commands: Commands, mut images: ResMut<Assets<Image>>) {
    let data = generate(FACE_SIZE);
    let mut image = Image::new(
        Extent3d { width: FACE_SIZE as u32, height: FACE_SIZE as u32, depth_or_array_layers: 6 },
        TextureDimension::D2,
        data,
        TextureFormat::Rgba16Float,
        RenderAssetUsages::RENDER_WORLD,
    );
    image.texture_view_descriptor =
        Some(TextureViewDescriptor { dimension: Some(TextureViewDimension::Cube), ..default() });
    commands.insert_resource(SkyCubemap(images.add(image)));
}

fn attach_skybox(
    mut commands: Commands,
    sky: Option<Res<SkyCubemap>>,
    cameras: Query<Entity, (With<Camera3d>, Without<Skybox>)>,
) {
    let Some(sky) = sky else { return };
    for e in &cameras {
        commands.entity(e).insert(Skybox {
            image: Some(sky.0.clone()),
            brightness: 1.0,
            rotation: Quat::IDENTITY,
        });
    }
}

/// Bevy multiplies skybox brightness by the camera exposure (2^-ev/1.2). Physically the stars
/// would vanish near the Sun; for looks we undo most of that: final ~ 2^(-0.15 ev).
fn update_brightness(mut cameras: Query<(&mut Skybox, Option<&Exposure>), With<Camera3d>>) {
    for (mut sky, exp) in &mut cameras {
        let ev = exp.map_or(Exposure::default().ev100, |e| e.ev100);
        sky.brightness = SKY_K * (ev * 0.85).exp2();
    }
}

// ---------------------------------------------------------------------------------------------
// Generation
// ---------------------------------------------------------------------------------------------

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn f(&mut self) -> f32 {
        (self.next() >> 40) as f32 / (1u64 << 24) as f32
    }
}

fn hash3(x: i32, y: i32, z: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8da6_b343)
        ^ (y as u32).wrapping_mul(0xd816_3841)
        ^ (z as u32).wrapping_mul(0xcb1a_b31f);
    h ^= h >> 13;
    h = h.wrapping_mul(0x85eb_ca6b);
    h ^= h >> 16;
    (h & 0xff_ffff) as f32 / 0xff_ffff as f32
}

fn vnoise(p: Vec3) -> f32 {
    let i = p.floor();
    let f = p - i;
    let s = f * f * (Vec3::splat(3.0) - 2.0 * f);
    let (x, y, z) = (i.x as i32, i.y as i32, i.z as i32);
    let c = |dx, dy, dz| hash3(x + dx, y + dy, z + dz);
    let l = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let x00 = l(c(0, 0, 0), c(1, 0, 0), s.x);
    let x10 = l(c(0, 1, 0), c(1, 1, 0), s.x);
    let x01 = l(c(0, 0, 1), c(1, 0, 1), s.x);
    let x11 = l(c(0, 1, 1), c(1, 1, 1), s.x);
    l(l(x00, x10, s.y), l(x01, x11, s.y), s.z)
}

fn fbm(mut p: Vec3, oct: u32) -> f32 {
    let (mut a, mut sum, mut norm) = (0.5, 0.0, 0.0);
    for _ in 0..oct {
        sum += a * vnoise(p);
        norm += a;
        p = p * 2.03 + Vec3::new(17.1, 3.7, 9.2);
        a *= 0.5;
    }
    sum / norm
}

/// Galactic north pole and centre direction in render space (derived from ecliptic coordinates).
fn galactic_axes() -> (Vec3, Vec3) {
    (Vec3::new(-0.868, 0.497, 0.0).normalize(), Vec3::new(-0.0625, -0.0976, 0.993).normalize())
}

/// Surface brightness of the Milky Way along a unit direction (HDR units, ~0..0.1).
fn milky_way(d: Vec3) -> Vec3 {
    let (pole, centre) = galactic_axes();
    let b = d.dot(pole);
    let wide = (-(b / 0.22).powi(2)).exp();
    let core = (-(b / 0.07).powi(2)).exp();
    let bulge = 0.35 + 0.65 * d.dot(centre).max(0.0).powi(3);
    // Warp the plane a bit so the band isn't a perfect great circle.
    let warp = (fbm(d * 2.5, 3) - 0.5) * 0.12;
    let bw = b + warp;
    let wide = wide * 0.5 + (-(bw / 0.2).powi(2)).exp() * 0.5;
    let clouds = ((fbm(d * 7.0 + Vec3::splat(3.0), 5) - 0.5) * 1.9 + 0.5).clamp(0.05, 1.3);
    let big = 0.7 + 0.6 * fbm(d * 2.2 + Vec3::splat(5.0), 3);
    let grain = 0.6 + 0.8 * fbm(d * 60.0, 3);
    // Dust lanes: dark ridges close to the plane.
    let ridge = 1.0 - (fbm(d * 9.0 + Vec3::splat(11.0), 4) * 2.0 - 1.0).abs();
    let lane = (-(bw / 0.07).powi(2)).exp() * ridge.powi(3) * 0.95;
    let dens = (wide * 0.55 + core * 0.9) * bulge * (0.3 + 1.2 * clouds) * big * grain * (1.0 - lane);
    let warm = Vec3::new(1.0, 0.86, 0.68);
    let cool = Vec3::new(0.75, 0.85, 1.0);
    let col = cool.lerp(warm, (bulge * 0.8 + core * 0.3).clamp(0.0, 1.0));
    col * dens * 0.035
}

struct Star {
    dir: Vec3,
    colour: Vec3,
    peak: f32,
    sigma: f32,
}

fn make_stars() -> Vec<Star> {
    let mut rng = Rng(0x9e37_79b9_7f4a_7c15);
    let (m_min, m_max) = (0.0f32, 7.2f32);
    let (lo, hi) = (10f32.powf(0.6 * m_min), 10f32.powf(0.6 * m_max));
    let mut stars = Vec::with_capacity(STAR_COUNT);
    while stars.len() < STAR_COUNT {
        // Uniform direction; accept preferentially near the galactic plane.
        let z = rng.f() * 2.0 - 1.0;
        let ph = rng.f() * std::f32::consts::TAU;
        let r = (1.0 - z * z).sqrt();
        let dir = Vec3::new(r * ph.cos(), z, r * ph.sin());
        let (pole, _) = galactic_axes();
        let band = (-(dir.dot(pole) / 0.25).powi(2)).exp();
        if rng.f() > 0.3 + 0.7 * band {
            continue;
        }
        // Power-law magnitude distribution: N(<m) ~ 10^(0.6 m).
        let m = (lo + rng.f() * (hi - lo)).log10() / 0.6;
        let flux = 10f32.powf(-0.4 * m);
        // Colour temperature: mostly white-ish, tails to blue and orange.
        let t = (rng.f() + rng.f() + rng.f()) / 3.0;
        let blue = Vec3::new(0.62, 0.76, 1.0);
        let white = Vec3::new(1.0, 0.97, 0.92);
        let orange = Vec3::new(1.0, 0.62, 0.36);
        let colour = if t < 0.5 { blue.lerp(white, t * 2.0) } else { white.lerp(orange, (t - 0.5) * 2.0) };
        let peak = 1.9 * flux.powf(0.62);
        let sigma = 0.5 + 0.4 * (peak / 1.9).clamp(0.0, 1.0).powf(0.7);
        stars.push(Star { dir, colour, peak, sigma });
    }
    stars
}

/// Direction for face pixel coords u,v in [-1,1] (v down), wgpu cube layer order.
fn face_dir(face: usize, u: f32, v: f32) -> Vec3 {
    match face {
        0 => Vec3::new(1.0, -v, -u),
        1 => Vec3::new(-1.0, -v, u),
        2 => Vec3::new(u, 1.0, v),
        3 => Vec3::new(u, -1.0, -v),
        4 => Vec3::new(u, -v, 1.0),
        _ => Vec3::new(-u, -v, -1.0),
    }
    .normalize()
}

/// Inverse of `face_dir` for a (non-normalised) direction that lies in front of this face.
fn project(face: usize, d: Vec3) -> Option<(f32, f32)> {
    let (w, u, v) = match face {
        0 => (d.x, -d.z, -d.y),
        1 => (-d.x, d.z, -d.y),
        2 => (d.y, d.x, d.z),
        3 => (-d.y, d.x, -d.z),
        4 => (d.z, d.x, -d.y),
        _ => (-d.z, -d.x, -d.y),
    };
    (w > 1e-4).then(|| (u / w, v / w))
}

fn f16_bits(x: f32) -> u16 {
    let b = x.to_bits();
    let s = ((b >> 16) & 0x8000) as u16;
    let e = ((b >> 23) & 0xff) as i32 - 127 + 15;
    let m = b & 0x7f_ffff;
    if e <= 0 {
        if e < -10 {
            return s;
        }
        let m = (m | 0x80_0000) >> (1 - e);
        return s | ((m + 0x1000) >> 13) as u16;
    }
    if e >= 31 {
        return s | 0x7bff;
    }
    s | (((((e as u32) << 23) | m) + 0x1000) >> 13) as u16
}

fn generate(n: usize) -> Vec<u8> {
    let stars = make_stars();
    let mut faces: Vec<Vec<f32>> = Vec::new();
    std::thread::scope(|s| {
        let handles: Vec<_> = (0..6)
            .map(|face| {
                let stars = &stars;
                s.spawn(move || render_face(face, n, stars))
            })
            .collect();
        for h in handles {
            faces.push(h.join().expect("sky thread"));
        }
    });
    let mut bytes = Vec::with_capacity(6 * n * n * 8);
    for f in faces {
        for v in f {
            bytes.extend_from_slice(&f16_bits(v).to_le_bytes());
        }
    }
    bytes
}

fn render_face(face: usize, n: usize, stars: &[Star]) -> Vec<f32> {
    let mut px = vec![0.0f32; n * n * 4];
    let inv = 2.0 / n as f32;
    for y in 0..n {
        for x in 0..n {
            let d = face_dir(face, (x as f32 + 0.5) * inv - 1.0, (y as f32 + 0.5) * inv - 1.0);
            let c = milky_way(d);
            let o = (y * n + x) * 4;
            px[o] = c.x;
            px[o + 1] = c.y;
            px[o + 2] = c.z;
            px[o + 3] = 1.0;
        }
    }
    let half = n as f32 * 0.5;
    for st in stars {
        let Some((u, v)) = project(face, st.dir) else { continue };
        let (cx, cy) = ((u + 1.0) * half, (v + 1.0) * half);
        // Gnomonic projection stretches pixels toward the face corners; shrink sigma accordingly.
        let sigma = st.sigma / (1.0 + u * u + v * v).sqrt();
        let sigma = sigma.max(0.45);
        let r = (sigma * 3.5).ceil();
        let (x0, x1) = ((cx - r).floor() as i32, (cx + r).ceil() as i32);
        let (y0, y1) = ((cy - r).floor() as i32, (cy + r).ceil() as i32);
        let norm = st.peak;
        for y in y0.max(0)..=y1.min(n as i32 - 1) {
            for x in x0.max(0)..=x1.min(n as i32 - 1) {
                let dx = x as f32 + 0.5 - cx;
                let dy = y as f32 + 0.5 - cy;
                let g = (-(dx * dx + dy * dy) / (2.0 * sigma * sigma)).exp();
                let o = (y as usize * n + x as usize) * 4;
                px[o] += norm * g * st.colour.x;
                px[o + 1] += norm * g * st.colour.y;
                px[o + 2] += norm * g * st.colour.z;
            }
        }
    }
    px
}
