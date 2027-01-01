//! World-space footprints. Both backends use the same cached drawing and
//! sample the model's planted foot *after* the safe-area correction.
use super::rig::{GROUND_Y, RIG_LOGICAL_SIZE};
use super::{SpriteUniform, sprite_buffer, make_sprite_texture, write_sprite};
use bytemuck::Zeroable;
use cat_core::{CatAction, RenderState};
use glam::{Vec2, vec2};
use std::collections::VecDeque;
use std::f32::consts::{FRAC_PI_2, PI, TAU};
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Transform};

const MAX_PRINTS: usize = 12;
// One crater plus up to two puffs per landing in the same instanced draw.
// This limit must match the sprite instance array in shader.wgsl.
pub(super) const CAPACITY: usize = MAX_PRINTS * 3;
const LIFETIME: f32 = 2.4;
const TILE: Vec2 = vec2(36., 20.);
// Bounds of the pit including the rim, excluding loose soil and cracks.
const MOUTH: Vec2 = vec2(26., 12.);

#[derive(Clone, Copy)]
pub(crate) struct FootContact {
    pub center: [f32; 2],
    pub size: [f32; 2],
    pub dust: bool,
}

struct Print {
    center: Vec2,
    size: Vec2,
    born: f32,
    left: bool,
    impact: f32,
}

impl Print {
    // Keep dust in the ground plane of the original landing, even when
    // the character moves, turns, changes size or crosses a display seam.
    fn puff(&self, age: f32, side: f32) -> Option<SpriteUniform> {
        if self.impact == 0. {
            return None;
        }
        let outer = self.left == (side > 0.);
        let life = 0.48 * self.impact.sqrt() * if outer { 1. } else { 0.85 };
        let t = age / life;
        if !(0.0..1.).contains(&t) {
            return None;
        }
        let width = self.size.x * MOUTH.x / TILE.x;
        let force = self.impact * if outer { 1. } else { 0.8 };
        // The impact pushes outwards first. The billow unfurls, lifts,
        // then thins out well before the crater starts to fade.
        let spread = 1. - (1. - t).powi(3);
        let offset = vec2(
            side * (0.47 + 0.64 * force * spread),
            -(0.04 + force * (0.12 * spread + 0.47 * t)),
        );
        let size = vec2(0.88, 0.62) * width * force * (0.32 + 0.68 * spread);
        let opacity = 0.95 * (t / 0.09).min(1.) * (1. - t * t * (3. - 2. * t));
        Some(SpriteUniform {
            center_logical: (self.center + width * offset).to_array(),
            size_logical: size.to_array(),
            flip_x: u32::from(side < 0.),
            uv_rect: [0., 0.5, 1., 1.],
            opacity,
            ..SpriteUniform::zeroed()
        })
    }
}

#[derive(Clone, Copy)]
struct Step {
    ground: Vec2,
    scale: f32,
    phase: f32,
    retreat: bool,
}

#[derive(Default)]
pub(super) struct Trail {
    prints: VecDeque<Print>,
    previous: Option<Step>,
    time: f32,
}

impl Trail {
    pub(super) fn len(&self) -> u32 {
        self.prints.len() as u32
    }

