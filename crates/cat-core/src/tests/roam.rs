use super::*;
use crate::attention::{RoamPace, Stimulus};
use crate::controller::EventReaction;
use crate::roam::RoamPhase;

fn roaming() -> CatWorld {
    let mut world = CatWorld::new(PhysicsParams::default());
    world.set_bounds(1440., 900.);
    world.set_roam(RoamSettings {
        enabled: true,
        pause_min: 0.3,
        pause_max: 0.6,
        step_min: 0.6,
        step_max: 1.2,
        margin: 120.,
        speed_scale: 0.9,
        react_radius: 180.,
        nap_chance: 0.,
        visit_chance: 0.,
    });
    world
}

fn travel(world: &mut CatWorld, frames: i32) -> f32 {
    let mut total = 0.;
    let mut prev = world.snapshot().cat_pos;
    for _ in 0..frames {
        world.step(DT);
        let pos = world.snapshot().cat_pos;
        total += ((pos.0 - prev.0).powi(2) + (pos.1 - prev.1).powi(2)).sqrt();
        prev = pos;
    }
    total
}

#[test]
fn roaming_cat_strolls_without_any_cursor_input() {
    let mut world = roaming();
    let start = world.snapshot().cat_pos;
    let walked = travel(&mut world, 60 * 12);
    let end = world.snapshot().cat_pos;
    assert!(walked > 150., "expected autonomous stroll, travelled {walked}");
    assert!(
        ((end.0 - start.0).powi(2) + (end.1 - start.1).powi(2)).sqrt() > 40.,
        "expected the cat to end up away from the start: {start:?} -> {end:?}"
    );
}

#[test]
fn roaming_ignores_cursor_movement_for_its_route() {
    let mut world = roaming();
    tick(&mut world, 30);
    let before = world.snapshot().cat_pos;
    // Sweep the real cursor to the far corner repeatedly; the pet's route
    // should be governed by its own waypoint, not the cursor.
    for i in 0..90 {
        cursor(&mut world, if i % 2 == 0 { 20. } else { 1420. }, 40.);
        world.step(DT);
    }
    let after = world.snapshot().cat_pos;
    assert!(
        (after.0 - 20.).abs() > 200. && (after.0 - 1420.).abs() > 200.,
        "cursor pulled the roaming cat to the corner: {after:?}"
    );
    assert!(after != before);
}

#[test]
fn roaming_keeps_clicks_drags_and_scrolls_working() {
    let mut world = roaming();
    tick(&mut world, 30);
    tap(&mut world, MouseButton::Left);
    // A click is a curious head-turn in free roam, never a paw strike.
    let s = tick(&mut world, 3);
    assert_eq!(s.action, CatAction::Idle);
    assert!(s.click_ripple.is_none(), "a click should not pat the ground");
    assert!(world.curious_glance.is_some());

    tick(&mut world, 60);
    world.push_input(GlobalInput::Scroll { delta_x: 0., delta_y: -120. });
    let s = tick(&mut world, 3);
    assert_eq!(s.action, CatAction::Roll);

    tick(&mut world, 90);
    world.push_input(GlobalInput::MouseDown(MouseButton::Left));
    cursor(&mut world, 700., 420.);
    cursor(&mut world, 760., 460.);
    let s = tick(&mut world, 2);
    assert_eq!(s.action, CatAction::Stretch, "{s:?}");
    world.push_input(GlobalInput::MouseUp(MouseButton::Left));
}

#[test]
fn a_click_turns_the_head_curiously_without_walking_or_patting() {
    let mut world = roaming();
    let start = tick(&mut world, 30).cat_pos;
    // Click far to the right, well beyond the roam react radius.
    let click = (start.0 + 520., start.1 - 40.);
    cursor(&mut world, click.0, click.1);
    tap(&mut world, MouseButton::Left);
    let mut max_head = 0f32;
    let mut max_move = 0f32;
    let mut patted = false;
    for _ in 0..60 * 3 {
        let s = tick(&mut world, 1);
        if world.curious_glance.is_none() {
            break;
        }
        max_head = max_head.max(s.head_yaw.abs());
        max_move = max_move.max(gap(s.cat_pos, start));
        patted |= s.action.is_striking() || s.click_ripple.is_some();
    }
    assert!(max_head > 0.15, "the head did not turn toward the click: {max_head}");
    assert!(max_move < 12., "the cat walked toward the click: {max_move}px");
    assert!(!patted, "the cat patted the ground on click");
    // The curious glance ends and autonomous roaming resumes.
    assert!(world.curious_glance.is_none());
    assert!(travel(&mut world, 60 * 6) > 40., "roaming did not resume");
}

