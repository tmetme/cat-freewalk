use super::*;
use serde_json::{Value, json};

fn sheet(behavior: Value) -> Result<SpriteSheetMeta, serde_json::Error> {
    let mut meta = serde_json::to_value(SpriteSheetMeta::builtin_default()).unwrap();
    meta["behavior"] = behavior;
    SpriteSheetMeta::from_json_str(&meta.to_string())
}

#[test]
fn rules_are_validated_for_both_formats_before_playback() {
    for invalid in [
        json!({"rules":[{"on":"click_left","play":[{"clip":"oops","seconds":1}]}]}),
        json!({"rules":[{"on":"click_left","play":[{"clip":"idle","seconds":0}]}]}),
        json!({"rules":[{"on":"click_left","chance":1.1,"set_mood":"happy"}]}),
        json!({"rules":[{"on":"sit","cooldown":-1,"set_mood":"happy"}]}),
        json!({"rules":[{"on":"sit","when":{"max_energy":0.2,"min_energy":0.8},"set_mood":"a"}]}),
        json!({"rules":[{"on":"run","when":{"min_distance":-1},"set_mood":"a"}]}),
        json!({"rules":[{"on":"sleep","when":{"mood":""},"set_mood":"a"}]}),
        json!({"rules":[{"on":"hover","play":[]}]}),
        json!({"rules":[{"on":"not_an_event","set_mood":"x"}]}),
        json!({"rules":[{"on":"walk","script":"bad","set_mood":"x"}]}),
        json!({"personality":{"pace":99}}),
        json!({"replace_scroll":"yes"}),
    ] {
        assert!(sheet(invalid.clone()).is_err(), "{invalid}");
    }
    let meta =
        sheet(json!({"rules":[{"on":"hover","play":[{"clip":"idle","seconds":1}]}]})).unwrap();
    let toml = toml::to_string(&meta).unwrap();
    assert_eq!(SpriteSheetMeta::from_toml_str(&toml).unwrap(), meta);
    assert!(
        SpriteSheetMeta::from_toml_str(&toml.replace("seconds = 1.0", "seconds = nan")).is_err()
    );
    assert!(
        SpriteSheetMeta::from_toml_str(&toml.replace("clip = \"idle\"", "clip = \"oops\""))
            .is_err()
    );
}

#[test]
fn double_click_selects_a_timed_sequence_and_preserves_default_physics() {
    let meta = sheet(json!({"rules":[
        {"on":"click_left","set_mood":"ready"},
        {"on":"double_click","when":{"mood":"ready"},"set_mood":"dancing",
         "play":[{"clip":"shake","seconds":0.22},{"clip":"rest","seconds":0.47}]},
        {"on":"idle","set_mood":"interrupted"}
    ]}))
    .unwrap();
    for fps in [15, 60, 240] {
        let mut world = ready();
        world.set_behavior(meta.behavior.clone());
        tap(&mut world, MouseButton::Left);
        assert_eq!(world.mood(), "ready");
        tick(&mut world, 7);
        tap(&mut world, MouseButton::Left);
        assert_eq!(world.mood(), "dancing");
        assert_eq!(meta.resolve_state(&world.snapshot()).v0, 14. / 15.);
        for _ in 0..fps / 3 {
            world.step(1. / fps as f32);
        }
        let s = world.snapshot();
        assert!(s.ripples[1].is_some());
        let r = s.reaction.unwrap();
        assert_eq!((r.rule, r.step), (1, 1));
        assert!((r.elapsed - (1. / 3. - 0.22)).abs() < 0.001);
        assert_eq!(meta.resolve_state(&s).v0, 9. / 15.);
        assert_eq!(world.mood(), "dancing");
        assert!(tick(&mut world, 23).reaction.is_none());
    }
}

#[test]
fn priority_probability_cooldown_and_distance_are_checked_at_the_event() {
    let meta = sheet(json!({"rules":[
        {"on":"click_right","chance":0,"set_mood":"never"},
        {"on":"click_right","when":{"min_distance":200},"set_mood":"far"},
        {"on":"click_right","when":{"min_energy":0.1},"cooldown":1,"set_mood":"yes"},
        {"on":"click_right","set_mood":"later"}
    ]}))
    .unwrap();
    let mut w = ready();
    w.set_behavior(meta.behavior);
    tap(&mut w, MouseButton::Right);
    assert_eq!(w.mood(), "yes");
    tick(&mut w, 7);
    tap(&mut w, MouseButton::Right);
    assert_eq!(w.mood(), "later");
    tick(&mut w, 60);
    tap(&mut w, MouseButton::Right);
    assert_eq!(w.mood(), "yes");
    tick(&mut w, 5); // right-button debounce
    cursor(&mut w, 800., 300.);
    tap(&mut w, MouseButton::Right);
    assert_eq!(w.mood(), "far");
}

