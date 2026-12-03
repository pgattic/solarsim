// Additive collision effects: glowing flash sphere (kind 0) and camera-facing shockwave ring (kind 1).
import bevy_pbr::render::{
    forward_io::VertexOutput,
    mesh_view_bindings::view,
};

// rgb: radiance (nits) of the brightest part, a: fade 0..1.
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> color: vec4<f32>;
// x: kind, y: ring radius (fraction of quad half-extent), z: ring half-width.
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<uniform> params: vec4<f32>;

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    var a = 0.0;
    if params.x < 0.5 {
        let n = normalize(in.world_normal);
        let v = normalize(view.world_position.xyz - in.world_position.xyz);
        let c = clamp(dot(n, v), 0.0, 1.0);
        a = 0.25 + 0.75 * c * c;
    } else {
        let q = (in.uv - vec2<f32>(0.5)) * 2.0;
        let r = length(q);
        let x = (r - params.y) / params.z;
        a = exp(-x * x) * select(0.35, 1.0, r < params.y + 4.0 * params.z);
        a *= 1.0 - smoothstep(0.9, 1.0, r);
    }
    // Alpha 0: the Add pipeline is premultiplied (src + dst * (1 - alpha)); alpha 1 would
    // black out everything behind the quad instead of adding light.
    return vec4<f32>(color.rgb * (a * color.a * view.exposure), 0.0);
}
