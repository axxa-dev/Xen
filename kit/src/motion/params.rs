//! Defaults are the original choreography. Values are logical units, fractions or radians.
use super::Timing;
use std::f32::consts::TAU;

fn in_out(t: f32) -> f32 {
    if t < 0.5 {
        4. * t * t * t
    } else {
        1. - (-2. * t + 2.).powi(3) / 2.
    }
}
fn out(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}
fn random(i: usize, k: u32) -> f32 {
    let x = ((i as f64) * 12.9898 + f64::from(k) * 78.233).sin() * 43_758.545_3;
    (x - x.floor()) as f32
}

/// A damped landing with exact endpoints.
#[derive(Clone, Copy)]
pub struct Elastic {
    /// Exponential base.
    pub base: f32,
    /// Decay per traversal.
    pub decay: f32,
    /// Cycles before division by period.
    pub cycles: f32,
    /// Initial phase shift.
    pub phase: f32,
    /// Oscillation period.
    pub period: f32,
    /// Recoil multiplier; zero gives a linear landing.
    pub strength: f32,
    /// Replace the complete recoil equation.
    pub curve: fn(&Elastic, f32) -> f32,
}
impl Elastic {
    /// Original values, also available through Default.
    pub const DEFAULT: Self = Self {
        base: 2.,
        decay: 9.,
        cycles: 8.,
        phase: 0.75,
        period: 3.2,
        strength: 1.,
        curve: elastic,
    };
}
impl Default for Elastic {
    fn default() -> Self {
        Self::DEFAULT
    }
}

