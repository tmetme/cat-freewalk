//! Skin-authored movement limits in logical screen pixels per second.
//! Neither the display DPI nor the zoom of the artwork multiplies the limits.
use serde::{Deserialize, Serialize};

/// User preferences independent of the active skin's movement profile.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FollowSettings {
    /// Additional speed ceiling of 1–9000 logical pixels per second. Zero disables it.
    pub speed: f32,
    /// Follow sampled bends instead of heading to the latest position.
    pub track_path: bool,
    /// Weight of accumulated fatigue in the skin's energy calculation, from 0 to 1.
    pub fatigue: f32,
    /// Up to 400 logical pixels past the face and paw. Zero aims at the pointer.
    pub keep_distance: f32,
    /// Multiplier for the hover retreat, from 0 to 3. Zero lets the pet rest in place.
    pub give_way_scale: f32,
}

impl Default for FollowSettings {
    fn default() -> Self {
        Self {
            speed: 0.,
            track_path: true,
            fatigue: 1.,
            keep_distance: 0.,
            give_way_scale: 1.,
        }
    }
}

impl FollowSettings {
    pub(crate) fn normalized(self) -> Self {
        let bounded = |v: f32, max: f32, fallback: f32| {
            if v.is_finite() {
                v.clamp(0., max)
            } else {
                fallback
            }
        };
        let speed = bounded(self.speed, 9000., 0.);
        Self {
            speed: if speed > 0. { speed.max(1.) } else { 0. },
            track_path: self.track_path,
            fatigue: bounded(self.fatigue, 1., 1.),
            keep_distance: bounded(self.keep_distance, 400., 0.),
            give_way_scale: bounded(self.give_way_scale, 3., 1.),
        }
    }

    pub(crate) fn limit(self, max_speed: f32) -> f32 {
        if self.speed > 0. {
            max_speed.min(self.speed)
        } else {
            max_speed
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MovementProfile {
    pub slow: f32,
    pub brisk: f32,
    pub run: f32,
    pub reverse: f32,
}

impl Default for MovementProfile {
    fn default() -> Self {
        Self {
            slow: 105.,
            brisk: 185.,
            run: 650.,
            reverse: 92.,
        }
    }
}

impl MovementProfile {
    /// Remap the pursuit curve through each designed speed without
    /// quantizing the actual step or losing personality changes.
    pub(crate) fn target(self, desired: f32) -> f32 {
        let base = Self::default();
        if desired <= base.slow {
            self.slow * (desired / base.slow)
        } else if desired <= base.brisk {
            self.slow
                + (self.brisk - self.slow) * ((desired - base.slow) / (base.brisk - base.slow))
        } else {
            self.brisk
                + (self.run - self.brisk) * ((desired - base.brisk) / (base.run - base.brisk))
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !(1.0..=9000.).contains(&self.run)
            || !(1.0..=self.run).contains(&self.brisk)
            || !(1.0..=self.brisk).contains(&self.slow)
            || !(1.0..=self.run).contains(&self.reverse)
        {
            return Err(
                "movement requires 1 <= slow <= brisk <= run <= 9000 and 1 <= reverse <= run"
                    .into(),
            );
        }
        Ok(())
    }
}

/// Speed band of the actual body center, independent of an overlaid gesture.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum MovementMode {
    #[default]
    Idle,
    Slow,
    Brisk,
    Run,
    Reverse,
}

impl MovementMode {
    /// Clockwise from east, like the legacy move_* keys. Resolve without
    /// constructing a string for every frame.
    pub(crate) fn keys(self, dir: crate::Direction8) -> Option<(&'static str, &'static str)> {
        let (prefix, keys) = match self {
            Self::Slow => (
                "slow",
                [
                    "slow_e", "slow_se", "slow_s", "slow_sw", "slow_w", "slow_nw", "slow_n",
                    "slow_ne",
                ],
            ),
            Self::Brisk => (
                "brisk",
                [
                    "brisk_e", "brisk_se", "brisk_s", "brisk_sw", "brisk_w", "brisk_nw", "brisk_n",
                    "brisk_ne",
                ],
            ),
            Self::Run => (
                "run",
                [
                    "run_e", "run_se", "run_s", "run_sw", "run_w", "run_nw", "run_n", "run_ne",
                ],
            ),
            _ => return None,
        };
        Some((keys[dir.row_index() as usize], prefix))
    }
}
