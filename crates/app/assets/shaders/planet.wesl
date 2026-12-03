// Procedural planet surfaces. All patterns are evaluated in OBJECT space so they rotate with the body.
import bevy_pbr::render::{
    pbr_fragment::pbr_input_from_standard_material,
    forward_io::{VertexOutput, FragmentOutput},
    pbr_functions::{apply_pbr_lighting, main_pass_post_lighting_processing},
    mesh_view_bindings::view,
};

struct PlanetParams {
    c0: vec4<f32>,
    c1: vec4<f32>,
    c2: vec4<f32>,
    info: vec4<f32>,   // kind, seed, style, cloud phase
    sun: vec4<f32>,    // star pos, lux
    center: vec4<f32>, // centre, radius
    rot0: vec4<f32>,
    rot1: vec4<f32>,
    rot2: vec4<f32>,
    ring: vec4<f32>,   // inner, outer (render units, TRUE), seed, enabled
}

@group(constants::MATERIAL_BIND_GROUP) @binding(100)
var<uniform> planet: PlanetParams;

@group(constants::MATERIAL_BIND_GROUP) @binding(101)
var<uniform> ecl: Eclipse;

const PI: f32 = 3.14159265;

// ---------------------------------------------------------------- noise

fn hash_u(x: u32) -> u32 {
    var h = x;
    h = h ^ (h >> 16u);
    h *= 0x7feb352du;
    h = h ^ (h >> 15u);
    h *= 0x846ca68bu;
    h = h ^ (h >> 16u);
    return h;
}

fn hash3(p: vec3<i32>, s: u32) -> f32 {
    let h = hash_u(u32(p.x) * 0x1f1f1f1fu + hash_u(u32(p.y) * 0x9e3779b1u + hash_u(u32(p.z) * 0x85ebca6bu + s)));
    return f32(h) * (1.0 / 4294967295.0);
}

fn vnoise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = p - i;
    let u = f * f * f * (f * (f * 6.0 - 15.0) + 10.0);
    let ii = vec3<i32>(i);
    let n000 = hash3(ii, 0u);
    let n100 = hash3(ii + vec3<i32>(1, 0, 0), 0u);
    let n010 = hash3(ii + vec3<i32>(0, 1, 0), 0u);
    let n110 = hash3(ii + vec3<i32>(1, 1, 0), 0u);
    let n001 = hash3(ii + vec3<i32>(0, 0, 1), 0u);
    let n101 = hash3(ii + vec3<i32>(1, 0, 1), 0u);
    let n011 = hash3(ii + vec3<i32>(0, 1, 1), 0u);
    let n111 = hash3(ii + vec3<i32>(1, 1, 1), 0u);
    return mix(
        mix(mix(n000, n100, u.x), mix(n010, n110, u.x), u.y),
        mix(mix(n001, n101, u.x), mix(n011, n111, u.x), u.y),
        u.z);
}

const ROT = mat3x3<f32>(
    vec3<f32>(0.00, 0.80, 0.60),
    vec3<f32>(-0.80, 0.36, -0.48),
    vec3<f32>(-0.60, -0.48, 0.64));

// fBm in [0,1]. `fp` = footprint of one pixel in the same units as p; octaves finer than that fade out.
fn fbm(p_in: vec3<f32>, oct: i32, fp: f32) -> f32 {
    var p = p_in;
    var a = 0.5;
    var sum = 0.0;
    var norm = 0.0;
    var freq = 1.0;
    for (var i = 0; i < oct; i++) {
        let w = clamp(1.0 - fp * freq * 1.5, 0.0, 1.0);
        sum += a * w * vnoise(p);
        norm += a * w;
        p = ROT * p * 2.03 + vec3<f32>(17.1, 3.7, 9.2);
        a *= 0.5;
        freq *= 2.03;
    }
    return sum / max(norm, 1e-4);
}

// Cellular craters. Returns (height, albedo darkening mask).
fn craters(p: vec3<f32>, scale: f32, density: f32, sd: u32, fp: f32) -> vec2<f32> {
    let w = clamp(1.0 - fp * scale * 1.6, 0.0, 1.0);
    if w <= 0.0 { return vec2<f32>(0.0); }
    let q = p * scale;
    let ic = vec3<i32>(floor(q));
    let f = q - floor(q);
    var h = 0.0;
    var m = 0.0;
    for (var z = -1; z <= 1; z++) {
        for (var y = -1; y <= 1; y++) {
            for (var x = -1; x <= 1; x++) {
                let o = vec3<i32>(x, y, z);
                let c = ic + o;
                if hash3(c, sd + 4u) > density { continue; }
                let ctr = vec3<f32>(o) + vec3<f32>(hash3(c, sd), hash3(c, sd + 1u), hash3(c, sd + 2u));
                let r4 = hash3(c, sd + 3u);
                let rad = mix(0.1, 0.46, r4 * r4);
                let d = length(f - ctr) / rad;
                let depth = rad * (0.18 + 0.2 * hash3(c, sd + 5u));
                if d < 1.0 {
                    // bowl with flat-ish floor and a raised rim
                    h -= depth * (1.0 - d * d) * 0.55;
                    m += (1.0 - d) * 0.5;
                }
                let rd = (d - 1.0) * 3.5;
                h += depth * 0.5 * exp(-rd * rd);
                if d < 1.25 { m += 0.0; }
            }
        }
    }
    // convert to unit-sphere units (cell size is 1/scale)
    return vec2<f32>(h / scale * w, clamp(m, 0.0, 1.0) * w);
}