    pub(super) fn update(
        &mut self,
        state: &RenderState,
        center: [f32; 2],
        size: [f32; 2],
        contact: impl Fn(bool, f32) -> Option<FootContact>,
    ) {
        let dt = state.total_time - self.time;
        self.time = state.total_time;
        self.prints
            .retain(|p| dt >= 0. && self.time - p.born < LIFETIME);
        if !matches!(state.gait, CatAction::Walk | CatAction::Run)
            || state.retreat_progress == Some(0.)
            || state.preview.is_some()
        {
            self.previous = None;
            return;
        }

        let scale = size[0] / RIG_LOGICAL_SIZE;
        let ground = Vec2::from(center) + Vec2::Y * (GROUND_Y - RIG_LOGICAL_SIZE * 0.5) * scale;
        let now = Step {
            ground,
            scale,
            phase: state.gait_phase,
            retreat: state.retreat_progress.is_some(),
        };
        let Some(prev) = self.previous.replace(now) else {
            return;
        };
        if dt <= 0. || dt > 0.5 || prev.ground == ground || prev.retreat != now.retreat {
            return;
        }
        // Each leg lifts during its positive cosine half-cycle. Walk the
        // interval in stride order, so reverse steps land on the same leg
        // as forward steps and a slow frame can cross multiple contacts.
        let raw = now.phase - prev.phase;
        let (sy, cy) = state.yaw.sin_cos();
        let backwards = state.cat_vel.0 * cy + state.cat_vel.1 * sy / cat_core::ELEV_SIN < 0.;
        let direction = if now.retreat || backwards { -1. } else { 1. };
        let mut delta = raw * direction;
        if !now.retreat {
            delta = delta.rem_euclid(TAU);
        }
        // Direction can change between velocity sampling and drawing. In a
        // short frame, take the smaller arc rather than add a spurious cycle.
        let (direction, delta) = if !now.retreat && dt < 0.2 && delta > PI + 1e-5 {
            (-direction, TAU - delta)
        } else {
            (direction, delta)
        };
        let from = prev.phase * direction;
        if delta <= 0. {
            return;
        }
        let count = |phase: f32| ((phase - FRAC_PI_2) / PI).floor() as i32;
        for i in count(from) + 1..=count(from + delta) {
            let phase = FRAC_PI_2 + i as f32 * PI;
            let t = ((phase - from) / delta).clamp(0., 1.);
            let left = i % 2 == 0;
            let Some(foot) = contact(left, phase * direction) else {
                continue;
            };
            let scale = prev.scale + (scale - prev.scale) * t;
            let center = prev.ground.lerp(ground, t) + Vec2::from(foot.center) * scale;
            if self.prints.len() == MAX_PRINTS {
                self.prints.pop_front();
            }
            self.prints.push_back(Print {
                center,
                born: self.time - (1. - t) * dt,
                impact: if !foot.dust {
                    0.
                } else if now.retreat {
                    0.8
                } else if state.gait == CatAction::Run {
                    1.3
                } else {
                    1.
                },
                left,
                size: Vec2::from(foot.size) * scale * TILE / MOUTH,
            });
        }
    }

    fn sprites(&self) -> impl Iterator<Item = SpriteUniform> + '_ {
        let pits = self.prints.iter().map(|p| {
            let age = self.time - p.born;
            let t = ((LIFETIME - age) / 1.2).clamp(0., 1.);
            SpriteUniform {
                center_logical: p.center.to_array(),
                size_logical: p.size.to_array(),
                flip_x: u32::from(!p.left),
                uv_rect: [0., 0., 1., 0.5],
                opacity: 0.9 * t * t * (3. - 2. * t),
                ..SpriteUniform::zeroed()
            }
        });
        // Draw all the pits first so an adjacent step never cuts a cloud in half.
        pits.chain(self.prints.iter().flat_map(move |p| {
            [-1., 1.]
                .into_iter()
                .filter_map(move |side| p.puff(self.time - p.born, side))
        }))
    }

    #[cfg(any(windows, target_os = "macos", test))]
    pub(super) fn intersects(&self, origin: [f32; 2], size: [f32; 2]) -> bool {
        let min = Vec2::from(origin);
        let max = min + Vec2::from(size);
        self.sprites().any(|s| {
            let center = Vec2::from(s.center_logical);
            let half = Vec2::from(s.size_logical) * 0.5;
            (center + half).cmpgt(min).all() && (center - half).cmplt(max).all()
        })
    }

    #[cfg(any(target_os = "windows", test))]
    pub(super) fn draw_bgra(
        &self,
        dst: &mut tiny_skia::PixmapMut<'_>,
        dpi: f32,
        origin: [f32; 2],
        cache: &mut Option<Pixmap>,
    ) {
        for s in self.sprites() {
            let image = cache.get_or_insert_with(|| {
                let mut image = trail_sheet();
                for pixel in image.data_mut().as_chunks_mut::<4>().0 {
                    pixel.swap(0, 2);
                }
                image
            });
            // The atlas has two equally sized rows. Borrow the selected
            // one directly so the CPU path needs no per-frame image copies.
            let (width, height) = (image.width(), image.height() / 2);
            let row = (s.uv_rect[1] * 2.) as usize;
            let bytes = width as usize * height as usize * 4;
            let tile = tiny_skia::PixmapRef::from_bytes(
                &image.data()[row * bytes..(row + 1) * bytes],
                width,
                height,
            )
            .unwrap();
            let [x, y] = s.center_logical;
            let [w, h] = s.size_logical;
            let w = if s.flip_x != 0 { -w } else { w };
            let transform = Transform::from_row(
                w * dpi / width as f32,
                0.,
                0.,
                h * dpi / height as f32,
                (x - origin[0] - w * 0.5) * dpi,
                (y - origin[1] - h * 0.5) * dpi,
            );
            let paint = tiny_skia::PixmapPaint {
                opacity: s.opacity,
                quality: tiny_skia::FilterQuality::Bilinear,
                ..Default::default()
            };
            dst.draw_pixmap(0, 0, tile, &paint, transform, None);
        }
    }
}

