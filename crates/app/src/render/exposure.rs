//! Auto-exposure: ease the camera's EV100 toward the illuminance at the focus point.
use super::star::LUMENS_PER_WATT;
use crate::coords::{METERS_PER_UNIT, from_render};
use crate::sim::{Focus, RenderOrigin, SimSet, SimState};
use physics::DVec3;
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

#[allow(clippy::too_many_arguments)]
fn auto_exposure(
    time: Res<Time>,
    sim: Res<SimState>,
    origin: Res<RenderOrigin>,
    focus: Res<Focus>,
    camera: Query<&GlobalTransform, With<Camera3d>>,
    mut scene: ResMut<SceneExposure>,
    mut cameras: Query<&mut Exposure, With<Camera3d>>,
    mut first: Local<bool>,
) {
    let illuminance = |p: DVec3| -> f64 {
        let mut lux = 0.0f64;
        for b in &sim.system.bodies {
            if let BodyKind::Star { luminosity_w, .. } = b.kind {
                let d = (b.pos - p).length().max(2.0 * b.radius);
                lux += luminosity_w * LUMENS_PER_WATT / (4.0 * std::f64::consts::PI * d * d);
            }
        }
        lux
    };
    let focus_lux = illuminance(origin.0);
    // Far from the focused body, meter at the camera instead (blend in log space).
    let mut lux = focus_lux;
    if let Ok(cam) = camera.single() {
        let cam_dist_m = cam.translation().length() as f64 * METERS_PER_UNIT;
        let focus_r = match *focus {
            Focus::Body(id) => sim.system.get(id).map_or(0.0, |b| b.radius),
            Focus::Free(_) => 0.0,
        };
        let ratio = cam_dist_m / focus_r.max(1.0);
        let w = ((ratio / 200.0).log10() / 0.7).clamp(0.0, 1.0); // full effect at 1000x radius
        let w = w * w * (3.0 - 2.0 * w);
        let cam_lux = illuminance(origin.0 + from_render(cam.translation()));
        if w > 0.0 && focus_lux > 0.0 && cam_lux > 0.0 {
            lux = (focus_lux.ln() * (1.0 - w) + cam_lux.ln() * w).exp();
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
