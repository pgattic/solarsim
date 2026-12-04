//! egui front-end: HUD, inspector, placement palette, help overlay.
use crate::interact::velocity::{circularize, set_mass};
use crate::interact::{Gesture, InteractSet, PlaceKind, spawn};
use crate::camera::CameraInputBlocked;
use crate::sim::{BodyRemoved, Focus, Selected, SimState, TimeWarp};
use bevy::prelude::*;
use bevy_egui::{EguiContexts, EguiPlugin, EguiPrimaryContextPass, egui, input::EguiWantsInput};
use physics::{AU, BodyId, DAY, G, SOLAR_MASS, YEAR};

/// True when egui is using the pointer this frame; interaction systems must ignore clicks.
#[derive(Resource, Default)]
pub struct UiHasPointer(pub bool);

/// True when egui is capturing the keyboard (text editing); hotkeys must be ignored.
#[derive(Resource, Default)]
pub struct UiHasKeyboard(pub bool);

#[derive(Resource, Default)]
struct HelpOpen(bool);

pub struct UiPlugin;

impl Plugin for UiPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(EguiPlugin::default())
            .init_resource::<UiHasPointer>()
            .init_resource::<UiHasKeyboard>()
            .init_resource::<HelpOpen>()
            .add_systems(Update, update_ui_state.before(InteractSet))
            .add_systems(Update, block_camera.in_set(InteractSet))
            .add_systems(EguiPrimaryContextPass, draw_ui);
    }
}

fn update_ui_state(
    wants: Res<EguiWantsInput>,
    keys: Res<ButtonInput<KeyCode>>,
    mut ptr: ResMut<UiHasPointer>,
    mut kb: ResMut<UiHasKeyboard>,
    mut help: ResMut<HelpOpen>,
) {
    ptr.0 = wants.wants_any_pointer_input();
    kb.0 = wants.wants_any_keyboard_input();
    if !kb.0 && keys.just_pressed(KeyCode::KeyH) {
        help.0 = !help.0;
    }
}

fn block_camera(ptr: Res<UiHasPointer>, mut blocked: ResMut<CameraInputBlocked>) {
    if ptr.0 {
        blocked.0 = true;
    }
}

// ---------- pure helpers ----------

/// Days since 1970-01-01 -> (year, month, day), proleptic Gregorian.
fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Sim date for `time_s` seconds after 2000-01-01 12:00 TT, as "YYYY-MM-DD HH:MM".
pub fn format_date(time_s: f64) -> String {
    // 2000-01-01 12:00 is 10957.5 days after the Unix epoch.
    let minutes = (time_s / 60.0).floor() as i64 + 10_957 * 1440 + 720;
    let days = minutes.div_euclid(1440);
    let mod_min = minutes.rem_euclid(1440);
    let (y, m, d) = civil_from_days(days);
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}", mod_min / 60, mod_min % 60)
}

fn num(v: f64) -> String {
    if (v - v.round()).abs() < 0.05 { format!("{:.0}", v) } else { format!("{:.1}", v) }
}

/// Human-readable warp rate ("1 day/s", "10 days/s", "1.2 yr/s").
pub fn format_rate(rate: f64) -> String {
    let (v, unit, plural) = if rate >= YEAR {
        (rate / YEAR, "yr", false)
    } else if rate >= DAY {
        (rate / DAY, "day", true)
    } else if rate >= 3600.0 {
        (rate / 3600.0, "hr", false)
    } else if rate >= 60.0 {
        (rate / 60.0, "min", false)
    } else {
        (rate, "s", false)
    };
    let s = if plural && num(v) != "1" { "s" } else { "" };
    format!("{} {unit}{s}/s", num(v))
}

fn format_distance(m: f64) -> String {
    if m >= 0.01 * AU { format!("{:.3} AU", m / AU) } else { format!("{:.0} km", m / 1e3) }
}

fn format_period(s: f64) -> String {
    if s >= YEAR {
        format!("{:.2} yr", s / YEAR)
    } else if s >= DAY {
        format!("{:.2} d", s / DAY)
    } else {
        format!("{:.2} h", s / 3600.0)
    }
}

struct OrbitInfo {
    att_name: String,
    dist: f64,
    speed: f64,
    period: Option<f64>,
    ecc: f64,
}