fn rotate_y(p: vec3<f32>, a: f32) -> vec3<f32> {
    let c = cos(a);
    let s = sin(a);
    return vec3<f32>(c * p.x + s * p.z, p.y, -s * p.x + c * p.z);
}

struct Surf {
    albedo: vec3<f32>,
    rough: f32,
    height: f32,   // in units of body radius
    night: f32,    // city-light emission strength mask
}

fn lum(c: vec3<f32>) -> f32 { return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722)); }

// ---------------------------------------------------------------- rocky / airless

fn airless(p: vec3<f32>, fp: f32, so: vec3<f32>, maria: f32, crat: f32, sd: u32) -> Surf {
    var s: Surf;
    let c0 = planet.c0.rgb; let c1 = planet.c1.rgb; let c2 = planet.c2.rgb;
    let big = fbm(p * 1.6 + so, 5, fp);
    let mid = fbm(p * 7.0 + so * 2.0, 4, fp);
    var col = mix(c1, c0, smoothstep(0.45, 0.62, big) * maria);
    col = mix(col, c2, smoothstep(0.55, 0.8, mid) * 0.35);
    let k1 = craters(p, 4.0, 0.55 * crat, sd, fp);
    let k2 = craters(p, 11.0, 0.7 * crat, sd + 11u, fp);
    let k3 = craters(p, 30.0, 0.8 * crat, sd + 23u, fp);
    let k4 = craters(p, 80.0, 0.8 * crat, sd + 41u, fp);
    let hm = k1.x * 0.8 + k2.x + k3.x + k4.x * 0.7;
    let mm = clamp(k1.y + k2.y + k3.y + k4.y, 0.0, 1.0);
    // fresh crater interiors are brighter, rims much brighter
    col *= 1.0 + 0.5 * clamp(hm * 14.0, -0.4, 0.8) + (mid - 0.5) * 0.35;
    col = mix(col, col * 0.8, mm * 0.3);
    s.albedo = col;
    s.rough = 0.92;
    s.height = hm * 0.9 + (big - 0.5) * 0.012;
    s.night = 0.0;
    return s;
}

fn earth(p: vec3<f32>, fp: f32, so: vec3<f32>) -> Surf {
    var s: Surf;
    let c0 = planet.c0.rgb; let c1 = planet.c1.rgb; let c2 = planet.c2.rgb;
    let warp = vec3<f32>(fbm(p * 1.7 + so + 11.0, 3, fp), fbm(p * 1.7 + so + 23.0, 3, fp), fbm(p * 1.7 + so + 37.0, 3, fp)) - 0.5;
    let h = fbm(p * 1.5 + warp * 0.9 + so, 6, fp);
    let sea = 0.5;
    let lat = abs(p.y);
    let land = smoothstep(sea - 0.003, sea + 0.004, h);
    let depth = clamp((sea - h) * 7.0, 0.0, 1.0);
    let shallow = mix(c0, vec3<f32>(0.03, 0.28, 0.32), 0.75);
    let ocean = mix(shallow, c0 * 0.55, smoothstep(0.0, 0.8, depth));
    let moist = fbm(p * 3.1 + so + 5.0, 4, fp);
    let e = clamp((h - sea) * 5.0, 0.0, 1.0);
    let dry = vec3<f32>(0.5, 0.4, 0.22);
    let desert = smoothstep(0.5, 0.66, moist) * (1.0 - smoothstep(0.32, 0.62, lat));
    var ground = mix(c1, c1 * vec3<f32>(1.3, 1.25, 0.8) + vec3<f32>(0.02, 0.02, 0.0), smoothstep(0.35, 0.55, moist));
    ground = mix(ground, dry, desert);
    ground = mix(ground, vec3<f32>(0.2, 0.17, 0.13), smoothstep(0.4, 0.9, e) * 0.8);
    let ice_edge = 0.93 + (fbm(p * 5.0 + so, 4, fp) - 0.5) * 0.08;
    let ice = smoothstep(ice_edge, ice_edge + 0.03, lat);
    let ice_l = land * ice;
    var col = mix(ocean, ground, land);
    col = mix(col, c2 * 0.95, clamp(ice, 0.0, 1.0));
    var rough = mix(0.1, 0.85, land);
    rough = mix(rough, 0.35, ice * (1.0 - land));
    // clouds drift relative to the surface
    let cp = rotate_y(p, planet.info.w);
    let cw = vec3<f32>(fbm(cp * 2.0 + 40.0, 3, fp), fbm(cp * 2.0 + 52.0, 3, fp), fbm(cp * 2.0 + 71.0, 3, fp)) - 0.5;
    let cn = fbm(cp * 2.8 + cw * 1.3 + vec3<f32>(3.0), 6, fp);
    let storm = 0.5 + 0.5 * sin(asin(p.y) * 6.0 + cw.x * 3.0);
    let cover = smoothstep(0.56, 0.78, cn + 0.12 * (storm - 0.5) + 0.06 * smoothstep(0.7, 0.95, lat));
    col = mix(col, vec3<f32>(0.93, 0.94, 0.96), cover * 0.96);
    rough = mix(rough, 0.8, cover);
    s.albedo = col;
    s.rough = rough;
    s.height = land * (h - sea) * 0.035 + cover * (0.003 + 0.01 * cn);
    // city lights: land, mid latitudes, patchy, hidden under cloud
    let city = smoothstep(0.62, 0.8, fbm(p * 14.0 + so, 3, fp * 0.5)) * smoothstep(0.1, 0.0, e - 0.5)
        * smoothstep(0.6, 0.4, moist + lat * 0.5 - 0.35) * land * (1.0 - ice) * (1.0 - cover)
        * smoothstep(0.55, 0.62, fbm(p * 3.0 + so + 9.0, 3, fp));
    s.night = city * (ice_l * 0.0 + 1.0);
    return s;
}

