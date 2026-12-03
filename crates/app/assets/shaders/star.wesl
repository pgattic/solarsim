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

// Log-compress exposed radiance above 1: the disc stays far above the bloom threshold (so it
// blazes white after tonemapping) while keeping a gradient towards the limb.
fn soft(x: f32) -> f32 {
    return select(1.0 + 0.45 * log(x), x, x < 1.0);
}

// Ridged noise: bright network of lines where vnoise crosses 0.5.
fn ridge(p: vec3<f32>) -> f32 {
    return 1.0 - abs(2.0 * vnoise(p) - 1.0);
}

@fragment
fn fragment(in: VertexOutput) -> @location(0) vec4<f32> {
    let n = normalize(in.world_normal);
    let v = normalize(view.world_position - in.world_position.xyz);
    let mu = clamp(dot(n, v), 0.0, 1.0);
    let t = globals.time;
    let seed = params.y * 17.0;
    let s = soft(params.x * view.exposure);

    // Limb darkening: intensity falls and the colour reddens towards the limb.
    let limb = 1.0 - 0.85 * pow(1.0 - mu, 1.3);
    let warm = pow(1.0 - mu, 1.6);
    var rgb = color.rgb * vec3(1.0, 1.0, 0.97);
    rgb = mix(rgb, color.rgb * vec3(1.0, 0.52, 0.18), warm);

    // Granulation: bright cell interiors, darker orange intergranular lanes (two scales,
    // slowly boiling). Applied as a colour/brightness shift so it survives tonemapping.
    let gp = n * 90.0 + vec3(seed) + vec3(0.0, t * 0.08, 0.0);
    let lanes = smoothstep(0.55, 0.95, 0.65 * ridge(gp) + 0.35 * ridge(gp * 2.3 + 5.0));
    let mott = vnoise(n * 22.0 + vec3(seed) + vec3(t * 0.02));
    rgb = mix(rgb, rgb * vec3(1.0, 0.62, 0.35), lanes * 0.55 * (0.4 + 0.6 * mu));
    var b = 1.0 - 0.22 * lanes + 0.10 * (mott - 0.5);

    // Rare, small sunspots (umbra + penumbra) confined to active latitudes.
    let sp = fbm(n * 7.0 + vec3(seed * 0.37));
    let lat = exp(-pow(n.y / 0.45, 2.0));
    let q = sp + 0.10 * lat;
    let umbra = smoothstep(0.80, 0.84, q);
    let penumbra = smoothstep(0.745, 0.80, q);
    b *= 1.0 - 0.75 * umbra - 0.25 * penumbra * (1.0 - umbra);
    rgb = mix(rgb, rgb * vec3(1.0, 0.6, 0.35), penumbra * 0.6);

    return vec4(rgb * s * limb * b, 1.0);
}
