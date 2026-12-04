//! Command-line flags: `--screenshot <path> --frames N --focus <BodyName> --select <BodyName> --warp <rate>` (+ debug aids below).
use crate::sim::{BodyAdded, Focus, SimState, TimeWarp};
use physics::DVec3;
use bevy::{
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
};

#[derive(Resource, Default, Debug)]
struct Cli {
    screenshot: Option<String>,
    frames: u32,
    /// --demo-collision: shoot 0.35 s (real time) after the impact instead of at a frame count.
    demo: bool,
}

pub struct CliPlugin;

impl Plugin for CliPlugin {
    fn build(&self, app: &mut App) {
        let mut cli = Cli { frames: 120, ..default() };
        let mut focus_name = None;
        let mut select_name: Option<String> = None;
        let mut warp = None;
        let mut distance = None;
        let mut start_time = None;
        let mut demo = false;
        let mut sunside = None;
        let mut preset: Option<String> = None;
        let mut args = std::env::args().skip(1);
        while let Some(a) = args.next() {
            match a.as_str() {
                "--screenshot" => cli.screenshot = args.next(),
                "--frames" => cli.frames = args.next().and_then(|v| v.parse().ok()).unwrap_or(120),
                "--focus" => focus_name = args.next(),
                "--select" => select_name = args.next(),
                "--warp" => warp = args.next().and_then(|v| v.parse::<f64>().ok()),
                "--distance" => distance = args.next().and_then(|v| v.parse::<f64>().ok()),
                "--time" => start_time = args.next().and_then(|v| v.parse::<f64>().ok()),
                "--preset" => preset = args.next(),
                "--demo-collision" => demo = true,
                "--sunside" => sunside = args.next().and_then(|v| v.parse::<f32>().ok()),
                other => warn!("unknown argument {other}"),
            }
        }
        // Requires SimPlugin to be registered first.
        match preset.as_deref() {
            Some("binary") => app.world_mut().resource_mut::<SimState>().system = physics::presets::binary_star(),
            Some("solar") | None => {}
            Some(o) => warn!("--preset: unknown preset {o}"),
        }
        if preset.is_some() && focus_name.is_none() {
            let sys = &app.world().resource::<SimState>().system;
            focus_name = sys.bodies.iter().max_by(|a, b| a.mass.total_cmp(&b.mass)).map(|b| b.name.clone());
        }
        if let Some(name) = select_name {
            let id = app.world().resource::<SimState>().system.bodies.iter()
                .find(|b| b.name.eq_ignore_ascii_case(&name)).map(|b| b.id);
            match id {
                Some(id) => app.world_mut().resource_mut::<crate::sim::Selected>().0 = Some(id),
                None => warn!("--select: no body named {name}"),
            }
        }
        if let Some(name) = focus_name {
            let id = app
                .world()
                .resource::<SimState>()
                .system
                .bodies
                .iter()
                .find(|b| b.name.eq_ignore_ascii_case(&name))
                .map(|b| b.id);
            match id {
                Some(id) => *app.world_mut().resource_mut::<Focus>() = Focus::Body(id),
                None => warn!("--focus: no body named {name}"),
            }
        }
        if let Some(rate) = warp {
            app.world_mut().resource_mut::<TimeWarp>().rate = rate;
        }
        if let Some(d) = distance {
            // Applied after the camera's own focus-change retarget on the first frames.
            app.add_systems(Update, move |mut cam: ResMut<crate::camera::OrbitCam>, mut n: Local<u32>| {
                *n += 1;
                if *n == 3 {
                    cam.distance_m = d;
                    cam.target_distance_m = d;
                }
            });
        }
        // Debug aid: pre-step the simulation by `--time` seconds before the first frame.
        if let Some(total) = start_time {
            let mut sim = app.world_mut().resource_mut::<SimState>();
            let mut left = total;
            while left > 0.0 {
                let dt = left.min(600.0);
                sim.system.step(dt);
                left -= dt;
            }
        }
        if demo {
            app.world_mut().resource_mut::<TimeWarp>().rate = 1.0;
            let earth = app
                .world()
                .resource::<SimState>()
                .system
                .bodies
                .iter()
                .find(|b| b.name == "Earth")
                .map(|b| b.id);
            if let Some(id) = earth {
                *app.world_mut().resource_mut::<Focus>() = Focus::Body(id);
            }
            // Wait until every render pipeline (planet/atmosphere shaders etc.) has compiled, then
            // let the viewer see Earth for a moment before the impactor appears. Otherwise Earth
            // pops in at the same moment as the impact.
            app.init_resource::<PipelinesReady>();
            app.sub_app_mut(bevy::render::RenderApp)
                .add_systems(bevy::render::ExtractSchedule, update_pipelines_ready);
            app.add_systems(Update, move |mut sim: ResMut<SimState>,
                                          mut added: MessageWriter<BodyAdded>,
                                          ready: Res<PipelinesReady>,
                                          time: Res<Time<Real>>,
                                          mut ready_since: Local<Option<f32>>,
                                          mut done: Local<bool>,
                                          cam: Query<&Transform, With<Camera3d>>,
                                          mut warp: ResMut<TimeWarp>,
                                          mut selected: ResMut<crate::sim::Selected>,
                                          mut orbit: ResMut<crate::camera::OrbitCam>| {
                if *done {
                    return;
                }
                // Frame Earth plus the incoming body; keep re-asserting until the spawn because the
                // camera retargets its distance on the initial focus change.
                orbit.target_distance_m = DEMO_CAM_DIST_M;
                if !ready.0 {
                    *ready_since = None;
                    return;
                }
                let since = *ready_since.get_or_insert(time.elapsed_secs());
                if time.elapsed_secs() - since < DEMO_SETTLE_S {
                    return;
                }
                *done = true;
                let Some(earth) = sim.system.bodies.iter().find(|b| b.name == "Earth").cloned() else { return };
                // Come in from the right-hand side of the screen (camera's right vector mapped to
                // the physics frame), starting ~6 Earth radii out, aimed straight at Earth. The
                // relative velocity is radial, so Earth's gravity only speeds it up — it still hits.
                let dir = cam
                    .single()
                    .map(|t| crate::coords::from_render(*t.right()).normalize())
                    .unwrap_or(DVec3::X);
                let speed = 12.0e3;
                let gap = DEMO_START_GAP_M;
                warp.rate = DEMO_WARP;
                warp.paused = false;
                let mut b = physics::Body::new(
                    "Impactor",
                    physics::BodyKind::Rocky,
                    7.342e22,
                    1.7374e6,
                    earth.pos + dir * gap,
                    earth.vel - dir * speed,
                );
                b.color_seed = 7;
                let id = sim.system.add(b);
                added.write(BodyAdded(id));
                // Selected => its predicted path (ending in a red collision X) is drawn.
                selected.0 = Some(id);
            });
        }
        // Debug aid: put the camera on the Sun side of the focus body (`--sunside <yaw offset deg>`).
        if let Some(off) = sunside {
            app.add_systems(
                Update,
                move |mut cam: ResMut<crate::camera::OrbitCam>,
                      sim: Res<SimState>,
                      focus: Res<Focus>,
                      mut n: Local<u32>| {
                    *n += 1;
                    if *n != 4 {
                        return;
                    }
                    let Focus::Body(id) = *focus else { return };
                    let (Some(f), Some(s)) = (
                        sim.system.get(id),
                        sim.system.bodies.iter().find(|b| b.is_star()),
                    ) else {
                        return;
                    };
                    let d = (s.pos - f.pos).normalize();
                    let r = Vec3::new(d.x as f32, d.z as f32, -d.y as f32);
                    cam.yaw = r.x.atan2(r.z) + off.to_radians();
                    cam.pitch = r.y.asin();
                },
            );
        }
        if cli.screenshot.is_some() {
            app.add_systems(Update, screenshot_flow);
        }
        cli.demo = demo;
        app.insert_resource(cli);
    }
}