fn mars(p: vec3<f32>, fp: f32, so: vec3<f32>) -> Surf {
    var s: Surf;
    let c0 = planet.c0.rgb; let c1 = planet.c1.rgb; let c2 = planet.c2.rgb;
    let warp = fbm(p * 2.0 + so, 3, fp) - 0.5;
    let big = fbm(p * 1.7 + warp * 0.8 + so, 5, fp);
    let dark = smoothstep(0.5, 0.6, big);
    let fine = fbm(p * 9.0 + so, 4, fp);
    var col = mix(c0, c2, smoothstep(0.35, 0.55, fbm(p * 2.6 + so + 4.0, 4, fp)) * 0.7);
    col = mix(col, c1 * 0.75, dark * 0.85);
    col *= 0.85 + 0.3 * fine;
    let k1 = craters(p, 7.0, 0.2, 7u, fp);
    let k2 = craters(p, 22.0, 0.3, 19u, fp);
    let k3 = craters(p, 60.0, 0.6, 31u, fp);
    let hm = k1.x + k2.x + k3.x;
    col *= 1.0 + 0.35 * clamp(hm * 14.0, -0.4, 0.6);
    let lat = abs(p.y);
    let capedge = 0.95 + (fbm(p * 6.0 + so, 3, fp) - 0.5) * 0.06;
    let cap = smoothstep(capedge, capedge + 0.012, lat);
    col = mix(col, vec3<f32>(0.85, 0.85, 0.88), cap);
    s.albedo = col;
    s.rough = mix(0.9, 0.5, cap);
    s.height = hm + (big - 0.5) * 0.02 + cap * 0.004;
    s.night = 0.0;
    return s;
}

// Venus / Titan: smooth hazy cloud tops.
fn haze_world(p: vec3<f32>, fp: f32, so: vec3<f32>, swirl: f32, contrast: f32) -> Surf {
    var s: Surf;
    let c0 = planet.c0.rgb; let c1 = planet.c1.rgb; let c2 = planet.c2.rgb;
    let lat = p.y;
    let a = lat * 2.2;
    let q = rotate_y(p, 0.9 * sin(lat * 3.0) * swirl);
    let w1 = vec3<f32>(fbm(q * vec3<f32>(1.6, 4.0, 1.6) + so, 3, fp), fbm(q * 1.6 + so + 7.0, 3, fp), fbm(q * 1.6 + so + 13.0, 3, fp)) - 0.5;
    let n = fbm(q * vec3<f32>(1.5, 3.2, 1.5) + w1 * 1.8 * swirl + so, 5, fp);
    let bandv = 0.5 + 0.5 * sin(lat * 7.0 + w1.x * 4.0);
    var col = mix(c0, c1, smoothstep(0.3, 0.7, n));
    col = mix(col, c2, smoothstep(0.55, 0.9, n * 0.6 + bandv * 0.5) * 0.7);
    let polar = smoothstep(0.55, 0.95, abs(lat));
    col = mix(col, c0 * 0.8, polar * 0.35 * contrast);
    col = mix(vec3<f32>(lum(col)), col, 1.0) * (1.0 + (n - 0.5) * contrast);
    s.albedo = col;
    s.rough = 0.65;
    s.height = (n - 0.5) * 0.006;
    s.night = 0.0;
    return s;
}