fn elastic(e: &Elastic, t: f32) -> f32 {
    1. + e.base.powf(-e.decay * t) * ((t * e.cycles - e.phase) * TAU / e.period).sin()
}
impl Elastic {
    /// Evaluate recoil, falling back to linear travel for a nonfinite result.
    pub fn sample(&self, t: f32) -> f32 {
        if t <= 0. || t >= 1. {
            return t.clamp(0., 1.);
        }
        let curve = (self.curve)(self, t);
        let v = if self.strength == 1. {
            curve
        } else {
            super::lerp(t, curve, self.strength)
        };
        if v.is_finite() { v } else { t }
    }
}
/// Per-phase easing functions; inputs are unit fractions.
#[derive(Clone, Copy)]
pub struct Curves {
    /// Departure and approach.
    pub in_out: fn(f32) -> f32,
    /// Shoot and progressive reveal.
    pub out: fn(f32) -> f32,
    /// Elastic landing.
    pub recoil: Elastic,
}
impl Curves {
    /// Original values, also available through Default.
    pub const DEFAULT: Self = Self {
        in_out,
        out,
        recoil: Elastic::DEFAULT,
    };
}
impl Default for Curves {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// A per-element wave in radians.
#[derive(Clone, Copy)]
pub struct Wave {
    /// Peak deviation.
    pub amplitude: f32,
    /// Angular speed per trip.
    pub rate: f32,
    /// Phase step between neighbours.
    pub phase: f32,
}
impl Wave {
    /// Original values, also available through Default.
    pub const DEFAULT: Self = Self {
        amplitude: 1.,
        rate: 1.,
        phase: 0.,
    };
}
impl Default for Wave {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Wave {
    /// Sine displacement at fraction `t` for element index `i`.
    pub fn sin(self, t: f32, i: f32) -> f32 {
        self.amplitude * (t * self.rate + i * self.phase).sin()
    }
}
/// Shape cutoffs and shared goo filter.
#[derive(Clone, Copy)]
pub struct Goo {
    /// Blur standard deviation.
    pub soft: f32,
    /// Glow opacity.
    pub halo: f32,
    /// Smallest visible bar dimension.
    pub min_bar: f32,
    /// Smallest visible blob radius.
    pub min_blob: f32,
}
impl Goo {
    /// Original values, also available through Default.
    pub const DEFAULT: Self = Self {
        soft: 4.5,
        halo: 110. / 255.,
        min_bar: 0.5,
        min_blob: 0.3,
    };
}
impl Default for Goo {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Deterministic drop layout; each row occupies the same number of columns except a partial final row.
#[derive(Clone, Copy)]
pub struct Drops {
    /// Number of drops, including zero.
    pub count: usize,
    /// Requested number of rows, with at least one for nonempty input.
    pub row_count: usize,
    /// Vertical fractions of the first and last rows. A single row is centred.
    pub rows: [f32; 2],
    /// Column centre as a cell fraction.
    pub offset: f32,
    /// Vertical displacement scale.
    pub spread: f32,
    /// Resting radius as a height fraction.
    pub radius: f32,
    /// Stride of the stagger sequence.
    pub stride: usize,
    /// Length of the stagger sequence.
    pub modulus: usize,
}
impl Drops {
    /// Original values, also available through Default.
    pub const DEFAULT: Self = Self {
        count: 12,
        row_count: 2,
        rows: [0.3, 0.7],
        offset: 0.5,
        spread: 0.5,
        radius: 0.3,
        stride: 37,
        modulus: 11,
    };
}
impl Default for Drops {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Small-marker treatment for either axis.
#[derive(Clone, Copy)]
pub struct Rail {
    /// Maximum short edge treated as a rail.
    pub threshold: f32,
    /// Rail travel and cadence.
    pub timing: Timing,
    /// Speed of collapse and reassembly.
    pub squeeze: f32,
    /// Trailing drop count.
    pub drops: usize,
    /// Last drop delay.
    pub delay: f32,
    /// Drop diameter gain at full squeeze.
    pub growth: f32,
    /// Bar corner radius as a fraction of rail thickness.
    pub roundness: f32,
    /// Blur as a thickness fraction.
    pub soft: f32,
    /// Halo opacity.
    pub halo: f32,
}
impl Rail {
    /// Original values, also available through Default.
    pub const DEFAULT: Self = Self {
        threshold: 4.,
        timing: Timing::millis(420),
        squeeze: 3.,
        drops: 5,
        delay: 0.19,
        growth: 0.65,
        roundness: 0.5,
        soft: 0.25,
        halo: 0.,
    };
}
impl Default for Rail {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Body dimensions and flow stages of a drip.
#[derive(Clone, Copy)]
pub struct Drain {
    /// Bar inset per side.
    pub inset: f32,
    /// Corner radius.
    pub radius: f32,
    /// End margin for drops.
    pub drop_inset: f32,
    /// End of the draining phase.
    pub drained: f32,
    /// End of the gathered phase.
    pub gathered: f32,
    /// Centre between neighbouring edges.
    pub gap: f32,
    /// Gathered radius as a height fraction.
    pub core: f32,
    /// Trailing-edge exponent.
    pub trail_power: f32,
    /// Collapsed bar height in core radii.
    pub core_height: f32,
    /// Radius gain during the hold.
    pub tremble: f32,
    /// Tremble half-cycles.
    pub beats: f32,
    /// Fraction spent flinging the leading edge.
    pub lead: f32,
    /// Delay of the trailing edge.
    pub follow: f32,
    /// Maximum fractional swell.
    pub swell: f32,
    /// Fraction of drainage retaining contrast.
    pub ink_exit: f32,
    /// Fraction of pouring before contrast returns.
    pub ink_enter: f32,
}
impl Drain {
    /// Original values, also available through Default.
    pub const DEFAULT: Self = Self {
        inset: 2.,
        radius: 10.,
        drop_inset: 8.,
        drained: 0.45,
        gathered: 0.55,
        gap: 0.5,
        core: 0.34,
        trail_power: 3.,
        core_height: 1.4,
        tremble: 0.18,
        beats: 3.,
        lead: 0.85,
        follow: 0.12,
        swell: 1.08,
        ink_exit: 0.55,
        ink_enter: 0.4,
    };
}
impl Default for Drain {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Stagger and trajectory of individual slime drops.
#[derive(Clone, Copy)]
pub struct Flight {
    /// Departure delay by distance and stagger.
    pub leave: [f32; 2],
    /// Arrival delay by distance and stagger.
    pub arrive: [f32; 2],
    /// Drop time past drainage.
    pub overlap: f32,
    /// Outbound height multiplier.
    pub sway: f32,
    /// Radius at the gap in core radii.
    pub gather: f32,
    /// Return height multiplier.
    pub arc: f32,
}
impl Flight {
    /// Original values, also available through Default.
    pub const DEFAULT: Self = Self {
        leave: [0.22, 0.06],
        arrive: [0.2, 0.06],
        overlap: 0.04,
        sway: 0.5,
        gather: 0.55,
        arc: 0.7,
    };
}
impl Default for Flight {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// A draining marker that gathers and pours into its destination.
#[derive(Clone, Copy)]
pub struct Slime {
    /// Full-size duration and cadence.
    pub timing: Timing,
    /// Easing.
    pub curves: Curves,
    /// Filter and cutoffs.
    pub goo: Goo,
    /// Drop layout.
    pub drops: Drops,
    /// Body and phase parameters.
    pub body: Drain,
    /// Individual drop paths.
    pub flight: Flight,
    /// Thin-marker motion.
    pub rail: Rail,
}
impl Slime {
    /// Original values, also available through Default.
    pub const DEFAULT: Self = Self {
        timing: Timing::millis(1150),
        curves: Curves::DEFAULT,
        goo: Goo::DEFAULT,
        drops: Drops::DEFAULT,
        body: Drain::DEFAULT,
        flight: Flight::DEFAULT,
        rail: Rail::DEFAULT,
    };
}
impl Default for Slime {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Geometry and volume of a stretching body.
#[derive(Clone, Copy)]
pub struct Volume {
    /// End inset.
    pub inset: f32,
    /// Corner radius.
    pub radius: f32,
    /// End margin for drops.
    pub drop_inset: f32,
    /// Cross-size below which mobile ornaments shrink.
    pub reference: f32,
    /// Maximum fraction given to the tendril.
    pub drain_limit: f32,
    /// Far-edge thinning per drained fraction.
    pub far_loss: f32,
    /// Fraction at full height before tapering.
    pub neck: f32,
    /// Relative height oscillation.
    pub wobble: f32,
    /// Wobble half-cycles.
    pub beats: f32,
    /// Envelope exponent.
    pub damping: f32,
    /// Recentering window.
    pub recenter: [f32; 2],
}
impl Volume {
    /// Original values, also available through Default.
    pub const DEFAULT: Self = Self {
        inset: 2.,
        radius: 18.,
        drop_inset: 10.,
        reference: 48.,
        drain_limit: 0.6,
        far_loss: 0.9,
        neck: 0.6,
        wobble: 0.16,
        beats: 3.,
        damping: 2.,
        recenter: [0.62, 0.7],
    };
}
impl Default for Volume {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// The shoot, pull and recoil stages.
#[derive(Clone, Copy)]
pub struct Grip {
    /// Pull window.
    pub travel: [f32; 2],
    /// Initial resistance fraction.
    pub yield_time: f32,
    /// Backward motion during resistance.
    pub resistance: f32,
    /// Maximum backward fraction.
    pub limit: f32,
    /// Fractional stretch of the word.
    pub stretch: f32,
    /// Shoot window.
    pub shoot: [f32; 2],
    /// Expansion window.
    pub grip: [f32; 2],
    /// Landing window.
    pub recoil: [f32; 2],
    /// Relaxed and expanded strand widths.
    pub thickness: [f32; 2],
    /// Relaxed and expanded tip radii.
    pub tip: [f32; 2],
    /// Strand disappearance.
    pub strand_end: f32,
    /// Tip disappearance.
    pub tip_end: f32,
}
impl Grip {
    /// Original values, also available through Default.
    pub const DEFAULT: Self = Self {
        travel: [0.18, 0.62],
        yield_time: 0.2,
        resistance: 0.07,
        limit: 0.2,
        stretch: 0.22,
        shoot: [0., 0.2],
        grip: [0.1, 0.66],
        recoil: [0.58, 1.],
        thickness: [6., 16.],
        tip: [4., 22.],
        strand_end: 0.62,
        tip_end: 0.7,
    };
}
impl Default for Grip {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Waves along the tapered end of the body.
#[derive(Clone, Copy)]
pub struct Tongue {
    /// Number of lobes.
    pub lobes: usize,
    /// Relative radius.
    pub swell: Wave,
    /// Axial displacement.
    pub lag: Wave,
    /// Cross-axis displacement.
    pub sag: Wave,
}
impl Tongue {
    /// Original values, also available through Default.
    pub const DEFAULT: Self = Self {
        lobes: 7,
        swell: Wave {
            amplitude: 0.14,
            rate: 23.,
            phase: 2.7,
        },
        lag: Wave {
            amplitude: 6.,
            rate: 9.,
            phase: 1.3,
        },
        sag: Wave {
            amplitude: 3.5,
            rate: 15.,
            phase: 1.9,
        },
    };
}
impl Default for Tongue {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Lumps moving along the strand.
#[derive(Clone, Copy)]
pub struct Pulses {
    /// Number of pulses.
    pub count: usize,
    /// Trips along the strand.
    pub speed: f32,
    /// Cross-axis displacement.
    pub sway: Wave,
    /// Radius relative to strand width.
    pub radius: f32,
    /// Fractional radius variation.
    pub swell: Wave,
}
impl Pulses {
    /// Original values, also available through Default.
    pub const DEFAULT: Self = Self {
        count: 4,
        speed: 3.2,
        sway: Wave {
            amplitude: 2.,
            rate: 19.,
            phase: 2.1,
        },
        radius: 0.62,
        swell: Wave {
            amplitude: 0.22,
            rate: 13.,
            phase: 1.7,
        },
    };
}
impl Default for Pulses {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Dispatch, orbit and return of the far drops.
#[derive(Clone, Copy)]
pub struct Drift {
    /// Outgoing columns counted from the far end.
    pub columns: usize,
    /// First departure.
    pub leave: f32,
    /// Delay per column.
    pub spacing: f32,
    /// Individual timing variation.
    pub stagger: f32,
    /// Time to reach the tip.
    pub go: f32,
    /// First return.
    pub back: f32,
    /// Spread of return times.
    pub wave: f32,
    /// Outbound progress when drain begins.
    pub area_start: f32,
    /// Progress interval for taking full volume.
    pub area_span: f32,
    /// Horizontal drift.
    pub x: Wave,
    /// Vertical drift (cosine).
    pub y: Wave,
    /// Waiting displacement multiplier.
    pub wait: f32,
    /// Waiting radius multiplier.
    pub rest: f32,
    /// Waiting radius change.
    pub pulse: Wave,
    /// Orbit angular speed.
    pub rotation: f32,
    /// Orbit phase per drop.
    pub phase: f32,
    /// Orbit radii in tip radii.
    pub orbit: [f32; 2],
    /// Outbound arc height multiplier.
    pub sway: f32,
    /// Radius in the tip.
    pub radius: f32,
    /// Sine share of the outbound radius change.
    pub surge: f32,
    /// Return arc height multiplier.
    pub arc: f32,
}
impl Drift {
    /// Original values, also available through Default.
    pub const DEFAULT: Self = Self {
        columns: 3,
        leave: 0.05,
        spacing: 0.05,
        stagger: 0.05,
        go: 0.24,
        back: 0.56,
        wave: 0.06,
        area_start: 0.15,
        area_span: 0.25,
        x: Wave {
            amplitude: 2.2,
            rate: 17.,
            phase: 1.7,
        },
        y: Wave {
            amplitude: 2.,
            rate: 13.,
            phase: 2.3,
        },
        wait: 0.5,
        rest: 0.8,
        pulse: Wave {
            amplitude: 1.5,
            rate: 21.,
            phase: 1.,
        },
        rotation: 5.,
        phase: 2.1,
        orbit: [0.55, 0.4],
        sway: 0.6,
        radius: 7.,
        surge: 0.7,
        arc: 0.8,
    };
}
impl Default for Drift {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Letter choreography for a fixed-seat exchange.
#[derive(Clone, Copy)]
pub struct Letters {
    /// Digestion window.
    pub digest: [f32; 2],
    /// Delay between letters.
    pub delay: f32,
    /// Time for a letter to break away.
    pub loosen: f32,
    /// Shake displacement.
    pub tremble: Wave,
    /// Shake onset.
    pub shake: [f32; 2],
    /// Deterministic scatter, seeded by index and axis.
    pub random: fn(usize, u32) -> f32,
    /// Minimum inward displacement.
    pub push: f32,
    /// Additional inward displacement.
    pub scatter: f32,
    /// Vertical scatter.
    pub spread: f32,
    /// Quadratic sinking distance.
    pub sink: f32,
    /// Blend into the body.
    pub fade: [f32; 2],
    /// Fraction lost in digestion.
    pub shrink: f32,
    /// Coverage window.
    pub cover: [f32; 2],
    /// Coverage needed for contrasting ink.
    pub covered: f32,
    /// Change from stretch to settling.
    pub settle_after: f32,
    /// Settling window.
    pub settle: [f32; 2],
    /// Settling scale gain.
    pub lift: f32,
    /// Recoil weight.
    pub recoil: f32,
    /// Trailing letter offset.
    pub lag: f32,
    /// Rewrite window.
    pub rewrite: [f32; 2],
    /// Delay budget for successive letters.
    pub stagger: f32,
    /// Minimum stagger divisor.
    pub steps: usize,
    /// Duration of each reveal.
    pub reveal: f32,
    /// Extra reveal width.
    pub padding: f32,
    /// Start of foreground fill.
    pub fill: f32,
}
impl Letters {
    /// Original values, also available through Default.
    pub const DEFAULT: Self = Self {
        digest: [0.16, 0.78],
        delay: 0.025,
        loosen: 0.42,
        tremble: Wave {
            amplitude: 1.4,
            rate: 90.,
            phase: 2.,
        },
        shake: [0.18, 0.3],
        random,
        push: 14.,
        scatter: 46.,
        spread: 18.,
        sink: 10.,
        fade: [0.6, 1.],
        shrink: 0.85,
        cover: [0.4, 0.6],
        covered: 0.5,
        settle_after: 0.6,
        settle: [0.58, 0.85],
        lift: 0.07,
        recoil: 0.4,
        lag: -0.25,
        rewrite: [0.66, 1.],
        stagger: 0.45,
        steps: 9,
        reveal: 0.55,
        padding: 2.,
        fill: 0.55,
    };
}
impl Default for Letters {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// Bursts of the outgoing letters.
#[derive(Clone, Copy)]
pub struct Bubbles {
    /// RGB colour underneath a bubble's accent mix.
    pub shadow_ink: u32,
    /// Body colour fraction mixed with the shadow ink.
    pub shadow: f32,
    /// Rise window.
    pub rise: [f32; 2],
    /// Stagger of rise start and end.
    pub delay: [f32; 2],
    /// Vertical travel.
    pub lift: f32,
    /// Maximum bubble radius.
    pub radius: f32,
    /// Radius half-cycles.
    pub rate: f32,
    /// Start of brightening.
    pub brighten: f32,
    /// Start of expansion.
    pub burst: f32,
    /// Expansion factor.
    pub expand: f32,
    /// Ring thickness.
    pub rim: f32,
}
impl Bubbles {
    /// Original values, also available through Default.
    pub const DEFAULT: Self = Self {
        shadow_ink: 0,
        shadow: 0.72,
        rise: [0.45, 0.95],
        delay: [0.025, 0.005],
        lift: 22.,
        radius: 3.5,
        rate: 1.3,
        brighten: 0.8,
        burst: 0.82,
        expand: 1.8,
        rim: 0.8,
    };
}
impl Default for Bubbles {
    fn default() -> Self {
        Self::DEFAULT
    }
}

/// A stretching tendril, for travelling markers or a fixed-seat exchange.
#[derive(Clone, Copy)]
pub struct Pull {
    /// Travel and cadence.
    pub timing: Timing,
    /// Easing.
    pub curves: Curves,
    /// Filter and cutoffs.
    pub goo: Goo,
    /// Drop layout.
    pub drops: Drops,
    /// Body volume.
    pub body: Volume,
    /// Tendril and tip.
    pub grip: Grip,
    /// Body contour.
    pub tongue: Tongue,
    /// Strand contour.
    pub pulses: Pulses,
    /// Drop travel.
    pub drift: Drift,
    /// Caption choreography.
    pub letters: Letters,
    /// Outgoing bubbles.
    pub bubbles: Bubbles,
}
impl Pull {
    /// Original values, also available through Default.
    pub const DEFAULT: Self = Self {
        timing: Timing::millis(1700),
        curves: Curves::DEFAULT,
        goo: Goo {
            soft: 5.,
            halo: 115. / 255.,
            ..Goo::DEFAULT
        },
        drops: Drops::DEFAULT,
        body: Volume::DEFAULT,
        grip: Grip::DEFAULT,
        tongue: Tongue::DEFAULT,
        pulses: Pulses::DEFAULT,
        drift: Drift::DEFAULT,
        letters: Letters::DEFAULT,
        bubbles: Bubbles::DEFAULT,
    };
}
impl Default for Pull {
    fn default() -> Self {
        Self::DEFAULT
    }
}