#[test]
fn roaming_stays_inside_bounds_and_can_be_toggled_back_to_follow() {
    let mut world = roaming();
    for _ in 0..60 * 20 {
        world.step(DT);
        let pos = world.snapshot().cat_pos;
        assert!(pos.0 > -120. && pos.0 < 1560., "x out of bounds: {}", pos.0);
        assert!(pos.1 > -120. && pos.1 < 1020., "y out of bounds: {}", pos.1);
    }
    world.set_roam_enabled(false);
    cursor(&mut world, 300., 300.);
    let s = tick(&mut world, 120);
    assert!(
        ((s.cat_pos.0 - 300.).powi(2) + (s.cat_pos.1 - 300.).powi(2)).sqrt() < 160.,
        "follow mode did not resume: {:?}",
        s.cat_pos
    );
}

#[test]
fn roam_waypoints_prefer_short_strolls_and_respect_the_margin() {
    let mut world = roaming();
    tick(&mut world, 30);
    let margin = 120.;
    let mut short = 0;
    let total = 200;
    for _ in 0..total {
        world.choose_roam_goal();
        let goal = world.roam_state.goal;
        assert!(goal.0 >= margin - 1. && goal.0 <= 1440. - margin + 1., "{goal:?}");
        assert!(goal.1 >= margin - 1. && goal.1 <= 900. - margin + 1., "{goal:?}");
        let here = world.snapshot().cat_pos;
        let dist =
            ((goal.0 - here.0).powi(2) + (goal.1 - here.1).powi(2)).sqrt();
        if dist < 700. {
            short += 1;
        }
        tick(&mut world, 6);
    }
    assert!(
        short as f32 / total as f32 > 0.7,
        "expected mostly short strolls, got {short}/{total}"
    );
}

#[test]
fn some_arrivals_turn_into_naps_longer_than_a_breather() {
    let mut world = roaming();
    world.roam.nap_chance = 1.;
    tick(&mut world, 30);
    let mut longest_pause = 0f32;
    for _ in 0..60 * 30 {
        world.step(DT);
        if world.roam_state.phase == RoamPhase::Pause {
            longest_pause = longest_pause.max(world.roam_state.timer);
        }
    }
    // A nap pause is pause_max * 2.2 or more; plain pauses never exceed it.
    assert!(
        longest_pause > 0.6 * 2.2,
        "expected a nap-length pause, longest was {longest_pause}"
    );
}

#[test]
fn roam_waypoints_stay_inside_screen_work_areas() {
    let mut world = CatWorld::new(PhysicsParams::default());
    world.set_bounds(3000., 900.);
    // 错位双显示器：左屏上方有 300px 死区，路点绝不能落在里面。
    world.set_work_areas(&[[0., 300., 1600., 600.], [1600., 0., 1400., 900.]]);
    world.set_roam(RoamSettings {
        enabled: true,
        pause_min: 0.3,
        pause_max: 0.6,
        step_min: 0.6,
        step_max: 1.2,
        margin: 60.,
        speed_scale: 0.9,
        react_radius: 180.,
        nap_chance: 0.,
        visit_chance: 0.,
    });
    tick(&mut world, 30);
    for _ in 0..300 {
        world.choose_roam_goal();
        let goal = world.roam_state.goal;
        let inside = [[0., 300., 1600., 600.], [1600., 0., 1400., 900.]].iter().any(
            |a| {
                goal.0 >= a[0] && goal.0 <= a[0] + a[2] && goal.1 >= a[1] && goal.1 <= a[1] + a[3]
            },
        );
        assert!(inside, "waypoint landed in a dead zone: {goal:?}");
        tick(&mut world, 3);
    }
}

