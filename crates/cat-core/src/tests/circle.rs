use super::*;
use std::f32::consts::{PI, TAU};

fn dragon() -> CatWorld {
    let mut w = ready();
    w.set_scale(0.5);
    w.set_movement(MovementProfile {
        slow: 46.,
        brisk: 82.,
        run: 155.,
        reverse: 31.,
    });
    let behavior: Behavior = serde_json::from_str(
        r#"{
        "turn_radius":55,
        "sleep_timing":{"rest":3.5,"wake":2.3},
        "replace_scroll":true,
        "personality":{"watch_secs":0.35, "pace":0.75},
        "rules":[
            {"on":"circle","play":[{"clip":"confused","seconds":3.8}]},
            {"on":"click_right","play":[{"clip":"grin","seconds":1.3}]},
            {"on":"scroll_up","play":[{"clip":"swipe","seconds":2.65}]}
        ]
    }"#,
    )
    .unwrap();
    behavior.validate_clips(|_| true).unwrap();
    w.set_behavior(Some(behavior));
    w
}

fn turn(a: f32, b: f32) -> f32 {
    ((b - a + PI).rem_euclid(TAU) - PI).abs()
}

#[test]
fn turns_use_the_walk_or_run_speed_even_during_a_reversal_and_retreat() {
    for fps in [15, 60, 144] {
        let mut w = dragon();
        let dt = 1. / fps as f32;
        let mut ran = false;
        let mut backed_up = false;
        for i in 0..fps * 18 {
            if i == 0 {
                cursor(&mut w, 100., 300.);
            }
            if i == fps * 2 {
                cursor(&mut w, 680., 220.);
            }
            let before = w.snapshot();
            w.step(dt);
            let s = w.snapshot();
            let rate = turn(before.yaw, s.yaw) / dt;
            assert!(rate < 2.83, "{fps} fps: {rate} rad/s at {i}: {s:?}");
            assert!((before.head_yaw - s.head_yaw).abs() < 4.3 * dt);
            if fps == 60 && s.retreat_progress.is_none() && before.retreat_progress.is_none() {
                let speed = before.cat_vel.0.hypot(before.cat_vel.1);
                assert!(
                    rate < speed.max(46.) / 55. + 0.01,
                    "{rate} rad/s at {speed} px/s"
                );
            }
            ran |= rate > 1.5;
            backed_up |= s.retreat_progress.is_some();
        }
        assert!(ran && backed_up);
        assert_clear_at_rest(&w.snapshot(), 0.5);
    }
}

fn orbit(w: &mut CatWorld, frame: i32, frames: i32, radius: f32) -> RenderState {
    let angle = TAU * frame as f32 / frames as f32;
    cursor(
        w,
        300. + radius * angle.cos(),
        300. + radius * angle.sin() * 0.85,
    );
    tick(w, 1)
}

#[test]
fn two_loops_plant_the_feet_ignore_more_turns_and_release_towards_the_latest_cursor() {
    for (radius, frames, direction) in [(16., 18, 1), (88., 54, -1), (205., 98, 1)] {
        let mut w = dragon();
        let mut planted = None;
        for i in 0..=frames * 2 {
            let s = orbit(&mut w, direction * i, frames, radius);
            assert!(!matches!(
                s.action,
                CatAction::SpinFall | CatAction::Purr360
            ));
            if s.reaction.is_some() {
                assert!(i as f32 >= 1.8 * frames as f32);
                planted = Some(s);
                break;
            }
        }
        let stop = planted.expect("no response after two laps");
        for i in 0..140 {
            let s = orbit(&mut w, i, 26, 135.);
            assert_eq!(s.cat_pos, stop.cat_pos);
            assert_eq!(s.yaw, stop.yaw);
            assert_eq!(s.gait, CatAction::Idle);
            assert!(s.reaction.unwrap().elapsed >= i as f32 * DT - 0.01);
            if i > 60 {
                assert!(s.head_yaw.abs() < 0.01);
            }
        }
        cursor(&mut w, 820., 300.);
        let held = tick(&mut w, 76);
        assert_eq!(held.cat_pos, stop.cat_pos);
        let mut distance = 0.;
        let mut previous = held;
        for _ in 0..120 {
            let s = tick(&mut w, 1);
            distance += turn(previous.yaw, s.yaw);
            previous = s;
        }
        assert!(previous.reaction.is_none());
        assert!(previous.cat_pos.0 > stop.cat_pos.0 + 30.);
        assert!(distance < PI + 0.4, "repaid old rotations: {distance}");
    }
}

#[test]
fn circles_while_rising_wait_for_the_last_frame_and_yield_to_deliberate_input() {
    let mut w = dragon();
    let asleep = tick(&mut w, 700);
    assert_eq!(asleep.action, CatAction::Sleep);
    for i in 0..=96 {
        let s = orbit(&mut w, i, 48, 72.);
        assert_eq!(s.action, CatAction::WakeUp);
        assert_eq!(s.cat_pos, asleep.cat_pos);
        assert!(s.reaction.is_none());
    }
    for expected in 0..=2 {
        let mut waking = w.clone();
        match expected {
            1 => tap(&mut waking, MouseButton::Right),
            2 => waking.push_input(GlobalInput::Scroll {
                delta_x: 0.,
                delta_y: 1.,
            }),
            _ => {}
        }
        let rising = tick(&mut waking, 35);
        assert_eq!(rising.action, CatAction::WakeUp);
        assert!(rising.reaction.is_none());
        let awake = tick(&mut waking, 12);
        assert_ne!(awake.action, CatAction::WakeUp);
        assert_eq!(awake.reaction.unwrap().rule, expected);
        if expected == 0 {
            assert_eq!(awake.cat_pos, asleep.cat_pos);
        }
    }
}

