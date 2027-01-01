use cat_core::{CatWorld, GlobalInput, MouseButton};
use cat_render::{CelModel, CelRig, rig::RIG_TEX_SIZE};
use std::{
    f32::consts::{FRAC_PI_2, TAU},
    path::Path,
};

fn example() -> CelModel {
    CelModel::load(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/galleon-cel/model.json"),
    )
    .unwrap()
}

#[test]
fn a_complete_rotation_shows_a_face_only_from_the_front() {
    let mut rig = CelRig::new(example());
    let mut s = CatWorld::new(Default::default()).snapshot();
    let mut frames = Vec::new();
    for i in 0..16 {
        s.yaw = FRAC_PI_2 + i as f32 * TAU / 16.;
        let frame = rig.render_frame(&s);
        let mut visible = 0;
        for (n, px) in frame.as_chunks::<4>().0.iter().enumerate() {
            if px[3] == 0 {
                continue;
            }
            let side = RIG_TEX_SIZE as usize;
            assert!(n % side > 2 && n % side < side - 3 && n / side > 2 && n / side < side - 3);
            visible += 1;
        }
        assert!(visible > 10000);
        assert!(!frames.iter().any(|f: &Vec<u8>| f == frame));
        frames.push(frame.to_vec());
    }
    // Match warm belly colours only. The cool clouds are visible from behind too.
    let cream = |frame: &Vec<u8>| {
        frame
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 240 && p[1] > 230 && (215..=235).contains(&p[2]) && p[3] == 255)
            .count()
    };
    assert!(cream(&frames[0]) > 2500);
    assert_eq!(cream(&frames[8]), 0);
}

#[test]
fn double_click_drives_custom_reactions_on_geometry() {
    let m = example();
    let mut world = CatWorld::new(Default::default());
    world.set_behavior(m.behavior.clone());
    world.push_input(GlobalInput::PointerMove { x: 500., y: 300. });
    for _ in 0..2 {
        world.push_input(GlobalInput::MouseDown(MouseButton::Left));
        world.push_input(GlobalInput::MouseUp(MouseButton::Left));
        world.step(0.08);
    }
    let mood_clip = |world: &CatWorld| {
        m.behavior
            .as_ref()
            .unwrap()
            .clip(world.snapshot().reaction.unwrap())
    };
    assert_eq!(mood_clip(&world), Some("idle"));
    for _ in 0..4 {
        world.step(0.08);
    }
    assert_eq!(mood_clip(&world), Some("grin"));
    let mut s = world.snapshot();
    let mut rig = CelRig::new(m.clone());
    s.yaw = FRAC_PI_2;
    let smile = rig.render_frame(&s);
    assert!(
        smile
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 246 && p[1] > 241 && p[2] > 231)
            .count()
            > 50
    );
    for _ in 0..14 {
        world.step(0.1);
    }
    assert_eq!(mood_clip(&world), Some("dance"));
}