#[test]
fn hover_only_once_and_manual_interactions_preempt_it() {
    let mut w = ready();
    w.set_behavior(sheet(json!({"hover_after":0.5,"rules":[
        {"on":"spawn","set_mood":"new"},
        {"on":"retreat","when":{"mood":"new"},"set_mood":"aside"},
        {"on":"hover","when":{"mood":"aside"},"set_mood":"paused","play":[{"clip":"idle","seconds":0.2}]},
        {"on":"hover","set_mood":"again"},
        {"on":"drag_start","set_mood":"dragging"},
        {"on":"drag_end","set_mood":"done"}
    ]})).unwrap().behavior);
    assert_eq!(w.mood(), "new");
    tick(&mut w, 25);
    assert_eq!(w.mood(), "aside");
    assert!(tick(&mut w, 7).reaction.is_none()); // finish the backstep first
    assert!(tick(&mut w, 86).reaction.is_some());
    tick(&mut w, 70);
    assert_eq!(w.mood(), "paused");
    w.push_input(GlobalInput::MouseDown(MouseButton::Left));
    cursor(&mut w, 330., 330.);
    assert_eq!(w.mood(), "dragging");
    w.push_input(GlobalInput::MouseUp(MouseButton::Left));
    assert_eq!(w.mood(), "done");
    tick(&mut w, 210);
    assert_eq!(w.mood(), "again");
}

#[test]
fn screen_change_keeps_mood_and_cooldown_but_forgets_local_gestures() {
    let mut w = ready();
    w.set_behavior(
        sheet(json!({"initial_mood":"one","rules":[
            {"on":"click_left","cooldown":1,"set_mood":"two","play":[{"clip":"idle","seconds":1}]},
            {"on":"double_click","set_mood":"bad"}
        ]}))
        .unwrap()
        .behavior,
    );
    tap(&mut w, MouseButton::Left);
    assert!(w.snapshot().reaction.is_some());
    w.switch_screen(1024., 768., 300., 300.);
    assert_eq!(w.mood(), "two");
    tap(&mut w, MouseButton::Left);
    assert!(w.snapshot().reaction.is_none());
    assert_eq!(w.mood(), "two");
    w.set_behavior(None);
    assert_eq!(w.mood(), "calm");
}

#[test]
fn personality_affects_pursuit_and_defaults_are_neutral() {
    let chase = |personality: Value| {
        let mut w = ready();
        w.set_behavior(sheet(personality).unwrap().behavior);
        cursor(&mut w, 900., 300.);
        tick(&mut w, 18)
    };
    assert_eq!(chase(Value::Null), chase(json!({})));
    let slow = chase(json!({"personality":{"pace":0.65,"curiosity":0.1,"stamina":0.2}}));
    let fast = chase(json!({"personality":{"pace":1.25,"curiosity":0.95,"stamina":0.8}}));
    assert!(fast.cat_pos.0 > slow.cat_pos.0 + 40.);
}

#[test]
fn named_moods_can_change_pace_and_inherit_other_traits() {
    fn chase(mood: &str) -> RenderState {
        let meta = sheet(json!({
            "personality":{"pace":0.65,"curiosity":0.95,"stamina":0.8},
            "moods":{"excited":{"pace":1.25},"full":{"pace":1.25,"curiosity":0.95,"stamina":0.8}},
            "rules":[{"on":"spawn","set_mood":mood}]
        }))
        .unwrap();
        let mut w = CatWorld::new(PhysicsParams::default());
        w.set_behavior(meta.behavior);
        cursor(&mut w, 300., 300.);
        cursor(&mut w, 900., 300.);
        tick(&mut w, 18)
    }
    let fast = chase("excited");
    assert_eq!(fast, chase("full"));
    assert!(fast.cat_pos.0 > chase("back_to_base").cat_pos.0 + 40.);
    assert!(sheet(json!({"moods":{"excited":{"pace":-1}}})).is_err());
}

