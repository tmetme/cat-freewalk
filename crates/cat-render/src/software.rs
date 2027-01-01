//! Rasterize directly into a top-down Windows DIB. All tiny-skia inputs use
//! BGRA channel order so no full-screen conversion or extra framebuffer is needed.
use crate::footprints::Trail;
use crate::rig::ProceduralCatRig;
use crate::safe_area::{Frame, SafeArea};
use crate::{CelRig, DisplayView, DotStyle, SkinSource};
use cat_core::{DotMode, RenderState, SpriteSheetMeta};
use tiny_skia::{
    FillRule, FilterQuality, IntSize, Paint, PathBuilder, Pattern, Pixmap, PixmapMut, Rect,
    SpreadMode, Stroke, Transform,
};

#[derive(Default)]
pub struct SoftwareRenderer {
    rig: ProceduralCatRig,
    safe_area: SafeArea,
    cel: Option<CelRig>,
    atlas: Option<(Pixmap, SpriteSheetMeta)>,
    trail: Trail,
    trail_sheet: Option<Pixmap>,
}

/// A single desktop-space pose shared by every layered window this tick.
struct Sprite<'a> {
    image: tiny_skia::PixmapRef<'a>,
    center: [f32; 2],
    size: [f32; 2],
    uv: [f32; 4],
    quality: FilterQuality,
    tracks: Option<(&'a Trail, &'a mut Option<Pixmap>)>,
}

impl SoftwareRenderer {
    pub fn new(skin: SkinSource) -> Self {
        let mut renderer = Self::default();
        renderer.reload_skin(skin);
        renderer
    }

    pub fn reload_skin(&mut self, skin: SkinSource) {
        self.reset_motion();
        self.cel = None;
        self.atlas = match skin {
            SkinSource::ProceduralVector => None,
            SkinSource::Cel(model) => {
                self.cel = Some(CelRig::new(*model));
                None
            }
            SkinSource::ExternalSprite(atlas) => {
                let mut atlas = *atlas;
                // PNG data arrives as straight RGBA. Convert once per skin.
                for [r, g, b, a] in atlas.rgba.as_chunks_mut::<4>().0 {
                    let premul = |c: u8| ((u16::from(c) * u16::from(*a) + 127) / 255) as u8;
                    (*r, *g, *b) = (premul(*b), premul(*g), premul(*r));
                }
                IntSize::from_wh(atlas.width, atlas.height)
                    .and_then(|size| Pixmap::from_vec(atlas.rgba, size))
                    .map(|image| (image, atlas.meta))
            }
        };
    }

    pub fn reset_motion(&mut self) {
        self.rig.reset_motion();
        self.safe_area.reset_motion();
        self.trail = Trail::default();
    }

    pub fn render(
        &mut self,
        pixels: &mut [u8],
        (width, height): (u32, u32),
        scale_factor: f32,
        state: &RenderState,
        dot_style: &DotStyle,
        cat_scale: f32,
    ) {
        let view = DisplayView {
            origin: [0.; 2],
            pixels: (width, height),
            scale: scale_factor.max(0.5),
        };
        self.render_desktop([(view, pixels)], state, dot_style, cat_scale);
    }

    pub fn set_work_areas(&mut self, regions: &[[f32; 4]]) {
        self.safe_area.set_regions(regions);
    }

