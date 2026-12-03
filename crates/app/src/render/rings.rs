//! Planetary rings: a flat annulus child (local XZ plane, radii in true body radii; the root's
//! uniform scale inflates it together with the planet) with a custom translucent material.
use super::eclipse::{EclipseData, EclipseSet, EclipseU};
use super::star::LUMENS_PER_WATT;
use crate::coords::{METERS_PER_UNIT, to_render};
use crate::sim::{BodyLink, RenderOrigin, SimState};
use bevy::{
    asset::RenderAssetUsages,
    mesh::{Indices, PrimitiveTopology},
    prelude::*,
    reflect::TypePath,
    render::render_resource::AsBindGroup,
    shader::ShaderRef,
};
use physics::BodyKind;

const SEGMENTS: usize = 360;

pub struct RingsPlugin;

impl Plugin for RingsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<RingMaterial>::default())
            .add_observer(attach_rings)
            .add_systems(PostUpdate, update_rings.after(TransformSystems::Propagate).after(EclipseSet));
    }
}

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone)]
pub struct RingMaterial {
    /// xyz: nearest star (render-space world position), w: luminous flux in lumens.
    #[uniform(0)]
    star: Vec4,
    #[uniform(1)]
    local_from_world: Mat4,
    /// x: inner radius m, y: outer radius m, z: seed.
    #[uniform(2)]
    params: Vec4,
    #[uniform(3)]
    tint: Vec4,
    #[uniform(4)]
    eclipse: EclipseU,
}

impl Material for RingMaterial {
    fn fragment_shader() -> ShaderRef {
        "shaders/rings.wesl".into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Premultiplied
    }
}

#[derive(Component)]
struct RingVisual {
    body: physics::BodyId,
    material: Handle<RingMaterial>,
}

/// Two-sided annulus in the XZ plane. UV.x = radial fraction, UV.y = angle fraction.
fn annulus(inner: f32, outer: f32) -> Mesh {
    let mut pos = Vec::new();
    let mut nrm = Vec::new();
    let mut uv = Vec::new();
    let mut idx = Vec::new();
    for side in 0..2u32 {
        let ny = if side == 0 { 1.0 } else { -1.0 };
        let base = pos.len() as u32;
        for i in 0..=SEGMENTS {
            let t = i as f32 / SEGMENTS as f32;
            let (s, c) = (t * std::f32::consts::TAU).sin_cos();
            pos.push([inner * c, 0.0, inner * s]);
            pos.push([outer * c, 0.0, outer * s]);
            nrm.push([0.0, ny, 0.0]);
            nrm.push([0.0, ny, 0.0]);
            uv.push([0.0, t]);
            uv.push([1.0, t]);
        }
        for i in 0..SEGMENTS as u32 {
            let a = base + i * 2;
            // Vertices: a = inner_i, a+1 = outer_i, a+2 = inner_next, a+3 = outer_next.
            if side == 0 {
                idx.extend_from_slice(&[a, a + 1, a + 2, a + 2, a + 1, a + 3]);
            } else {
                idx.extend_from_slice(&[a, a + 2, a + 1, a + 2, a + 3, a + 1]);
            }
        }
    }
    Mesh::new(PrimitiveTopology::TriangleList, RenderAssetUsages::default())
        .with_inserted_attribute(Mesh::ATTRIBUTE_POSITION, pos)
        .with_inserted_attribute(Mesh::ATTRIBUTE_NORMAL, nrm)
        .with_inserted_attribute(Mesh::ATTRIBUTE_UV_0, uv)
        .with_inserted_indices(Indices::U32(idx))
}

fn attach_rings(
    on: On<Add<BodyLink>>,
    mut commands: Commands,
    sim: Res<SimState>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<RingMaterial>>,
    links: Query<&BodyLink>,
) {
    let Ok(link) = links.get(on.entity) else { return };
    let Some(body) = sim.system.get(link.0) else { return };
    let Some((inner, outer)) = body.visual.rings else { return };
    let r = body.radius as f32;
    let material = materials.add(RingMaterial {
        star: Vec4::ZERO,
        local_from_world: Mat4::IDENTITY,
        params: Vec4::new(inner as f32, outer as f32, (body.color_seed % 97) as f32, 0.0),
        tint: Vec4::new(0.92, 0.82, 0.66, 1.0),
        eclipse: EclipseU::default(),
    });
    let mesh = meshes.add(annulus(inner as f32 / r, outer as f32 / r));
    commands.entity(on.entity).with_children(|p| {
        p.spawn((
            Mesh3d(mesh),
            MeshMaterial3d(material.clone()),
            RingVisual { body: link.0, material },
            bevy::light::NotShadowCaster,
            bevy::light::NotShadowReceiver,
        ));
    });
}

fn update_rings(
    sim: Res<SimState>,
    origin: Res<RenderOrigin>,
    mut materials: ResMut<Assets<RingMaterial>>,
    eclipses: Res<EclipseData>,
    rings: Query<(&RingVisual, &GlobalTransform)>,
) {
    for (ring, gt) in &rings {
        let Some(body) = sim.system.get(ring.body) else { continue };
        // Star that illuminates this body most (flux / d^2).
        let best = sim
            .system
            .bodies
            .iter()
            .filter_map(|s| match s.kind {
                BodyKind::Star { luminosity_w, .. } if s.id != body.id => {
                    let d2 = (s.pos - body.pos).length_squared().max(1.0);
                    Some((luminosity_w / d2, s.pos, luminosity_w))
                }
                _ => None,
            })
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let Some(mut mat) = materials.get_mut(&ring.material) else { continue };
        mat.local_from_world = gt.to_matrix().inverse();
        mat.eclipse = eclipses.0.get(&ring.body).copied().unwrap_or_default();
        if let Some((_, pos, lum)) = best {
            let flux = lum * LUMENS_PER_WATT / (METERS_PER_UNIT * METERS_PER_UNIT);
            mat.star = to_render(pos, origin.0).extend(flux as f32);
        } else {
            mat.star = Vec4::ZERO;
        }
    }
}
