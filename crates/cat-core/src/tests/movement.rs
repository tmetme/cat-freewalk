use super::*;

const TURTLE: MovementProfile = MovementProfile {
    slow: 32.,
    brisk: 58.,
    run: 125.,
    reverse: 29.,
};

#[test]
fn movement_profile_validates_all_limits_and_survives_display_changes() {
    assert_eq!(
        serde_json::from_str::<MovementProfile>(
            r#"{"slow":32, "brisk":58, "run":125, "reverse":29}"#
        )
        .unwrap(),
        TURTLE
    );
    assert!(TURTLE.validate().is_ok());
    for p in [
        MovementProfile { slow: 0., ..TURTLE },
        MovementProfile {
            brisk: 31.,
            ..TURTLE
        },
        MovementProfile {
            reverse: 126.,
            ..TURTLE
        },
        MovementProfile {
            run: f32::NAN,
            ..TURTLE
        },
    ] {
        assert!(p.validate().is_err(), "{p:?}");
    }
    let mut world = ready();
    world.set_movement(TURTLE);
    world.switch_screen(2000., 1600., 300., 300.);
    assert_eq!(world.movement(), TURTLE);
}

fn bounded(w: &mut CatWorld, dt: f32) -> RenderState {
    let before = w.snapshot().cat_pos;
    w.step(dt);
    let s = w.snapshot();
    let speed = (s.cat_pos.0 - before.0).hypot(s.cat_pos.1 - before.1) / dt;
    let p = w.movement();
    let limit = if s.retreat_progress.is_some() {
        p.reverse
    } else {
        p.run
    }
    .min(w.params.max_speed);
    assert!(
        speed <= limit + 0.06,
        "{:?} actual speed {speed} > {limit}",
        s.action
    );
    assert!(s.cat_vel.0.hypot(s.cat_vel.1) <= limit + 0.06);
    s
}

#[test]
fn movement_ceiling_applies_to_pursuit_drag_dash_shake_and_wheel_at_any_scale() {
    for fps in [15, 60, 240] {
        for scale in [0.35, 1., 3.] {
            let mut w = ready();
            w.set_scale(scale);
            w.set_movement(TURTLE);
            let dt = 1. / fps as f32;
            cursor(&mut w, 4500., -800.);
            for _ in 0..fps {
                bounded(&mut w, dt);
            }
            tap(&mut w, MouseButton::Middle);
            for _ in 0..fps {
                bounded(&mut w, dt);
            }
            w.push_input(GlobalInput::MouseDown(MouseButton::Left));
            cursor(&mut w, 80., 1300.);
            for _ in 0..fps {
                bounded(&mut w, dt);
            }
            w.push_input(GlobalInput::MouseUp(MouseButton::Left));
            w.push_input(GlobalInput::Scroll {
                delta_x: 0.,
                delta_y: 50.,
            });
            for i in 0..fps * 5 {
                if i < fps && i % (fps / 10) == 0 {
                    cursor(
                        &mut w,
                        if (i / (fps / 10)) % 2 == 0 {
                            900.
                        } else {
                            540.
                        },
                        600.,
                    );
                }
                bounded(&mut w, dt);
            }
        }
    }
}

#[test]
fn a_short_slow_retreat_and_click_return_stay_within_the_skin_limits() {
    let mut w = ready();
    w.set_movement(TURTLE);
    let mut reversed = false;
    for _ in 0..420 {
        reversed |= bounded(&mut w, DT).movement_mode == MovementMode::Reverse;
    }
    assert!(reversed);
    assert_clear_at_rest(&w.snapshot(), 1.);
    tap(&mut w, MouseButton::Left);
    for _ in 0..120 {
        let s = bounded(&mut w, DT);
        if s.click_ripple.is_some() {
            let (x, y) = hotspot(&s, 1.);
            assert!((x - 300.).hypot(y - 300.) < 3.);
            return;
        }
    }
    panic!("click did not land");
}

#[test]
fn moving_during_a_right_click_keeps_the_underlying_steps_and_speed_limit() {
    for fps in [15, 60, 240] {
        let mut w = ready();
        w.set_movement(TURTLE);
        w.set_behavior(Some(
            serde_json::from_str(
                r#"{"rules":[{"on":"click_right","play":[{"clip":"idle","seconds":2}]}]}"#,
            )
            .unwrap(),
        ));
        let dt = 1. / fps as f32;
        tap(&mut w, MouseButton::Right);
        let mut phase = w.snapshot().gait_phase;
        let mut striking = false;
        for frame in 1..=fps {
            cursor(&mut w, 300. - 450. * frame as f32 * dt, 300.);
            let s = bounded(&mut w, dt);
            assert!(s.reaction.is_some());
            if s.cat_vel.0.abs() > TURTLE.brisk {
                striking |= s.action == CatAction::PawRight;
                assert!(matches!(s.gait, CatAction::Walk | CatAction::Run));
                assert_ne!(phase, s.gait_phase);
            }
            phase = s.gait_phase;
        }
        assert!(striking);
    }
}

