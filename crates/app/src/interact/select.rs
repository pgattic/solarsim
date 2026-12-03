//! Selection, focus-by-click, body dragging, highlight ring and name labels.
use super::{AutoPaused, Gesture, InteractSet};
use crate::camera::CameraInputBlocked;
use crate::coords::{from_render, to_render};
use crate::render::UnitSphere;
use crate::sim::{BodyLink, BodyRemoved, Focus, RenderOrigin, Selected, SimSet, SimState, TimeWarp};
use bevy::prelude::*;
use physics::BodyId;

/// Pixels of movement that turn a click into a drag.
const DRAG_PX: f32 = 4.0;
/// Screen-space pick radius for tiny bodies.
const PICK_PX: f32 = 12.0;
const DOUBLE_CLICK_S: f64 = 0.35;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum PressKind {
    Click,
    Drag,
}

/// Click vs drag classification from press/current cursor positions.
pub fn classify(press: Vec2, now: Vec2) -> PressKind {
    if press.distance(now) < DRAG_PX { PressKind::Click } else { PressKind::Drag }
}

/// Closest candidate (id, screen position) within `radius` px of the cursor.
pub fn pick_screen(cursor: Vec2, candidates: &[(BodyId, Vec2)], radius: f32) -> Option<BodyId> {
    candidates
        .iter()
        .map(|(id, p)| (*id, p.distance(cursor)))
        .filter(|(_, d)| *d <= radius)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(id, _)| id)
}

#[derive(bevy::ecs::system::SystemParam)]
struct Pick<'w, 's> {
    ray_cast: MeshRayCast<'w, 's>,
    sphere: Res<'w, UnitSphere>,
    meshes: Query<'w, 's, &'static Mesh3d>,
    parents: Query<'w, 's, &'static ChildOf>,
    links: Query<'w, 's, &'static BodyLink>,
}

#[derive(bevy::ecs::system::SystemParam)]
struct Pause<'w> {
    gesture: ResMut<'w, Gesture>,
    warp: ResMut<'w, TimeWarp>,
    auto: ResMut<'w, AutoPaused>,
}

#[derive(Component)]
struct SelLabel(bool); // true = selected label, false = focus label

#[derive(Default)]
struct PressState {
    active: bool,
    pos: Vec2,
    body: Option<BodyId>,
    /// Body was already selected when pressed (so a drag moves it).
    moving_ok: bool,
    dragging: bool,
    grab: Vec3,
    restore_focus: Option<BodyId>,
}

#[derive(Resource, Default)]
struct Hover(Option<BodyId>);

pub struct SelectPlugin;

impl Plugin for SelectPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(MeshPickingPlugin)
            .init_resource::<Hover>()
            .add_systems(Startup, spawn_labels)
            .add_systems(
                Update,
                (interact, keys, highlight, ambient_labels)
                    .chain()
                    .in_set(InteractSet)
                    .after(SimSet::Sync),
            );
    }
}

fn spawn_labels(mut commands: Commands) {
    for (sel, a) in [(true, 0.95), (false, 0.5)] {
        commands.spawn((
            SelLabel(sel),
            Text::new(""),
            TextFont { font_size: FontSize::Px(14.0), ..default() },
            TextColor(Color::srgba(0.4, 0.9, 1.0, a)),
            Node { position_type: PositionType::Absolute, ..default() },
            Visibility::Hidden,
            Pickable::IGNORE,
        ));
    }
}

fn body_ids_screen(
    sim: &SimState,
    origin: Vec3Origin,
    camera: &Camera,
    gt: &GlobalTransform,
) -> Vec<(BodyId, Vec2)> {
    sim.system
        .bodies
        .iter()
        .filter_map(|b| {
            let p = to_render(b.pos, origin.0);
            camera.world_to_viewport(gt, p).ok().map(|s| (b.id, s))
        })
        .collect()
}

struct Vec3Origin(physics::DVec3);