#[test]
fn waking_up_cancels_a_long_sleep_clip_and_rearms_hover() {
    let mut w = ready();
    w.set_behavior(
        sheet(json!({"rules":[
            {"on":"sleep","play":[{"clip":"rest","seconds":60}]},
            {"on":"wake","set_mood":"awake"}
        ]}))
        .unwrap()
        .behavior,
    );
    assert!(tick(&mut w, 300).reaction.is_some());
    cursor(&mut w, 600., 500.);
    assert!(w.snapshot().reaction.is_none());
    assert_eq!(w.mood(), "awake");
}

#[test]
fn wheel_bursts_fire_once_and_a_new_gesture_cancels_a_sequence() {
    let mut w = ready();
    w.set_behavior(
        sheet(json!({"rules":[
            {"on":"scroll_up","play":[{"clip":"shake","seconds":0.6}]},
            {"on":"scroll_down","set_mood":"down"},
            {"on":"click_left","play":[{"clip":"click_left","seconds":1}]}
        ]}))
        .unwrap()
        .behavior,
    );
    let scroll = GlobalInput::Scroll {
        delta_x: 0.,
        delta_y: 1.,
    };
    w.push_input(scroll);
    tick(&mut w, 4);
    w.push_input(scroll);
    assert!(w.snapshot().reaction.unwrap().elapsed > 0.06);
    w.push_input(GlobalInput::Scroll {
        delta_x: 3.,
        delta_y: 1.,
    });
    assert_eq!(w.mood(), "down");
    assert!(w.snapshot().reaction.is_none());
    w.push_input(GlobalInput::MouseDown(MouseButton::Left));
    assert!(w.snapshot().reaction.is_some());
    cursor(&mut w, 350., 300.);
    assert!(w.snapshot().reaction.is_none());
}

const SCROLL_UP: GlobalInput = GlobalInput::Scroll {
    delta_x: 0.,
    delta_y: 1.,
};
const SCROLL_DOWN: GlobalInput = GlobalInput::Scroll {
    delta_x: 2.,
    delta_y: 1.,
};

fn custom_scroll() -> Behavior {
    sheet(json!({"replace_scroll":true,"rules":[
        {"on":"scroll_up","play":[{"clip":"click_left","seconds":0.4},{"clip":"idle","seconds":0.9}]},
        {"on":"scroll_down","play":[{"clip":"click_right","seconds":0.8}]},
        {"on":"sleep","play":[{"clip":"rest","seconds":60}]}
    ]}))
    .unwrap().behavior.unwrap()
}

#[test]
fn replacing_scroll_preserves_facing_and_runs_once_per_gesture_and_sequence() {
    let mut w = ready();
    w.set_behavior(Some(custom_scroll()));
    let before = w.snapshot();
    w.push_input(SCROLL_UP);
    let s = tick(&mut w, 12);
    assert_eq!(s.action, CatAction::Idle);
    assert_eq!(s.roll_angle, 0.);
    assert!((s.yaw - before.yaw).abs() < 0.001);
    assert_eq!(s.cat_pos, before.cat_pos);
    // A quiet pause and then a reversal during the same sequence must
    // neither restart the selected clip nor pick another one.
    w.push_input(SCROLL_DOWN);
    assert_eq!(w.snapshot().reaction, s.reaction);
    let r = tick(&mut w, 24).reaction.unwrap();
    assert_eq!((r.rule, r.step), (0, 1));
    for i in 0..10 {
        w.push_input(if i % 2 == 0 { SCROLL_UP } else { SCROLL_DOWN });
        assert_ne!(tick(&mut w, 6).action, CatAction::Roll);
    }
    assert!(w.snapshot().reaction.is_none());
    tick(&mut w, 6);
    w.push_input(SCROLL_DOWN);
    assert_eq!(w.snapshot().reaction.unwrap().rule, 1);
}

