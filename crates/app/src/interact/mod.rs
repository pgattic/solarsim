//! User interaction. Shared state lives here; each submodule is one Plugin owned by one task.
//! Input arbitration: interaction systems run in `InteractSet` (before the camera). Any system that
//! consumes the mouse this frame sets `CameraInputBlocked(true)`; `reset_block` clears it first.
use crate::camera::CameraInputBlocked;
use bevy::prelude::*;
use physics::BodyKind;

pub mod select;
pub mod spawn;
pub mod time;
pub mod velocity;

#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub struct InteractSet;

/// What the mouse is currently doing. Only one gesture at a time.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq)]
pub enum Gesture {
    #[default]
    Idle,
    /// LMB drag moving the selected body (select.rs).
    MovingBody,
    /// LMB drag on the velocity-arrow tip (velocity.rs).
    AimingVelocity,
    /// Placement mode active (spawn.rs); `kind` = what will be placed.
    Placing(PlaceKind),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaceKind {
    Star,
    GasGiant,
    Rocky,
    Moon,
    Asteroid,
}

impl PlaceKind {
    pub fn kind(self) -> BodyKind {
        match self {
            PlaceKind::Star => BodyKind::Star { temp_k: 5772.0, luminosity_w: physics::SOLAR_LUMINOSITY },
            PlaceKind::GasGiant => BodyKind::GasGiant,
            PlaceKind::Rocky | PlaceKind::Moon | PlaceKind::Asteroid => BodyKind::Rocky,
        }
    }
}

/// Sim was auto-paused by a gesture; restore `TimeWarp.paused = false` when the gesture ends.
#[derive(Resource, Debug, Default)]
pub struct AutoPaused(pub bool);

pub struct InteractPlugin;

impl Plugin for InteractPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Gesture>()
            .init_resource::<AutoPaused>()
            .add_systems(Update, reset_block.before(InteractSet))
            .add_plugins((
                select::SelectPlugin,
                velocity::VelocityPlugin,
                spawn::SpawnPlugin,
                time::TimePlugin,
            ));
    }
}

fn reset_block(mut blocked: ResMut<CameraInputBlocked>) {
    blocked.0 = false;
}
