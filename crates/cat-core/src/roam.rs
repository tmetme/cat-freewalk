//! Autonomous desktop roaming.
//!
//! When enabled, the pet picks random waypoints inside the desktop bounds and
//! strolls between them on its own instead of chasing the system pointer. The
//! real pointer stays wired to clicks, drags, scrolls, shakes and (when close)
//! gaze, so the desktop pet keeps all of its original interactions.
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::attention::RoamPace;
use crate::motion::Point;

/// User-tunable free-roam parameters. Independent of the active skin.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RoamSettings {
    /// Let the pet wander on its own instead of following the system pointer.
    pub enabled: bool,
    /// Shortest rest between two strolls, in seconds.
    pub pause_min: f32,
    /// Longest rest between two strolls, in seconds.
    pub pause_max: f32,
    /// Shortest stroll toward a waypoint, in seconds.
    pub step_min: f32,
    /// Longest stroll toward a waypoint, in seconds.
    pub step_max: f32,
    /// Keep waypoints at least this far from the desktop edge (logical pixels).
    pub margin: f32,
    /// Multiplier on the skin's stroll speed (0.3..2.0).
    pub speed_scale: f32,
    /// Distance at which the real cursor can attract a glance or a wake-up.
    pub react_radius: f32,
    /// Chance (0–1) that an arrival turns into a sit-down or a nap instead of
    /// a quick breather.
    pub nap_chance: f32,
    /// Per-second chance that a mouse resting for a long while attracts a
    /// curious visit from the pet. `0` disables the behaviour.
    pub visit_chance: f32,
}

impl Default for RoamSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            pause_min: 0.8,
            pause_max: 3.2,
            step_min: 1.4,
            step_max: 4.0,
            margin: 140.,
            speed_scale: 0.72,
            react_radius: 180.,
            nap_chance: 0.35,
            visit_chance: 0.008,
        }
    }
}

impl RoamSettings {
    pub fn normalized(self) -> Self {
        let finite = |v: f32, lo: f32, hi: f32, fallback: f32| {
            if v.is_finite() {
                v.clamp(lo, hi)
            } else {
                fallback
            }
        };
        let defaults = Self::default();
        let pause_min = finite(self.pause_min, 0.1, 30., defaults.pause_min);
        let step_min = finite(self.step_min, 0.1, 30., defaults.step_min);
        Self {
            enabled: self.enabled,
            pause_min,
            pause_max: finite(self.pause_max, pause_min, 60., defaults.pause_max),
            step_min,
            step_max: finite(self.step_max, step_min, 60., defaults.step_max),
            margin: finite(self.margin, 0., 600., defaults.margin),
            speed_scale: finite(self.speed_scale, 0.3, 2.0, defaults.speed_scale),
            react_radius: finite(self.react_radius, 0., 800., defaults.react_radius),
            nap_chance: finite(self.nap_chance, 0., 1., defaults.nap_chance),
            visit_chance: finite(self.visit_chance, 0., 0.2, defaults.visit_chance),
        }
    }

    /// Ceiling applied to both the pursuit guide and the body while roaming,
    /// so the pet strolls instead of sprinting across the entire desktop.
    pub(crate) fn speed_limit(self) -> f32 {
        (150. * self.speed_scale).clamp(30., 600.)
    }

    /// Speed ceiling for a given pace. Even a startled quick-step stays below
    /// the skin's Run threshold so the pet never sprints or looks jittery.
    pub(crate) fn pace_limit(self, pace: RoamPace) -> f32 {
        let base = self.speed_limit();
        match pace {
            RoamPace::Stroll => base,
            // All three tiers stay below the skin's Run threshold.
            RoamPace::Trot => (base * pace.factor()).min(165.),
            RoamPace::Startle => (base * pace.factor()).min(175.),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RoamPhase {
    Walk,
    Pause,
}

#[derive(Debug, Clone)]
pub(crate) struct RoamState {
    pub started: bool,
    pub phase: RoamPhase,
    /// Virtual pointer fed into the pursuit pipeline.
    pub goal: Point,
    /// Seconds left in the current phase.
    pub timer: f32,
    /// Velocity of the pursuit guide, used for mood and typing thresholds.
    pub velocity: Point,
    /// Waypoint selected at the start of the current idle stretch.
    pub resting_at: Point,
    /// Timestamp of the last autonomous departure, for the "arriving" check.
    pub active_since: f64,
    /// How many curious visits have been triggered, for tests and debugging.
    pub visits: u32,
    /// Intermediate corner used to walk around a window that sits between the
    /// pet and its waypoint. Cleared once the corner is reached.
    pub detour: Option<Point>,
    /// Current movement speed tier (slow stroll / curious trot / startled steps).
    pub pace: RoamPace,
    /// Timestamp when the current pace expires and falls back to Stroll.
    pub pace_until: f64,
    /// Deadline for an in-progress squeeze escape; after it the pet resumes
    /// its normal pause/attention cycle even if a window still overlaps.
    pub squeeze_until: f64,
    /// Direction (+1 / -1) the pet is patrolling the outer perimeter on a
    /// crowded desk, kept stable so it circles instead of oscillating.
    pub perimeter_dir: f32,
    seed: u64,
}

impl Default for RoamState {
    fn default() -> Self {
        Self {
            started: false,
            phase: RoamPhase::Walk,
            goal: Point::default(),
            timer: 0.,
            velocity: Point::default(),
            resting_at: Point::default(),
            active_since: 0.,
            visits: 0,
            detour: None,
            pace: RoamPace::Stroll,
            pace_until: 0.,
            squeeze_until: 0.,
            perimeter_dir: 1.,
            seed: 0x9E37_79B9_7F4A_7C15,
        }
    }
}

impl RoamState {
    pub(crate) fn reseed(&mut self) {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.subsec_nanos() as u64)
            ^ (std::process::id() as u64);
        self.seed = (nanos | 1) ^ 0x9E37_79B9_7F4A_7C15;
    }

    pub(crate) fn next_f32(&mut self) -> f32 {
        // xorshift64*
        self.seed ^= self.seed >> 12;
        self.seed ^= self.seed << 25;
        self.seed ^= self.seed >> 27;
        ((self.seed.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 40) as f32) / ((1u64 << 24) as f32)
    }

    pub(crate) fn between(&mut self, lo: f32, hi: f32) -> f32 {
        lo + self.next_f32() * (hi - lo).max(0.)
    }
}