    /// After setting the shared work areas, clip the same sprite, footsteps
    /// and input effects into each display's independent top-down bitmap.
    pub fn render_desktop<'a>(
        &mut self,
        outputs: impl IntoIterator<Item = (DisplayView, &'a mut [u8])>,
        state: &RenderState,
        dot_style: &DotStyle,
        cat_scale: f32,
    ) {
        let mut outputs = outputs.into_iter().peekable();
        let Some((primary, _)) = outputs.peek() else {
            return;
        };
        // Single-output fallback. With work areas set, placement uses their union.
        let viewport = (
            primary.pixels.0 as f32 / primary.scale,
            primary.pixels.1 as f32 / primary.scale,
        );
        let scale = if cat_scale.is_finite() {
            cat_scale.clamp(0.35, 3.)
        } else {
            1.
        };

        let mut sprite = if state.has_cursor && state.show_cat {
            Some(self.prepare(viewport, state, scale))
        } else {
            self.trail = Trail::default();
            None
        };
        for (view, pixels) in outputs {
            pixels.fill(0);
            if !state.has_cursor {
                continue;
            }
            let Some(mut dst) = PixmapMut::from_bytes(pixels, view.pixels.0, view.pixels.1) else {
                continue;
            };
            let [ox, oy] = view.origin;
            let dpi = view.scale;
            if let Some(sprite) = &mut sprite {
                for &((x, y), progress, size) in state.ripples.iter().rev().flatten() {
                    let fade = 1. - progress;
                    let radius =
                        (42. - 34. * fade.powi(3)) * size * scale * cat_core::MODEL_SCALE * dpi;
                    let radii = (radius, radius * cat_core::ELEV_SIN);
                    let center = ((x - ox) * dpi, (y - oy) * dpi);
                    oval(&mut dst, center, radii, [0., 0., 0., 0.07], fade, 0.);
                    oval(
                        &mut dst,
                        center,
                        radii,
                        [0.965, 0.965, 0.953, 1.],
                        fade,
                        (0.5 + 2.5 * fade) * dpi,
                    );
                }
                sprite.draw(&mut dst, view);
            }
            if state.show_dot && state.dot_alpha > 0.005 {
                let center = (
                    (state.cursor_pos.0 - ox) * dpi,
                    (state.cursor_pos.1 - oy) * dpi,
                );
                let r = dot_style.radius.max(1.) * dpi;
                let mut circle = |radius, color, stroke| {
                    oval(
                        &mut dst,
                        center,
                        (radius, radius),
                        color,
                        state.dot_alpha,
                        stroke,
                    );
                };
                if state.dot_mode == DotMode::Smart {
                    for (factor, alpha) in [(1.875, 0.1), (1.5, 0.18), (1.125, 0.32)] {
                        circle(r * factor, [0.24, 0.24, 0.23, alpha], 0.);
                    }
                } else {
                    circle(r, dot_style.fill_rgba, 0.);
                    let stroke = dot_style.stroke_width * dpi;
                    if stroke > 0. {
                        circle(r + stroke * 0.5, dot_style.stroke_rgba, stroke);
                    }
                }
            }
        }
    }

    fn prepare(&mut self, viewport: (f32, f32), state: &RenderState, scale: f32) -> Sprite<'_> {
        let (image, frame, uv, quality, tracks) = if let Some((image, meta)) = &self.atlas {
            let mut uv = meta.resolve_state(state);
            if uv.flip_x {
                std::mem::swap(&mut uv.u0, &mut uv.u1);
            }
            let frame = Frame::External {
                width: meta.frame_width,
                height: meta.frame_height,
            };
            (
                image.as_ref(),
                frame,
                [uv.u0, uv.v0, uv.u1, uv.v1],
                FilterQuality::Nearest,
                None,
            )
        } else if let Some(cel) = &mut self.cel {
            let frame = cel.render(state, true).1;
            (
                cel.rendered_image(),
                frame,
                [0., 0., 1., 1.],
                FilterQuality::Bilinear,
                cel.footprints().then_some(&*cel),
            )
        } else {
            let (image, frame) = self.rig.render_bgra(state, scale);
            (
                image,
                frame,
                [0., 0., 1., 1.],
                FilterQuality::Bilinear,
                None,
            )
        };
        let (center, size) = self.safe_area.place(viewport, state, scale, frame);
        let tracks = tracks.map(|cel| {
            self.trail.update(state, center, size, |left, phase| {
                cel.foot_contact(left, phase, state)
            });
            (&self.trail, &mut self.trail_sheet)
        });
        Sprite {
            image,
            center,
            size,
            uv,
            quality,
            tracks,
        }
    }
}

impl Sprite<'_> {
    fn draw(&mut self, dst: &mut PixmapMut<'_>, view: DisplayView) {
        let dpi = view.scale;
        if let Some((trail, sheet)) = &mut self.tracks {
            trail.draw_bgra(dst, dpi, view.origin, sheet);
        }
        let [x, y] = self.center;
        let [w, h] = self.size;
        let left = (x - view.origin[0] - w * 0.5) * dpi;
        let top = (y - view.origin[1] - h * 0.5) * dpi;
        let [u0, v0, u1, v1] = self.uv;
        let image = self.image;
        if let Some(dest) = Rect::from_xywh(left, top, w * dpi, h * dpi)
            && u0 != u1
            && v0 != v1
        {
            // Map just the selected atlas frame onto the destination rectangle.
            let du = dest.width() / (u1 - u0);
            let dv = dest.height() / (v1 - v0);
            let transform = Transform::from_row(
                du / image.width() as f32,
                0.,
                0.,
                dv / image.height() as f32,
                left - u0 * du,
                top - v0 * dv,
            );
            let paint = Paint {
                shader: Pattern::new(image, SpreadMode::Pad, self.quality, 1., transform),
                anti_alias: false,
                ..Default::default()
            };
            dst.fill_rect(dest, &paint, Transform::identity(), None);
        }
    }
}