// ---------------------------------------------------------------- gas giants

fn oval(p: vec3<f32>, lat0: f32, lon0: f32, rlon: f32, rlat: f32) -> f32 {
    let phi = asin(clamp(p.y, -1.0, 1.0));
    var dl = atan2(p.z, p.x) - lon0;
    dl = atan2(sin(dl), cos(dl));
    let x = dl * cos(phi) / rlon;
    let y = (phi - lat0) / rlat;
    return x * x + y * y;
}

fn gas(p: vec3<f32>, fp: f32, so: vec3<f32>, style: i32) -> Surf {
    var s: Surf;
    let c0 = planet.c0.rgb; let c1 = planet.c1.rgb; let c2 = planet.c2.rgb;
    var amp = 0.8;
    var turb = 1.0;
    var nb = 7.0;
    if style == 5 { amp = 1.0; turb = 1.3; nb = 9.0; }
    if style == 6 { amp = 0.45; turb = 0.5; nb = 8.0; }
    if style == 7 { amp = 0.12; turb = 0.2; nb = 5.0; }
    if style == 8 { amp = 0.35; turb = 0.7; nb = 6.0; }

    var lat = p.y;
    // Great Red Spot / Neptune dark spot displace the flow around them.
    var spot = 0.0;
    var spot_d = 10.0;
    if style == 5 {
        spot_d = oval(p, -0.40, 0.7, 0.2, 0.085);
    }
    if style == 8 {
        spot_d = oval(p, -0.38, 0.7, 0.2, 0.1);
    }
    // shear: rotate longitude by a latitude-dependent angle so turbulence streams along bands
    let shear = 0.7 * sin(lat * nb * 0.8 + so.x) + 0.4 * sin(lat * nb * 1.9 + so.y);
    let q = rotate_y(p, shear);
    let wv = vec3<f32>(
        fbm(q * vec3<f32>(2.2, 7.0, 2.2) + so, 4, fp),
        fbm(q * vec3<f32>(2.2, 7.0, 2.2) + so + 5.0, 4, fp),
        fbm(q * vec3<f32>(3.0, 9.0, 3.0) + so + 9.0, 4, fp)) - 0.5;
    let swirl_pull = exp(-spot_d * 1.2) * 0.07;
    let wlat = lat + wv.x * 0.1 * turb + swirl_pull * sign(wv.y + 0.001);
    let b1 = vnoise(vec3<f32>(wlat * nb, so.z, 0.0));
    let b2 = vnoise(vec3<f32>(wlat * nb * 2.3, so.z + 4.0, 1.0));
    let b3 = vnoise(vec3<f32>(wlat * nb * 5.1, so.z + 8.0, 2.0));
    let band = clamp(b1 * 0.62 + b2 * 0.28 + b3 * 0.1, 0.0, 1.0);
    let streak = fbm(q * vec3<f32>(4.0, 36.0, 4.0) + wv * 3.0 + so, 4, fp);
    let eddy = fbm(q * vec3<f32>(5.0, 14.0, 5.0) + wv * 4.0 + so + 20.0, 4, fp);
    let t = clamp(0.5 + (band - 0.5) * 3.2 * amp + (streak - 0.5) * 0.35 * turb, 0.0, 1.0);
    var col = mix(c1, c0, smoothstep(0.2, 0.6, t));
    col = mix(col, c2, smoothstep(0.55, 0.9, t) * 0.8);
    col *= 1.0 + (eddy - 0.5) * 0.25 * turb;
    if style == 5 {
        let belt = smoothstep(0.5, 0.2, t);
        col = mix(col, c1 * vec3<f32>(1.1, 0.85, 0.7), belt * 0.4);
        // Solid oval core (spot_d = 1 at the edge) in deep brick red, darker toward the centre,
        // with eddy texture so it reads as a storm rather than a flat decal.
        let core = smoothstep(1.15, 0.55, spot_d);
        let grs_col = mix(vec3<f32>(0.62, 0.17, 0.07), vec3<f32>(0.42, 0.09, 0.04), exp(-spot_d * 2.5))
            * (0.8 + 0.4 * eddy);
        col = mix(col, grs_col, core * 0.95);
        // white ring around the spot
        col = mix(col, c2 * 1.1, smoothstep(0.35, 0.0, abs(spot_d - 1.35)) * 0.45);
    }
    if style == 6 {
        col = mix(col, vec3<f32>(lum(col)) * vec3<f32>(1.05, 0.98, 0.82), 0.4);
        col = mix(col, vec3<f32>(0.5, 0.45, 0.4), smoothstep(0.7, 1.0, abs(p.y)) * 0.25);
    }
    if style == 7 {
        col = mix(col, c2 * 1.1, smoothstep(0.1, 0.9, p.y * 0.5 + 0.5) * 0.15 + (eddy - 0.5) * 0.1);
    }
    if style == 8 {
        col = mix(col, vec3<f32>(0.01, 0.03, 0.2), exp(-spot_d * 2.0) * 0.9);
        // bright methane cirrus streaks
        let cir = smoothstep(0.62, 0.8, fbm(q * vec3<f32>(3.0, 24.0, 3.0) + so + 31.0, 4, fp));
        col = mix(col, vec3<f32>(0.75, 0.85, 1.0), cir * 0.55 * smoothstep(0.1, 0.0, abs(abs(p.y) - 0.45) - 0.12));
    }
    s.albedo = col;
    s.rough = 0.75;
    s.height = 0.0;
    s.night = 0.0;
    return s;
}