fn plane_hit(ray: Ray3d, origin: Vec3, normal: Vec3) -> Option<Vec3> {
    let d = ray.direction.dot(normal);
    if d.abs() < 1e-6 {
        return None;
    }
    let t = (origin - ray.origin).dot(normal) / d;
    (t > 0.0).then(|| ray.origin + *ray.direction * t)
}

#[allow(clippy::too_many_arguments)]
fn interact(
    time: Res<Time<Real>>,
    buttons: Res<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    window: Single<&Window>,
    cam: Single<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut pk: Pick,
    ui: Res<crate::ui::UiHasPointer>,
    origin: Res<RenderOrigin>,
    mut sim: ResMut<SimState>,
    mut selected: ResMut<Selected>,
    mut focus: ResMut<Focus>,
    mut blocked: ResMut<CameraInputBlocked>,
    mut ps: Pause,
    mut hover: ResMut<Hover>,
    mut st: Local<PressState>,
    mut last_click: Local<Option<(f64, BodyId)>>,
) {
    let Pause { gesture, warp, auto } = &mut ps;
    let Pick { ray_cast, sphere, meshes, parents, links } = &mut pk;
    let (camera, gt) = *cam;
    let ui_hot = ui.0;
    let cursor = window.cursor_position();

    // Hover / pick under the cursor.
    let pick = |cursor: Vec2, sim: &SimState, ray_cast: &mut MeshRayCast| -> Option<BodyId> {
        if let Ok(ray) = camera.viewport_to_world(gt, cursor) {
            let filter = |e: Entity| meshes.get(e).is_ok_and(|m| m.0 == sphere.0);
            let settings = MeshRayCastSettings::default().with_filter(&filter);
            if let Some((e, _)) = ray_cast.cast_ray(ray, &settings).first() {
                let mut cur = *e;
                loop {
                    if let Ok(l) = links.get(cur) {
                        return Some(l.0);
                    }
                    match parents.get(cur) {
                        Ok(p) => cur = p.parent(),
                        Err(_) => break,
                    }
                }
            }
        }
        pick_screen(cursor, &body_ids_screen(sim, Vec3Origin(origin.0), camera, gt), PICK_PX)
    };

    let idle = **gesture == Gesture::Idle || **gesture == Gesture::MovingBody;
    hover.0 = match cursor {
        Some(c) if idle && !ui_hot && !st.dragging => pick(c, &sim, ray_cast),
        _ => None,
    };

    // Press.
    if buttons.just_pressed(MouseButton::Left) && idle && !ui_hot && let Some(c) = cursor {
        let body = pick(c, &sim, ray_cast);
        let mut grab = Vec3::ZERO;
        if let Some(id) = body
            && let Some(b) = sim.system.get(id)
            && let Ok(ray) = camera.viewport_to_world(gt, c)
        {
            let bp = to_render(b.pos, origin.0);
            if let Some(h) = plane_hit(ray, bp, *gt.forward()) {
                grab = h - bp;
            }
        }
        *st = PressState {
            active: true,
            pos: c,
            body,
            moving_ok: body.is_some() && body == selected.0,
            dragging: false,
            grab,
            restore_focus: None,
        };
    }
    if st.active && st.body.is_some() {
        blocked.0 = true;
    }

    if st.active
        && buttons.pressed(MouseButton::Left)
        && let Some(c) = cursor
        && let Some(id) = st.body
    {
        if !st.dragging && st.moving_ok && classify(st.pos, c) == PressKind::Drag {
            st.dragging = true;
            **gesture = Gesture::MovingBody;
            if !warp.paused {
                warp.paused = true;
                auto.0 = true;
            }
            if *focus == Focus::Body(id)
                && let Some(b) = sim.system.get(id)
            {
                st.restore_focus = Some(id);
                *focus = Focus::Free(b.pos);
            }
        }
        if st.dragging {
            blocked.0 = true;
            let ctrl = keys.any_pressed([KeyCode::ControlLeft, KeyCode::ControlRight]);
            if let Some(b) = sim.system.get_mut(id)
                && let Ok(ray) = camera.viewport_to_world(gt, c)
            {
                let bp = to_render(b.pos, origin.0);
                let (normal, grab) = if ctrl {
                    (Vec3::Y, Vec3::new(st.grab.x, 0.0, st.grab.z))
                } else {
                    (*gt.forward(), st.grab)
                };
                if let Some(h) = plane_hit(ray, bp, normal) {
                    b.pos += from_render(h - grab - bp);
                }
            }
        }
    }

    // Release.
    if st.active && !buttons.pressed(MouseButton::Left) {
        if st.dragging {
            if let Some(id) = st.restore_focus {
                *focus = Focus::Body(id);
            }
            **gesture = Gesture::Idle;
            if auto.0 {
                auto.0 = false;
                warp.paused = false;
            }
        } else if let Some(c) = cursor
            && classify(st.pos, c) == PressKind::Click
        {
            let now = time.elapsed_secs_f64();
            match st.body {
                Some(id) => {
                    selected.0 = Some(id);
                    if last_click.is_some_and(|(t, b)| b == id && now - t < DOUBLE_CLICK_S) {
                        *focus = Focus::Body(id);
                        *last_click = None;
                    } else {
                        *last_click = Some((now, id));
                    }
                }
                None => {
                    selected.0 = None;
                    *last_click = None;
                }
            }
        }
        st.active = false;
        st.dragging = false;
    }
}

