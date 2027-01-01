use super::*;

const GALLEON: MovementProfile = MovementProfile {
    slow: 46.,
    brisk: 82.,
    run: 155.,
    reverse: 31.,
};

#[test]
fn invalid_follow_values_fall_back_or_clamp_per_field() {
    let raw: FollowSettings =
        toml::from_str("speed = inf\nfatigue = nan\nkeep_distance = -inf\ngive_way_scale = nan")
            .unwrap();
    assert_eq!(raw.normalized(), FollowSettings::default());
    let raw: FollowSettings = toml::from_str(
        "speed = 20000\nfatigue = -1\nkeep_distance = 500\ngive_way_scale = 4\ntrack_path = false",
    )
    .unwrap();
    assert_eq!(
        raw.normalized(),
        FollowSettings {
            speed: 9000.,
            track_path: false,
            fatigue: 0.,
            keep_distance: 400.,
            give_way_scale: 3.,
        }
    );
    assert_eq!(FollowSettings { speed: 0.25, ..raw }.normalized().speed, 1.);
}

#[test]
fn partial_follow_settings_preserve_legacy_defaults() {
    let settings: FollowSettings = toml::from_str("speed = 50").unwrap();
    assert_eq!(
        settings,
        FollowSettings {
            speed: 50.,
            track_path: true,
            fatigue: 1.,
            keep_distance: 0.,
            give_way_scale: 1.,
        }
    );
    let mut w = ready();
    let mut legacy = w.clone();
    w.set_follow(settings);
    w.set_follow(toml::from_str("").unwrap());
    for world in [&mut w, &mut legacy] {
        cursor(world, 600., 300.);
        cursor(world, 600., 540.);
    }
    for frame in 0..420 {
        if frame == 350 {
            tap(&mut w, MouseButton::Left);
            tap(&mut legacy, MouseButton::Left);
        }
        assert_eq!(tick(&mut w, 1), tick(&mut legacy, 1));
    }
}

#[test]
fn speed_cap_never_raises_skin_or_physics_limits_even_on_click() {
    for (speed, physics, limit) in [(9000., 9000., 155.), (50., 9000., 50.), (50., 38., 38.)] {
        let mut w = ready();
        w.set_follow(FollowSettings {
            speed,
            ..Default::default()
        });
        w.set_movement(GALLEON);
        w.params.max_speed = physics;
        w.switch_screen(3000., 900., 1900., 300.);
        cursor(&mut w, 300., 300.);
        for dash in [false, true] {
            if dash {
                tap(&mut w, MouseButton::Middle);
            }
            let mut peak = 0_f32;
            for _ in 0..120 {
                let before = w.snapshot().cat_pos;
                let s = tick(&mut w, 1);
                let measured = (s.cat_pos.0 - before.0).hypot(s.cat_pos.1 - before.1) / DT;
                assert!(measured <= limit + 0.03, "{measured} > {limit}");
                assert!(s.cat_vel.0.hypot(s.cat_vel.1) <= limit + 0.03);
                peak = peak.max(measured);
            }
            assert!(peak > limit * 0.85, "dash={dash} {peak} vs {limit}");
        }
        assert_eq!(w.movement(), GALLEON);
        assert_eq!(w.params.max_speed, physics);
    }
}

#[test]
fn a_very_low_limit_still_animates_the_walk_and_reaches_the_goal() {
    let mut w = ready();
    w.set_follow(FollowSettings {
        speed: 5.,
        give_way_scale: 0.,
        ..Default::default()
    });
    cursor(&mut w, 220., 300.);
    let moving = tick(&mut w, 240);
    assert_eq!(moving.gait, CatAction::Walk);
    let settled = tick(&mut w, 1200);
    let paw = hotspot(&settled, 1.);
    assert!((paw.0 - 220.).hypot(paw.1 - 300.) < 1.);
    assert_eq!(settled.action, CatAction::Sleep);
}

#[test]
fn direct_pursuit_drops_pending_corners_without_teleporting() {
    let mut w = ready();
    cursor(&mut w, 700., 300.);
    cursor(&mut w, 700., 650.);
    let before = w.snapshot().cat_pos;
    w.set_follow(FollowSettings {
        track_path: false,
        ..Default::default()
    });
    assert_eq!(w.snapshot().cat_pos, before);
    let s = tick(&mut w, 1);
    assert!((s.cat_pos.0 - before.0).hypot(s.cat_pos.1 - before.1) <= 650. * DT + 0.01);
    assert!(tick(&mut w, 22).cat_pos.1 > 385.);
    w.switch_screen(1200., 900., 300., 300.);
    cursor(&mut w, 700., 300.);
    cursor(&mut w, 700., 650.);
    assert!(tick(&mut w, 23).cat_pos.1 > 385.);
}

#[test]
fn fatigue_scales_the_cost_of_a_long_chase() {
    let travel = |fatigue| {
        let mut w = ready();
        w.set_follow(FollowSettings {
            fatigue,
            ..Default::default()
        });
        for frame in 1..=900 {
            cursor(&mut w, 300. + 12. * frame as f32, 300.);
            w.step(DT);
        }
        w.switch_screen(1200., 900., 500., 300.);
        let start = w.snapshot().cat_pos;
        cursor(&mut w, 300., 300.);
        start.0 - tick(&mut w, 18).cat_pos.0
    };
    let half = travel(0.5);
    assert!(travel(0.) > half + 5.);
    assert!(travel(1.) < half - 5.);
}