// ---------------------------------------------------------------- icy

fn ridge(n: f32, w: f32) -> f32 {
    return 1.0 - smoothstep(0.0, w, abs(n - 0.5));
}

fn icy(p: vec3<f32>, fp: f32, so: vec3<f32>, style: i32) -> Surf {
    var s: Surf;
    let c0 = planet.c0.rgb; let c1 = planet.c1.rgb; let c2 = planet.c2.rgb;
    var col = c0;
    var hm = 0.0;
    var rough = 0.55;
    if style == 10 {
        // Europa: pale ice criss-crossed with brown lineae and mottled chaos terrain
        let wp = vec3<f32>(fbm(p * 2.0 + so, 3, fp), fbm(p * 2.0 + so + 5.0, 3, fp), fbm(p * 2.0 + so + 9.0, 3, fp)) - 0.5;
        let l1 = ridge(fbm(p * 3.5 + wp * 1.2 + so, 3, fp), 0.022);
        let l2 = ridge(fbm(p * 6.0 + wp * 1.6 + so + 13.0, 3, fp), 0.016);
        let l3 = ridge(fbm(p * 11.0 + wp * 2.0 + so + 27.0, 2, fp), 0.014);
        let lines = clamp(l1 + l2 * 0.8 + l3 * 0.6, 0.0, 1.0);
        let mott = fbm(p * 5.0 + so + 3.0, 4, fp);
        col = mix(c0, c2, smoothstep(0.4, 0.7, mott) * 0.6);
        col = mix(col, c1, smoothstep(0.55, 0.8, fbm(p * 2.4 + so + 8.0, 4, fp)) * 0.55);
        col = mix(col, c1 * 0.85, lines * 0.7);
        hm = -lines * 0.0006;
        rough = 0.4;
    } else if style == 11 {
        // Ganymede: dark old terrain vs bright grooved terrain, bright-rayed craters
        let m = smoothstep(0.45, 0.6, fbm(p * 2.2 + so, 5, fp));
        col = mix(c0, c1, m);
        let groove = ridge(fbm(p * vec3<f32>(40.0, 10.0, 40.0) + so, 2, fp * 0.2), 0.12) * m;
        col = mix(col, c1 * 1.25, groove * 0.45);
        let k1 = craters(p, 8.0, 0.4, 3u, fp);
        let k2 = craters(p, 24.0, 0.6, 9u, fp);
        let k3 = craters(p, 70.0, 0.7, 15u, fp);
        let hh = k1.x + k2.x + k3.x;
        col = mix(col, vec3<f32>(0.75, 0.75, 0.72), clamp((k1.y + k2.y) * 0.35, 0.0, 0.5) * (1.0 - m * 0.4));
        hm = hh + (m - 0.5) * 0.01;
    } else if style == 12 {
        // Callisto: very dark, saturated with bright small craters
        let k1 = craters(p, 7.0, 0.7, 4u, fp);
        let k2 = craters(p, 20.0, 0.85, 10u, fp);
        let k3 = craters(p, 55.0, 0.9, 16u, fp);
        let k4 = craters(p, 120.0, 0.9, 24u, fp);
        let hh = k1.x + k2.x + k3.x + k4.x;
        let mm = clamp(k1.y + k2.y + k3.y + k4.y, 0.0, 1.0);
        let n = fbm(p * 5.0 + so, 4, fp);
        col = mix(c0, c1, n);
        col = mix(col, vec3<f32>(0.62, 0.62, 0.6), clamp(hh * 16.0, 0.0, 1.0) * 0.55);
        col *= 1.0 - 0.15 * mm;
        hm = hh;
        rough = 0.85;
    } else if style == 14 {
        // Pluto: tan/red mottling with a big bright nitrogen "heart"
        let n = fbm(p * 3.0 + so, 5, fp);
        col = mix(c0, c2, smoothstep(0.35, 0.65, n));
        let dark = smoothstep(0.1, 0.0, abs(p.y + 0.1) - 0.14) * smoothstep(0.45, 0.6, fbm(p * 2.0 + so + 5.0, 3, fp));
        col = mix(col, vec3<f32>(0.22, 0.1, 0.07), dark * 0.7);
        let hd = oval(p, 0.15, 0.6, 0.55, 0.42);
        let heart = smoothstep(1.0, 0.55, hd + (fbm(p * 5.0 + so, 3, fp) - 0.5) * 0.6);
        col = mix(col, vec3<f32>(0.9, 0.86, 0.8), heart);
        let k = craters(p, 14.0, 0.2, 5u, fp);
        hm = k.x * 0.8;
        rough = 0.6;
    } else {
        // generic ice ball: bright, cracked and cratered
        let n = fbm(p * 2.4 + so, 5, fp);
        col = mix(c0, c1, smoothstep(0.35, 0.65, n));
        col = mix(col, c2, smoothstep(0.6, 0.85, fbm(p * 6.0 + so + 5.0, 4, fp)) * 0.5);
        let cr = ridge(fbm(p * 4.0 + so + 2.0, 3, fp), 0.02);
        col = mix(col, c1 * 0.8, cr * 0.5);
        let k1 = craters(p, 6.0, 0.4, 5u, fp);
        let k2 = craters(p, 20.0, 0.6, 12u, fp);
        let k3 = craters(p, 60.0, 0.7, 18u, fp);
        hm = k1.x + k2.x + k3.x - cr * 0.0005;
        col *= 1.0 + clamp(hm * 12.0, -0.3, 0.5);
    }
    s.albedo = col;
    s.rough = rough;
    s.height = hm;
    s.night = 0.0;
    return s;
}

