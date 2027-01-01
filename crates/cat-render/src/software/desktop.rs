use super::*;
use cat_core::{CatAction, CatWorld};

const LEFT: DisplayView = DisplayView {
    origin: [0., 0.],
    pixels: (480, 420),
    scale: 1.5,
};
const RIGHT: DisplayView = DisplayView {
    origin: [320., 0.],
    ..LEFT
};

fn state() -> RenderState {
    let mut s = CatWorld::new(Default::default()).snapshot();
    s.has_cursor = true;
    s.show_cat = true;
    s.show_dot = false;
    s.cat_pos = (320., 175.);
    s
}

#[test]
fn two_layered_windows_match_one_canvas_and_clear_the_previous_screen() {
    let mut single = SoftwareRenderer::new(SkinSource::ProceduralVector);
    let mut split = SoftwareRenderer::new(SkinSource::ProceduralVector);
    split.set_work_areas(&[
        [0., 0., 320., 280.],
        [320., 0., 320., 280.],
        [0., 0., 640., 280.],
    ]);
    let mut left = vec![255; 480 * 420 * 4];
    let mut right = left.clone();
    let mut full = vec![0; 960 * 420 * 4];
    let mut s = state();
    for x in [520., 320., 115.] {
        s.cat_pos.0 = x;
        s.total_time += 0.1;
        single.render(&mut full, (960, 420), 1.5, &s, &DotStyle::default(), 1.);
        split.render_desktop(
            [(RIGHT, right.as_mut_slice()), (LEFT, left.as_mut_slice())],
            &s,
            &DotStyle::default(),
            1.,
        );
        let visible = |pixels: &[u8]| {
            pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[3] > 0)
                .count()
                > 100
        };
        assert_eq!(visible(&left), x <= 320., "left at {x}");
        assert_eq!(visible(&right), x >= 320., "right at {x}");
        let mut difference = 0u64;
        for row in 0..420 {
            let a = row * 480 * 4;
            let b = a + 480 * 4;
            for (actual, expected) in left[a..b]
                .iter()
                .chain(&right[a..b])
                .zip(&full[2 * a..2 * b])
            {
                difference += u64::from(actual.abs_diff(*expected));
            }
        }
        // tiny-skia can round bilinear samples by one channel level after a translation.
        assert!(difference < 2000, "x={x}, summed byte error {difference}");
    }
}

#[test]
fn marker_click_and_pit_keep_their_world_coordinates_after_crossing() {
    let model =
        crate::CelModel::from_json_str(include_str!("../../../../examples/galleon-cel/model.json"))
            .unwrap();
    let mut r = SoftwareRenderer::new(SkinSource::Cel(Box::new(model)));
    r.set_work_areas(&[[0., 0., 640., 280.]]);
    let mut left = vec![0; 480 * 420 * 4];
    let mut right = left.clone();
    let mut s = state();
    s.yaw = 0.;
    s.gait = CatAction::Walk;
    s.action = s.gait;
    let draw = |r: &mut SoftwareRenderer, left: &mut [u8], right: &mut [u8], s: &RenderState| {
        r.render_desktop([(LEFT, left), (RIGHT, right)], s, &DotStyle::default(), 1.);
    };
    for (x, phase) in [(505., 1.), (514., 2.)] {
        s.cat_pos.0 = x;
        s.gait_phase = phase;
        s.total_time += 0.1;
        draw(&mut r, &mut left, &mut right, &s);
    }
    s.gait = CatAction::Idle;
    s.action = s.gait;
    s.cat_pos.0 = 100.;
    s.total_time += 0.2;
    draw(&mut r, &mut left, &mut right, &s);
    assert!(
        right
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] != 0)
            .count()
            > 100
    );
    s.total_time += 3.;
    draw(&mut r, &mut left, &mut right, &s);
    assert!(right.iter().all(|&c| c == 0));
    s.show_dot = true;
    s.dot_mode = DotMode::Always;
    s.dot_alpha = 1.;
    s.cursor_pos = (360., 60.);
    s.ripples[1] = Some(((510., 100.), 0.5, 1.));
    draw(&mut r, &mut left, &mut right, &s);
    assert_eq!(right[(90 * 480 + 60) * 4 + 3], 255);
    assert!(right[(150 * 480 + 285) * 4 + 3] > 0);
    assert_eq!(left[(90 * 480 + 60) * 4 + 3], 0);
}
