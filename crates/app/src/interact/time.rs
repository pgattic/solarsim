//! Time controls (Space, `,` `.`) and preset reloads (Ctrl+R / Ctrl+B).
use super::{AutoPaused, Gesture, InteractSet};
use crate::sim::{BodyAdded, BodyRemoved, Focus, Selected, SimSet, SimState, TimeWarp};
use crate::ui::UiHasKeyboard;
use bevy::prelude::*;
use physics::BodyId;

pub const MIN_RATE: f64 = 1.0;
pub const MAX_RATE: f64 = 1.0e8;

pub struct TimePlugin;

impl Plugin for TimePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, time_keys.in_set(InteractSet).after(SimSet::Sync));
    }
}

#[allow(clippy::too_many_arguments)]
fn time_keys(
    keys: Res<ButtonInput<KeyCode>>,
    kb: Res<UiHasKeyboard>,
    mut warp: ResMut<TimeWarp>,
    mut auto: ResMut<AutoPaused>,
    mut sim: ResMut<SimState>,
    mut focus: ResMut<Focus>,
    mut selected: ResMut<Selected>,
    mut gesture: ResMut<Gesture>,
    mut added: MessageWriter<BodyAdded>,
    mut removed: MessageWriter<BodyRemoved>,
    mut pending: Local<Vec<BodyId>>,
) {
    // Preset bodies are announced one frame after the old ones are removed, because the new
    // system reuses body ids and `spawn_bodies` ignores ids it still has entities for.
    for id in pending.drain(..) {
        added.write(BodyAdded(id));
    }
    if kb.0 {
        return;
    }
    if keys.just_pressed(KeyCode::Space) {
        warp.paused = !warp.paused;
        auto.0 = false;
    }
    if keys.just_pressed(KeyCode::Period) {
        warp.rate = (warp.rate * 10.0).min(MAX_RATE);
    }
    if keys.just_pressed(KeyCode::Comma) {
        warp.rate = (warp.rate / 10.0).max(MIN_RATE);
    }
    let ctrl = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
    if ctrl {
        let system = if keys.just_pressed(KeyCode::KeyR) {
            Some(physics::presets::solar_system())
        } else if keys.just_pressed(KeyCode::KeyB) {
            Some(physics::presets::binary_star())
        } else {
            None
        };
        if let Some(new) = system {
            for b in &sim.system.bodies {
                removed.write(BodyRemoved(b.id));
            }
            let heaviest = new.bodies.iter().max_by(|a, b| a.mass.total_cmp(&b.mass)).map(|b| b.id);
            pending.extend(new.bodies.iter().map(|b| b.id));
            sim.system = new;
            if let Some(id) = heaviest {
                *focus = Focus::Body(id);
            }
            selected.0 = None;
            *gesture = Gesture::Idle;
        }
    }
}