#[test]
fn disabling_give_way_allows_sleep_without_a_retreat() {
    let mut w = ready();
    w.set_follow(FollowSettings {
        give_way_scale: 0.,
        ..Default::default()
    });
    let start = w.snapshot().cat_pos;
    for _ in 0..360 {
        let s = tick(&mut w, 1);
        assert!(s.retreat_progress.is_none());
        assert!((s.cat_pos.0 - start.0).hypot(s.cat_pos.1 - start.1) < 0.1);
    }
    assert_eq!(w.snapshot().action, CatAction::Sleep);
}

#[test]
fn disabling_give_way_during_a_backstep_plants_the_feet() {
    let mut w = ready();
    let mid = tick(&mut w, 60);
    assert!(mid.retreat_progress.is_some());
    w.set_follow(FollowSettings {
        give_way_scale: 0.,
        ..Default::default()
    });
    let next = tick(&mut w, 1);
    assert!(next.retreat_progress.is_none());
    let end = tick(&mut w, 360);
    assert_eq!(end.action, CatAction::Sleep);
    assert!((end.cat_pos.0 - mid.cat_pos.0).hypot(end.cat_pos.1 - mid.cat_pos.1) < 0.2);
}

#[test]
fn an_inward_anchor_cannot_prevent_a_remote_click_or_violate_clearance() {
    for offset in [(0., 0.), (-24., 0.), (20., 10.)] {
        let mut w = CatWorld::new(PhysicsParams {
            anchor_offset: offset,
            ..Default::default()
        });
        w.set_follow(FollowSettings {
            speed: 50.,
            keep_distance: 32.,
            give_way_scale: 0.25,
            ..Default::default()
        });
        cursor(&mut w, 200., 400.);
        cursor(&mut w, 550., 400.);
        tap(&mut w, MouseButton::Left);
        let mut contact = false;
        for _ in 0..1200 {
            let s = tick(&mut w, 1);
            assert!(s.cat_vel.0.hypot(s.cat_vel.1) <= 50.03);
            assert!((s.cat_pos.0 - 550.).hypot(s.cat_pos.1 - 400.) >= 93.95);
            contact |= s.click_ripple.is_some_and(|(p, _)| p == (550., 400.));
        }
        assert!(contact, "{offset:?}, {:?}", w.snapshot());
        assert_eq!(w.snapshot().action, CatAction::Sleep, "{offset:?}");
    }
}

#[test]
fn give_way_scale_changes_the_outward_walk_without_raising_reverse_speed() {
    let retreat = |give_way_scale| {
        let mut w = ready();
        w.set_follow(FollowSettings {
            give_way_scale,
            speed: 42.,
            ..Default::default()
        });
        let start = w.snapshot().cat_pos;
        for _ in 0..660 {
            let s = tick(&mut w, 1);
            assert!(s.cat_vel.0.hypot(s.cat_vel.1) <= 42.03);
        }
        let end = w.snapshot().cat_pos;
        (end.0 - start.0).hypot(end.1 - start.1)
    };
    let normal = retreat(1.);
    assert!(retreat(0.5) < normal * 0.65);
    assert!(retreat(2.) > normal * 1.7);
}

#[test]
fn a_short_retreat_and_click_respect_face_and_paw_clearance() {
    for scale in [0.5, 1., 2.] {
        let mut w = CatWorld::new(PhysicsParams {
            cat_scale: scale,
            ..Default::default()
        });
        w.set_follow(FollowSettings {
            keep_distance: 32.,
            give_way_scale: 0.25,
            ..Default::default()
        });
        w.set_movement(GALLEON);
        w.set_behavior(Some(serde_json::from_str(r#"{"turn_radius":55}"#).unwrap()));
        w.switch_screen(1200., 800., 950., 200.);
        cursor(&mut w, 500., 400.);
        let mut retreated = false;
        let mut contact = false;
        for frame in 0..1260 {
            if frame == 1020 {
                assert_eq!(w.snapshot().action, CatAction::Sleep);
                tap(&mut w, MouseButton::Left);
            }
            let s = tick(&mut w, 1);
            let body = (s.cat_pos.0 - 500.).hypot(s.cat_pos.1 - 400.);
            let paw = hotspot(&s, scale);
            assert!(body >= 62. * scale + 31.95, "body gap {body}, {s:?}");
            assert!((paw.0 - 500.).hypot(paw.1 - 400.) >= 31.95);
            let limit = if s.retreat_progress.is_some() {
                31.
            } else {
                155.
            };
            assert!(s.cat_vel.0.hypot(s.cat_vel.1) <= limit + 0.03);
            retreated |= s.retreat_progress.is_some();
            contact |= s.click_ripple.is_some_and(|(p, _)| p == (500., 400.));
        }
        assert!(retreated && contact);
    }
}

#[test]
fn looking_straight_up_still_permits_a_short_retreat_and_sleep() {
    let mut w = CatWorld::new(PhysicsParams::default());
    w.set_follow(FollowSettings {
        keep_distance: 32.,
        give_way_scale: 0.25,
        ..Default::default()
    });
    cursor(&mut w, 500., 650.);
    for _ in 0..240 {
        let x = w.snapshot().cat_pos.0;
        cursor(&mut w, x, 150.);
        w.step(DT);
    }
    let mut moved = false;
    for _ in 0..480 {
        let s = tick(&mut w, 1);
        moved |= s.retreat_progress.is_some_and(|p| p > 0.2);
    }
    assert!(moved, "{:?}", w.snapshot());
    assert_eq!(w.snapshot().action, CatAction::Sleep);
}
