//! Visuals. Each submodule is one Plugin owned by one task. Body visuals are attached with
//! `On<Add<BodyLink>>` observers; the root entity's Transform (translation + uniform scale =
//! render radius) is driven by coords.rs, and its rotation by planet.rs (spin/tilt).
//! Children therefore live in "unit body radius" space.
use bevy::prelude::*;

pub mod atmosphere;
pub mod eclipse;
pub mod fx;
pub mod exposure;
pub mod planet;
pub mod rings;
pub mod skybox;
pub mod star;
pub mod trails;

/// Shared high-resolution unit sphere mesh (radius 1, with UVs/normals/tangents).
#[derive(Resource, Clone)]
pub struct UnitSphere(pub Handle<Mesh>);

pub struct RenderPlugin;

impl Plugin for RenderPlugin {
    fn build(&self, app: &mut App) {
        let mesh = {
            let mut meshes = app.world_mut().resource_mut::<Assets<Mesh>>();
            let mut m = Sphere::new(1.0).mesh().uv(128, 64);
            m.generate_tangents().ok();
            meshes.add(m)
        };
        app.insert_resource(UnitSphere(mesh)).add_plugins((
            eclipse::EclipsePlugin,
            fx::FxPlugin,
            star::StarPlugin,
            exposure::ExposurePlugin,
            planet::PlanetPlugin,
            atmosphere::AtmospherePlugin,
            rings::RingsPlugin,
            skybox::SkyboxPlugin,
            trails::TrailsPlugin,
        ));
    }
}
