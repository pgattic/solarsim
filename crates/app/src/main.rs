//! solarsim — Bevy front-end. Shared types live in `sim.rs`; see CLAUDE.md for module ownership.
use bevy::{prelude::*, window::PresentMode};

mod camera;
mod cli;
mod coords;
mod interact;
mod render;
mod ui;
mod sim;

fn main() {
    // Headless-ish screenshot runs must not block on vsync (Wayland withholds frame callbacks
    // for windows the compositor isn't showing).
    let screenshot = std::env::args().any(|a| a == "--screenshot");
    App::new()
        .add_plugins(DefaultPlugins.set(WindowPlugin {
            primary_window: Some(Window {
                title: "solarsim".into(),
                present_mode: if screenshot { PresentMode::AutoNoVsync } else { PresentMode::AutoVsync },
                ..default()
            }),
            ..default()
        }))
        // Space is black: no ambient light.
        .insert_resource(GlobalAmbientLight::NONE)
        // CliPlugin must come after SimPlugin (it overrides Focus / TimeWarp).
        .add_plugins((sim::SimPlugin, coords::CoordsPlugin, camera::CameraPlugin, cli::CliPlugin))
        .add_plugins((render::RenderPlugin, interact::InteractPlugin, ui::UiPlugin))
        .run();
}