#[derive(Default)]
struct Flow {
    frame: u32,
    taken_at: Option<u32>,
}

fn screenshot_flow(
    mut commands: Commands,
    cli: Res<Cli>,
    mut flow: Local<Flow>,
    mut exit: MessageWriter<AppExit>,
    time: Res<Time<Real>>,
    mut collided: MessageReader<crate::sim::Collided>,
    mut impact_at: Local<Option<f32>>,
) {
    flow.frame += 1;
    if collided.read().next().is_some() && impact_at.is_none() {
        *impact_at = Some(time.elapsed_secs());
    }
    let ready = if cli.demo {
        impact_at.is_some_and(|t| time.elapsed_secs() - t >= 0.35)
    } else {
        flow.frame >= cli.frames
    };
    match flow.taken_at {
        None if ready => {
            if let Some(path) = &cli.screenshot {
                commands.spawn(Screenshot::primary_window()).observe(save_to_disk(path.clone()));
            }
            flow.taken_at = Some(flow.frame);
        }
        // Give the async capture/save time to finish before exiting.
        Some(t) if flow.frame >= t + 30 => {
            exit.write(AppExit::Success);
        }
        _ => {}
    }
}

/// Seconds of continuous "all pipelines compiled" before the demo impactor is spawned.
const DEMO_SETTLE_S: f32 = 1.5;
/// Demo impactor start distance from Earth's centre (~6 Earth radii), metres.
const DEMO_START_GAP_M: f64 = 4.0e7;
/// Sim warp during the demo approach (~5 s real time to impact).
const DEMO_WARP: f64 = 600.0;
/// Camera distance from Earth during the demo, metres.
const DEMO_CAM_DIST_M: f64 = 1.1e8;

/// True once the render world has no pipelines left to compile (pattern from Bevy's
/// `showcase/loading_screen.rs` example).
#[derive(Resource, Default)]
struct PipelinesReady(bool);

fn update_pipelines_ready(
    mut main_world: ResMut<bevy::render::MainWorld>,
    pipelines: Res<bevy::render::render_resource::PipelineCache>,
) {
    if let Some(mut r) = main_world.get_resource_mut::<PipelinesReady>() {
        r.0 = pipelines.waiting_pipelines().count() == 0;
    }
}
