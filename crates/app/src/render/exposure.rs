//! Auto-exposure: ease the camera's EV100 toward the illuminance at the focus point.
use super::star::LUMENS_PER_WATT;
use crate::sim::{RenderOrigin, SimSet, SimState};
use bevy::{camera::Exposure, prelude::*};
use physics::BodyKind;

const EV_MIN: f32 = 4.0;
const EV_MAX: f32 = 17.0;
const TIME_CONSTANT_S: f32 = 0.5;
/// Stops brighter than a "correct" 18%-grey exposure; space scenes read better slightly lifted.
const EV_BIAS: f32 = 0.9;

/// Current (smoothed) scene exposure, for other render modules.
#[derive(Resource, Debug, Clone, Copy)]
pub struct SceneExposure {
    pub ev100: f32,
}

impl Default for SceneExposure {
    fn default() -> Self {
        Self { ev100: 12.0 }
    }
}

pub struct ExposurePlugin;

impl Plugin for ExposurePlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<SceneExposure>().add_systems(Update, auto_exposure.after(SimSet::Sync));
    }
}

fn auto_exposure(
    time: Res<Time>,
    sim: Res<SimState>,
    origin: Res<RenderOrigin>,
    mut scene: ResMut<SceneExposure>,
    mut cameras: Query<&mut Exposure, With<Camera3d>>,
    mut first: Local<bool>,
) {
    let mut lux = 0.0f64;
    for b in &sim.system.bodies {
        if let BodyKind::Star { luminosity_w, .. } = b.kind {
            let d = (b.pos - origin.0).length().max(2.0 * b.radius);
            lux += luminosity_w * LUMENS_PER_WATT / (4.0 * std::f64::consts::PI * d * d);
        }
    }
    let target = if lux > 0.0 {
        ((lux * 100.0 / 250.0).log2() as f32 - EV_BIAS).clamp(EV_MIN, EV_MAX)
    } else {
        EV_MAX
    };
    if !*first {
        scene.ev100 = target;
        *first = true;
    } else {
        let a = 1.0 - (-time.delta_secs() / TIME_CONSTANT_S).exp();
        scene.ev100 += (target - scene.ev100) * a;
    }
    for mut e in &mut cameras {
        e.ev100 = scene.ev100;
    }
}