#[test]
fn a_lap_can_start_during_wake_and_finish_afterwards() {
    let mut w = dragon();
    tick(&mut w, 700);
    for i in 0..=180 {
        orbit(&mut w, i, 90, 135.);
    }
    assert_eq!(w.snapshot().reaction.unwrap().rule, 0);
}

#[test]
fn lower_frame_rates_preserve_fast_loops_and_batched_pointer_samples() {
    for (frames_per_lap, samples) in [(7.5, 1), (5., 1), (4., 4)] {
        let mut w = dragon();
        for i in 0..=(frames_per_lap * 2.) as i32 {
            for j in 0..samples {
                let angle = TAU * (i as f32 + j as f32 / samples as f32) / frames_per_lap;
                cursor(&mut w, 300. + angle.cos() * 48., 300. + angle.sin() * 42.);
            }
            w.step(1. / 15.);
        }
        assert!(
            w.snapshot().reaction.is_some(),
            "{frames_per_lap} frames, {samples} samples"
        );
    }
}

#[test]
fn small_hand_drawn_ellipses_do_not_count_as_alternating_shake_strokes() {
    for (fps, radius, aspect, seconds) in [
        (15, 15., 0.45, 0.35),
        (15, 15., 0.6, 0.35),
        (15, 15., 0.45, 0.6),
        (15, 24., 0.6, 0.45),
        (60, 42., 0.6, 0.6),
        (60, 15., 0.45, 0.8),
        (120, 15., 0.6, 0.6),
    ] {
        let mut w = dragon();
        let frames = fps as f32 * seconds;
        for i in 0..=(2.15 * frames) as i32 {
            let angle = TAU * i as f32 / frames;
            let r = radius * (1. + 0.06 * (2.3 * angle).sin());
            cursor(
                &mut w,
                300. + r * angle.cos() + angle,
                300. + aspect * r * angle.sin() + angle,
            );
            w.step(1. / fps as f32);
            assert!(!matches!(
                w.snapshot().action,
                CatAction::SpinFall | CatAction::Purr360
            ));
        }
        assert!(w.snapshot().reaction.is_some());
    }
}

#[test]
fn slanted_zigzags_are_not_circles_even_with_few_samples() {
    for fps in [15, 30, 60] {
        let mut w = dragon();
        for i in 0..48 {
            let a = TAU * i as f32 / 5.;
            let x = 31. * a.cos();
            cursor(&mut w, 300. + x, 300. + 0.7 * x + 4. * a.sin());
            w.step(1. / fps as f32);
            assert!(w.snapshot().reaction.is_none());
        }
    }
}

#[test]
fn disconnected_or_opposite_laps_do_not_stack_and_straight_shakes_still_work() {
    let mut jitter = dragon();
    for i in 0..96 {
        assert!(orbit(&mut jitter, i, 18, 6.).reaction.is_none());
    }
    for gap in [0, 32] {
        let mut w = dragon();
        for i in 0..=48 {
            orbit(&mut w, i, 48, 70.);
        }
        tick(&mut w, gap);
        for i in 1..=48 {
            assert!(
                orbit(&mut w, if gap == 0 { -i } else { i }, 48, 70.)
                    .reaction
                    .is_none()
            );
        }
    }
    let mut w = dragon();
    for i in 0..7 {
        cursor(&mut w, if i % 2 == 0 { 440. } else { 200. }, 300.);
        w.step(0.04);
    }
    assert_eq!(w.snapshot().action, CatAction::SpinFall);
    assert!(w.snapshot().reaction.is_none());
}

#[test]
fn slow_pivots_never_sprint_backwards() {
    let mut w = dragon();
    cursor(&mut w, 680., 300.);
    let mut fastest = 0.0f32;
    for _ in 0..300 {
        let s = tick(&mut w, 1);
        let (vx, vy) = s.cat_vel;
        let speed = vx.hypot(vy);
        if vx * s.yaw.cos() + vy / ELEV_SIN * s.yaw.sin() < 0. {
            assert!(speed <= 31.05, "ran backwards at {speed}: {s:?}");
        }
        fastest = fastest.max(speed);
    }
    assert!(fastest > 82.);
    assert!(w.snapshot().cat_pos.0 > 500.);
}

#[test]
fn turn_radius_rejects_out_of_range_values() {
    for radius in [-5., 0., 501.] {
        let b: Behavior =
            serde_json::from_value(serde_json::json!({"turn_radius":radius})).unwrap();
        assert!(b.validate_clips(|_| true).is_err());
    }
}

#[test]
fn a_global_speed_cap_applies_to_pivots_even_during_a_shake() {
    let mut w = dragon();
    cursor(&mut w, 760., 300.);
    tick(&mut w, 160);
    w.params.max_speed = 22.;
    let mut previous = w.snapshot();
    for i in 0..90 {
        if i < 7 {
            cursor(&mut w, if i % 2 == 0 { 440. } else { 200. }, 300.);
        }
        let s = tick(&mut w, 1);
        assert!(turn(previous.yaw, s.yaw) < 0.41 * DT);
        previous = s;
    }
}