fn orbit_info(sim: &SimState, id: BodyId) -> Option<OrbitInfo> {
    let b = sim.system.get(id)?;
    let f = sim.system.reference_frame(b.pos, Some(id))?;
    let (cp, cv, cm) = crate::interact::velocity::orbit_centre(&f, b, &sim.system.bodies);
    let r = b.pos - cp;
    let v = b.vel - cv;
    let mu = G * (cm + b.mass);
    let name_of = |m: &BodyId| sim.system.get(*m).map_or("?".to_string(), |o| o.name.clone());
    let names = f.members.iter().map(name_of).collect::<Vec<_>>().join(" + ");
    let att_name = if f.contains(id) {
        let partner = f.members.iter().find(|m| **m != id).map(name_of).unwrap_or_default();
        format!("{partner} (binary: {names})")
    } else if f.members.len() > 1 {
        format!("{names} barycentre")
    } else {
        names
    };
    let dist = r.length();
    let eps = 0.5 * v.length_squared() - mu / dist.max(1.0);
    let period = (eps < 0.0).then(|| {
        let sma = -mu / (2.0 * eps);
        std::f64::consts::TAU * (sma * sma * sma / mu).sqrt()
    });
    let evec = (r * (v.length_squared() - mu / dist.max(1.0)) - v * r.dot(v)) / mu;
    Some(OrbitInfo { att_name, dist, speed: v.length(), period, ecc: evec.length() })
}

fn mass_text(m: f64) -> String {
    let big = if m >= 0.1 * SOLAR_MASS {
        format!("{:.3} M_sun", m / SOLAR_MASS)
    } else if m >= 0.1 * 1.89813e27 {
        format!("{:.3} M_jup", m / 1.89813e27)
    } else {
        format!("{:.3} M_earth", m / 5.9722e24)
    };
    format!("{m:.3e} kg ({big})")
}

// ---------- drawing ----------

fn panel_frame() -> egui::Frame {
    egui::Frame::new()
        .fill(egui::Color32::from_rgba_unmultiplied(12, 14, 20, 200))
        .corner_radius(6.0)
        .inner_margin(egui::Margin::same(10))
        .stroke(egui::Stroke::new(1.0, egui::Color32::from_rgba_unmultiplied(120, 130, 160, 70)))
}

#[allow(clippy::too_many_arguments)]
fn draw_ui(
    mut contexts: EguiContexts,
    mut sim: ResMut<SimState>,
    mut selected: ResMut<Selected>,
    mut focus: ResMut<Focus>,
    mut gesture: ResMut<Gesture>,
    mut removed: MessageWriter<BodyRemoved>,
    warp: Res<TimeWarp>,
    mut help: ResMut<HelpOpen>,
) -> Result {
    let ctx = contexts.ctx_mut()?;
    let dim = egui::Color32::from_gray(150);

    // (a) HUD
    egui::Area::new("hud".into()).anchor(egui::Align2::LEFT_TOP, [12.0, 12.0]).show(ctx, |ui| {
        panel_frame().show(ui, |ui| {
            ui.label(egui::RichText::new(format_date(sim.system.time_s)).monospace().size(18.0));
            ui.horizontal(|ui| {
                ui.label(format_rate(warp.rate));
                if warp.paused {
                    ui.colored_label(egui::Color32::from_rgb(255, 200, 60), "PAUSED");
                }
                if warp.throttled {
                    ui.colored_label(egui::Color32::from_rgb(255, 110, 80), "THROTTLED");
                }
            });
            let name = match *focus {
                Focus::Body(id) => sim.system.get(id).map_or("?".to_string(), |b| b.name.clone()),
                Focus::Free(_) => "free".to_string(),
            };
            ui.colored_label(dim, format!("Focus: {name}"));
            ui.colored_label(dim, "H: help");
        });
    });

    // (b) inspector
    if let Some(id) = selected.0
        && sim.system.get(id).is_some()
    {
        let info = orbit_info(&sim, id);
        let mut action = None;
        egui::Area::new("inspector".into()).anchor(egui::Align2::RIGHT_TOP, [-12.0, 12.0]).show(ctx, |ui| {
            panel_frame().show(ui, |ui| {
                ui.set_width(270.0);
                let Some(b) = sim.system.get_mut(id) else { return };
                ui.text_edit_singleline(&mut b.name);
                let kind = match b.kind {
                    physics::BodyKind::Star { .. } => "Star",
                    physics::BodyKind::Rocky => "Rocky",
                    physics::BodyKind::GasGiant => "Gas giant",
                    physics::BodyKind::Icy => "Icy",
                };
                ui.colored_label(dim, kind);
                ui.separator();
                ui.label(mass_text(b.mass));
                let mut m = b.mass;
                if ui
                    .add(egui::Slider::new(&mut m, 1.0e10..=1.0e32).logarithmic(true).text("mass").custom_formatter(|v, _| format!("{v:.2e}")))
                    .changed()
                {
                    set_mass(b, m);
                }
                let mut km = b.radius / 1e3;
                let speed = km.max(1.0) * 0.01;
                ui.horizontal(|ui| {
                    ui.label("radius");
                    if ui.add(egui::DragValue::new(&mut km).speed(speed).range(0.001..=1.0e8).suffix(" km")).changed() {
                        b.radius = km * 1e3;
                    }
                });
                ui.separator();
                if let Some(i) = &info {
                    egui::Grid::new("orbit").num_columns(2).show(ui, |ui| {
                        ui.colored_label(dim, "around");
                        ui.label(&i.att_name);
                        ui.end_row();
                        ui.colored_label(dim, "speed");
                        ui.label(format!("{:.3} km/s", i.speed / 1e3));
                        ui.end_row();
                        ui.colored_label(dim, "distance");
                        ui.label(format_distance(i.dist));
                        ui.end_row();
                        ui.colored_label(dim, "period");
                        ui.label(i.period.map_or("unbound".to_string(), format_period));
                        ui.end_row();
                        ui.colored_label(dim, "eccentricity");
                        ui.label(format!("{:.4}", i.ecc));
                        ui.end_row();
                    });
                    ui.separator();
                }
                ui.horizontal(|ui| {
                    if ui.button("Circularize").clicked() {
                        action = Some(0);
                    }
                    if ui.button("Focus").clicked() {
                        action = Some(1);
                    }
                    if ui.button("Delete").clicked() {
                        action = Some(2);
                    }
                });
            });
        });
        match action {
            Some(0) => circularize(&mut sim, id),
            Some(1) => *focus = Focus::Body(id),
            Some(2) => {
                if let Some(b) = sim.system.remove(id) {
                    if *focus == Focus::Body(id) {
                        *focus = Focus::Free(b.pos);
                    }
                    removed.write(BodyRemoved(id));
                }
                selected.0 = None;
            }
            _ => {}
        }
    }

    // (c) placement palette
    if let Gesture::Placing(cur) = *gesture {
        egui::Area::new("palette".into()).anchor(egui::Align2::CENTER_BOTTOM, [0.0, -16.0]).show(ctx, |ui| {
            panel_frame().show(ui, |ui| {
                ui.horizontal(|ui| {
                    for (i, k) in
                        [PlaceKind::Star, PlaceKind::GasGiant, PlaceKind::Rocky, PlaceKind::Moon, PlaceKind::Asteroid].into_iter().enumerate()
                    {
                        if ui.selectable_label(cur == k, format!("{} {}", i + 1, spawn::kind_label(k))).clicked() {
                            *gesture = Gesture::Placing(k);
                        }
                    }
                });
                ui.colored_label(dim, "Click to place, drag to slingshot. N/Esc to exit.");
            });
        });
    }

    // (d) help
    if help.0 {
        egui::Window::new("Controls").open(&mut help.0).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).collapsible(false).resizable(false).show(ctx, |ui| {
            egui::Grid::new("help").num_columns(2).spacing([20.0, 4.0]).show(ui, |ui| {
                for (k, d) in HELP {
                    ui.monospace(*k);
                    ui.label(*d);
                    ui.end_row();
                }
            });
        });
    }
    Ok(())
}