pub(super) struct TrailGpu {
    pub(super) group: wgpu::BindGroup,
    pub(super) instances: u32,
    buffer: wgpu::Buffer,
}

impl TrailGpu {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        output: wgpu::TextureFormat,
    ) -> Self {
        let buffer = sprite_buffer(device);
        let image = trail_sheet();
        let (texture, group) = make_sprite_texture(
            device,
            layout,
            &buffer,
            sampler,
            output,
            (image.width(), image.height()),
        );
        write_sprite(queue, &texture, &image.take_demultiplied());
        Self {
            buffer,
            group,
            instances: 0,
        }
    }

    pub(super) fn upload(&mut self, queue: &wgpu::Queue, trail: &Trail) {
        let mut items = [SpriteUniform::zeroed(); CAPACITY];
        self.instances = 0;
        for sprite in trail.sprites() {
            items[self.instances as usize] = sprite;
            self.instances += 1;
        }
        queue.write_buffer(
            &self.buffer,
            0,
            bytemuck::cast_slice(&items[..self.instances as usize]),
        );
    }
}

// Art in logical points. The near lip cuts into the pit floor and the far
// wall stays in shadow. Detached chips keep the silhouette legible at 1x.
fn trail_sheet() -> Pixmap {
    let mut image = Pixmap::new(TILE.x as u32 * 4, TILE.y as u32 * 8).unwrap();
    let mut fill = |[r, g, b, a]: [u8; 4], points: &[(f32, f32)]| {
        let mut paint = Paint::default();
        paint.set_color_rgba8(r, g, b, a);
        let mut path = PathBuilder::new();
        path.move_to(points[0].0, points[0].1);
        for &(x, y) in &points[1..] {
            path.line_to(x, y);
        }
        path.close();
        image.fill_path(
            &path.finish().unwrap(),
            &paint,
            FillRule::Winding,
            Transform::from_scale(4., 4.),
            None,
        );
    };
    let umber = [85, 56, 51, 255];
    let clay = [173, 122, 87, 255];
    let sand = [249, 207, 144, 255];
    // Broken outer rim and hairline fractures.
    fill(
        umber,
        &[
            (5., 10.),
            (8., 7.),
            (12., 6.),
            (10., 4.),
            (15., 5.),
            (21., 4.),
            (25., 5.5),
            (28., 5.),
            (27., 7.),
            (31., 9.),
            (29., 11.),
            (34., 13.),
            (28., 12.5),
            (25., 15.),
            (18., 16.),
            (15., 15.5),
            (11., 18.),
            (12., 15.),
            (7., 13.),
            (3., 14.),
            (6., 12.),
        ],
    );
    fill(
        clay,
        &[
            (6., 10.),
            (10., 7.),
            (16., 5.),
            (22., 5.),
            (27., 7.5),
            (30., 9.),
            (28., 12.),
            (24., 14.),
            (16., 15.),
            (10., 13.5),
        ],
    );
    fill(
        sand,
        &[
            (6., 10.),
            (11., 6.5),
            (16., 5.),
            (21., 5.),
            (24., 6.),
            (14., 7.),
            (7., 11.),
        ],
    );
    // Inner wall, facets and occluded floor.
    fill(
        [49, 33, 38, 255],
        &[
            (7., 10.),
            (12., 7.),
            (17., 6.),
            (24., 6.5),
            (28., 9.),
            (26., 12.),
            (21., 14.),
            (14., 13.5),
            (9., 12.),
        ],
    );
    fill(
        umber,
        &[(9., 11.), (11., 8.), (15., 7.), (14., 10.), (12., 12.)],
    );
    fill(
        [113, 71, 57, 255],
        &[(22., 7.), (26., 8.), (27., 10.), (24., 12.), (23., 9.)],
    );
    fill(
        [30, 23, 29, 255],
        &[
            (11., 12.),
            (15., 10.),
            (22., 10.),
            (25., 12.),
            (21., 14.),
            (14., 13.5),
        ],
    );
    fill(
        sand,
        &[
            (10., 12.5),
            (15., 13.3),
            (20., 13.5),
            (26., 11.5),
            (24., 14.),
            (20., 14.3),
            (17., 15.),
            (13., 14.5),
        ],
    );
    // Small angular fragments, attached and loose.
    fill(
        umber,
        &[(23., 14.), (25., 12.), (28., 13.), (28., 15.), (25., 16.)],
    );
    fill(sand, &[(24., 14.), (25., 12.5), (27., 13.), (26., 14.5)]);
    fill(clay, &[(2., 8.), (3., 6.), (5., 6.3), (5., 8.), (3., 9.)]);
    fill(sand, &[(2., 8.), (3., 6.), (5., 6.3), (4., 7.5)]);
    fill(umber, &[(28., 3.), (30., 1.7), (31., 3.5), (29., 4.6)]);
    fill(clay, &[(31., 16.), (32., 14.5), (34., 16.), (33., 17.)]);
    // Lower tile: sand-coloured scallops and two pieces of loose earth.
    // Paint the three silhouettes before filling so the outline is continuous.
    let mut oval = |x: f32, y: f32, w: f32, h: f32, [r, g, b]: [u8; 3]| {
        let mut paint = Paint::default();
        paint.set_color_rgba8(r, g, b, 255);
        let path = PathBuilder::from_oval(
            tiny_skia::Rect::from_xywh(x - w, TILE.y + y - h, w * 2., h * 2.).unwrap(),
        )
        .unwrap();
        image.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::from_scale(4., 4.),
            None,
        );
    };
    let rim = [174, 131, 94];
    for (pad, color) in [(1.65, rim), (0., [241, 219, 188])] {
        for (x, y, w, h) in [
            (9., 13., 5., 3.5),
            (17., 10.2, 7.1, 6.1),
            (24., 12.6, 5.6, 3.8),
        ] {
            oval(x, y, w + pad, h + pad, color);
        }
    }
    oval(15.6, 7.7, 3.6, 1.7, [255, 240, 211]);
    oval(29., 3.5, 2.1, 2.1, rim);
    oval(33., 8., 1.3, 1.3, [213, 168, 106]);
    image
}

