// Saturn-like planetary rings: radial density profile, analytic planet shadow, forward scatter.
import bevy_pbr::render::{
    mesh_view_bindings::view,
    forward_io::VertexOutput,
};

// xyz: nearest star, render-space world position. w: star luminous flux (lumens, scene units).
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> star: vec4<f32>;
// Inverse of the ring entity's world-from-local (local space = unit body radii).
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<uniform> local_from_world: mat4x4<f32>;
// x: inner radius (m), y: outer radius (m), z: seed, w: unused.
@group(constants::MATERIAL_BIND_GROUP) @binding(2) var<uniform> params: vec4<f32>;
// Base ring tint (linear rgb).
@group(constants::MATERIAL_BIND_GROUP) @binding(3) var<uniform> tint: vec4<f32>;

const PI: f32 = 3.14159265;

fn hash11(n: f32) -> f32 {
    return fract(sin(n * 127.1 + 311.7) * 43758.5453);
}

fn noise1(x: f32) -> f32 {
    let i = floor(x);
    let f = fract(x);
    let s = f * f * (3.0 - 2.0 * f);
    return mix(hash11(i), hash11(i + 1.0), s);
}

// Smooth step-in at a and step-out at b (edges in km).
fn band(r: f32, a: f32, b: f32, w: f32) -> f32 {
    return smoothstep(a - w, a + w, r) * (1.0 - smoothstep(b - w, b + w, r));
}

struct Ring {
    tau: f32,
    albedo: f32,
}

fn ring_profile(r_km: f32, seed: f32) -> Ring {
    // Fine ringlets at several scales.
    let n = noise1(r_km / 40.0 + seed) * 0.5 + noise1(r_km / 9.0 + seed * 3.0) * 0.3
        + noise1(r_km / 2.2 + seed * 7.0) * 0.2;
    let ringlets = 0.55 + 0.9 * n;
    // Coarse structure.
    let c = band(r_km, 74500.0, 92000.0, 600.0) * (0.12 + 0.1 * noise1(r_km / 700.0 + seed));
    let b_ramp = mix(0.55, 1.0, smoothstep(92000.0, 99000.0, r_km));
    let b_dip = 1.0 - 0.35 * band(r_km, 105000.0, 108500.0, 800.0);
    let b = band(r_km, 92000.0, 117500.0, 300.0) * 2.4 * b_ramp * b_dip;
    // Cassini division: not quite empty.
    let cass = band(r_km, 117500.0, 122200.0, 250.0) * 0.07 * (0.5 + noise1(r_km / 120.0));
    var a = band(r_km, 122200.0, 136800.0, 250.0) * 0.55;
    // Encke and Keeler gaps.
    a *= 1.0 - band(r_km, 133350.0, 133650.0, 60.0) * 0.96;
    a *= 1.0 - band(r_km, 136400.0, 136550.0, 30.0) * 0.9;
    // Faint D / F ring fringes.
    let fringe = band(r_km, 66900.0, 74500.0, 800.0) * 0.015 + band(r_km, 140100.0, 140500.0, 120.0) * 0.12;
    var res: Ring;
    res.tau = (c + b + cass + a) * ringlets + fringe;
    // Albedo: grey-brown C ring, bright tan B, medium A.
    let tc = band(r_km, 60000.0, 92000.0, 500.0);
    let tb = band(r_km, 92000.0, 122200.0, 500.0);
    res.albedo = mix(0.55, 0.9, tb) * mix(1.0, 0.55, tc) * (0.9 + 0.2 * noise1(r_km / 15.0 + seed));
    return res;
}

fn hg4pi(c: f32, g: f32) -> f32 {
    return (1.0 - g * g) / pow(1.0 + g * g - 2.0 * g * c, 1.5);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let r_m = mix(params.x, params.y, in.uv.x);
    let ring = ring_profile(r_m / 1000.0, params.z);
    let tau = ring.tau * 1.15;
    if (tau < 0.002) {
        discard;
    }
    let alpha = 1.0 - exp(-tau);

    // Light and view in ring-local space (unit body radius, planet at origin).
    let p = (local_from_world * vec4<f32>(in.world_position.xyz, 1.0)).xyz;
    let s = (local_from_world * vec4<f32>(star.xyz, 1.0)).xyz;
    let cam = (local_from_world * vec4<f32>(view.world_position.xyz, 1.0)).xyz;
    let l = normalize(s - p);
    let v = normalize(cam - p);
    let n = vec3<f32>(0.0, 1.0, 0.0);
    let ndl = dot(n, l);
    let ndv = dot(n, v);

    // Planet shadow: ray p + t*l against the unit sphere (soft edge ~ solar disc).
    let b = dot(p, l);
    let miss = sqrt(max(dot(p, p) - b * b, 0.0));
    let w = 0.004 + 0.0045 * abs(b);
    var lit = 1.0;
    if (b < 0.0) {
        lit = smoothstep(1.0 - w, 1.0 + w, miss);
    }

    // Illuminance (lux) at the fragment, then radiance of a Lambertian-ish dust layer.
    let d = length(star.xyz - in.world_position.xyz);
    let e = star.w / (4.0 * PI * d * d);
    let base = ring.albedo * tint.rgb * e / PI * abs(ndl) * lit;

    var rgb: vec3<f32>;
    if (ndl * ndv > 0.0) {
        // Viewed from the lit side: reflected light, slight opposition-like back-scatter.
        let cb = dot(v, l);
        rgb = base * (0.85 + 0.15 * hg4pi(cb, 0.3)) * alpha;
    } else {
        // Backlit: dust forward-scatters; thick regions block, thin ones glow.
        let cf = dot(v, -l);
        let scat = clamp(tau * exp(-tau) * 2.7, 0.0, 1.0);
        rgb = base * (0.12 + 0.18 * hg4pi(cf, 0.6)) * scat * 1.6;
    }
    return vec4<f32>(rgb * view.exposure, alpha);
}
