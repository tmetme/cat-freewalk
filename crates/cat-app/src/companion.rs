//! Glue between the local companion bridge and the pet.
//!
//! Polls `outbox.jsonl`, keeps the speech bubble up for a few seconds over the
//! cat's head, triggers one existing `GlobalInput` per intent and writes the
//! bond bookkeeping back to `state.json`. It never touches the cat's model,
//! rig or roaming behaviour: it only reads `cat_pos` and pushes inputs the pet
//! already understands.
use std::time::Duration;

use cat_core::GlobalInput;

use crate::bridge::Bridge;

/// How long the bubble stays up before starting to fade.
const HOLD: Duration = Duration::from_millis(5200);
/// Fade-out duration once the hold elapses.
pub const FADE: Duration = Duration::from_millis(700);
/// Gap in logical points between the bubble's tail tip and the cat's head.
const HEAD_GAP: f32 = 4.;
/// Head height (logical points at scale 1.0) used until the first frame has
/// been measured, or when the active skin is not the built-in rig. It is the
/// tallest pose the built-in rig draws: a cat mid-meow lifts its silhouette
/// 150 points above the ground anchor.
pub const FALLBACK_HEAD_TOP: f32 = 150.;

/// Frame-rate independent exponential approach of `current` towards `target`.
/// `rate` is in 1/s; larger values follow faster. Never overshoots.
pub fn approach(current: f32, target: f32, dt: Duration, rate: f32) -> f32 {
    let k = (1. - (-dt.as_secs_f32() * rate).exp()).clamp(0., 1.);
    current + (target - current) * k
}

/// Exact mapping from the brain's intent to one of the pet's existing effects.
/// Any unknown intent falls back to "bubble only", so a new brain can never
/// invent an action the pet cannot render.
pub fn action_for(intent: &str) -> Option<GlobalInput> {
    match intent {
        "meow" => Some(GlobalInput::Meow),
        "playful" => Some(GlobalInput::Loading(true)),
        "sleepy" => Some(GlobalInput::Loading(false)),
        "cuddle" | "curious" | "ignore" => None,
        _ => None,
    }
}

/// One bubble currently on screen.
pub struct ActiveBubble {
    pub text: String,
    pub shown_for: Duration,
    pub hold: Duration,
}

impl ActiveBubble {
    pub fn new(text: impl Into<String>, hold: Duration) -> Self {
        Self {
            text: text.into(),
            shown_for: Duration::ZERO,
            hold,
        }
    }

    /// Opacity after `shown_for` seconds: 1 during hold, linear fade after.
    pub fn alpha(&self, fade: Duration) -> f32 {
        if self.shown_for < self.hold {
            1.
        } else {
            let t = (self.shown_for - self.hold).as_secs_f32() / fade.as_secs_f32().max(1e-3);
            (1. - t).clamp(0., 1.)
        }
    }

    /// Replaces the text of the bubble already on screen. Used when the brain
    /// sends a follow-up while the previous line is still readable: keeping
    /// `shown_for` avoids a flicker and makes the new line extend the hold.
    pub fn replace_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.shown_for = Duration::ZERO;
    }

    pub fn expired(&self, fade: Duration) -> bool {
        self.shown_for >= self.hold + fade
    }
}

/// Rectangle (in desktop points) the bubble should be drawn at, centred over
/// the cat with its tail pointing at the head. `head_above_ground` is the
/// height of the silhouette top above the cat's ground anchor at scale 1.0
/// (`CatRenderer::head_top_logical`). Clamped to the desktop so the bubble
/// never leaves the screen on an edge.
pub fn bubble_rect(
    cat_pos: (f32, f32),
    cat_scale: f32,
    head_above_ground: f32,
    bubble_w: f32,
    bubble_h: f32,
    desktop: (f32, f32),
) -> [f32; 4] {
    let scale = if cat_scale.is_finite() { cat_scale.clamp(0.35, 3.) } else { 1. };
    let head = head_above_ground.max(1.) * scale + HEAD_GAP;
    let mut x = cat_pos.0 - bubble_w * 0.5;
    let mut y = cat_pos.1 - head - bubble_h;
    x = x.clamp(2., (desktop.0 - bubble_w - 2.).max(2.));
    // If the cat is near the top, flip the bubble below it.
    if y < 2. {
        y = cat_pos.1 + HEAD_GAP;
    }
    y = y.clamp(2., (desktop.1 - bubble_h - 2.).max(2.));
    [x, y, bubble_w, bubble_h]
}

/// Stateful side of the companion for the pet process.
pub struct Companion {
    bridge: Option<Bridge>,
    pub active: Option<ActiveBubble>,
    pub enabled: bool,
    /// Set when a fresh reply was consumed this tick; the caller renders the
    /// text into a bitmap once and uploads it.
    pub rasterize_needed: bool,
}

impl Companion {
    pub fn new() -> Self {
        Self {
            bridge: Bridge::open_default(),
            active: None,
            enabled: true,
            rasterize_needed: false,
        }
    }

    /// Polls the bridge and returns any actions the pet should perform.
    pub fn poll(&mut self) -> Vec<GlobalInput> {
        let mut inputs = Vec::new();
        if !self.enabled {
            return inputs;
        }
        let Some(bridge) = self.bridge.as_mut() else {
            return inputs;
        };
        let replies = bridge.poll();
        // Only the newest reply is shown; a backlog is collapsed to its tail so
        // the bubble never queues up lagging behind the conversation.
        if let Some(last) = replies.last() {
            match self.active.as_mut() {
                Some(active) => active.replace_text(last.text.clone()),
                None => self.active = Some(ActiveBubble::new(last.text.clone(), HOLD)),
            }
            self.rasterize_needed = true;
            if let Some(input) = action_for(&last.intent) {
                inputs.push(input);
            }
            if let Some(bridge) = self.bridge.as_ref() {
                bridge.commit_turn(last.bond_delta);
            }
        }
        inputs
    }

