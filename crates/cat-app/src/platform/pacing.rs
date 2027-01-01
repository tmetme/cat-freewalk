//! One scheduling policy for winit and Wayland. Keep a brief grace period between
//! pointer samples so an intermittent mouse doesn't toggle the rate every frame.
use crate::config::DisplayConfig;
use cat_core::{CatAction, MovementMode, RenderState};
use std::time::{Duration, Instant};

#[derive(Default)]
pub(super) struct FramePacer {
    pointer: Option<(f32, f32)>,
    last_move: Option<Instant>,
}

impl FramePacer {
    #[cfg(test)]
    pub(super) fn interval(
        &mut self,
        display: &DisplayConfig,
        frame: &RenderState,
        now: Instant,
    ) -> Duration {
        self.interval_with_fx(display, frame, now, false)
    }

    /// `fx_active` keeps the active frame rate while luminous trails or bursts
    /// are fading, so a three-second trail doesn't stutter as the cat settles.
    pub(super) fn interval_with_fx(
        &mut self,
        display: &DisplayConfig,
        frame: &RenderState,
        now: Instant,
        fx_active: bool,
    ) -> Duration {
        let active = display.fps_limit.clamp(15, 240);
        let idle = display.idle_fps.clamp(10, active);
        let sleep = display.sleep_fps.clamp(10, idle);
        let pointer = frame.has_cursor.then_some(frame.cursor_pos);
        if self.pointer.is_some() && self.pointer != pointer {
            self.last_move = pointer.map(|_| now);
        }
        self.pointer = pointer;
        let moving = self
            .last_move
            .is_some_and(|t| now.duration_since(t) < Duration::from_millis(200));
        let hz = if !display.dynamic_fps {
            active
        } else if !frame.has_cursor || !(frame.show_cat || frame.show_dot) {
            // The simulation accepts steps up to 100ms. Keep polling for tray actions.
            10
        } else if moving || (frame.show_cat && (fx_active || Self::animating(frame))) {
            active
        } else if frame.show_cat && frame.action == CatAction::Sleep {
            sleep
        } else {
            idle
        };
        Duration::from_secs_f64(1.0 / f64::from(hz))
    }

    fn animating(frame: &RenderState) -> bool {
        frame.preview.is_some()
            || frame.reaction.is_some()
            || frame.retreat_progress.is_some()
            || frame.movement_mode != MovementMode::Idle
            || frame.ripples.iter().any(Option::is_some)
            || !matches!(
                frame.action,
                CatAction::Idle | CatAction::Sit | CatAction::Sleep
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::AppConfig, skins::Skin};
    use cat_core::{CatAction, CatWorld, GlobalInput};
    use std::path::Path;

    fn rate(hz: u32) -> Duration {
        Duration::from_secs_f64(1. / f64::from(hz))
    }

    #[test]
    fn saves_power_at_rest_but_immediately_reacts_to_input_and_visible_dots() {
        let display = DisplayConfig::default();
        let mut clock = FramePacer::default();
        let mut frame = CatWorld::new(Default::default()).snapshot();
        let t = Instant::now();
        frame.has_cursor = true;
        frame.action = CatAction::Idle;
        assert_eq!(clock.interval(&display, &frame, t), rate(30));
        frame.action = CatAction::Sleep;
        assert_eq!(clock.interval(&display, &frame, t), rate(15));
        frame.cursor_pos = (53., 49.);
        assert_eq!(clock.interval(&display, &frame, t), rate(60));
        assert_eq!(
            clock.interval(&display, &frame, t + Duration::from_millis(80)),
            rate(60)
        );
        frame.show_cat = false;
        frame.show_dot = false;
        assert_eq!(
            clock.interval(&display, &frame, t + Duration::from_millis(100)),
            rate(10)
        );
        frame.show_dot = true;
        frame.cursor_pos = (59., 49.);
        assert_eq!(
            clock.interval(&display, &frame, t + Duration::from_millis(120)),
            rate(60)
        );
    }

    #[test]
    fn fading_magic_particles_hold_the_active_rate_while_the_cat_rests() {
        let display = DisplayConfig::default();
        let mut clock = FramePacer::default();
        let mut frame = CatWorld::new(Default::default()).snapshot();
        let t = Instant::now();
        frame.has_cursor = true;
        frame.action = CatAction::Sleep;
        assert_eq!(clock.interval(&display, &frame, t), rate(15));
        assert_eq!(
            clock.interval_with_fx(&display, &frame, t, true),
            rate(60)
        );
        assert_eq!(
            clock.interval_with_fx(&display, &frame, t, false),
            rate(15)
        );
        frame.show_cat = false;
        frame.show_dot = false;
        assert_eq!(
            clock.interval_with_fx(&display, &frame, t, true),
            rate(10)
        );
    }

    #[test]
    fn custom_caps_apply_to_both_event_loops_and_fixed_mode_is_preserved() {
        let mut clock = FramePacer::default();
        let mut frame = CatWorld::new(Default::default()).snapshot();
        frame.has_cursor = true;
        frame.action = CatAction::Sleep;
        let t = Instant::now();
        for (toml, hz) in [
            ("sleep_fps=10", 10),
            ("idle_fps=17\nsleep_fps=29", 17),
            ("fps_limit=20\nsleep_fps=50", 20),
            ("dynamic_fps=false\nfps_limit=72", 72),
            ("sleep_fps=0", 10),
        ] {
            let display: DisplayConfig = toml::from_str(toml).unwrap();
            assert_eq!(clock.interval(&display, &frame, t), rate(hz), "{toml}");
        }
    }

    #[test]
    fn sleeping_dragons_tea_preview_and_island_scroll_play_at_full_rate() {
        let mut config = AppConfig::default();
        let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/galleon-cel");
        config.current = Some(Skin::read(&path).unwrap());
        let mut clock = FramePacer::default();
        let mut world = CatWorld::new(config.to_physics_params());
        config.load_skin(&mut world, None);
        world.push_input(GlobalInput::PointerMove { x: 410., y: 270. });
        // A randomly selected sit clip can include the entire tea ceremony.
        for _ in 0..(60 * 40) {
            world.step(1. / 60.);
            if world.snapshot().action == CatAction::Sleep && world.snapshot().reaction.is_none() {
                break;
            }
        }
        let t = Instant::now();
        assert_eq!(world.snapshot().action, CatAction::Sleep);
        assert_eq!(
            clock.interval(&config.display, &world.snapshot(), t),
            rate(15)
        );
        world.preview_clip("tea", 0.25).unwrap();
        world.step(1. / 60.);
        assert_eq!(
            clock.interval(&config.display, &world.snapshot(), t),
            rate(60)
        );
        for _ in 0..60 {
            world.step(1. / 60.);
        }
        world.push_input(GlobalInput::Scroll {
            delta_x: 0.,
            delta_y: 1.,
        });
        for _ in 0..360 {
            world.step(1. / 60.);
            let frame = world.snapshot();
            if frame.reaction.is_some() && frame.action == CatAction::Idle {
                assert_eq!(clock.interval(&config.display, &frame, t), rate(60));
                return;
            }
        }
        panic!("no scroll reaction after waking up");
    }
}
