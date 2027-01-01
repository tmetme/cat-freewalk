//! Check visible body clearance on the final software-rendered frame.
use crate::{DotStyle, SkinSource, software::SoftwareRenderer};
use cat_core::{CatWorld, FollowSettings, GlobalInput, MouseButton};

#[test]
fn shaoye_leaves_room_while_approaching_a_click_and_after_a_short_backstep() {
    const W: usize = 1024;
    const H: usize = 860;
    let mut pixels = vec![0; W * H * 4];
    use MouseButton::*;
    for (dx, dy, scale, button) in [
        (0., -1., 1., Left),
        (1., 0., 1., Left),
        (-1., 0., 1., Left),
        (0., 1., 1., Left),
        (1., -1., 1., Left),
        (-1., -1., 1., Left),
        (1., 1., 1., Left),
        (-1., 1., 1., Left),
        (1., -1., 0.5, Left),
        (1., -1., 1.5, Left),
        (-1., 0., 1., Middle),
    ] {
        let mut render = SoftwareRenderer::new(SkinSource::ProceduralVector);
        let mut w = CatWorld::new(Default::default());
        w.set_scale(scale);
        w.set_follow(FollowSettings {
            keep_distance: 32.,
            give_way_scale: 0.25,
            ..Default::default()
        });
        w.switch_screen(W as f32, H as f32, 512., 430.);
        let mut retreated = false;
        let mut struck = false;
        for i in 1..=420 {
            let distance = i.min(180) as f32;
            w.push_input(GlobalInput::PointerMove {
                x: 512. + distance * dx,
                y: 430. + distance * dy,
            });
            if i == 150 {
                w.push_input(GlobalInput::MouseDown(button));
                w.push_input(GlobalInput::MouseUp(button));
            }
            w.step(1. / 60.);
            let mut pose = w.snapshot();
            retreated |= pose.retreat_progress.is_some_and(|p| p > 0.2);
            let contact = pose.click_ripple.is_some_and(|(_, t)| t == 0.);
            struck |= contact;
            if !contact && ![120, 155, 174, 190, 210, 250, 300].contains(&i) {
                continue;
            }
            // The click ripple belongs at the cursor and is intentionally exempt.
            pose.ripples = [None; 4];
            pose.click_ripple = None;
            pose.show_dot = false;
            render.render(
                &mut pixels,
                (W as u32, H as u32),
                1.,
                &pose,
                &DotStyle::default(),
                scale,
            );
            let (x, y) = pose.cursor_pos;
            let mut gap = f32::INFINITY;
            for row in (y as usize - 60)..(y as usize + 60) {
                for col in (x as usize - 60)..(x as usize + 60) {
                    if pixels[(row * W + col) * 4 + 3] > 160 {
                        gap = gap.min((row as f32 + 0.5 - y).hypot(col as f32 + 0.5 - x));
                    }
                }
            }
            assert!(
                gap >= 32.,
                "{dx},{dy} at {scale}x frame {i} {:?} gap {gap}, center {:?} cursor {:?}",
                pose.action,
                pose.cat_pos,
                pose.cursor_pos
            );
        }
        assert!(
            struck && retreated,
            "{dx},{dy} at {scale}x: {:?}",
            w.snapshot()
        );
    }
}
