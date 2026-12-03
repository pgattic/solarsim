// Single-scattering atmosphere shell, rendered additively. Works in units of the planet radius.
import bevy_pbr::render::{
    forward_io::VertexOutput,
    mesh_view_bindings::view,
};

struct AtmosphereParams {
    geom: vec4<f32>,  // planet centre, planet radius (render units)
    star: vec4<f32>,  // star position, illuminance (lux)
    tint: vec4<f32>,  // rgb tint, thickness (fraction of radius)
}

@group(constants::MATERIAL_BIND_GROUP) @binding(0)
var<uniform> atm: AtmosphereParams;

@group(constants::MATERIAL_BIND_GROUP) @binding(1)
var<uniform> ecl: Eclipse;

const PI: f32 = 3.14159265;

// Distances along a ray to a sphere of radius r at the origin; (near, far) or (-1,-1) on miss.
fn sphere_hit(ro: vec3<f32>, rd: vec3<f32>, r: f32) -> vec2<f32> {
    let b = dot(ro, rd);
    let c = dot(ro, ro) - r * r;
    let d = b * b - c;
    if d < 0.0 { return vec2<f32>(-1.0, -1.0); }
    let s = sqrt(d);
    return vec2<f32>(-b - s, -b + s);
}

@fragment
fn fragment(in: VertexOutput, @builtin(front_facing) front: bool) -> @location(0) vec4<f32> {
    let thick = atm.tint.w;
    let ra = 1.0 + thick;
    let R = atm.geom.w;
    let cam = (view.world_position - atm.geom.xyz) / R;
    let inside = dot(cam, cam) < ra * ra;
    // Only one face of the shell shades each pixel.
    if front == inside { discard; }
    if atm.star.w <= 0.0 { discard; }

    let frag = (in.world_position.xyz - atm.geom.xyz) / R;
    let rd = normalize(frag - cam);

    let hit = sphere_hit(cam, rd, ra);
    var t0 = max(hit.x, 0.0);
    var t1 = hit.y;
    if t1 <= t0 { discard; }
    let ph = sphere_hit(cam, rd, 1.0);
    if ph.x > 0.0 { t1 = min(t1, ph.x); }

    let L = normalize((atm.star.xyz - atm.geom.xyz) / R);

    let H = max(thick * 0.25, 1e-4);
    let column = clamp(thick * 20.0, 0.1, 1.2);
    let tint = max(atm.tint.rgb, vec3<f32>(0.02));
    let beta_r = tint / max(max(tint.r, tint.g), tint.b) * column / H;
    let beta_m = vec3<f32>(0.05 * column / (H * 0.6));
    let beta_e = beta_r + beta_m * 1.1;

    let mu = dot(rd, L);
    let g = 0.76;
    let phase_r = 3.0 / (16.0 * PI) * (1.0 + mu * mu);
    let phase_m = (1.0 - g * g) / (4.0 * PI * pow(1.0 + g * g - 2.0 * g * mu, 1.5));

    let steps = 20;
    let ds = (t1 - t0) / f32(steps);
    var od = 0.0;            // view optical depth (density-integrated)
    var sum = vec3<f32>(0.0);
    let tr = ecl.body.w;
    for (var i = 0; i < steps; i++) {
        let t = t0 + (f32(i) + 0.5) * ds;
        let p = cam + rd * t;
        let h = length(p) - 1.0;
        let dens = exp(-max(h, 0.0) / H);
        od += dens * ds;
        // light march
        var lod = 0.0;
        let lh = sphere_hit(p, L, ra);
        let lb = dot(p, L);
        let in_shadow = lb < 0.0 && (lb * lb - (dot(p, p) - 1.0)) > 0.0;
        if !in_shadow {
            let lt = lh.y;
            let lds = lt / 5.0;
            for (var j = 0; j < 5; j++) {
                let q = p + L * ((f32(j) + 0.5) * lds);
                lod += exp(-max(length(q) - 1.0, 0.0) / H) * lds;
            }
            let trans = exp(-beta_e * (od + lod));
            let ef = eclipse_light(atm.geom.xyz + p * tr, ecl);
            sum += ef * trans * dens * ds * (beta_r * phase_r + beta_m * phase_m);
        }
    }
    let color = sum * atm.star.w * view.exposure;
    return vec4<f32>(color, 0.0);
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
