//! Bridge between `physics::System` (authoritative, f64 SI) and the ECS.
//! SHARED TYPES — other modules depend on these; change only with care.
use bevy::prelude::*;
use physics::{BodyId, DVec3};
use std::collections::HashMap;

/// Authoritative simulation state.
#[derive(Resource)]
pub struct SimState {
    pub system: physics::System,
    /// physics id -> render entity (root entity of the body).
    pub entities: HashMap<BodyId, Entity>,
}

/// Marker + link on each body's root entity.
#[derive(Component, Clone, Copy, Debug)]
pub struct BodyLink(pub BodyId);

/// Simulated seconds per real second. `paused` stops stepping without losing the rate.
#[derive(Resource, Debug)]
pub struct TimeWarp {
    pub rate: f64,
    pub paused: bool,
    /// Set by the stepper when physics couldn't keep up this frame.
    pub throttled: bool,
}

/// What the camera orbits. `Free` holds a world-space (f64, metres) point.
#[derive(Resource, Debug, Clone, Copy, PartialEq)]
pub enum Focus {
    Body(BodyId),
    Free(DVec3),
}

/// Currently selected body for editing, if any.
#[derive(Resource, Debug, Default, Clone, Copy, PartialEq)]
pub struct Selected(pub Option<BodyId>);

/// World-space (f64 m) position that render space is centred on this frame. Written by
/// coords.rs from `Focus` (smoothed); everyone converts via `coords::to_render`.
#[derive(Resource, Debug, Default, Clone, Copy)]
pub struct RenderOrigin(pub DVec3);

/// Fired after physics merges two bodies.
#[derive(Message, Clone, Debug)]
#[allow(dead_code)]
pub struct Collided(pub physics::CollisionEvent);

/// Fired when a body is added to `SimState.system` outside the stepper (spawn tool, preset load)
/// so render modules can build visuals. The sim bridge also emits it for every body at startup.
#[derive(Message, Clone, Copy, Debug)]
pub struct BodyAdded(pub BodyId);

/// Fired when a body leaves the system (merge or deletion).
#[derive(Message, Clone, Copy, Debug)]
pub struct BodyRemoved(pub BodyId);

/// Ordering of the per-frame simulation pipeline. `Step` runs before `Sync`.
#[derive(SystemSet, Debug, Clone, PartialEq, Eq, Hash)]
pub enum SimSet {
    /// Advance physics, emit messages, spawn/despawn entities.
    Step,
    /// Push simulation state into render state (origin, transforms).
    Sync,
}

pub struct SimPlugin;

impl Plugin for SimPlugin {
    fn build(&self, app: &mut App) {
        let system = physics::presets::solar_system();
        let earth = system
            .bodies
            .iter()
            .find(|b| b.name == "Earth")
            .or(system.bodies.first())
            .map(|b| b.id)
            .expect("preset has bodies");
        app.insert_resource(SimState { system, entities: HashMap::new() })
            .insert_resource(TimeWarp { rate: 86400.0, paused: false, throttled: false })
            .insert_resource(Focus::Body(earth))
            .insert_resource(Selected::default())
            .insert_resource(RenderOrigin::default())
            .add_message::<Collided>()
            .add_message::<BodyAdded>()
            .add_message::<BodyRemoved>()
            .configure_sets(Update, (SimSet::Step, SimSet::Sync).chain())
            .add_systems(Startup, announce_bodies)
            .add_systems(
                Update,
                (step_physics, spawn_bodies, despawn_bodies).chain().in_set(SimSet::Step),
            );
    }
}

fn announce_bodies(sim: Res<SimState>, mut added: MessageWriter<BodyAdded>) {
    for b in &sim.system.bodies {
        added.write(BodyAdded(b.id));
    }
}

fn step_physics(
    time: Res<Time>,
    mut sim: ResMut<SimState>,
    mut warp: ResMut<TimeWarp>,
    mut focus: ResMut<Focus>,
    mut selected: ResMut<Selected>,
    mut collided: MessageWriter<Collided>,
    mut removed: MessageWriter<BodyRemoved>,
) {
    if warp.paused {
        warp.throttled = false;
        return;
    }
    let dt = time.delta_secs_f64().min(0.25) * warp.rate;
    if dt <= 0.0 {
        return;
    }
    let report = sim.system.step(dt);
    warp.throttled = report.throttled;
    for ev in report.collisions {
        if *focus == Focus::Body(ev.absorbed) {
            *focus = Focus::Body(ev.survivor);
        }
        if selected.0 == Some(ev.absorbed) {
            selected.0 = Some(ev.survivor);
        }
        collided.write(Collided(ev));
    }
    for id in report.removed {
        removed.write(BodyRemoved(id));
    }
}

fn spawn_bodies(
    mut commands: Commands,
    mut added: MessageReader<BodyAdded>,
    mut sim: ResMut<SimState>,
    mut meshes: ResMut<Assets<Mesh>>,
    mut materials: ResMut<Assets<StandardMaterial>>,
    mut unit_sphere: Local<Option<Handle<Mesh>>>,
) {
    let mesh = unit_sphere
        .get_or_insert_with(|| meshes.add(Sphere::new(1.0).mesh().uv(48, 24)))
        .clone();
    for BodyAdded(id) in added.read() {
        if sim.entities.contains_key(id) {
            continue;
        }
        let Some(body) = sim.system.get(*id) else { continue };
        let name = Name::new(body.name.clone());
        let visual = placeholder_visual(body, &mesh, &mut materials);
        let e = commands
            .spawn((BodyLink(*id), Transform::default(), Visibility::default(), name, visual))
            .id();
        sim.entities.insert(*id, e);
    }
}

// ---- PLACEHOLDER VISUAL: a later render task replaces this function. ----
/// Builds the temporary look of a body: a unit UV sphere (scaled via `Transform.scale`).
fn placeholder_visual(
    body: &physics::Body,
    mesh: &Handle<Mesh>,
    materials: &mut Assets<StandardMaterial>,
) -> (Mesh3d, MeshMaterial3d<StandardMaterial>) {
    let material = if body.is_star() {
        StandardMaterial {
            base_color: Color::linear_rgb(40.0, 36.0, 28.0),
            emissive: LinearRgba::rgb(40.0, 36.0, 28.0),
            unlit: true,
            ..default()
        }
    } else {
        let c = body.visual.palette.first().copied().unwrap_or([0.5, 0.5, 0.5]);
        StandardMaterial { base_color: Color::srgb(c[0], c[1], c[2]), ..default() }
    };
    (Mesh3d(mesh.clone()), MeshMaterial3d(materials.add(material)))
}

fn despawn_bodies(
    mut commands: Commands,
    mut removed: MessageReader<BodyRemoved>,
    mut sim: ResMut<SimState>,
) {
    for BodyRemoved(id) in removed.read() {
        if let Some(e) = sim.entities.remove(id)
            && let Ok(mut ec) = commands.get_entity(e)
        {
            ec.despawn();
        }
    }
}