fn io(p: vec3<f32>, fp: f32, so: vec3<f32>) -> Surf {
    var s: Surf;
    let c0 = planet.c0.rgb; let c1 = planet.c1.rgb; let c2 = planet.c2.rgb;
    let n = fbm(p * 3.0 + so, 5, fp);
    var col = mix(c0, c2, smoothstep(0.35, 0.65, n));
    col = mix(col, c1, smoothstep(0.55, 0.8, fbm(p * 5.0 + so + 3.0, 4, fp)) * 0.7);
    // volcanic paterae: dark pits ringed with red/orange deposits
    let k = craters(p, 9.0, 0.45, 77u, fp);
    let k2 = craters(p, 26.0, 0.35, 99u, fp);
    let pits = clamp(k.y * 1.8 + k2.y * 1.4, 0.0, 1.0);
    col = mix(col, vec3<f32>(0.04, 0.03, 0.025), smoothstep(0.55, 0.9, pits));
    col = mix(col, vec3<f32>(0.75, 0.18, 0.05), smoothstep(0.1, 0.5, pits) * (1.0 - smoothstep(0.55, 0.9, pits)) * 0.6);
    s.albedo = col;
    s.rough = 0.8;
    s.height = (n - 0.5) * 0.004 - k.x * 0.2;
    s.night = 0.0;
    return s;
}