#[test]
fn roam_long_trips_cross_between_side_by_side_displays() {
    let mut world = CatWorld::new(PhysicsParams::default());
    world.set_bounds(2000., 900.);
    world.set_work_areas(&[[0., 0., 1000., 900.], [1000., 0., 1000., 900.]]);
    world.set_roam(RoamSettings {
        enabled: true,
        pause_min: 0.2,
        pause_max: 0.4,
        step_min: 0.5,
        step_max: 1.,
        margin: 40.,
        speed_scale: 0.9,
        react_radius: 180.,
        nap_chance: 0.,
        visit_chance: 0.,
    });
    tick(&mut world, 30);
    let mut left = 0;
    let mut right = 0;
    for _ in 0..400 {
        world.choose_roam_goal();
        if world.roam_state.goal.0 < 1000. {
            left += 1;
        } else {
            right += 1;
        }
        tick(&mut world, 4);
    }
    assert!(left > 2 && right > 2, "no display crossing: {left}/{right}");
}

#[test]
fn a_long_still_mouse_attracts_a_curious_visit() {
    let mut world = roaming();
    world.roam.visit_chance = 0.8;
    tick(&mut world, 10);
    cursor(&mut world, 1300., 760.);
    let mut visit_goal = None;
    let mut visits = 0;
    for _ in 0..60 * 240 {
        world.step(DT);
        if world.roam_state.visits > visits {
            visits = world.roam_state.visits;
            visit_goal = Some(world.roam_state.goal);
        }
    }
    assert!(visits > 0, "240s of an idle mouse produced no curious visit");
    // 串门那一刻的目标点落在鼠标附近。
    let goal = visit_goal.expect("a visit happened");
    assert!(
        ((goal.0 - 1300.).powi(2) + (goal.1 - 760.).powi(2)).sqrt() < 160.,
        "visit goal is not near the mouse: {goal:?}"
    );
}

#[test]
fn an_active_mouse_never_gets_visited_and_settings_clamp() {
    // 鼠标持续移动时不应触发串门；visit_chance 越界值会被归一化钳制。
    let mut world = roaming();
    world.set_roam(RoamSettings {
        enabled: true,
        visit_chance: 9.,
        ..RoamSettings {
            enabled: true,
            pause_min: 0.3,
            pause_max: 0.6,
            step_min: 0.6,
            step_max: 1.2,
            margin: 120.,
            speed_scale: 0.9,
            react_radius: 180.,
            nap_chance: 0.,
            visit_chance: 0.,
        }
    });
    assert_eq!(world.roam.visit_chance, 0.2);
    tick(&mut world, 10);
    cursor(&mut world, 1300., 760.);
    for i in 0..60 * 120 {
        cursor(&mut world, if i % 2 == 0 { 1300. } else { 1310. }, 760.);
        world.step(DT);
    }
    assert_eq!(
        world.roam_state.visits, 0,
        "an actively moving mouse was visited"
    );
}

// ---------- window awareness ----------

fn window(x0: f32, y0: f32, x1: f32, y1: f32, kind: WindowKind) -> WindowObstacle {
    WindowObstacle::new([x0, y0, x1, y1], kind)
}

