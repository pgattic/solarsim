# solarsim — agent guide

N-body solar system simulator. Rust workspace, Bevy **0.20.1**, Nix flake dev shell.

## Build (always inside the flake; NEVER `nix build`)
- Check: `nix develop -c cargo check --features dev -p solarsim`
- Physics tests (fast, no Bevy): `nix develop -c cargo test -p physics`
- Lint: `nix develop -c cargo clippy --workspace --features dev`
- Run: `nix develop -c cargo run --features dev`
- Screenshot (once implemented): `nix develop -c cargo run --features dev -- --screenshot shots/x.png --frames 120 [--focus Earth] [--warp 1000]`
- Prefer `cargo check` over `cargo build`; first build is slow, incremental should be seconds.
- Do NOT change `Cargo.toml` profiles, `.cargo/config.toml`, `flake.nix`, or the Bevy feature set without being told to.

## Bevy 0.20 is newer than your training data — never guess APIs
Before using any Bevy API you are not 100% sure of:
1. `grep -rn "<Thing>" .reference/bevy/examples` (examples are ground truth for 0.20).
2. Then `.reference/bevy/crates/bevy_*/src` for signatures.
3. bevy_egui 0.43 source: `~/.cargo/registry/src/*/bevy_egui-0.43*/` (examples dir inside).
Notable 0.20-isms: events are `Message` (`#[derive(Message)]`, `MessageReader/MessageWriter`, `app.add_message::<T>()`); observers use `On<...>`; `Camera3d` + components (no bundles); `Mesh3d`, `MeshMaterial3d`.

## Layout & ownership
- `crates/physics` — pure Rust, no Bevy. SI units, f64, `glam::DVec3`. All physics lives here; the app never integrates motion itself.
- `crates/app/src/sim.rs` — SHARED TYPES (`SimState`, `BodyLink`, `TimeWarp`, `Focus`, `Selected`, `RenderOrigin`, messages `Collided`, `BodyAdded`, `BodyRemoved`). Don't rename/remove; add fields only if your task says so.
- `coords.rs` — floating origin. Always convert with `coords::to_render(world, origin.0)` / `coords::from_render`. `METERS_PER_UNIT = 1e6`.
- `camera.rs`, `render/*`, `interact/*`, `ui.rs` — each task owns specific files; only touch files your task lists (plus `main.rs` plugin registration lines).
- Shaders: `crates/app/assets/shaders/*.wesl` (Bevy 0.20 uses WESL: `import` syntax; avoid `^` inside call args). After editing a shader, screenshot runs need `--frames 1200+` (pipeline compile is slow).

## Conventions
- Physics frame: ecliptic = XY, +Z = north. Bevy frame: Y-up. Mapping physics (x,y,z) → render (x, z, -y).
- Render scale of a body = max(true radius, inflation) — collisions always use true radius.
- Lighting is physically based: star PointLight lumens = L_W·93 / METERS_PER_UNIT²; exposure follows illuminance at focus. Don't "fix" brightness with fudge factors; adjust exposure instead.
- Keep code warning-free under clippy. Small focused plugins: one `Plugin` per file, registered in `main.rs`.
- When done, reply with a ≤150-word summary (what changed, anything uncertain). Don't paste code.