#[cfg(test)]
mod tests {
    use super::*;
    use cat_core::CatWorld;
    use std::f32::consts::PI;

    fn step(trail: &mut Trail, s: &mut RenderState, time: f32, x: f32, phase: f32) {
        s.total_time = time;
        s.gait_phase = phase;
        trail.update(s, [x, 70.], [RIG_LOGICAL_SIZE; 2], |left, _| {
            Some(FootContact {
                center: [if left { -15. } else { 15. }, 2.],
                size: [22., 9.],
                dust: false,
            })
        });
    }

    #[test]
    fn a_burst_spreads_from_the_planted_sole_then_leaves_only_the_pit() {
        for scale in [0.5, 1., 2.] {
            let mut trail = Trail::default();
            let mut s = CatWorld::new(Default::default()).snapshot();
            s.gait = CatAction::Walk;
            let update = |trail: &mut Trail, s: &RenderState, x| {
                trail.update(s, [x, 80.], [RIG_LOGICAL_SIZE * scale; 2], |_, _| {
                    Some(FootContact {
                        center: [0., 0.],
                        size: [26., 12.],
                        dust: true,
                    })
                });
            };
            update(&mut trail, &s, 0.);
            s.total_time = 0.1;
            s.gait_phase = FRAC_PI_2;
            update(&mut trail, &s, 10.);
            let pit = trail.sprites().next().unwrap();
            let center = Vec2::from(pit.center_logical);
            let mut previous = 0.;
            for t in [0.18, 0.29, 0.4] {
                s.total_time = t;
                s.gait = CatAction::Idle;
                update(&mut trail, &s, 500.);
                let mut all = trail.sprites();
                let old = all.next().unwrap();
                assert_eq!(old.center_logical, pit.center_logical);
                assert_eq!(old.size_logical, pit.size_logical);
                let mut spread = 0.;
                for side in [-1., 1.] {
                    let puff = all.next().expect("dust on each side of the fresh pit");
                    let d = (Vec2::from(puff.center_logical) - center) / scale;
                    assert!(d.x * side > 12. && d.x * side < 42.);
                    assert!(d.y < 0.);
                    assert!(puff.opacity > 0.);
                    assert!((6.0..35.).contains(&(puff.size_logical[0] / scale)));
                    spread += d.x.abs();
                }
                assert!(spread > previous);
                assert!(all.next().is_none());
                previous = spread;
            }
            s.total_time = 0.82;
            update(&mut trail, &s, 500.);
            assert_eq!(trail.sprites().count(), 1);
            assert_eq!(trail.len(), 1);
        }
    }