fn shade_surface(p: vec3<f32>, fp: f32) -> Surf {
    let kind = i32(planet.info.x + 0.5);
    let style = i32(planet.info.z + 0.5);
    let sdv = planet.info.y;
    let so = vec3<f32>(sdv, sdv * 1.7 + 3.0, sdv * 0.6 + 8.0);
    let sdi = u32(sdv * 100.0);
    var s: Surf;
    if style == 1 { s = earth(p, fp, so); }
    else if style == 2 { s = mars(p, fp, so); }
    else if style == 3 { s = airless(p, fp, so, 1.0, 0.8, 1u); }
    else if style == 15 { s = airless(p, fp, so, 0.35, 1.3, 2u); }
    else if style == 4 { s = haze_world(p, fp, so, 1.0, 0.5); }
    else if style == 13 { s = haze_world(p, fp, so, 0.3, 0.35); }
    else if style == 9 { s = io(p, fp, so); }
    else if style >= 5 && style <= 8 { s = gas(p, fp, so, style); }
    else if style >= 10 && style <= 14 { s = icy(p, fp, so, style); }
    else if kind == 1 { s = gas(p, fp, so, 0); }
    else if kind == 2 { s = icy(p, fp, so, 0); }
    else { s = airless(p, fp, so, 0.6 + 0.4 * fract(sdv * 3.1), 0.6 + 0.8 * fract(sdv * 1.3), sdi % 50u); }
    return s;
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) is_front: bool) -> FragmentOutput {
    var pbr_input = pbr_input_from_standard_material(in, is_front);

    let rel = (in.world_position.xyz - planet.center.xyz) / planet.center.w;
    let p = normalize(vec3<f32>(dot(planet.rot0.xyz, rel), dot(planet.rot1.xyz, rel), dot(planet.rot2.xyz, rel)));
    let fp = length(dpdx(p)) + length(dpdy(p));

    let s = shade_surface(p, fp);

    pbr_input.material.base_color = vec4<f32>(clamp(s.albedo, vec3<f32>(0.0), vec3<f32>(1.0)), 1.0);
    pbr_input.material.perceptual_roughness = s.rough;

    // Screen-space bump from the height field (units: body radii).
    let wpu = rel;
    let dpx = dpdx(wpu);
    let dpy = dpdy(wpu);
    let dhx = dpdx(s.height);
    let dhy = dpdy(s.height);
    let N0 = pbr_input.N;
    let r1 = cross(dpy, N0);
    let r2 = cross(N0, dpx);
    let det = dot(dpx, r1);
    let grad = sign(det) * (dhx * r1 + dhy * r2);
    let limb = smoothstep(0.0, 0.3, dot(N0, pbr_input.V));
    let N1 = normalize(abs(det) * N0 - grad * limb);
    if abs(det) > 1e-12 {
        pbr_input.N = N1;
    }

    var out: FragmentOutput;
    out.color = apply_pbr_lighting(pbr_input);

    // Analytic eclipses + ring shadow, evaluated on TRUE geometry (the mesh is inflated).
    var shadow = vec3<f32>(1.0);
    if ecl.star.w > 0.0 {
        let fp = ecl.body.xyz + normalize(in.world_position.xyz - ecl.body.xyz) * ecl.body.w;
        shadow = eclipse_light(fp, ecl) * ring_shadow(fp);
        out.color = vec4<f32>(out.color.rgb * shadow, out.color.a);
    }

    // Visibility aid for inflated (far, few-pixel) bodies: exposure is metered elsewhere, so the
    // physical shading would be black. Blend to display-referred marker shading with a phase.
    let inflate = smoothstep(1.5, 4.0, planet.rot0.w);
    if inflate > 0.0 && planet.sun.w > 0.0 {
        let Ls = normalize(planet.sun.xyz - in.world_position.xyz);
        let ndl = dot(normalize(in.world_normal), Ls);
        let lit = smoothstep(-0.1, 0.25, ndl);
        let a = clamp(s.albedo, vec3<f32>(0.0), vec3<f32>(1.0));
        let m = max(max(a.r, max(a.g, a.b)), 0.05);
        let col = mix(a, a / m, 0.7);
        let k = (0.08 + 0.92 * lit * lum(shadow)) * 0.85;
        out.color = vec4<f32>(mix(out.color.rgb, col * k, inflate), out.color.a);
    }

    // Faint city lights on the night side, scaled with the star's illuminance so they stay
    // visible but tiny at any exposure.
    if s.night > 0.0 && planet.sun.w > 0.0 {
        let L = normalize(planet.sun.xyz - in.world_position.xyz);
        let night = smoothstep(0.02, -0.12, dot(normalize(in.world_normal), L));
        let rad = view.exposure * planet.sun.w / PI * 0.006;
        out.color = vec4<f32>(out.color.rgb + vec3<f32>(1.0, 0.72, 0.38) * s.night * night * rad, out.color.a);
    }

    out.color = main_pass_post_lighting_processing(pbr_input, out.color);
    return out;
}

// ---- Analytic eclipses (duplicated in planet/rings/atmosphere shaders; keep in sync) ----
struct Eclipse {
    star: vec4<f32>,                // star centre (render space), TRUE radius
    body: vec4<f32>,                // this body's centre, TRUE radius
    occ: array<vec4<f32>, 4>,       // occluder centres, TRUE radii
    occ_atm: vec4<f32>,             // 1 where the occluder has an atmosphere
    count: vec4<f32>,               // x: occluder count
}

// Fraction of the star disc (angular radius rs) covered by an occluder disc (ro) at separation d.
fn disc_cover(rs: f32, ro: f32, d: f32) -> f32 {
    if d >= rs + ro { return 0.0; }
    let k = ro / rs;
    let x = d / rs;
    if x <= abs(1.0 - k) {
        if k >= 1.0 { return 1.0; }
        return k * k;
    }
    let a1 = acos(clamp((x * x + 1.0 - k * k) / (2.0 * x), -1.0, 1.0));
    let a2 = acos(clamp((x * x + k * k - 1.0) / (2.0 * x * k), -1.0, 1.0));
    let tri = 0.5 * sqrt(max((-x + 1.0 + k) * (x + 1.0 - k) * (x - 1.0 + k) * (x + 1.0 + k), 0.0));
    return clamp((a1 + k * k * a2 - tri) / 3.14159265, 0.0, 1.0);
}

