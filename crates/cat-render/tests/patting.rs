use cat_core::{CatAction, CatWorld, RenderState};
use cat_render::{CelModel, CelRig, rig::RIG_TEX_SIZE};
use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

#[test]
fn each_pre_sleep_pat_kicks_up_dust_at_the_landing_foot() {
    let model =
        CelModel::from_json_str(include_str!("../../../examples/galleon-cel/model.json")).unwrap();
    let mut rig = CelRig::new(model);
    let mut world = CatWorld::new(Default::default());
    let mut dust = |state: &RenderState| {
        let mut counts = [0; 2];
        let side = RIG_TEX_SIZE as usize;
        let pixels = rig.render_frame(state).as_chunks::<4>().0;
        // Look for warm sand near the feet, allowing a few antialiased
        // pixels from the belly to fall within the same colour range.
        for row in pixels.chunks_exact(side).skip(286).take(60) {
            for (x, &[r, g, b, a]) in row.iter().enumerate() {
                if (225..=251).contains(&r)
                    && (203..=236).contains(&g)
                    && (170..=209).contains(&b)
                    && a == 255
                {
                    counts[usize::from(x >= side / 2)] += 1;
                }
            }
        }
        counts
    };
    let mut state = world.snapshot();
    state.action = CatAction::LieDown;
    state.yaw = FRAC_PI_2;
    for seconds in [0.40, 1.61, 2.3, 3.45] {
        state.total_time = seconds;
        state.anim_time = seconds;
        assert!(dust(&state).iter().sum::<usize>() < 50, "{seconds}");
    }
    // Each clump peaks a moment after the sole touches the ground.
    for (seconds, foot) in [(0.56, 1), (0.91, 0), (1.25, 1)] {
        state.yaw = FRAC_PI_2;
        state.total_time = seconds;
        state.anim_time = seconds;
        let counts = dust(&state);
        assert!(
            counts[foot] > 200 && counts[1 - foot] < 50,
            "{seconds}s: {counts:?}"
        );
        for angle in [-FRAC_PI_4, FRAC_PI_4] {
            state.yaw = FRAC_PI_2 + angle;
            assert!(
                dust(&state).iter().sum::<usize>() > 100,
                "{seconds}s at {angle} rad"
            );
        }
    }
    world.preview_clip("rest", 3.5).unwrap();
    let mut preview = world.snapshot();
    preview.preview.as_mut().unwrap().elapsed = 0.56;
    preview.yaw = FRAC_PI_2;
    assert!(dust(&preview)[1] > 200);
}
