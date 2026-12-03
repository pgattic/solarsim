# solarsim

A real-scale N-body solar system simulator written in Rust with Bevy 0.20.

The physics core works in SI units (metres, kilograms, seconds) using f64. It integrates with a 4th-order Yoshida symplectic integrator using adaptive global substeps, and handles collisions with swept-sphere detection and perfectly inelastic merging. The built-in presets are a J2000 Solar System and a binary star. Rendering is physically based: each star's luminosity becomes a PointLight in lumens, with blackbody colour, and auto-exposure follows the real illuminance at the focus. Eclipses are analytic, with umbra and penumbra shadows. Planets, atmospheres and rings are procedural. Distant bodies get a visibility inflation so they remain visible at scale.

## Getting started

Enter the dev shell, then run the dev build:

```sh
nix develop
cargo run --features dev
```

The `dev` feature enables dynamic linking and shader hot reload (`bevy/dynamic_linking`, `bevy/file_watcher`), which speeds up iteration.

For an optimised build:

```sh
cargo run --release
```

The flake provides only the dev shell (toolchain, clang, mold, pkg-config and runtime libraries). It has no `nix build` output, so build with `cargo` inside `nix develop`.

## Controls

| Input | Action |
| --- | --- |
| LMB / RMB drag | orbit camera |
| MMB / Shift+drag | pan |
| Scroll | zoom |
| Tab | cycle focus |
| Click / double-click | select / focus body |
| F, Esc, Del | focus selected, deselect, delete |
| Drag body | move (Ctrl = ecliptic plane) |
| Drag arrow tip | set velocity (Ctrl = ecliptic) |
| C | circularize orbit |
| + / - | mass x1.5 / ÷1.5 |
| N, 1-5 | place bodies, choose kind |
| Space | pause |
| , / . | slower / faster time |
| T | toggle trail frame |
| Ctrl+R / Ctrl+B | solar system / binary star preset |
| H | toggle this help |

## Command-line flags

Flags are parsed in `crates/app/src/cli.rs`. Unrecognised arguments produce a warning and are otherwise ignored.

| Flag | Argument | Effect |
| --- | --- | --- |
| `--screenshot` | `<path>` | Save the primary window to `<path>` |
| `--frames` | `N` (default 120) | Frame at which the screenshot is taken; the app exits about 30 frames later |
| `--focus` | `<BodyName>` | Focus the named body (case-insensitive) |
| `--warp` | `<rate>` (f64) | Set time warp rate |
| `--distance` | `<metres>` (f64) | Set camera distance |
| `--time` | `<seconds>` (f64) | Pre-step the simulation by this much simulated time before the first frame |
| `--demo-collision` | none | Set warp to 1 and launch a 15 km/s impactor at Earth, focusing Earth |
| `--sunside` | `<degrees>` (f32) | Place the camera on the Sun's side of the focus body, with this yaw offset |

Screenshot example:

```sh
nix develop -c cargo run --features dev -- --screenshot shots/x.png --frames 120 --focus Earth --warp 1000
```

Shaders are WESL and may need more frames before the first capture, because pipeline compilation is slow. Use `--frames 1200` or more after editing a shader.

## Project layout

```
crates/
  physics/          Pure Rust N-body core. No Bevy dependency.
    src/body.rs       Body, BodyId, BodyKind
    src/collision.rs  Swept-sphere collision detection and merging
    src/integrator.rs Yoshida-4 integrator, adaptive substeps
    src/kepler.rs     Orbital helpers (circular velocity, dominant attractor)
    src/presets.rs    Solar system and binary star presets
  app/              Bevy front-end (binary: solarsim)
    src/main.rs       Plugin registration
    src/sim.rs        Shared simulation resources, messages, time warp, focus
    src/coords.rs     Floating origin conversion (METERS_PER_UNIT = 1e6)
    src/camera.rs     Orbit camera
    src/render/       Lighting, planets, atmospheres, rings, skybox, trails
    src/interact/     Picking, selection, move, velocity aiming, placement
    src/ui.rs         egui HUD, inspector, placement palette, help overlay
    src/cli.rs        Command-line flags
    assets/shaders/   WESL shaders (*.wesl)
```

Conventions: the physics frame is ecliptic, with XY as the plane and +Z as north. Bevy is Y-up, and physics `(x, y, z)` maps to render `(x, z, -y)`. Physics owns all motion, and the app never integrates it directly.

## Tests

```sh
cargo test --workspace
```

The physics tests cover energy drift, the Kepler period, merge conservation, the absence of tunnelling through collisions, and one-year stability.

## Build speed

- Linking uses `clang` with `mold` (`.cargo/config.toml`). Both come from the dev shell.
- The dev profile sets `opt-level = 1` for the workspace and `opt-level = 3` for dependencies, with line-table debug info for dependencies.
- `--features dev` enables dynamic linking of Bevy.
- Release uses thin LTO and `codegen-units = 1`.