#[test]
fn a_right_click_during_a_short_backstep_advances_steps_on_the_way_back() {
    let mut w = ready();
    w.set_movement(TURTLE);
    let s = (0..120)
        .map(|_| bounded(&mut w, DT))
        .find(|s| s.retreat_progress.is_some_and(|p| p > 0.08))
        .unwrap();
    tap(&mut w, MouseButton::Right);
    let next = bounded(&mut w, DT);
    assert_eq!(next.action, CatAction::PawRight);
    assert!(next.cat_vel.0.hypot(next.cat_vel.1) > TURTLE.brisk);
    assert!(matches!(next.gait, CatAction::Walk | CatAction::Run));
    assert_ne!(next.gait_phase, s.gait_phase);
}

#[test]
fn preview_uses_live_sheet_and_expires_without_suppressing_input() {
    let mut w = ready();
    let meta = SpriteSheetMeta::builtin_default();
    for (name, time) in [
        ("", 1.),
        ("  ", 1.),
        ("坏", f32::NAN),
        ("x", 0.),
        ("x", 61.),
    ] {
        assert!(w.preview_clip(name, time).is_err());
    }
    assert!(w.preview_clip(&"土".repeat(22), 0.1).is_err());
    w.preview_clip("rest", 0.25).unwrap();
    tap(&mut w, MouseButton::Left);
    let s = tick(&mut w, 11);
    assert_eq!(s.preview.unwrap().name(), "rest");
    assert!(s.click_ripple.is_some());
    assert_eq!(meta.resolve_state(&s).v0, 9. / 15.);
    assert!(tick(&mut w, 6).preview.is_none());
    w.preview_clip("idle", 1.).unwrap();
    w.set_behavior(None);
    assert!(w.snapshot().preview.is_none());
}

#[test]
fn movement_animation_prefers_speed_and_heading_then_speed_then_old_mapping() {
    let mut meta = SpriteSheetMeta::builtin_default();
    let mut s = ready().snapshot();
    s.direction = Direction8::East;
    s.action = CatAction::Walk;
    s.movement_mode = MovementMode::Brisk;
    assert_eq!(meta.resolve_state(&s).v0, 0.);
    meta.animations
        .insert("brisk".into(), meta.animations["rest"].clone());
    assert_eq!(meta.resolve_state(&s).v0, 9. / 15.);
    meta.animations
        .insert("brisk_e".into(), meta.animations["idle"].clone());
    assert_eq!(meta.resolve_state(&s).v0, 8. / 15.);
}

#[test]
fn tiny_speed_profiles_still_walk_then_run_and_stop_before_backing_up() {
    let mut w = ready();
    w.set_movement(MovementProfile {
        slow: 4.,
        brisk: 8.,
        run: 16.,
        reverse: 3.,
    });
    cursor(&mut w, 50., 300.);
    let mut running = false;
    for _ in 0..60 {
        let s = bounded(&mut w, DT);
        running |= s.action == CatAction::Run && s.movement_mode == MovementMode::Run;
    }
    assert!(running, "{:?}", w.snapshot());
}

#[test]
fn lower_global_ceiling_and_switching_a_skin_mid_retreat_take_effect_immediately() {
    let mut world = ready();
    assert!(tick(&mut world, 58).retreat_progress.is_some());
    world.set_movement(TURTLE);
    let mut reached = false;
    for _ in 0..300 {
        let s = bounded(&mut world, DT);
        if s.retreat_progress.is_none() {
            reached = true;
            break;
        }
    }
    assert!(reached);
    world.params.max_speed = 45.;
    cursor(&mut world, 1650., 690.);
    for _ in 0..60 {
        bounded(&mut world, DT);
    }
    world.set_movement(MovementProfile::default());
    for _ in 0..60 {
        bounded(&mut world, DT);
    }
}

#[test]
fn slow_skins_at_half_scale_do_not_scramble_their_legs_at_full_sprint() {
    let mut w = ready();
    w.set_scale(0.5);
    w.set_movement(TURTLE);
    cursor(&mut w, -1250., 300.);
    let mut phase = tick(&mut w, 90).gait_phase;
    let mut cycles = 0.;
    for _ in 0..60 {
        let s = tick(&mut w, 1);
        assert_eq!(s.action, CatAction::Run);
        let delta = (s.gait_phase - phase).rem_euclid(std::f32::consts::TAU);
        cycles += delta / std::f32::consts::TAU;
        phase = s.gait_phase;
    }
    assert!((0.8..1.85).contains(&cycles), "{cycles} strides per second");
}
