import bevy_pbr::render::{
    mesh_functions,
    mesh_view_bindings::{view, globals},
    view_transformations::position_world_to_clip
};

@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> color: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<uniform> params: vec4<f32>;

struct Vertex {
    @builtin(instance_index) instance_index: u32,
    @location(0) position: vec3<f32>,
};

struct VertexOutput {
    @builtin(position) clip_position: vec4<f32>,
    @location(0) p: vec2<f32>,
};

// Camera-facing quad: size taken from the (uniform) scale of the entity's world matrix.
@vertex
fn vertex(vertex: Vertex) -> VertexOutput {
    var out: VertexOutput;
    let m = mesh_functions::get_world_from_local(vertex.instance_index);
    let center = m[3].xyz;
    let s = length(m[0].xyz);
    let right = view.world_from_view[0].xyz;
    let up = view.world_from_view[1].xyz;
    let wp = center + (right * vertex.position.x + up * vertex.position.y) * s;
    out.clip_position = position_world_to_clip(wp);
    out.p = vertex.position.xy;
    return out;
}

fn soft(x: f32) -> f32 {
    return select(1.0 + 0.10 * log(x), x, x < 1.0);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    // Quad spans +-EXTENT star radii.
    let extent = params.z;
    let r = max(length(in.p) * extent, 1.0);
    let a = atan2(in.p.y, in.p.x);
    let t = globals.time;
    let seed = params.y;
    let streamers = 0.65 + 0.35 * (
        sin(a * 9.0 + seed + t * 0.04) * sin(a * 6.0 - seed * 2.0 - t * 0.025)
        + 0.5 * sin(a * 19.0 + seed * 3.0 + t * 0.06));
    let st = mix(1.0, streamers, smoothstep(1.0, 2.0, r));
    let fall = pow(r, -2.5) * st;
    let fade = pow(smoothstep(extent, 1.0, r), 1.5);
    let surface = soft(params.x * view.exposure);
    let c = surface * 0.05 * fall * fade;
    return vec4(color.rgb * c, 1.0);
}