fn keys(
    keys: Res<ButtonInput<KeyCode>>,
    mut selected: ResMut<Selected>,
    mut focus: ResMut<Focus>,
    mut sim: ResMut<SimState>,
    mut removed: MessageWriter<BodyRemoved>,
    kb: Res<crate::ui::UiHasKeyboard>,
) {
    if kb.0 {
        return;
    }
    if keys.just_pressed(KeyCode::Escape) {
        selected.0 = None;
    }
    if keys.just_pressed(KeyCode::KeyF)
        && let Some(id) = selected.0
    {
        *focus = Focus::Body(id);
    }
    if (keys.just_pressed(KeyCode::Delete) || keys.just_pressed(KeyCode::Backspace))
        && let Some(id) = selected.0
    {
        if *focus == Focus::Body(id)
            && let Some(b) = sim.system.get(id)
        {
            *focus = Focus::Free(b.pos);
        }
        if sim.system.remove(id).is_some() {
            removed.write(BodyRemoved(id));
        }
        selected.0 = None;
    }
}

#[allow(clippy::too_many_arguments)]
fn highlight(
    mut gizmos: Gizmos,
    sim: Res<SimState>,
    origin: Res<RenderOrigin>,
    selected: Res<Selected>,
    focus: Res<Focus>,
    hover: Res<Hover>,
    roots: Query<&Transform, With<BodyLink>>,
    cam: Single<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut labels: Query<(&SelLabel, &mut Text, &mut Node, &mut Visibility)>,
) {
    let (camera, gt) = *cam;
    let cyan = |a: f32| Color::srgba(0.35, 0.9, 1.0, a);
    let focused = match *focus {
        Focus::Body(id) if Some(id) != selected.0 => Some(id),
        _ => None,
    };
    let info = |id: BodyId| {
        let b = sim.system.get(id)?;
        let e = sim.entities.get(&id)?;
        let r = roots.get(*e).map(|t| t.scale.x).unwrap_or(0.0);
        let p = to_render(b.pos, origin.0);
        let d = p.distance(gt.translation());
        // ~8 px minimum ring on screen (fov 45 deg).
        let per_px = 2.0 * (std::f32::consts::FRAC_PI_8).tan() * d / camera.logical_viewport_size()?.y.max(1.0);
        let ring = (r * 1.15).max(8.0 * per_px);
        let px = ring / per_px;
        Some((b.name.clone(), p, ring, px))
    };
    let ring = |p: Vec3, r: f32, a: f32, gizmos: &mut Gizmos| {
        gizmos.circle(Isometry3d::new(p, gt.rotation()), r, cyan(a));
    };
    if let Some(id) = hover.0
        && Some(id) != selected.0
        && let Some((_, p, r, _)) = info(id)
    {
        ring(p, r, 0.3, &mut gizmos);
    }
    let sel = selected.0.and_then(info);
    if let Some((_, p, r, _)) = &sel {
        ring(*p, *r, 0.8, &mut gizmos);
    }
    let foc = focused.and_then(info);
    for (tag, mut text, mut node, mut vis) in &mut labels {
        let data = if tag.0 { &sel } else { &foc };
        match data {
            Some((name, p, _, px)) => {
                if let Ok(s) = camera.world_to_viewport(gt, *p) {
                    if text.0 != *name {
                        text.0 = name.clone();
                    }
                    node.left = Val::Px(s.x + px + 6.0);
                    node.top = Val::Px(s.y - 8.0);
                    *vis = Visibility::Inherited;
                } else {
                    *vis = Visibility::Hidden;
                }
            }
            None => *vis = Visibility::Hidden,
        }
    }
}