    /// Turns the companion off or back on. Off is a hard stop: no polling, no
    /// bubble, no bond bookkeeping; the pet behaves exactly as it did before
    /// the companion existed.
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        if !enabled {
            self.active = None;
            self.rasterize_needed = false;
        }
    }

    /// Advances the on-screen timers. Returns true while a bubble is showing.
    pub fn tick(&mut self, dt: Duration) -> bool {
        let Some(bubble) = self.active.as_mut() else {
            return false;
        };
        bubble.shown_for += dt;
        if bubble.expired(FADE) {
            self.active = None;
            return false;
        }
        true
    }
}

impl Default for Companion {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bubble_fades_out_after_hold_and_disappears() {
        let mut b = ActiveBubble::new("主人，我在呢喵～", Duration::from_millis(1000));
        b.shown_for = Duration::from_millis(500);
        assert_eq!(b.alpha(Duration::from_millis(500)), 1.);
        assert!(!b.expired(Duration::from_millis(500)));
        b.shown_for = Duration::from_millis(1500);
        let half = b.alpha(Duration::from_millis(1000));
        assert!((half - 0.5).abs() < 0.05, "half fade was {half}");
        // hold 1000ms + fade 700ms => expired at 1700ms
        b.shown_for = Duration::from_millis(1700);
        assert!(b.expired(Duration::from_millis(700)));
        b.shown_for = Duration::from_millis(1600);
        assert!(!b.expired(Duration::from_millis(700)));
    }

    #[test]
    fn bubble_sits_above_the_cat_and_stays_on_screen() {
        // Tail tip ends HEAD_GAP above the silhouette top reported by the renderer.
        let [x, y, w, h] = bubble_rect((500., 400.), 1.0, 110., 120., 40., (1440., 900.));
        assert!((x + w * 0.5 - 500.).abs() < 0.01);
        assert!((y + h - (400. - 110. - HEAD_GAP)).abs() < 0.01);
        // The head height scales with the cat.
        let [_, y, _, h] = bubble_rect((500., 400.), 1.5, 110., 120., 40., (1440., 900.));
        assert!((y + h - (400. - 110. * 1.5 - HEAD_GAP)).abs() < 0.01);
        // Near the left edge it is pushed inside the screen.
        let [x, _, w, _] = bubble_rect((4., 400.), 1.0, 110., 120., 40., (1440., 900.));
        assert!(x >= 2. && x + w <= 1440.);
        // Near the top it flips below the cat instead of clipping.
        let [_, y, _, _] = bubble_rect((500., 10.), 1.0, 110., 120., 40., (1440., 900.));
        assert!(y > 10.);
    }

    #[test]
    fn head_tracking_glides_towards_the_measured_top() {
        // Zero time leaves the value untouched.
        assert_eq!(approach(100., 150., Duration::ZERO, 12.), 100.);
        // One step moves part of the way and never overshoots.
        let mid = approach(100., 150., Duration::from_millis(16), 12.);
        assert!(mid > 100. && mid < 150., "mid was {mid}");
        // Converges monotonically to the target.
        let mut v = 100.;
        for _ in 0..120 {
            let next = approach(v, 150., Duration::from_millis(16), 12.);
            assert!(next >= v);
            v = next;
        }
        assert!((v - 150.).abs() < 0.5, "settled at {v}");
        // A long frame lands on the target instead of overshooting.
        assert!((approach(100., 150., Duration::from_secs(5), 12.) - 150.).abs() < 0.01);
    }

    #[test]
    fn intents_map_only_to_existing_pet_inputs() {
        assert_eq!(action_for("meow"), Some(GlobalInput::Meow));
        assert_eq!(action_for("playful"), Some(GlobalInput::Loading(true)));
        assert_eq!(action_for("cuddle"), None);
        // A novel intent from a future brain must not invent an action.
        assert_eq!(action_for("dance"), None);
    }

    #[test]
    fn disabled_companion_ignores_the_bridge_and_drops_the_bubble() {
        // A bridge pointing at an isolated temp root, so this test never reads
        // the real user outbox.
        let root = std::env::temp_dir().join(format!(
            "cat-companion-test-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("outbox.jsonl"),
            "{\"v\":1,\"seq\":1,\"text\":\"主人，我在呢喵～\",\"intent\":\"cuddle\",\"bond_delta\":0.05}\n",
        )
        .unwrap();
        let mut companion = Companion::new();
        companion.bridge = Some(Bridge::open(root.clone()));
        companion.active = Some(ActiveBubble::new("旧的", HOLD));
        companion.rasterize_needed = true;
        companion.set_enabled(false);
        assert!(!companion.enabled);
        assert!(companion.active.is_none());
        assert!(!companion.rasterize_needed);
        // A muted companion never polls, so the queued reply stays unread.
        assert!(companion.poll().is_empty());
        assert!(companion.active.is_none());
        // Re-enabling brings it back and the waiting reply is picked up once,
        // without resurrecting the bubble that was killed by muting.
        companion.set_enabled(true);
        assert!(companion.enabled);
        assert!(companion.active.is_none());
        let inputs = companion.poll();
        assert!(inputs.is_empty(), "cuddle maps to no pet action: {inputs:?}");
        assert_eq!(companion.active.as_ref().unwrap().text, "主人，我在呢喵～");
        // The reply was committed, so a second poll does not show it again.
        assert!(companion.poll().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