#[test]
fn replacing_scroll_wakes_before_playback_and_never_rolls_after_a_strike() {
    let mut w = ready();
    w.set_behavior(Some(custom_scroll()));
    assert_eq!(tick(&mut w, 300).action, CatAction::Sleep);
    w.push_input(SCROLL_UP);
    let rising = tick(&mut w, 16);
    assert_eq!(rising.action, CatAction::WakeUp);
    assert_eq!(rising.wake_from_lie_down, None);
    assert!(rising.reaction.is_none());
    w.push_input(SCROLL_DOWN);
    let awake = tick(&mut w, 46);
    assert_eq!(awake.action, CatAction::Idle);
    let r = awake.reaction.unwrap();
    assert_eq!(r.rule, 0);
    assert!(r.elapsed < 0.05);
    assert_eq!(tick(&mut w, 68).action, CatAction::Idle);
    tap(&mut w, MouseButton::Right);
    assert!(w.snapshot().reaction.is_none());
    tick(&mut w, 19);
    w.push_input(SCROLL_DOWN);
    let s = tick(&mut w, 8);
    assert_ne!(s.action, CatAction::Roll);
    assert_eq!(s.reaction.unwrap().rule, 1);
}

#[test]
fn replacing_scroll_remembers_partial_rest_and_a_new_click_cancels_the_pending_clip() {
    let mut w = ready();
    w.set_behavior(Some(custom_scroll()));
    let lowering = (0..300)
        .map(|_| tick(&mut w, 1))
        .find(|s| s.action == CatAction::LieDown && s.anim_time > 0.3)
        .unwrap();
    w.push_input(SCROLL_DOWN);
    let rising = tick(&mut w, 3);
    assert_eq!(rising.action, CatAction::WakeUp);
    assert_eq!(rising.wake_from_lie_down, Some(lowering.anim_time));
    tap(&mut w, MouseButton::Right);
    for _ in 0..90 {
        let s = tick(&mut w, 1);
        assert!(s.wake_from_lie_down.is_none());
        assert!(s.reaction.is_none());
        assert_ne!(s.action, CatAction::Roll);
    }
}

#[test]
fn replacing_scroll_cancels_an_old_roll_and_switching_back_restores_it() {
    let mut w = ready();
    w.push_input(SCROLL_UP);
    assert_eq!(tick(&mut w, 3).action, CatAction::Roll);
    w.set_behavior(Some(custom_scroll()));
    w.push_input(SCROLL_UP);
    let s = tick(&mut w, 4);
    assert_ne!(s.action, CatAction::Roll);
    assert_eq!(s.roll_angle, 0.);
    assert!(s.reaction.is_some());
    w.set_behavior(None);
    w.push_input(SCROLL_UP);
    assert_eq!(tick(&mut w, 4).action, CatAction::Roll);
}

#[test]
fn long_walk_rules_end_when_backing_up_and_never_mask_the_probe() {
    let mut w = ready();
    w.set_behavior(
        sheet(json!({"rules":[
            {"on":"walk","play":[{"clip":"click_left","seconds":60}]},
            {"on":"run","play":[{"clip":"click_right","seconds":60}]},
            {"on":"retreat","set_mood":"careful"},
            {"on":"sleep","set_mood":"sleepy"}
        ]}))
        .unwrap()
        .behavior,
    );
    cursor(&mut w, 710., 300.);
    let mut walking = false;
    let mut probed = false;
    for _ in 0..400 {
        let s = tick(&mut w, 1);
        if s.retreat_progress.is_some() {
            probed = true;
            assert!(s.reaction.is_none());
            assert_eq!(w.mood(), "careful");
        } else if matches!(s.action, CatAction::Run | CatAction::Walk) {
            walking |= s.reaction.is_some();
        }
    }
    assert!(walking && probed);
    assert_eq!(w.mood(), "sleepy");
}

#[test]
fn a_click_combo_defers_hover_until_the_last_clip_finishes() {
    let mut w = ready();
    w.set_behavior(
        sheet(json!({"rules":[
            {"on":"click_left","play":[{"clip":"click_left","seconds":3}]},
            {"on":"hover","set_mood":"finished"}
        ]}))
        .unwrap()
        .behavior,
    );
    tap(&mut w, MouseButton::Left);
    tick(&mut w, 165);
    assert_eq!(w.mood(), "calm");
    tick(&mut w, 20);
    assert_eq!(w.mood(), "finished");
}

fn watching_world() -> CatWorld {
    let mut w = ready();
    let meta = sheet(json!({
        "personality": {"watch_secs": 0.35, "curiosity": 0.16, "pace": 0.75}
    }))
    .unwrap();
    w.set_behavior(meta.behavior);
    w.set_movement(MovementProfile {
        slow: 46.,
        brisk: 82.,
        run: 155.,
        reverse: 31.,
    });
    w
}

