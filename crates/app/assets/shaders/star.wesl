import bevy_pbr::render::forward_io::VertexOutput;
import bevy_pbr::render::mesh_view_bindings::{view, globals};

// color.rgb: normalised linear blackbody colour. params.x: surface luminance (nits), params.y: seed.
@group(constants::MATERIAL_BIND_GROUP) @binding(0) var<uniform> color: vec4<f32>;
@group(constants::MATERIAL_BIND_GROUP) @binding(1) var<uniform> params: vec4<f32>;

fn hash3(p: vec3<f32>) -> f32 {
    var q = fract(p * 0.3183099 + vec3(0.1, 0.2, 0.3));
    q = q * 17.0;
    return fract(q.x * q.y * q.z * (q.x + q.y + q.z));
}

fn vnoise(p: vec3<f32>) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(mix(hash3(i), hash3(i + vec3(1.0, 0.0, 0.0)), u.x),
            mix(hash3(i + vec3(0.0, 1.0, 0.0)), hash3(i + vec3(1.0, 1.0, 0.0)), u.x), u.y),
        mix(mix(hash3(i + vec3(0.0, 0.0, 1.0)), hash3(i + vec3(1.0, 0.0, 1.0)), u.x),
            mix(hash3(i + vec3(0.0, 1.0, 1.0)), hash3(i + vec3(1.0, 1.0, 1.0)), u.x), u.y),
        u.z);
}

fn fbm(p: vec3<f32>) -> f32 {
    return 0.5 * vnoise(p) + 0.25 * vnoise(p * 2.03 + 7.1) + 0.125 * vnoise(p * 4.1 + 3.7);
}

// Log-compress exposed radiance above 1 so the disc keeps detail instead of clipping to white.
fn soft(x: f32) -> f32 {
    return select(1.0 + 0.10 * log(x), x, x < 1.0);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let v = normalize(view.world_position - in.world_position.xyz);
    let mu = clamp(dot(n, v), 0.0, 1.0);
    let t = globals.time;
    let seed = params.y * 17.0;

    // Limb darkening + reddening.
    var rgb = color.rgb * vec3(1.0, 0.82, 0.55) * 1.0 * (1.0 - 0.75 * (1.0 - mu));
    rgb = mix(rgb, rgb * vec3(1.0, 0.62, 0.32), (1.0 - mu) * 0.8);

    // Granulation (two scales, slowly evolving) and sunspots.
    let gp = n * 55.0 + vec3(seed);
    let gran = fbm(gp + vec3(0.0, t * 0.15, 0.0));
    let gran2 = vnoise(n * 14.0 + vec3(seed) + vec3(t * 0.03));
    var b = 1.0 + 0.30 * (gran - 0.44) + 0.12 * (gran2 - 0.5);
    let sp = fbm(n * 3.2 + vec3(seed * 0.37));
    let umbra = smoothstep(0.64, 0.70, sp);
    let penumbra = smoothstep(0.60, 0.66, sp);
    b *= 1.0 - 0.7 * umbra - 0.2 * penumbra * (1.0 - umbra);

    let base = soft(params.x * view.exposure);
    return vec4(rgb * base * b, 1.0);
}