fn oval(
    dst: &mut PixmapMut<'_>,
    (x, y): (f32, f32),
    (rx, ry): (f32, f32),
    [r, g, b, a]: [f32; 4],
    opacity: f32,
    stroke: f32,
) {
    let Some(path) =
        Rect::from_xywh(x - rx, y - ry, 2. * rx, 2. * ry).and_then(PathBuilder::from_oval)
    else {
        return;
    };
    let byte = |x: f32| (x * 255.).round() as u8;
    let mut paint = Paint::default();
    paint.set_color_rgba8(byte(b), byte(g), byte(r), byte(a * opacity));
    if stroke > 0. {
        let style = Stroke {
            width: stroke,
            ..Default::default()
        };
        dst.stroke_path(&path, &paint, &style, Transform::identity(), None);
    } else {
        dst.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::SkinAtlas;
    use cat_core::{AnimationSpec, CatWorld, DotMode, SpriteSheetMeta};

    fn state() -> RenderState {
        let mut s = CatWorld::new(Default::default()).snapshot();
        s.has_cursor = true;
        s.show_cat = true;
        s.show_dot = false;
        s
    }

    #[test]
    fn rig_keeps_the_desktop_transparent_and_clears_its_old_frame() {
        let mut r = SoftwareRenderer::new(SkinSource::ProceduralVector);
        let mut bytes = vec![255; 320 * 240 * 4];
        let mut s = state();
        s.cat_pos = (0., 0.);
        r.render(&mut bytes, (320, 240), 1., &s, &DotStyle::default(), 1.);
        let mut visible = 0;
        for (i, p) in bytes.as_chunks::<4>().0.iter().enumerate() {
            assert!(p[..3].iter().all(|&c| c <= p[3]));
            if p[3] != 0 {
                assert!((8..312).contains(&(i % 320)) && (8..232).contains(&(i / 320)));
                visible += 1;
            }
        }
        assert!(visible > 500);
        s.has_cursor = false;
        r.render(&mut bytes, (320, 240), 1., &s, &DotStyle::default(), 1.);
        assert!(bytes.iter().all(|&c| c == 0));
    }

    #[test]
    fn external_frame_is_cropped_flipped_and_premultiplied_in_bgra_order() {
        let mut r = SoftwareRenderer::new(SkinSource::ProceduralVector);
        r.reload_skin(SkinSource::ExternalSprite(Box::new(SkinAtlas {
            width: 4,
            height: 1,
            rgba: vec![
                0, 255, 0, 255, 0, 255, 0, 255, 255, 0, 0, 128, 0, 0, 255, 255,
            ],
            meta: SpriteSheetMeta {
                sheet_width: 4,
                sheet_height: 1,
                frame_width: 2,
                frame_height: 1,
                behavior: None,
                animations: [(
                    "idle".to_owned(),
                    AnimationSpec {
                        row: 0,
                        col_start: 0,
                        frames: 2,
                        fps: 1.,
                        flip_x: true,
                        looping: true,
                    },
                )]
                .into(),
            },
        })));
        let mut s = state();
        s.anim_time = 1.;
        s.cat_pos = (10., 10.);
        let mut bytes = vec![0; 40 * 40 * 4];
        r.render(&mut bytes, (40, 40), 2., &s, &DotStyle::default(), 1.);
        let i = (20 * 40 + 18) * 4;
        assert_eq!(&bytes[i..i + 4], &[255, 0, 0, 255]);
        assert_eq!(&bytes[i + 12..i + 16], &[0, 0, 128, 128]);
        assert_eq!(
            bytes.as_chunks::<4>().0.iter().filter(|p| p[3] > 0).count(),
            8
        );
    }

    #[test]
    fn cel_uses_premultiplied_bgra_and_clears_after_switching() {
        let model = crate::CelModel::from_json_str(
            r#"{"parts":[{"id":"dot","at":[0,21,0],"radius":[20,20,20],"color":[255,0,0]}]}"#,
        )
        .unwrap();
        let mut renderer = SoftwareRenderer::new(SkinSource::Cel(Box::new(model)));
        let mut s = state();
        s.cat_pos = (0., 0.);
        let mut out = vec![0; 320 * 240 * 4];
        renderer.render(&mut out, (320, 240), 1., &s, &DotStyle::default(), 1.);
        let mut red = 0;
        for (i, p) in out.as_chunks::<4>().0.iter().enumerate() {
            assert!(p[..3].iter().all(|v| *v <= p[3]));
            if p[3] > 0 {
                assert!((8..312).contains(&(i % 320)) && (8..232).contains(&(i / 320)));
            }
            if p[2] > 200 && p[0] == 0 && p[1] == 0 {
                red += 1;
            }
        }
        assert!(red > 400);
        renderer.reload_skin(SkinSource::ProceduralVector);
        renderer.render(&mut out, (320, 240), 1., &s, &DotStyle::default(), 1.);
        assert!(
            out.as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[2] <= 200 || p[1] > 0)
        );
    }

    #[test]
    fn galleon_leaves_premultiplied_pits_and_skin_switches_clear_them() {
        let model = crate::CelModel::from_json_str(include_str!(
            "../../../examples/galleon-cel/model.json"
        ))
        .unwrap();
        let mut renderer = SoftwareRenderer::new(SkinSource::Cel(Box::new(model)));
        let mut s = state();
        s.action = cat_core::CatAction::Walk;
        s.gait = s.action;
        s.yaw = 0.;
        let mut bytes = vec![0; 520 * 240 * 4];
        let draw = |r: &mut SoftwareRenderer, bytes: &mut [u8], s: &RenderState| {
            r.render(bytes, (520, 240), 1., s, &DotStyle::default(), 1.);
        };
        for (x, phase) in [(100., 1.), (109., 2.)] {
            s.cat_pos = (x, 170.);
            s.gait_phase = phase;
            s.total_time += 0.1;
            draw(&mut renderer, &mut bytes, &s);
        }
        s.gait = cat_core::CatAction::Idle;
        s.action = s.gait;
        s.cat_pos = (420., 170.);
        s.total_time += 0.2;
        draw(&mut renderer, &mut bytes, &s);
        let old_pit = |bytes: &[u8]| {
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
                .filter(|(i, p)| i % 520 < 200 && p[3] != 0)
                .count()
        };
        assert!(old_pit(&bytes) > 100);
        assert!(
            bytes
                .as_chunks::<4>()
                .0
                .iter()
                .all(|p| p[..3].iter().all(|&c| c <= p[3]))
        );
        renderer.reload_skin(SkinSource::ProceduralVector);
        draw(&mut renderer, &mut bytes, &s);
        assert_eq!(old_pit(&bytes), 0);
    }

    #[test]
    fn marker_and_ripples_stay_at_actual_input_positions() {
        let mut r = SoftwareRenderer::new(SkinSource::ProceduralVector);
        let mut s = state();
        let mut bytes = vec![0; 480 * 320 * 4];
        s.cat_pos = (400., 240.);
        s.cursor_pos = (40., 30.);
        s.dot_mode = DotMode::Always;
        s.show_dot = true;
        s.dot_alpha = 1.;
        s.ripples[1] = Some(((100., 100.), 0.5, 1.));
        let style = DotStyle {
            fill_rgba: [1., 0., 0., 1.],
            ..DotStyle::default()
        };
        r.render(&mut bytes, (480, 320), 1., &s, &style, 1.);
        let i = (30 * 480 + 40) * 4;
        assert_eq!(&bytes[i..i + 4], &[0, 0, 255, 255]);
        assert!(bytes[(100 * 480 + 100) * 4 + 3] > 0);
        assert_eq!(bytes[(135 * 480 + 100) * 4 + 3], 0);
        s.show_cat = false;
        s.dot_mode = DotMode::Smart;
        r.render(&mut bytes, (480, 320), 1., &s, &style, 1.);
        assert!((1..255).contains(&bytes[i + 3]));
        assert_eq!(bytes[(100 * 480 + 100) * 4 + 3], 0);
    }
}

#[cfg(test)]
mod clearance;

#[cfg(test)]
mod desktop;
