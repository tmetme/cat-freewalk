//! A skin can select clips and remember a mood. Input, motion and cursor
//! safety remain the responsibility of CatWorld, even during a sequence.
use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};

use serde::{Deserialize, Serialize};

use crate::{CatAction, SpriteSheetMeta, motion::Point};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct Personality {
    pub curiosity: f32,
    pub stamina: f32,
    pub pace: f32,
    pub watch_secs: f32,
}

impl Default for Personality {
    fn default() -> Self {
        Self {
            curiosity: 0.5,
            stamina: 0.5,
            pace: 1.,
            watch_secs: 0.,
        }
    }
}

impl Personality {
    fn valid(self) -> bool {
        (0.0..=1.).contains(&self.curiosity)
            && (0.0..=1.).contains(&self.stamina)
            && (0.5..=1.75).contains(&self.pace)
            && (0.0..=1.5).contains(&self.watch_secs)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Mood {
    curiosity: Option<f32>,
    stamina: Option<f32>,
    pace: Option<f32>,
    watch_secs: Option<f32>,
}

/// Seconds for two complete transitions. Without this the built-in cat
/// still uses its partial sit pose and may jump up to follow a fast cursor.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SleepTiming {
    pub rest: f32,
    pub wake: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Behavior {
    personality: Personality,
    moods: HashMap<String, Mood>,
    initial_mood: String,
    hover_after: f32,
    pub(crate) turn_radius: Option<f32>,
    replace_scroll: bool,
    sleep_timing: Option<SleepTiming>,
    rules: Vec<Rule>,
}

impl Default for Behavior {
    fn default() -> Self {
        Self {
            personality: Personality::default(),
            moods: HashMap::new(),
            initial_mood: "calm".into(),
            hover_after: 1.5,
            turn_radius: None,
            replace_scroll: false,
            sleep_timing: None,
            rules: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Event {
    Spawn,
    ClickLeft,
    ClickRight,
    ClickMiddle,
    DoubleClick,
    DragStart,
    DragEnd,
    ScrollUp,
    ScrollDown,
    Shake,
    ShakeHard,
    Circle,
    Loading,
    Meow,
    Hover,
    Retreat,
    Idle,
    Walk,
    Run,
    Sit,
    Rest,
    Sleep,
    Wake,
}

impl Event {
    pub fn for_action(action: CatAction) -> Option<Self> {
        use CatAction::*;
        Some(match action {
            Idle => Self::Idle,
            Walk => Self::Walk,
            Run => Self::Run,
            Sit => Self::Sit,
            LieDown => Self::Rest,
            Sleep => Self::Sleep,
            WakeUp => Self::Wake,
            Stretch => Self::DragStart,
            Purr360 => Self::Shake,
            SpinFall => Self::ShakeHard,
            Loading => Self::Loading,
            Meow => Self::Meow,
            // Clicks and wheel changes arrive at input time, before a
            // possible dash or queued strike. Don't emit them twice.
            PawLeft | PawRight | PawBoth | Roll | IdleStretch | Scratch | Type => return None,
        })
    }

    fn locomotion(self) -> bool {
        matches!(self, Self::Idle | Self::Walk | Self::Run | Self::Retreat)
    }

    fn ambient(self) -> bool {
        matches!(
            self,
            Self::Hover
                | Self::Retreat
                | Self::Idle
                | Self::Walk
                | Self::Run
                | Self::Sit
                | Self::Rest
                | Self::Sleep
                | Self::Wake
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Rule {
    on: Event,
    #[serde(default)]
    when: Condition,
    #[serde(default = "certain")]
    chance: f32,
    #[serde(default)]
    cooldown: f32,
    set_mood: Option<String>,
    #[serde(default)]
    play: Vec<Step>,
}

fn certain() -> f32 {
    1.
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Condition {
    mood: Option<String>,
    min_energy: Option<f32>,
    max_energy: Option<f32>,
    min_distance: Option<f32>,
    max_distance: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Step {
    clip: String,
    seconds: f32,
}

fn valid_mood(mood: &str) -> bool {
    !mood.trim().is_empty() && mood.chars().count() <= 64
}

impl Behavior {
    fn traits_for(&self, mood: &str) -> Personality {
        let base = self.personality;
        let Some(overrides) = self.moods.get(mood) else {
            return base;
        };
        Personality {
            curiosity: overrides.curiosity.unwrap_or(base.curiosity),
            stamina: overrides.stamina.unwrap_or(base.stamina),
            pace: overrides.pace.unwrap_or(base.pace),
            watch_secs: overrides.watch_secs.unwrap_or(base.watch_secs),
        }
    }

    pub(crate) fn validate(&self, sheet: &SpriteSheetMeta) -> Result<(), String> {
        self.validate_clips(|clip| sheet.animations.contains_key(clip))
    }

    /// Validate rules against the clip names supported by a skin renderer.
    pub fn validate_clips(&self, contains: impl Fn(&str) -> bool) -> Result<(), String> {
        if self.turn_radius.is_some_and(|r| !(1.0..=500.).contains(&r)) {
            return Err("behavior.turn_radius must be in 1..=500".into());
        }
        if let Some(timing) = self.sleep_timing
            && (!(0.2..=12.).contains(&timing.rest) || !(0.2..=12.).contains(&timing.wake))
        {
            return Err("behavior.sleep_timing requires rest and wake in 0.2..=12 seconds".into());
        }
        if !self.personality.valid() {
            return Err(
                "behavior.personality requires curiosity/stamina in 0..=1, pace in 0.5..=1.75 and watch_secs in 0..=1.5"
                    .into(),
            );
        }
        for name in self.moods.keys() {
            if !valid_mood(name) || !self.traits_for(name).valid() {
                return Err(format!(
                    "invalid name or personality in behavior.moods.{name}"
                ));
            }
        }
        if !valid_mood(&self.initial_mood)
            || !(0.05..=3600.).contains(&self.hover_after)
            || self.rules.len() > 128
            || !contains("idle")
        {
            return Err("behavior requires idle, a nonempty initial_mood (<=64 characters), hover_after in 0.05..=3600 and <=128 rules".into());
        }
        for (i, rule) in self.rules.iter().enumerate() {
            let invalid = |msg: &str| format!("behavior.rules[{i}]: {msg}");
            let c = &rule.when;
            if !c.mood.as_deref().is_none_or(valid_mood)
                || !rule.set_mood.as_deref().is_none_or(valid_mood)
            {
                return Err(invalid("mood must have 1..=64 characters"));
            }
            let min = c.min_energy.unwrap_or(0.);
            let max = c.max_energy.unwrap_or(1.);
            if !(0.0..=1.).contains(&max) || !(0.0..=max).contains(&min) {
                return Err(invalid("expected 0 <= min_energy <= max_energy <= 1"));
            }
            let max = c.max_distance.unwrap_or(f32::MAX);
            if !max.is_finite() || !(0.0..=max).contains(&c.min_distance.unwrap_or(0.)) {
                return Err(invalid("expected 0 <= min_distance <= max_distance"));
            }
            if !(0.0..=1.).contains(&rule.chance) || !(0.0..=3600.).contains(&rule.cooldown) {
                return Err(invalid("chance must be in 0..=1 and cooldown in 0..=3600"));
            }
            if (rule.play.is_empty() && rule.set_mood.is_none()) || rule.play.len() > 32 {
                return Err(invalid("provide set_mood or play (up to 32 steps)"));
            }
            for (j, step) in rule.play.iter().enumerate() {
                if step.clip.trim().is_empty() || !contains(&step.clip) {
                    return Err(invalid(&format!("play[{j}] unknown clip {:?}", step.clip)));
                }
                if !(0.01..=60.).contains(&step.seconds) {
                    return Err(invalid(&format!("play[{j}].seconds must be in 0.01..=60")));
                }
            }
        }
        Ok(())
    }

    pub fn clip(&self, reaction: Reaction) -> Option<&str> {
        Some(&self.rules.get(reaction.rule)?.play.get(reaction.step)?.clip)
    }
}

/// An allocation-free reference into the current sprite sheet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reaction {
    pub rule: usize,
    pub step: usize,
    pub elapsed: f32,
}

#[derive(Debug, Clone)]
pub(crate) struct Runtime {
    config: Behavior,
    circle: Option<crate::circle::Circle>,
    personality: Personality,
    pub mood: String,
    pub reaction: Option<Reaction>,
    next_allowed: Vec<f64>,
    last_left: Option<(f64, Point)>,
    hovered: bool,
    random: RandomState,
    draws: u64,
}

impl Runtime {
    pub fn new(config: Behavior) -> Self {
        Self {
            mood: config.initial_mood.clone(),
            personality: config.traits_for(&config.initial_mood),
            next_allowed: vec![0.; config.rules.len()],
            circle: config
                .rules
                .iter()
                .any(|r| r.on == Event::Circle)
                .then(Default::default),
            config,
            reaction: None,
            last_left: None,
            hovered: false,
            random: RandomState::new(),
            draws: 0,
        }
    }

    pub fn personality(&self) -> Personality {
        self.personality
    }

    pub fn playing_circle(&self) -> bool {
        self.reaction
            .is_some_and(|r| self.config.rules[r.rule].on == Event::Circle)
    }

    pub fn reset_circle(&mut self) {
        if let Some(circle) = &mut self.circle {
            circle.reset();
        }
    }

    pub fn circle_at(&mut self, pos: Point, now: f64) -> u8 {
        self.circle.as_mut().map_or(0, |c| c.push(pos, now))
    }

    pub fn replaces_scroll(&self) -> bool {
        self.config.replace_scroll
    }

    pub fn sleep_timing(&self) -> Option<SleepTiming> {
        self.config.sleep_timing
    }

    pub fn blocks_rest(&self) -> bool {
        self.playing_scroll()
            || self.config.sleep_timing.is_some()
                && self
                    .reaction
                    .is_some_and(|r| !self.config.rules[r.rule].on.locomotion())
    }

    pub fn playing_scroll(&self) -> bool {
        self.replaces_scroll()
            && self.reaction.is_some_and(|r| {
                matches!(
                    self.config.rules[r.rule].on,
                    Event::ScrollUp | Event::ScrollDown
                )
            })
    }

    pub fn reset_screen(&mut self) {
        self.reset_circle();
        self.last_left = None;
        self.reaction = None;
        self.hovered = false;
    }

    pub fn reset_hover(&mut self) {
        self.hovered = false;
    }

    pub fn resume_motion(&mut self) {
        // A resting pose must not hide footsteps or a wake-up. A deliberate
        // click combo can keep playing while the character follows the cursor.
        if let Some(r) = self.reaction
            && matches!(
                self.config.rules[r.rule].on,
                Event::Hover
                    | Event::Retreat
                    | Event::Idle
                    | Event::Sit
                    | Event::Rest
                    | Event::Sleep
            )
        {
            self.reaction = None;
        }
    }

    pub fn hover_due(&mut self, idle: f64) -> bool {
        if self.hovered || self.reaction.is_some() || idle < f64::from(self.config.hover_after) {
            return false;
        }
        self.hovered = true;
        true
    }

    pub fn fire(&mut self, event: Event, now: f64, pos: Point, energy: f32, distance: f32) {
        if event.ambient() {
            if let Some(r) = self.reaction {
                // A locomotion loop only belongs to that gait. Retreat can
                // begin while still walking, without an intervening idle.
                if self.config.rules[r.rule].on.locomotion() {
                    self.reaction = None;
                } else {
                    return;
                }
            }
        } else {
            self.reaction = None;
            let last = self.last_left.take();
            if event == Event::ClickLeft {
                if last.is_some_and(|(time, at)| now - time <= 0.35 && (pos - at).len() <= 12.) {
                    if self.select(Event::DoubleClick, now, energy, distance) {
                        return;
                    }
                } else {
                    self.last_left = Some((now, pos));
                }
            }
        }
        self.select(event, now, energy, distance);
    }

    fn select(&mut self, event: Event, now: f64, energy: f32, distance: f32) -> bool {
        for (i, rule) in self.config.rules.iter().enumerate() {
            let c = &rule.when;
            if event != rule.on
                || now < self.next_allowed[i]
                || c.mood.as_ref().is_some_and(|m| *m != self.mood)
                || energy < c.min_energy.unwrap_or(0.)
                || energy > c.max_energy.unwrap_or(1.)
                || distance < c.min_distance.unwrap_or(0.)
                || distance > c.max_distance.unwrap_or(f32::MAX)
            {
                continue;
            }
            if rule.chance < 1. {
                self.draws = self.draws.wrapping_add(1);
                let draw = (self.random.hash_one(self.draws) >> 40) as f32 / 16_777_216.;
                if draw >= rule.chance {
                    continue;
                }
            }
            self.next_allowed[i] = now + f64::from(rule.cooldown);
            if let Some(mood) = &rule.set_mood {
                self.mood.clone_from(mood);
                self.personality = self.config.traits_for(mood);
            }
            if !rule.play.is_empty() {
                self.reaction = Some(Reaction {
                    rule: i,
                    step: 0,
                    elapsed: 0.,
                });
            }
            return true;
        }
        false
    }

    pub fn advance(&mut self, dt: f32) {
        let Some(r) = &mut self.reaction else {
            return;
        };
        let steps = &self.config.rules[r.rule].play;
        r.elapsed += dt;
        while r.elapsed >= steps[r.step].seconds {
            r.elapsed -= steps[r.step].seconds;
            r.step += 1;
            if r.step == steps.len() {
                self.reaction = None;
                break;
            }
        }
    }
}