const HELP: &[(&str, &str)] = &[
    ("LMB / RMB drag", "orbit camera"),
    ("MMB / Shift+drag", "pan"),
    ("Scroll", "zoom"),
    ("Tab", "cycle focus"),
    ("Click / double-click", "select / focus body"),
    ("F, Esc, Del", "focus selected, deselect, delete"),
    ("Drag body", "move (Ctrl = ecliptic plane)"),
    ("Drag arrow tip", "set velocity (Ctrl = ecliptic)"),
    ("C", "circularize orbit"),
    ("+ / -", "mass x1.5 / ÷1.5"),
    ("N, 1-5", "place bodies, choose kind"),
    ("Space", "pause"),
    (", / .", "slower / faster time"),
    ("T", "toggle trail frame"),
    ("Ctrl+R / Ctrl+B", "solar system / binary star preset"),
    ("H", "toggle this help"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_formatting() {
        assert_eq!(format_rate(1.0), "1 s/s");
        assert_eq!(format_rate(86_400.0), "1 day/s");
        assert_eq!(format_rate(864_000.0), "10 days/s");
        assert_eq!(format_rate(1.2 * YEAR), "1.2 yr/s");
        assert_eq!(format_rate(3600.0), "1 hr/s");
    }

    #[test]
    fn date_formatting() {
        assert_eq!(format_date(0.0), "2000-01-01 12:00");
        assert_eq!(format_date(DAY * 0.5), "2000-01-02 00:00");
        assert_eq!(format_date(DAY * 59.0), "2000-02-29 12:00"); // 2000 is a leap year
        assert_eq!(format_date(-DAY * 0.5), "2000-01-01 00:00");
    }

    #[test]
    fn kepler_unused_guard() {
        // circular orbit has ~zero eccentricity via the same math as `orbit_info`.
        let r = physics::DVec3::new(AU, 0.0, 0.0);
        let v = physics::kepler::circular_velocity(r, SOLAR_MASS, 0.0);
        let mu = G * SOLAR_MASS;
        let e = (r * (v.length_squared() - mu / r.length()) - v * r.dot(v)) / mu;
        assert!(e.length() < 1e-9);
    }
}