/// Bodies at least this massive (kg) get an ambient label (Pluto and up, plus every star).
const LABEL_MIN_MASS: f64 = 1.0e22;
/// Ambient labels only appear while the body is this small on screen (px radius).
const LABEL_MAX_BODY_PX: f32 = 6.0;
const LABEL_ALPHA: f32 = 0.6;
const LABEL_FADE_PER_S: f32 = 6.0;
const LABEL_FONT_PX: f32 = 12.0;

/// Ambient name label for a major body.
#[derive(Component)]
struct BodyLabel(BodyId);

/// Subtle names for major bodies that are tiny on screen. Overlapping labels fade out, the
/// more massive body winning; selected/focused bodies keep their cyan label instead.
#[allow(clippy::too_many_arguments)]
fn ambient_labels(
    mut commands: Commands,
    time: Res<Time<Real>>,
    sim: Res<SimState>,
    origin: Res<RenderOrigin>,
    selected: Res<Selected>,
    focus: Res<Focus>,
    roots: Query<&Transform, With<BodyLink>>,
    cam: Single<(&Camera, &GlobalTransform), With<Camera3d>>,
    mut labels: Query<(Entity, &BodyLabel, &mut Text, &mut Node, &mut TextColor, &mut Visibility)>,
    mut alphas: Local<std::collections::HashMap<BodyId, f32>>,
) {
    let (camera, gt) = *cam;
    let Some(size) = camera.logical_viewport_size() else { return };
    let k = 2.0 * (std::f32::consts::FRAC_PI_8).tan() / size.y.max(1.0);
    let hot = |id: BodyId| selected.0 == Some(id) || *focus == Focus::Body(id);

    // Candidates: (mass, id, screen pos, body px radius).
    let mut cands: Vec<(f64, BodyId, Vec2, f32)> = Vec::new();
    for b in &sim.system.bodies {
        if (!b.is_star() && b.mass < LABEL_MIN_MASS) || hot(b.id) {
            continue;
        }
        let Some(e) = sim.entities.get(&b.id) else { continue };
        let r = roots.get(*e).map(|t| t.scale.x).unwrap_or(0.0);
        let p = to_render(b.pos, origin.0);
        let per_px = k * p.distance(gt.translation()).max(1e-6);
        let px = r / per_px;
        if px > LABEL_MAX_BODY_PX {
            continue;
        }
        if let Ok(s) = camera.world_to_viewport(gt, p)
            && s.x > -50.0
            && s.y > -50.0
            && s.x < size.x + 50.0
            && s.y < size.y + 50.0
        {
            cands.push((b.mass, b.id, s, px.max(1.5)));
        }
    }
    cands.sort_by(|a, b| b.0.total_cmp(&a.0));

    // Rectangles already claimed: the cyan labels' bodies first, then by descending mass.
    let rect = |s: Vec2, px: f32, name: &str| {
        let w = name.chars().count() as f32 * LABEL_FONT_PX * 0.58;
        Rect::new(s.x + px + 4.0, s.y - LABEL_FONT_PX * 0.6, s.x + px + 4.0 + w, s.y + LABEL_FONT_PX * 0.6)
    };
    let mut taken: Vec<Rect> = Vec::new();
    for id in [selected.0, if let Focus::Body(f) = *focus { Some(f) } else { None }].into_iter().flatten() {
        if let Some(b) = sim.system.get(id)
            && let Ok(s) = camera.world_to_viewport(gt, to_render(b.pos, origin.0))
        {
            taken.push(Rect::new(s.x - 12.0, s.y - 10.0, s.x + 12.0 + b.name.chars().count() as f32 * 9.0, s.y + 10.0));
        }
    }
    let mut want: std::collections::HashMap<BodyId, (Vec2, f32)> = std::collections::HashMap::new();
    for (_, id, s, px) in &cands {
        let Some(b) = sim.system.get(*id) else { continue };
        let r = rect(*s, *px, &b.name);
        if taken.iter().any(|t| !t.intersect(r).is_empty()) {
            continue;
        }
        taken.push(r.inflate(2.0));
        want.insert(*id, (*s, *px));
    }

    let dt = time.delta_secs();
    let mut seen = std::collections::HashSet::new();
    for (e, tag, mut text, mut node, mut color, mut vis) in &mut labels {
        let Some(b) = sim.system.get(tag.0) else {
            commands.entity(e).despawn();
            continue;
        };
        seen.insert(tag.0);
        let a = alphas.entry(tag.0).or_insert(0.0);
        let target = if want.contains_key(&tag.0) { LABEL_ALPHA } else { 0.0 };
        *a += (target - *a) * (1.0 - (-LABEL_FADE_PER_S * dt).exp());
        if let Some((s, px)) = want.get(&tag.0) {
            node.left = Val::Px(s.x + px + 4.0);
            node.top = Val::Px(s.y - LABEL_FONT_PX * 0.6);
            if text.0 != b.name {
                text.0 = b.name.clone();
            }
        }
        if *a < 0.01 {
            *vis = Visibility::Hidden;
        } else {
            *vis = Visibility::Inherited;
            color.0 = Color::srgba(0.82, 0.84, 0.88, *a);
        }
    }
    for (_, id, _, _) in &cands {
        if !seen.contains(id) && want.contains_key(id) {
            commands.spawn((
                BodyLabel(*id),
                Text::new(""),
                TextFont { font_size: FontSize::Px(LABEL_FONT_PX), ..default() },
                TextColor(Color::srgba(0.82, 0.84, 0.88, 0.0)),
                Node { position_type: PositionType::Absolute, ..default() },
                Visibility::Hidden,
                Pickable::IGNORE,
            ));
        }
    }
    alphas.retain(|id, _| sim.system.get(*id).is_some());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_vs_drag() {
        assert_eq!(classify(Vec2::ZERO, Vec2::new(2.0, 1.0)), PressKind::Click);
        assert_eq!(classify(Vec2::ZERO, Vec2::new(4.0, 1.0)), PressKind::Drag);
    }

    #[test]
    fn screen_pick_closest_within_radius() {
        let c = [(BodyId(1), Vec2::new(10.0, 0.0)), (BodyId(2), Vec2::new(5.0, 0.0)), (BodyId(3), Vec2::new(100.0, 0.0))];
        assert_eq!(pick_screen(Vec2::ZERO, &c, 12.0), Some(BodyId(2)));
        assert_eq!(pick_screen(Vec2::new(0.0, 50.0), &c, 12.0), None);
    }
}
