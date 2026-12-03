//! Analytic single-scattering atmosphere shell (additive) around bodies with `Visual.atmosphere`.
use bevy::{
    pbr::{Material, MaterialPlugin},
    prelude::*,
    render::render_resource::*,
    shader::ShaderRef,
};

use super::UnitSphere;
use super::eclipse::{EclipseData, EclipseSet, EclipseU};
use super::planet::star_light;
use crate::sim::{BodyLink, RenderOrigin, SimState};
use physics::BodyId;

const SHADER: &str = "shaders/atmosphere.wesl";

#[derive(Asset, TypePath, AsBindGroup, Debug, Clone, Default)]
pub struct AtmosphereMaterial {
    /// Planet centre (render space), planet radius (render units).
    #[uniform(0)]
    pub geom: Vec4,
    /// Nearest star render position, illuminance (lux).
    #[uniform(0)]
    pub star: Vec4,
    /// Scattering tint (linear RGB), shell thickness as a fraction of the planet radius.
    #[uniform(0)]
    pub tint: Vec4,
    #[uniform(1)]
    pub eclipse: EclipseU,
}

impl Material for AtmosphereMaterial {
    fn fragment_shader() -> ShaderRef {
        SHADER.into()
    }
    fn alpha_mode(&self) -> AlphaMode {
        AlphaMode::Premultiplied
    }
}

#[derive(Component)]
pub struct AtmosphereShell {
    pub thickness: f32,
    pub body: BodyId,
}

pub struct AtmospherePlugin;

impl Plugin for AtmospherePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MaterialPlugin::<AtmosphereMaterial>::default())
            .add_observer(attach_atmosphere)
            .add_systems(PostUpdate, update_atmospheres.after(TransformSystems::Propagate).after(EclipseSet));
    }
}

fn attach_atmosphere(
    add: On<Add<BodyLink>>,
    mut commands: Commands,
    links: Query<&BodyLink>,
    sim: Res<SimState>,
    sphere: Res<UnitSphere>,
    mut materials: ResMut<Assets<AtmosphereMaterial>>,
) {
    let Ok(link) = links.get(add.entity) else { return };
    let Some(body) = sim.system.get(link.0) else { return };
    let Some((tint, thickness)) = body.visual.atmosphere else { return };
    let mat = materials.add(AtmosphereMaterial {
        tint: Vec4::new(tint[0], tint[1], tint[2], thickness),
        ..default()
    });
    commands.entity(add.entity).with_children(|p| {
        p.spawn((
            AtmosphereShell { thickness, body: link.0 },
            Mesh3d(sphere.0.clone()),
            MeshMaterial3d(mat),
            Transform::from_scale(Vec3::splat(1.0 + thickness)),
            bevy::light::NotShadowCaster,
            bevy::light::NotShadowReceiver,
        ));
    });
}

fn update_atmospheres(
    sim: Res<SimState>,
    origin: Res<RenderOrigin>,
    eclipses: Res<EclipseData>,
    shells: Query<(&AtmosphereShell, &GlobalTransform, &MeshMaterial3d<AtmosphereMaterial>)>,
    mut materials: ResMut<Assets<AtmosphereMaterial>>,
) {
    for (shell, gt, handle) in &shells {
        let Some(mut m) = materials.get_mut(&handle.0) else { continue };
        let (scale, _, pos) = gt.to_scale_rotation_translation();
        m.geom = pos.extend(scale.x / (1.0 + shell.thickness));
        m.star = star_light(&sim, origin.0, pos).unwrap_or(Vec4::ZERO);
        m.eclipse = eclipses.0.get(&shell.body).copied().unwrap_or_default();
    }
}