#[test]
fn watch_once_while_the_pointer_keeps_moving_then_follow_the_recorded_trail() {
    for fps in [15, 60, 240] {
        let mut w = watching_world();
        let pos = w.snapshot().cat_pos;
        for frame in 1..=fps {
            let t = frame as f32 / fps as f32;
            cursor(&mut w, 245. - t * 250., 220.);
            w.step(1. / fps as f32);
            let s = w.snapshot();
            if t <= 0.34 {
                assert_eq!(s.cat_pos, pos, "watching at {t}, {fps} Hz");
                assert_eq!(s.gait, CatAction::Idle);
                assert_eq!(s.cursor_pos, (245. - t * 250., 220.));
                assert!(s.head_yaw.abs() > 0.01);
            } else if t >= 0.6 {
                // The route starts diagonally. A turning foot may travel
                // sideways before the whole body faces the destination.
                let moved = (s.cat_pos.0 - pos.0).hypot(s.cat_pos.1 - pos.1);
                assert!(moved > 1., "still waiting at {t}, {fps} Hz");
            }
        }
        assert!(w.snapshot().cat_pos.0 < pos.0 - 15.);
    }
}

#[test]
fn watch_delay_rearms_after_a_nap_and_does_not_delay_backing_up() {
    let mut w = watching_world();
    let waiting = tick(&mut w, 24);
    assert_eq!(waiting.retreat_progress, Some(0.));
    let asleep = tick(&mut w, 450);
    assert_eq!(asleep.action, CatAction::Sleep);
    cursor(&mut w, 30., 200.);
    let watching = tick(&mut w, 18);
    assert_eq!(watching.cat_pos, asleep.cat_pos);
    assert_ne!(tick(&mut w, 22).cat_pos, asleep.cat_pos);
}

#[test]
fn watch_delay_does_not_mask_clicks_or_drag_and_is_cancelled_by_skin_switch() {
    for mode in ["tap", "drag", "switch"] {
        let mut w = watching_world();
        cursor(&mut w, 110., 280.);
        let initial = w.snapshot().cat_pos;
        assert_eq!(tick(&mut w, 4).cat_pos, initial);
        match mode {
            "drag" => {
                w.push_input(GlobalInput::MouseDown(MouseButton::Left));
                cursor(&mut w, 30., 280.);
                assert_eq!(w.snapshot().action, CatAction::Stretch);
            }
            "tap" => tap(&mut w, MouseButton::Middle),
            _ => w.set_behavior(None),
        }
        assert_ne!(tick(&mut w, 8).cat_pos, initial, "{mode}");
    }
}

#[test]
fn watch_duration_is_bounded_and_overridable_per_mood() {
    for seconds in [-0.1, 1.51] {
        assert!(sheet(json!({"personality":{"watch_secs":seconds}})).is_err());
        assert!(sheet(json!({"moods":{"lost":{"watch_secs":seconds}}})).is_err());
    }
    let mut w = ready();
    w.set_behavior(
        sheet(json!({
            "personality":{"watch_secs":0.0},
            "moods":{"lost":{"watch_secs":1.5}},
            "initial_mood":"lost"
        }))
        .unwrap()
        .behavior,
    );
    let initial = w.snapshot().cat_pos;
    cursor(&mut w, 240., 280.);
    assert_eq!(tick(&mut w, 80).cat_pos, initial);
    assert_ne!(tick(&mut w, 25).cat_pos, initial);
}

#[test]
fn watch_delay_looks_toward_the_pointer_while_waking_even_after_a_tiny_nudge() {
    for nudge in [false, true] {
        let mut w = watching_world();
        let asleep = tick(&mut w, 470);
        assert_eq!(asleep.action, CatAction::Sleep);
        if nudge {
            cursor(&mut w, 294., 300.);
            tick(&mut w, 1);
        }
        cursor(&mut w, 30., 200.);
        let s = tick(&mut w, 9);
        assert_eq!(s.cat_pos, asleep.cat_pos);
        assert!(s.head_yaw.abs() > 0.05);
        assert!(s.lift.abs() < 0.01);
        assert_ne!(tick(&mut w, 30).cat_pos, asleep.cat_pos);
    }
}
