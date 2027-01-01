use super::*;
use serde_json::{Value, json};

fn timed_world(rules: Value) -> CatWorld {
    let behavior: Behavior = serde_json::from_value(json!({
        "sleep_timing":{"rest":3.5,"wake":2.3},
        "replace_scroll":true,
        "personality":{"watch_secs":0.35},
        "rules":rules,
    }))
    .unwrap();
    behavior.validate_clips(|_| true).unwrap();
    let mut w = ready();
    w.set_behavior(Some(behavior));
    w
}

fn wait_for(w: &mut CatWorld, action: CatAction) -> RenderState {
    (0..600)
        .map(|_| tick(w, 1))
        .find(|s| s.action == action)
        .expect("action not reached")
}

fn tea() -> CatWorld {
    timed_world(
        json!([{"on":"sit","play":[{"clip":"dust","seconds":2.0},{"clip":"tea","seconds":9.8}]}]),
    )
}

#[test]
fn finish_the_whole_seated_sequence_then_flatten_the_ground_and_lie_down() {
    let mut w = tea();
    let sitting = wait_for(&mut w, CatAction::Sit);
    assert_eq!(sitting.reaction.unwrap().step, 0);
    let sipping = tick(&mut w, 700);
    assert_eq!(sipping.reaction.unwrap().step, 1);
    assert_eq!(sipping.action, CatAction::Sit);
    assert_eq!(sipping.cat_pos, sitting.cat_pos);
    let preparing = wait_for(&mut w, CatAction::LieDown);
    assert!(preparing.reaction.is_none());
    assert_eq!(preparing.action_progress, 0.);
    let lying = tick(&mut w, 105);
    assert_eq!(lying.action, CatAction::LieDown);
    assert!((lying.action_progress - 0.5).abs() < 0.001);
    assert_eq!(tick(&mut w, 106).action, CatAction::Sleep);
}

#[test]
fn delayed_sleep_returns_to_the_start_of_sitting_without_rerolling_tea() {
    let mut w = tea();
    w.params.idle_sleep_secs = 20.;
    wait_for(&mut w, CatAction::Sit);
    let s = tick(&mut w, 710);
    assert_eq!(s.action, CatAction::Sit);
    assert!(s.anim_time < 0.1);
    assert!(s.reaction.is_none());
    assert!(tick(&mut w, 30).reaction.is_none());
}

#[test]
fn movement_cancels_tea_before_the_first_step() {
    let mut w = tea();
    wait_for(&mut w, CatAction::Sit);
    let sitting = tick(&mut w, 260);
    cursor(&mut w, 750., 400.);
    assert!(w.snapshot().reaction.is_none());
    let walking = tick(&mut w, 32);
    assert_ne!(walking.cat_pos, sitting.cat_pos);
    assert!(walking.reaction.is_none());
}

#[test]
fn fast_motion_cannot_skip_a_timed_rise_or_move_the_feet_early() {
    for fps in [15, 60, 144] {
        let mut w = timed_world(json!([]));
        let sleeping = wait_for(&mut w, CatAction::Sleep);
        for i in 0..(fps * 2) {
            cursor(&mut w, 640. + i as f32, 500.);
            w.step(1. / fps as f32);
            let s = w.snapshot();
            assert_eq!(s.action, CatAction::WakeUp);
            assert!(s.lift.abs() < 0.001);
            assert_eq!(s.cat_pos, sleeping.cat_pos);
        }
        assert!((w.snapshot().action_progress - 2. / 2.3).abs() < 0.001);
        let moving = tick(&mut w, 27);
        assert_ne!(moving.cat_pos, sleeping.cat_pos);
        assert_ne!(moving.action, CatAction::WakeUp);
    }
}

#[test]
fn interrupted_preparation_keeps_its_actual_starting_pose() {
    let mut w = timed_world(json!([]));
    wait_for(&mut w, CatAction::LieDown);
    let patting = tick(&mut w, 5);
    cursor(&mut w, 790., 300.);
    let rising = w.snapshot();
    assert_eq!(rising.action, CatAction::WakeUp);
    assert_eq!(rising.wake_from_lie_down, Some(patting.anim_time));
}

#[test]
fn scroll_and_clicks_wait_for_the_last_wake_frame_and_play_the_latest_gesture_once() {
    let mut w = timed_world(json!([
        {"on":"scroll_up","play":[{"clip":"swipe","seconds":3}]},
        {"on":"click_right","play":[{"clip":"grin","seconds":3}]},
        {"on":"double_click","play":[{"clip":"dance","seconds":3}]}
    ]));
    let sleeping = wait_for(&mut w, CatAction::Sleep);
    for expected in 0..3 {
        let mut world = w.clone();
        world.push_input(GlobalInput::Scroll {
            delta_x: 0.,
            delta_y: 1.,
        });
        tick(&mut world, 18);
        if expected == 1 {
            tap(&mut world, MouseButton::Right);
        }
        if expected == 2 {
            tap(&mut world, MouseButton::Left);
            tick(&mut world, 8);
            tap(&mut world, MouseButton::Left);
        }
        for _ in 0..100 {
            let s = tick(&mut world, 1);
            assert_eq!(s.action, CatAction::WakeUp);
            assert_eq!(s.cat_pos, sleeping.cat_pos);
            assert!(s.reaction.is_none());
        }
        let reaction = (0..24).find_map(|_| tick(&mut world, 1).reaction).unwrap();
        assert_eq!(reaction.rule, expected);
        assert!(reaction.elapsed < 0.02);
        assert!(tick(&mut world, 35).reaction.unwrap().elapsed > 0.55);
    }
}

#[test]
fn held_drag_after_waking_respects_mouse_up() {
    let mut w = timed_world(json!([]));
    wait_for(&mut w, CatAction::Sleep);
    w.push_input(GlobalInput::MouseDown(MouseButton::Left));
    cursor(&mut w, 600., 400.);
    assert_eq!(tick(&mut w, 112).action, CatAction::WakeUp);
    assert_eq!(tick(&mut w, 30).action, CatAction::Stretch);
    w.push_input(GlobalInput::MouseUp(MouseButton::Left));
    assert_ne!(tick(&mut w, 1).action, CatAction::Stretch);
}

#[test]
fn invalid_sleep_durations_do_not_reach_playback() {
    for (rest, wake) in [(0., 2.), (3., -1.), (12.1, 1.), (2., 99.)] {
        let b: Behavior =
            serde_json::from_value(json!({"sleep_timing":{"rest":rest,"wake":wake}})).unwrap();
        assert!(b.validate_clips(|_| true).is_err());
    }
}

#[test]
fn a_click_combo_finishes_before_the_idle_lottery() {
    let mut w = timed_world(json!([
        {"on":"click_right","play":[{"clip":"grin","seconds":4.0}]},
        {"on":"sit","play":[{"clip":"tea","seconds":11.8}]}
    ]));
    tap(&mut w, MouseButton::Right);
    let grin = tick(&mut w, 210);
    assert_eq!(grin.reaction.unwrap().rule, 0);
    assert_eq!(grin.action, CatAction::Idle);
    let sit = wait_for(&mut w, CatAction::Sit);
    assert_eq!(sit.reaction.unwrap().rule, 1);
}

#[test]
fn the_departure_watch_does_not_twitch_a_sleeping_head_before_rising() {
    let mut w = timed_world(json!([]));
    wait_for(&mut w, CatAction::Sleep);
    cursor(&mut w, 30., 200.);
    let waking = tick(&mut w, 9);
    assert_eq!(waking.action, CatAction::WakeUp);
    assert!(waking.head_yaw.abs() < 0.001);
}
