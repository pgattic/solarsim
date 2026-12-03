import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings::{view, globals},
    view_transformations::position_world_to_clip
};

// params.x: surface luminance (nits), params.y: seed, params.z: quad half-size in star radii.
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> color: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<uniform> params: vec4<f32>;

// Half-size (pixels) the glare quad is allowed to grow to when the star is a small disc.
const HALO_PX: f32 = 260.0;

struct Vertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) p: vec2<f32>,
    // x: radii per unit p, y: pixels per unit p, z: star disc radius in pixels.
    @location(1) @interpolate(flat) scales: vec3<f32>,
};

// Camera-facing quad: nominal size from the (uniform) scale of the entity's world matrix, but
// never smaller than HALO_PX on screen so distant stars keep a big soft glare.
@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let m = mesh_functions::get_world_from_local(vertex.instance_index);
    let center = m[3].xyz;
    let s = length(m[0].xyz);
    let radius = s / params.z;
    let d = distance(view.world_position, center);
    let per_px = 2.0 * d / (view.clip_from_view[1][1] * max(view.viewport.w, 1.0));
    let s_eff = max(s, HALO_PX * per_px);
    let right = view.world_from_view[0].xyz;
    let up = view.world_from_view[1].xyz;
    let wp = center + (right * vertex.position.x + up * vertex.position.y) * s_eff;
    out.clip_position = position_world_to_clip(wp);
    out.p = vertex.position.xy;
    out.scales = vec3(s_eff / radius, s_eff / per_px, radius / per_px);
    return out;
}

fn soft(x: f32) -> f32 {
    return select(1.0 + 0.45 * log(x), x, x < 1.0);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let rho = length(in.p);
    let extent = in.scales.x;
    let r = max(rho * extent, 1.0);
    let a = atan2(in.p.y, in.p.x);
    let t = globals.time;
    let seed = params.y;
    let surface = soft(params.x * view.exposure);

    // Subtle streamers: mostly radial falloff with gentle angular structure.
    let streamers = 0.8 + 0.2 * (
        sin(a * 7.0 + seed + t * 0.03) * sin(a * 11.0 - seed * 2.0 - t * 0.02)
        + 0.5 * sin(a * 23.0 + seed * 3.0));
    let st = mix(1.0, streamers, smoothstep(1.0, 1.8, r));
    let fall = pow(r, -3.6) * st;
    let edge = 1.0 - smoothstep(0.7, 1.0, rho);
    let corona = 0.06 * surface * fall * edge;

    // Glare: a soft halo whose size is set in pixels, so a distant star is a dazzling disc
    // with a wide glow instead of a dot.
    let q = rho * in.scales.y;
    let rc = max(in.scales.z, 2.0) * 1.5;
    let weight = 1.0 - smoothstep(25.0, 140.0, in.scales.z);
    let fade = 1.0 - smoothstep(0.08, 1.0, rho);
    let glare = 0.55 * surface * weight * fade * fade / (1.0 + pow(q / rc, 2.0));

    // Colour: white-hot core, warmer towards the fringe.
    let tint = mix(vec3(1.0), color.rgb * vec3(1.0, 0.85, 0.65), clamp(q / 120.0, 0.0, 1.0));
    // Alpha 0: the Add pipeline is premultiplied (src + dst * (1 - alpha)).
    return vec4(tint * (corona + glare), 0.0);
}
