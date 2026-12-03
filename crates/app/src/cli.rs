//! Command-line flags: `--screenshot <path> --frames N --focus <BodyName> --warp <rate>`.
use crate::sim::{Focus, SimState, TimeWarp};
use bevy::{
    prelude::*,
    render::view::screenshot::{Screenshot, save_to_disk},
};

#[derive(Resource, Default, Debug)]
struct Cli {
    screenshot: Option<String>,
    frames: u32,
}

pub struct CliPlugin;

impl Plugin for CliPlugin {
    fn build(&self, app: &mut App) {
        let mut cli = Cli { frames: 120, ..default() };
        let mut focus_name = None;
        let mut warp = None;
        let mut distance = None;
        let mut args = std::env::args().skip(1);
        while let Some(a) = args.next() {
            match a.as_str() {
                "--screenshot" => cli.screenshot = args.next(),
                "--frames" => cli.frames = args.next().and_then(|v| v.parse().ok()).unwrap_or(120),
                "--focus" => focus_name = args.next(),
                "--warp" => warp = args.next().and_then(|v| v.parse::<f64>().ok()),
                "--distance" => distance = args.next().and_then(|v| v.parse::<f64>().ok()),
                other => warn!("unknown argument {other}"),
            }
        }
        // Requires SimPlugin to be registered first.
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
        if cli.screenshot.is_some() {
            app.add_systems(Update, screenshot_flow);
        }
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
) {
    flow.frame += 1;
    match flow.taken_at {
        None if flow.frame >= cli.frames => {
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