#[test]
fn rejects_unknown_bones_bad_geometry_and_missing_clips() {
    for invalid in [
        r#"{"parts":[]}"#,
        r#"{"parts":[{"id":"s","radius":[1,-1,1]}]}"#,
        r#"{"parts":[{"id":"s","parent":"s","radius":[1,1,1]}]}"#,
        r#"{"parts":[{"id":"s","rings":[[1,2,3,4,5],[0,2,3,4,5]]}]}"#,
        r#"{"parts":[{"id":"s","radius":[1,1,1]}],"behavior":{"rules":[{"on":"spawn","play":[{"clip":"bad","seconds":1}]}]}}"#,
    ] {
        assert!(CelModel::from_json_str(invalid).is_err(), "{invalid}");
    }
    assert!(CelModel::from_json_str(r#"{"parts":[{"id":"s","radius":[1,1,1]}]}"#).is_ok());
}

#[test]
fn robot_from_the_guide_can_be_previewed_and_nods_together_with_its_lamp() {
    let doc = include_str!("../../../examples/galleon-cel/MODEL.md");
    let json = doc
        .split_once("```json")
        .unwrap()
        .1
        .split_once("```")
        .unwrap()
        .0;
    let model = CelModel::from_json_str(json).unwrap();
    assert!(model.has_clip("nod"));
    assert!(!model.has_clip("not_declared"));
    let mut w = CatWorld::new(Default::default());
    w.push_input(GlobalInput::PointerMove { x: 200., y: 100. });
    w.set_behavior(model.behavior.clone());
    w.push_input(GlobalInput::MouseDown(MouseButton::Left));
    w.push_input(GlobalInput::MouseUp(MouseButton::Left));
    assert_eq!(
        model
            .behavior
            .as_ref()
            .unwrap()
            .clip(w.snapshot().reaction.unwrap()),
        Some("nod")
    );
    w.preview_clip("nod", 0.6).unwrap();
    let mut state = w.snapshot();
    state.yaw = 0.;
    let mut rig = CelRig::new(model);
    let lamp_x = |pixels: &[u8]| {
        let mut sum = 0;
        let mut count = 0;
        for (i, p) in pixels.as_chunks::<4>().0.iter().enumerate() {
            if p[0] > 180 && p[1] < 180 && p[3] == 255 {
                sum += i % RIG_TEX_SIZE as usize;
                count += 1;
            }
        }
        assert!(count > 50);
        sum as f32 / count as f32
    };
    let start = lamp_x(rig.render_frame(&state));
    state.preview.as_mut().unwrap().elapsed = 0.24;
    let end = lamp_x(rig.render_frame(&state));
    assert!(
        end - start > 10.,
        "the child did not move with its parent: {start} -> {end}"
    );
}

#[test]
fn a_bad_pose_or_invalid_animation_never_reaches_the_rasterizer() {
    let invalid = [
        r#"{"parts":[{"id":"p","radius":[1,1,1]}],"clips":{"idle":{"seconds":1,"settle":[[0,0],[0.5,1.1]]}}}"#,
        r#"{"parts":[{"id":"p","radius":[1,1,1]}],"clips":{"idle":{"seconds":1,"hold":{"p":[0,0.2,0.8,1]}}}}"#,
        r#"{"parts":[{"id":"p","radius":[1,1,1]}],"clips":{"idle":{"seconds":1,"question":{"part":"missing","offset":[0,20],"color":[1,2,3]}}}}"#,
        r#"{"parts":[{"id":"p","radius":[1,1,1],"reveal":{"clip":"idle","also":["none"],"timing":[0,0.2,0.8,1]}}],"clips":{"idle":{"seconds":1}}}"#,
        r#"{"parts":[{"id":"p","radius":[1,1,1],"footprints":true}]}"#,
        r#"{"parts":[{"id":"p","joint":"body","radius":[1,1,1],"footprint_dust":true}]}"#,
        r#"{"parts":[{"id":"p","radius":[1,1,1],"drift":{"seconds":0,"amplitude":[0,1,0]}}]}"#,
        r#"{"parts":[{"id":"p","radius":[1,1,1]}],"clips":{"wave":{"seconds":1,"spin":{"part":"p","turns":1,"timing":[0.6,0.1]}}}}"#,
        r#"{"parts":[{"id":"p","radius":[1,1,1]}],"clips":{"turn":{"seconds":2,"spin":{"part":"absent","turns":1,"timing":[0,1]}}}}"#,
        r#"{"parts":[{"id":"a","radius":[1,2,3],"rest_pose":[1,2,3,4,5,181]}]}"#,
        r#"{"parts":[{"id":"a","radius":[1,2,3],"face":{"eye":[4,2],"eye_radius":1,"mouth":[3,2],"profile_turn":61}}]}"#,
        r#"{"parts":[{"id":"a","radius":[1,2,3]}],"clips":{"rest":{"seconds":1,"eyelids":[[0,1],[0,0]]}}}"#,
        r#"{"parts":[{"id":"a","radius":[1,2,3]}],"clips":{"walk":{"seconds":1,"tempo":0}}}"#,
        r#"{"parts":[{"id":"a","radius":[1,2,3],"reveal":{"clip":"missing","timing":[0,0.2,0.6,1]}}]}"#,
        r#"{"parts":[{"id":"a","radius":[1,2,3],"reveal":{"clip":"rest","timing":[0,0,0.6,1]}}],"clips":{"rest":{"seconds":1}}}"#,
        r#"{"parts":[{"id":"a","radius":[1,2,3]},{"id":"a","radius":[1,2,3]}]}"#,
        r#"{"parts":[{"id":"a","radius":[1,2,3]}],"clips":{"jump":{"seconds":0,"tracks":{}}}}"#,
        r#"{"parts":[{"id":"a","radius":[1,2,3]}],"clips":{"jump":{"seconds":1,"tracks":{"b":[[0,0,0,0,0,0,0]]}}}}"#,
        r#"{"parts":[{"id":"a","radius":[1,2,3]}],"clips":{"jump":{"seconds":1,"tracks":{"a":[[0.7,0,0,0,0,0,0],[0.5,0,0,0,0,0,0]]}}}}"#,
        r#"{"parts":[{"id":"a","radius":[1,2,3]}],"script":"hidden"}"#,
    ];
    for data in invalid {
        assert!(CelModel::from_json_str(data).is_err(), "{data}");
    }
    let large = " ".repeat(512 * 1024) + r#"{"parts":[{"id":"a","radius":[1,2,3]}]}"#;
    assert!(CelModel::from_json_str(&large).is_err());
}

#[test]
fn yuru_galleon_has_a_wide_face_and_a_patient_blessing() {
    let m = example();
    let mut world = CatWorld::new(Default::default());
    world.set_behavior(m.behavior.clone());
    world.push_input(GlobalInput::PointerMove { x: 500., y: 300. });
    world.push_input(GlobalInput::MouseDown(MouseButton::Middle));
    world.push_input(GlobalInput::MouseUp(MouseButton::Middle));
    let reaction = world
        .snapshot()
        .reaction
        .expect("middle click responds in every mood");
    assert_eq!(m.behavior.as_ref().unwrap().clip(reaction), Some("bless"));
    let mut rig = CelRig::new(m);
    let mut frame = |name: &str, time: f32, angle: f32| {
        world.preview_clip(name, 10.).unwrap();
        let mut s = world.snapshot();
        s.preview.as_mut().unwrap().elapsed = time;
        s.yaw = FRAC_PI_2 + angle;
        rig.render_frame(&s).to_owned()
    };
    let gold = |buf: &[u8]| {
        buf.as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 232 && p[1] > 140 && p[2] < 132 && p[3] == 255)
            .count()
    };
    let idle = frame("idle", 0.0, 0.);
    assert_eq!(gold(&idle), 0);
    assert_eq!(gold(&frame("bless", 0.1, 0.)), 0);
    assert!(gold(&frame("bless", 1.1, 0.)) > 25);
    assert_eq!(gold(&frame("bless", 2.35, 0.)), 0);
    let side = RIG_TEX_SIZE as usize;
    let bounds = |buf: &[u8]| {
        let (mut l, mut r, mut top, mut bottom) = (side, 0, side, 0);
        for (i, p) in buf.as_chunks::<4>().0.iter().enumerate() {
            if p[3] < 128 {
                continue;
            }
            l = l.min(i % side);
            r = r.max(i % side);
            top = top.min(i / side);
            bottom = bottom.max(i / side);
        }
        (r - l, bottom - top)
    };
    let (w, h) = bounds(&idle);
    assert!(w * 10 > h * 6);
    let lying = frame("rest", 3.45, FRAC_PI_2);
    let (lw, lh) = bounds(&lying);
    assert!(
        lw > lh && lh * 4 < h * 3,
        "lying {lw}×{lh}, standing {w}×{h}"
    );
    // Pink lips remain visible in profile, never on the back of the head.
    let lips = |buf: &[u8]| {
        buf.as_chunks::<4>()
            .0
            .iter()
            .filter(|p| {
                p[0] > 228
                    && (145..=166).contains(&p[1])
                    && (125..=150).contains(&p[2])
                    && p[3] == 255
            })
            .count()
    };
    assert!(lips(&idle) > 10);
    assert!(lips(&frame("idle", 0., FRAC_PI_2)) > 4);
    assert_eq!(lips(&frame("idle", 0., 2. * FRAC_PI_2)), 0);
}

#[test]
fn rubber_question_squeezes_through_then_rebounds_above_the_head_at_every_heading() {
    let mut world = CatWorld::new(Default::default());
    world.preview_clip("confused", 3.8).unwrap();
    let mut rig = CelRig::new(example());
    let mut s = world.snapshot();
    let mut height = |t: f32, angle: f32| {
        s.yaw = angle;
        s.preview.as_mut().unwrap().elapsed = t;
        let buf = rig.render_frame(&s);
        let mut top = 448;
        let mut end = 0;
        for (i, p) in buf.as_chunks::<4>().0.iter().enumerate() {
            if p[3] == 0 {
                continue;
            }
            let y = i / RIG_TEX_SIZE as usize;
            assert!(y > 2, "cut off at {t}");
            if p[0] > 232 && p[1] > 140 && p[2] < 132 && p[3] == 255 {
                top = top.min(y);
                end = end.max(y + 1);
            }
        }
        if end > 0 {
            assert!(end < 110, "below crown: {end}");
            end - top
        } else {
            0
        }
    };
    assert_eq!(height(0., 0.), 0);
    assert_eq!(height(3.8, 0.), 0);
    for angle in [0., FRAC_PI_2, 2. * FRAC_PI_2, 3. * FRAC_PI_2] {
        let squeezed = height(0.72, angle);
        let held = height(2.85, angle);
        assert!(squeezed > 0 && squeezed < held / 2, "{squeezed}/{held}");
        assert!(held > 53);
        let bounces: Vec<_> = (0..24)
            .map(|i| height(0.9 + i as f32 * 0.05, angle))
            .collect();
        let peaks = bounces
            .windows(3)
            .filter(|a| a[0] < a[1] && a[1] >= a[2])
            .count();
        assert!(
            peaks >= 2 && *bounces.iter().max().unwrap() > held + 4,
            "{bounces:?}"
        );
    }
}