    #[test]
    fn only_models_requesting_dust_change_and_running_kicks_up_more() {
        let burst = |gait, enabled| {
            let mut trail = Trail::default();
            let mut s = CatWorld::new(Default::default()).snapshot();
            s.gait = gait;
            for (time, x, phase) in [(0., 0., 0.), (0.1, 10., FRAC_PI_2), (0.28, 30., PI)] {
                s.total_time = time;
                s.gait_phase = phase;
                trail.update(&s, [x, 80.], [RIG_LOGICAL_SIZE; 2], |_, _| {
                    Some(FootContact {
                        center: [0., 0.],
                        size: [26., 12.],
                        dust: enabled,
                    })
                });
            }
            assert_eq!(trail.len(), 1);
            trail
                .sprites()
                .skip(1)
                .map(|s| s.size_logical[0])
                .sum::<f32>()
        };
        assert_eq!(burst(CatAction::Run, false), 0.);
        let walk = burst(CatAction::Walk, true);
        assert!(walk > 0. && burst(CatAction::Run, true) > walk);
    }

    #[test]
    fn steps_anchor_to_the_desktop_and_fade_after_stopping() {
        let mut trail = Trail::default();
        let mut s = CatWorld::new(Default::default()).snapshot();
        s.gait = CatAction::Walk;
        step(&mut trail, &mut s, 0., -45., 0.);
        step(&mut trail, &mut s, 0.1, -35., 1.);
        assert_eq!(trail.len(), 0);
        step(&mut trail, &mut s, 0.2, -25., 2.);
        let first = trail.sprites().next().unwrap();
        assert_eq!(first.center_logical, [-50. + 10. * (FRAC_PI_2 - 1.), 124.]);
        assert_eq!(first.flip_x, 0);
        step(&mut trail, &mut s, 0.3, -12., 4.);
        step(&mut trail, &mut s, 0.4, 4., 5.);
        let mut sprites = trail.sprites();
        assert_eq!(sprites.next().unwrap().center_logical, first.center_logical);
        let second = sprites.next().unwrap();
        assert_eq!(
            second.center_logical,
            [3. + 16. * (3. * FRAC_PI_2 - 4.), 124.]
        );
        assert_eq!(second.flip_x, 1);
        drop(sprites);
        assert!(trail.intersects([-400., 0.], [400., 300.]));
        assert!(trail.intersects([0., 0.], [400., 300.]));
        assert!(!trail.intersects([400., 0.], [400., 300.]));
        s.gait = CatAction::Idle;
        step(&mut trail, &mut s, 2., 4., 5.);
        let faded = trail.sprites().next().unwrap();
        assert!(faded.opacity > 0. && faded.opacity < first.opacity);
        step(&mut trail, &mut s, 2.9, 4., 5.);
        assert_eq!(trail.len(), 0);
    }