// Colour factor on direct starlight at true-geometry point `fp`.
fn eclipse_light(fp: vec3<f32>, e: Eclipse) -> vec3<f32> {
    var res = vec3<f32>(1.0);
    let n = i32(e.count.x + 0.5);
    if n == 0 { return res; }
    let ds = e.star.xyz - fp;
    let dist_s = length(ds);
    let us = ds / dist_s;
    let a_s = asin(min(e.star.w / dist_s, 1.0));
    for (var i = 0; i < 4; i++) {
        if i >= n { break; }
        let o = e.occ[i];
        let d = o.xyz - fp;
        let dist_o = length(d);
        if dist_o <= o.w || dist_o >= dist_s { continue; }
        let uo = d / dist_o;
        if dot(uo, us) <= 0.0 { continue; }
        let a_o = asin(min(o.w / dist_o, 1.0));
        let sep = asin(min(length(cross(us, uo)), 1.0));
        let v = 1.0 - disc_cover(a_s, a_o, sep);
        // Refracted red light through the occluder's atmosphere fills deep shadow.
        let floor_c = e.occ_atm[i] * 0.02 * vec3<f32>(1.0, 0.35, 0.15);
        res *= vec3<f32>(v) + (1.0 - v) * floor_c;
    }
    return res;
}

// ---- Ring shadow on the planet (profile duplicated from rings.wesl; keep in sync) ----
fn rp_hash(n: f32) -> f32 {
    return fract(sin(n * 127.1 + 311.7) * 43758.5453);
}
fn rp_noise(x: f32) -> f32 {
    let i = floor(x);
    let f = fract(x);
    let s = f * f * (3.0 - 2.0 * f);
    return mix(rp_hash(i), rp_hash(i + 1.0), s);
}
fn rp_band(r: f32, a: f32, b: f32, w: f32) -> f32 {
    return smoothstep(a - w, a + w, r) * (1.0 - smoothstep(b - w, b + w, r));
}
fn rp_tau(r_km: f32, seed: f32) -> f32 {
    let n = rp_noise(r_km / 40.0 + seed) * 0.5 + rp_noise(r_km / 9.0 + seed * 3.0) * 0.3
        + rp_noise(r_km / 2.2 + seed * 7.0) * 0.2;
    let ringlets = 0.55 + 0.9 * n;
    let c = rp_band(r_km, 74500.0, 92000.0, 600.0) * (0.12 + 0.1 * rp_noise(r_km / 700.0 + seed));
    let b_ramp = mix(0.55, 1.0, smoothstep(92000.0, 99000.0, r_km));
    let b_dip = 1.0 - 0.35 * rp_band(r_km, 105000.0, 108500.0, 800.0);
    let b = rp_band(r_km, 92000.0, 117500.0, 300.0) * 2.4 * b_ramp * b_dip;
    let cass = rp_band(r_km, 117500.0, 122200.0, 250.0) * 0.07 * (0.5 + rp_noise(r_km / 120.0));
    var a = rp_band(r_km, 122200.0, 136800.0, 250.0) * 0.55;
    a *= 1.0 - rp_band(r_km, 133350.0, 133650.0, 60.0) * 0.96;
    a *= 1.0 - rp_band(r_km, 136400.0, 136550.0, 30.0) * 0.9;
    let fringe = rp_band(r_km, 66900.0, 74500.0, 800.0) * 0.015 + rp_band(r_km, 140100.0, 140500.0, 120.0) * 0.12;
    return ((c + b + cass + a) * ringlets + fringe) * 1.15;
}

// Transmission of starlight from the star to true-geometry point `fp` through the ring plane.
fn ring_shadow(fp: vec3<f32>) -> f32 {
    if planet.ring.w < 0.5 { return 1.0; }
    let L = normalize(ecl.star.xyz - fp);
    let rel = fp - planet.center.xyz;
    let q = vec3<f32>(dot(planet.rot0.xyz, rel), dot(planet.rot1.xyz, rel), dot(planet.rot2.xyz, rel));
    let ld = vec3<f32>(dot(planet.rot0.xyz, L), dot(planet.rot1.xyz, L), dot(planet.rot2.xyz, L));
    if abs(ld.y) < 1e-4 { return 1.0; }
    let t = -q.y / ld.y;
    if t <= 0.0 { return 1.0; }
    let h = q + ld * t;
    let r = length(h.xz);
    if r < planet.ring.x || r > planet.ring.y { return 1.0; }
    let tau = rp_tau(r * 1000.0, planet.ring.z);
    return exp(-tau / max(abs(ld.y), 0.05));
}
