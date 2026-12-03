use glam::DVec3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct BodyId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum BodyKind {
    /// Emits light. luminosity in W, effective surface temperature in K.
    Star { temp_k: f64, luminosity_w: f64 },
    Rocky,
    GasGiant,
    Icy,
}

#[derive(Clone, Debug)]
pub struct Body {
    pub id: BodyId,
    pub name: String,
    pub kind: BodyKind,
    pub pos: DVec3,
    pub vel: DVec3,
    pub mass: f64,
    pub radius: f64,
    /// Seed for procedural appearance.
    pub color_seed: u32,
    /// Visual extras (not used by physics).
    pub visual: Visual,
}

/// Appearance hints used by the renderer. Physics ignores these.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Visual {
    /// Optional hand-tuned palette: up to 3 linear RGB colors. Empty = derive from seed.
    pub palette: Vec<[f32; 3]>,
    /// Atmosphere: (linear RGB scattering tint, thickness as fraction of radius). None = no atmosphere.
    pub atmosphere: Option<([f32; 3], f32)>,
    /// Ring system: (inner radius m, outer radius m). None = no rings.
    pub rings: Option<(f64, f64)>,
    /// Axial tilt in radians (relative to ecliptic normal +Z... see CLAUDE.md coordinate conventions).
    pub axial_tilt: f64,
    /// Sidereal rotation period, s (negative = retrograde). 0 = none.
    pub rotation_period_s: f64,
}

impl Body {
    pub fn new(name: impl Into<String>, kind: BodyKind, mass: f64, radius: f64, pos: DVec3, vel: DVec3) -> Self {
        Self {
            id: BodyId::default(),
            name: name.into(),
            kind,
            pos,
            vel,
            mass,
            radius,
            color_seed: 0,
            visual: Visual::default(),
        }
    }

    pub fn is_star(&self) -> bool {
        matches!(self.kind, BodyKind::Star { .. })
    }

    pub fn density(&self) -> f64 {
        self.mass / (4.0 / 3.0 * std::f64::consts::PI * self.radius.powi(3))
    }
}
