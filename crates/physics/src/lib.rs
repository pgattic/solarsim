//! Pure N-body physics core. SI units (m, kg, s), f64 everywhere. No Bevy dependency.

pub mod body;
pub mod collision;
pub mod integrator;
pub mod kepler;
pub mod presets;

pub use body::{Body, BodyId, BodyKind};
pub use collision::CollisionEvent;
pub use glam::DVec3;

/// Gravitational constant, m^3 kg^-1 s^-2.
pub const G: f64 = 6.674_30e-11;
pub const AU: f64 = 1.495_978_707e11;
pub const DAY: f64 = 86_400.0;
pub const YEAR: f64 = 365.256_363 * DAY;
pub const SOLAR_MASS: f64 = 1.988_47e30;
pub const SOLAR_RADIUS: f64 = 6.957e8;
pub const SOLAR_LUMINOSITY: f64 = 3.828e26;
pub const SOLAR_TEMP_K: f64 = 5772.0;

/// Integrator tuning.
#[derive(Clone, Copy, Debug)]
pub struct StepConfig {
    /// Accuracy factor for adaptive dt (dt = eta * min dynamical time). ~0.01.
    pub eta: f64,
    /// Max substeps per `System::step` call; if hit, remaining time is dropped
    /// and `StepReport::throttled` is set (app reduces warp).
    pub max_substeps: u32,
}

impl Default for StepConfig {
    fn default() -> Self {
        Self { eta: 0.01, max_substeps: 4000 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct StepReport {
    pub substeps: u32,
    /// Simulated time actually advanced (may be < requested when throttled).
    pub advanced_s: f64,
    pub throttled: bool,
    pub collisions: Vec<CollisionEvent>,
    /// Ids removed by merges this step (the survivor keeps its id).
    pub removed: Vec<BodyId>,
}

/// The whole simulated system. Cheap to clone (used for trajectory prediction).
#[derive(Clone, Debug, Default)]
pub struct System {
    pub bodies: Vec<Body>,
    pub time_s: f64,
    pub config: StepConfig,
    next_id: u64,
}

impl System {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a body, assigning a fresh id (any id on the input is overwritten). Returns the id.
    pub fn add(&mut self, mut body: Body) -> BodyId {
        body.id = BodyId(self.next_id);
        self.next_id += 1;
        let id = body.id;
        self.bodies.push(body);
        id
    }

    pub fn remove(&mut self, id: BodyId) -> Option<Body> {
        let i = self.index_of(id)?;
        Some(self.bodies.remove(i))
    }

    pub fn index_of(&self, id: BodyId) -> Option<usize> {
        self.bodies.iter().position(|b| b.id == id)
    }

    pub fn get(&self, id: BodyId) -> Option<&Body> {
        self.bodies.iter().find(|b| b.id == id)
    }

    pub fn get_mut(&mut self, id: BodyId) -> Option<&mut Body> {
        self.bodies.iter_mut().find(|b| b.id == id)
    }

    /// Advance by `dt` seconds using adaptive Yoshida-4 substeps with collision handling.
    pub fn step(&mut self, dt: f64) -> StepReport {
        integrator::step(self, dt)
    }

    /// Total energy (kinetic + potential), J. For tests/diagnostics.
    pub fn total_energy(&self) -> f64 {
        integrator::total_energy(&self.bodies)
    }

    pub fn total_momentum(&self) -> DVec3 {
        self.bodies.iter().map(|b| b.vel * b.mass).sum()
    }

    /// Body whose gravity dominates at `pos` (see kepler::dominant_attractor).
    pub fn dominant_attractor(&self, pos: DVec3, exclude: Option<BodyId>) -> Option<BodyId> {
        kepler::dominant_attractor(&self.bodies, pos, exclude)
    }

    /// Reference frame (body or binary barycentre) at `pos` (see kepler::reference_frame).
    pub fn reference_frame(&self, pos: DVec3, exclude: Option<BodyId>) -> Option<kepler::Frame> {
        kepler::reference_frame(&self.bodies, pos, exclude)
    }
}