    #[test]
    fn each_stride_leaves_two_sole_sized_pits_even_across_skipped_frames() {
        let model = crate::CelModel::from_json_str(include_str!(
            "../../../examples/galleon-cel/model.json"
        ))
        .unwrap();
        let rig = crate::CelRig::new(model);
        let mut s = CatWorld::new(Default::default()).snapshot();
        s.yaw = 0.;
        for (gait, stride) in [(CatAction::Walk, 46.4), (CatAction::Run, 116.)] {
            s.gait = gait;
            s.action = gait;
            for scale in [0.35, 1., 2.5] {
                for fps in [3, 15, 60] {
                    let mut trail = Trail::default();
                    for i in 0..=fps {
                        // 1.9 strides in one second. A 3 Hz frame can span
                        // two contacts or cross the phase wrap.
                        s.total_time = i as f32 / fps as f32;
                        let cycles = s.total_time * 1.9;
                        s.gait_phase = cycles.fract() * TAU;
                        let x = 100. + cycles * stride * scale;
                        trail.update(
                            &s,
                            [x, 120.],
                            [RIG_LOGICAL_SIZE * scale; 2],
                            |left, phase| rig.foot_contact(left, phase, &s),
                        );
                    }
                    assert_eq!(trail.len(), 4, "{gait:?} at {fps} FPS");
                    for (i, print) in trail.prints.iter().enumerate() {
                        let left = i % 2 == 0;
                        let foot = rig
                            .foot_contact(left, FRAC_PI_2 + i as f32 * PI, &s)
                            .unwrap();
                        let step = (0.25 + i as f32 * 0.5) * stride;
                        let expected = 100. + (step + foot.center[0]) * scale;
                        assert_eq!(print.left, left);
                        assert!(print.impact > 0., "Galleon kicks up dust on both feet");
                        assert!((print.center.x - expected).abs() < 1e-3);
                        assert!(
                            (print.size * MOUTH / TILE).distance(Vec2::from(foot.size) * scale)
                                < 1e-4
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn reverse_steps_can_land_but_stationary_turns_and_probes_cannot() {
        let mut trail = Trail::default();
        let mut s = CatWorld::new(Default::default()).snapshot();
        s.gait = CatAction::Walk;
        step(&mut trail, &mut s, 0., 150., 0.);
        step(&mut trail, &mut s, 0.1, 150., PI);
        s.retreat_progress = Some(0.);
        step(&mut trail, &mut s, 0.2, 148., 0.);
        assert_eq!(trail.len(), 0);
        s.retreat_progress = Some(0.2);
        step(&mut trail, &mut s, 0.3, 140., -1.);
        step(&mut trail, &mut s, 0.4, 136., -2.);
        assert_eq!(trail.len(), 1);
        assert_eq!(
            trail.sprites().next().unwrap().center_logical,
            [125. - 4. * (FRAC_PI_2 - 1.), 124.]
        );
        step(&mut trail, &mut s, 0., 80., 0.);
        assert_eq!(trail.len(), 0);
    }
}