fn gap(a: (f32, f32), b: (f32, f32)) -> f32 {
    ((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt()
}

#[test]
fn window_kinds_follow_the_owner_app_name() {
    assert_eq!(WindowKind::from_app_name("QuickTime Player"), WindowKind::Video);
    assert_eq!(WindowKind::from_app_name("QQ音乐"), WindowKind::Music);
    assert_eq!(WindowKind::from_app_name("WeChat"), WindowKind::Messaging);
    assert_eq!(WindowKind::from_app_name("Visual Studio Code"), WindowKind::Editor);
    assert_eq!(WindowKind::from_app_name("Google Chrome"), WindowKind::Browser);
    assert_eq!(WindowKind::from_app_name("Finder"), WindowKind::Other);
    assert_eq!(
        WindowKind::from_app_name("Steam"),
        WindowKind::Game
    );
    // Spec priority: 消息弹窗 > 视频 > (鼠标=5) > 音乐/游戏 > 文档 > 网页 > 空白
    assert!(WindowKind::Messaging.priority() > WindowKind::Video.priority());
    assert!(WindowKind::Video.priority() > crate::obstacles::MOUSE_PRIORITY);
    assert!(crate::obstacles::MOUSE_PRIORITY > WindowKind::Music.priority());
    assert!(WindowKind::Music.priority() >= WindowKind::Editor.priority());
    assert!(WindowKind::Editor.priority() > WindowKind::Browser.priority());
    assert!(WindowKind::Browser.priority() > WindowKind::Other.priority());
}

#[test]
fn roam_waypoints_never_land_inside_a_window() {
    let mut world = roaming();
    // A window on the left half leaves the right half open.
    world.set_obstacles(vec![window(0., 0., 720., 900., WindowKind::Editor)]);
    tick(&mut world, 10);
    assert!(!world.crowded);
    let mut inside = 0;
    let mut right = 0;
    for _ in 0..120 {
        world.choose_roam_goal();
        let g = world.roam_state.goal;
        if g.0 < 720. {
            inside += 1;
        }
        right += (g.0 > 800.) as i32;
    }
    assert_eq!(inside, 0, "a waypoint was placed inside a window");
    assert!(right > 60, "too few waypoints in the open half");
}

#[test]
fn a_desk_covered_in_windows_stays_walkable_along_the_perimeter() {
    let mut world = roaming();
    world.set_obstacles(vec![
        window(0., 0., 1440., 900., WindowKind::Editor),
        window(400., 200., 1000., 700., WindowKind::Video),
    ]);
    tick(&mut world, 10);
    assert!(world.crowded, "a fully covered desk should count as crowded");
    let start = world.snapshot().cat_pos;
    let mut walked = 0.;
    let mut prev = start;
    let mut excursion = 0f32;
    for _ in 0..60 * 20 {
        world.step(DT);
        let pos = world.snapshot().cat_pos;
        walked += gap(prev, pos);
        excursion = excursion.max(gap(start, pos));
        prev = pos;
    }
    let end = world.snapshot().cat_pos;
    assert!(walked > 300., "the pet froze on a crowded desk: {walked}");
    // A perimeter patrol can legitimately loop back near its start; check the
    // furthest point reached rather than the final position.
    assert!(excursion > 60., "never left the spot: {start:?} (max {excursion})");
    assert!(end.0 >= 0. && end.0 <= 1440. && end.1 >= 0. && end.1 <= 900.);
}

#[test]
fn a_window_dragged_onto_the_pet_makes_it_step_back_gently() {
    let mut world = roaming();
    // Pick a moment when the pet is not hugging the bottom edge, so the
    // nearest escape direction is downward.
    let mut pos = world.snapshot().cat_pos;
    for _ in 0..1200 {
        world.step(DT);
        pos = world.snapshot().cat_pos;
        if pos.0 > 300. && pos.0 < 1140. && pos.1 > 200. && pos.1 < 620. {
            break;
        }
    }
    let bottom = pos.1 + 100.;
    world.set_obstacles(vec![window(
        pos.0 - 300.,
        pos.1 - 300.,
        pos.0 + 300.,
        bottom,
        WindowKind::Other,
    )]);
    let mut max_step = 0f32;
    let mut prev = pos;
    let mut escaped_after = None;
    for i in 0..600 {
        world.step(DT);
        let p = world.snapshot().cat_pos;
        max_step = max_step.max(gap(p, prev));
        prev = p;
        if p.1 >= bottom + 20. {
            escaped_after = Some(i);
            break;
        }
    }
    let frames = escaped_after.expect("the pet stayed under the window");
    assert!(frames >= 20, "escaped suspiciously fast: {frames} frames");
    // Strolling speed with the window-easing factor, no teleporting.
    assert!(max_step < 150. * DT + 0.5, "jumped {max_step} in one frame");
}

#[test]
fn a_window_in_the_way_is_walked_around_not_through() {
    let mut world = roaming();
    tick(&mut world, 5);
    // A tall window right of the pet; keep picking until the goal lies
    // beyond it so the straight route would cross the window.
    world.set_obstacles(vec![window(850., 100., 1050., 800., WindowKind::Editor)]);
    for _ in 0..400 {
        world.choose_roam_goal();
        if world.roam_state.goal.0 > 1100. {
            break;
        }
    }
    assert!(world.roam_state.goal.0 > 1100., "{:?}", world.roam_state.goal);
    let mut detoured = false;
    let mut entered = false;
    for _ in 0..60 * 25 {
        world.step(DT);
        detoured |= world.roam_state.detour.is_some();
        let p = world.snapshot().cat_pos;
        if p.0 > 855. && p.0 < 1045. && p.1 > 105. && p.1 < 795. {
            entered = true;
        }
        if world.roam_state.phase == RoamPhase::Pause && detoured {
            break;
        }
    }
    assert!(detoured, "no detour corner was chosen");
    assert!(!entered, "the pet walked through a window");
}

#[test]
fn a_video_window_holds_the_gaze_for_a_few_seconds_then_bores() {
    let mut world = roaming();
    world.set_obstacles(vec![window(100., 60., 620., 360., WindowKind::Video)]);
    // Longer pauses give the pet time to notice its surroundings.
    world.roam.pause_min = 4.;
    world.roam.pause_max = 8.;
    tick(&mut world, 5);
    let mut watching = 0;
    let mut longest = 0f32;
    let mut current = 0f32;
    let mut bored_scratches = 0;
    for _ in 0..60 * 120 {
        world.step(DT);
        if world.attention.is_some() {
            watching += 1;
            current += DT;
            longest = longest.max(current);
        } else if current > 0. {
            current = 0.;
            if matches!(
                world.snapshot().action,
                CatAction::Scratch | CatAction::IdleStretch
            ) {
                bored_scratches += 1;
            }
        }
    }
    assert!(watching > 0, "the video never caught the eye");
    assert!(
        longest <= 12. + 2. * DT,
        "attention lasted {longest}s, expected at most 12s"
    );
    // Boredom leads to a little idle fidget now and then, not every time.
    assert!(bored_scratches <= watching / 10 + 3, "too fidgety");
}

// ---------- richer autonomous behaviour ----------

#[test]
fn priority_picks_one_stimulus_in_spec_order() {
    let mut world = roaming();
    world.set_obstacles(vec![
        window(100., 100., 400., 300., WindowKind::Video),
        window(500., 100., 800., 300., WindowKind::Messaging),
        window(900., 100., 1200., 300., WindowKind::Editor),
    ]);
    let pick = world.pick_stimulus().expect("a stimulus");
    assert_eq!(pick.priority(), WindowKind::Messaging.priority());

    // Without messaging, video wins over editor.
    world.set_obstacles(vec![
        window(100., 100., 400., 300., WindowKind::Video),
        window(900., 100., 1200., 300., WindowKind::Editor),
    ]);
    let pick = world.pick_stimulus().expect("a stimulus");
    assert_eq!(pick.priority(), WindowKind::Video.priority());

    // A fast-moving mouse outranks music and documents but never video.
    world.set_obstacles(vec![window(100., 100., 400., 300., WindowKind::Music)]);
    let mut pos = world.snapshot().cursor_pos;
    for _ in 0..8 {
        pos.0 += 60.;
        world.push_input(GlobalInput::PointerMove { x: pos.0, y: pos.1 });
        world.step(DT);
    }
    let pick = world.pick_stimulus().expect("a stimulus");
    assert_eq!(pick.priority(), crate::obstacles::MOUSE_PRIORITY);
}

#[test]
fn three_paces_stay_below_run_threshold_and_expire() {
    let mut world = roaming();
    let stroll = world.roam.pace_limit(RoamPace::Stroll);
    let trot = world.roam.pace_limit(RoamPace::Trot);
    let startle = world.roam.pace_limit(RoamPace::Startle);
    assert!(stroll < trot && trot < startle);
    assert!(startle <= 175., "startled steps must not turn into a sprint");
    assert!(startle < world.params.run_speed_on);

    world.set_pace(RoamPace::Startle, 0.5);
    assert_eq!(world.roam_state.pace, RoamPace::Startle);
    tick(&mut world, 60);
    assert_eq!(world.roam_state.pace, RoamPace::Stroll);

    // Even under a startle reaction, the cat never enters Run or jumps.
    world.push_input(GlobalInput::WindowEvent(WindowEvent::Appeared {
        rect: [600., 300., 1100., 800.],
        kind: WindowKind::Other,
    }));
    let mut prev = world.snapshot().cat_pos;
    let mut max_step = 0f32;
    let mut ran = false;
    for _ in 0..60 * 3 {
        world.step(DT);
        let p = world.snapshot().cat_pos;
        max_step = max_step.max(gap(p, prev));
        prev = p;
        ran |= world.snapshot().action == CatAction::Run;
    }
    assert!(!ran, "startled steps triggered Run");
    assert!(max_step < 8., "cat jumped {max_step} in one frame");
}

#[test]
fn a_new_window_makes_the_pet_step_back_cautiously() {
    let mut world = roaming();
    tick(&mut world, 5);
    let pos = world.snapshot().cat_pos;
    world.push_input(GlobalInput::WindowEvent(WindowEvent::Appeared {
        rect: [pos.0 - 90., pos.1 - 90., pos.0 + 90., pos.1 + 90.],
        kind: WindowKind::Other,
    }));
    assert!(world.event_reaction.is_some(), "no startle reaction");
    assert_eq!(world.roam_state.pace, RoamPace::Startle);
    let walked = travel(&mut world, 60 * 2);
    assert!(walked > 30., "the pet did not step back: {walked}");
    assert!(world.event_reaction.is_none(), "startle reaction never calmed down");
}

#[test]
fn a_minimized_window_is_searched_for_then_roaming_resumes() {
    let mut world = roaming();
    tick(&mut world, 5);
    world.push_input(GlobalInput::WindowEvent(WindowEvent::Minimized {
        center: (700., 450.),
    }));
    assert!(matches!(world.event_reaction, Some(EventReaction::Search { .. })));
    // Search paces back and forth for a few seconds, then gives up.
    let walked = travel(&mut world, 60 * 12);
    assert!(walked > 100., "no searching movement: {walked}");
    assert!(world.event_reaction.is_none(), "search never finished");
}

#[test]
fn a_closed_window_is_stared_at_briefly_then_departed() {
    let mut world = roaming();
    tick(&mut world, 5);
    world.push_input(GlobalInput::WindowEvent(WindowEvent::Closed {
        center: (700., 450.),
    }));
    assert!(matches!(world.event_reaction, Some(EventReaction::Stare { .. })));
    tick(&mut world, 60 * 3);
    assert!(world.event_reaction.is_none());
    assert!(travel(&mut world, 60 * 5) > 40., "did not resume roaming");
}

#[test]
fn a_fullscreen_video_is_watched_from_the_bottom_centre() {
    let mut world = roaming();
    world.set_obstacles(vec![window(0., 0., 1440., 900., WindowKind::Video)]);
    tick(&mut world, 5);
    world.push_input(GlobalInput::WindowEvent(WindowEvent::Fullscreen {
        rect: [0., 0., 1440., 900.],
        kind: WindowKind::Video,
    }));
    tick(&mut world, 60 * 2);
    let a = world.attention.expect("fullscreen video should hold attention");
    assert!(matches!(a.stimulus, Stimulus::Window(w) if w.flags.fullscreen));
    world.attention.as_mut().unwrap().until = world.clock + 20.;
    tick(&mut world, 60 * 5);
    let pos = world.snapshot().cat_pos;
    assert!(pos.1 > 760., "cat sat over the main picture instead of the bottom: {pos:?}");
}

#[test]
fn a_document_companion_dozes_and_wakes_on_typing() {
    let mut world = roaming();
    let doc = window(100., 60., 620., 420., WindowKind::Editor);
    world.set_obstacles(vec![doc]);
    world.attention_cooldown_until = 0.;
    world.begin_attention(Stimulus::Window(doc));
    // Keep the document attention active for the whole observation window.
    let now = world.clock;
    if let Some(a) = world.attention.as_mut() {
        a.until = now + 30.;
        a.stance = crate::attention::WatchStance::Doze;
        a.stance_until = now + 30.;
    }
    tick(&mut world, 60 * 8);
    let action = world.snapshot().action;
    assert!(
        matches!(
            action,
            CatAction::LieDown
                | CatAction::Sleep
                | CatAction::WakeUp
                | CatAction::Sit
                | CatAction::Idle
        ),
        "unexpected document pose: {action:?}"
    );
    // Fast typing lifts the head and watches calmly.
    for _ in 0..6 {
        world.push_input(GlobalInput::KeyStroke);
    }
    tick(&mut world, 12);
    assert!(
        matches!(world.snapshot().action, CatAction::Sit | CatAction::Type | CatAction::Idle),
        "typing should wake the document companion: {:?}",
        world.snapshot().action
    );
}

#[test]
fn watching_rotates_stances_and_does_not_loop_one_action_forever() {
    let mut world = roaming();
    let video = window(100., 60., 500., 320., WindowKind::Video);
    world.set_obstacles(vec![video]);
    world.roam.pause_min = 12.;
    world.roam.pause_max = 12.;
    world.attention_cooldown_until = 0.;
    world.begin_attention(Stimulus::Window(video));
    world.attention.as_mut().unwrap().until = world.clock + 40.;
    let mut stances: Vec<crate::attention::WatchStance> = Vec::new();
    let mut actions: Vec<CatAction> = Vec::new();
    for _ in 0..60 * 30 {
        world.step(DT);
        if let Some(a) = world.attention
            && !stances.contains(&a.stance)
        {
            stances.push(a.stance);
        }
        let action = world.snapshot().action;
        if !actions.contains(&action) {
            actions.push(action);
        }
    }
    assert!(stances.len() >= 2, "only one watching stance ever used");
    assert!(actions.len() >= 2, "only one animation looped forever");
}

#[test]
fn a_fast_cursor_drag_gets_a_trot_but_never_clings() {
    let mut world = roaming();
    tick(&mut world, 5);
    let mut pos = world.snapshot().cursor_pos;
    for _ in 0..12 {
        pos.0 += 60.;
        world.push_input(GlobalInput::PointerMove { x: pos.0, y: pos.1 });
        world.step(DT);
    }
    assert_eq!(world.roam_state.pace, RoamPace::Trot);
    // Once the cursor stops, the pace returns to a slow stroll.
    tick(&mut world, 60 * 2);
    assert_eq!(world.roam_state.pace, RoamPace::Stroll);
    let end = world.snapshot().cat_pos;
    assert!(gap(end, (pos.0, pos.1)) > 40., "cat clung to the cursor");
}

#[test]
fn video_and_music_alternate_gaze_instead_of_locking_on_one() {
    let mut world = roaming();
    world.set_obstacles(vec![
        window(100., 100., 500., 400., WindowKind::Video),
        window(800., 100., 1200., 400., WindowKind::Music),
    ]);
    world.roam.pause_min = 10.;
    world.roam.pause_max = 10.;
    world.attention_cooldown_until = 0.;
    world.begin_attention(Stimulus::Window(
        world.obstacles[0],
    ));
    world.attention.as_mut().unwrap().until = world.clock + 1.;
    let mut seen = Vec::new();
    for _ in 0..60 * 20 {
        world.step(DT);
        if let Some(a) = world.attention
            && let Stimulus::Window(w) = a.stimulus
            && !seen.contains(&w.kind)
        {
            seen.push(w.kind);
        }
    }
    assert!(
        seen.contains(&WindowKind::Video) && seen.contains(&WindowKind::Music),
        "did not alternate between video and music: {seen:?}"
    );
}

#[test]
fn watching_a_dragged_window_keeps_the_live_position() {
    let mut world = roaming();
    let video = window(200., 100., 600., 400., WindowKind::Video)
        .with_identity(42, Default::default());
    world.set_obstacles(vec![video]);
    world.attention_cooldown_until = 0.;
    world.begin_attention(Stimulus::Window(video));
    world.attention.as_mut().unwrap().until = world.clock + 20.;
    // Same window moves 300 px to the right.
    let moved = window(500., 100., 900., 400., WindowKind::Video)
        .with_identity(42, Default::default());
    world.set_obstacles(vec![moved]);
    tick(&mut world, 3);
    let a = world.attention.expect("attention survives a window drag");
    let Stimulus::Window(watched) = a.stimulus else {
        panic!("expected window stimulus");
    };
    assert!(
        (watched.center().0 - moved.center().0).abs() < 1.,
        "gaze stayed on the old window position: {:?}",
        watched.center()
    );
}
