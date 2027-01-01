//! One animation, one texture upload and one set of world-space uniforms.
//! Each GPU surface clips that same frame to its own part of the desktop.
use super::{CatRenderer, DotUniform, SpriteUniform};
use cat_core::{RenderState, tr};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DisplayView {
    /// Top-left in points relative to the union's upper-left corner.
    pub origin: [f32; 2],
    pub pixels: (u32, u32),
    pub scale: f32,
}

impl DisplayView {
    fn validate(&self, max: u32) -> Result<(), String> {
        if self.origin.into_iter().all(f32::is_finite)
            && self.scale.is_finite()
            && self.scale >= 0.5
            && (1..=max).contains(&self.pixels.0)
            && (1..=max).contains(&self.pixels.1)
        {
            return Ok(());
        }
        Err(tr!(
            "此屏幕的分辨率或缩放比例不受支持",
            "この画面の解像度または倍率はサポートされていません",
            "Unsupported display resolution or scale"
        )
        .to_owned())
    }

    fn size(&self) -> [f32; 2] {
        [
            self.pixels.0 as f32 / self.scale,
            self.pixels.1 as f32 / self.scale,
        ]
    }

    fn overlaps(&self, center: [f32; 2], half: [f32; 2]) -> bool {
        let size = self.size();
        (0..2).all(|i| {
            center[i] + half[i] > self.origin[i] && center[i] - half[i] < self.origin[i] + size[i]
        })
    }

    fn visible(
        &self,
        state: &RenderState,
        sprite: &SpriteUniform,
        dot: &DotUniform,
        scale: f32,
        magic_bounds: Option<([f32; 2], [f32; 2])>,
    ) -> bool {
        if !state.has_cursor {
            return false;
        }
        if let Some(([x, y, w, h], alpha)) = state.bubble
            && alpha > 0.005
            && w > 0.
            && h > 0.
            && self.overlaps([x + w * 0.5, y + h * 0.5], [w * 0.5, h * 0.5])
        {
            return true;
        }
        if let Some((min, max)) = magic_bounds
            && self.overlaps(
                [(min[0] + max[0]) * 0.5, (min[1] + max[1]) * 0.5],
                [(max[0] - min[0]) * 0.5, (max[1] - min[1]) * 0.5],
            )
        {
            return true;
        }
        if state.show_dot
            && state.dot_alpha > 0.005
            && self.overlaps(
                dot.center_logical,
                [dot.radius * 1.875 + dot.stroke_width + 2.; 2],
            )
        {
            return true;
        }
        state.show_cat
            && (self.overlaps(sprite.center_logical, sprite.size_logical.map(|s| s * 0.5))
                || state.ripples.iter().flatten().any(|&((x, y), _, size)| {
                    self.overlaps([x, y], [42. * size * scale * cat_core::MODEL_SCALE + 5.; 2])
                }))
    }
}

struct Output<'window> {
    view: DisplayView,
    surface: wgpu::Surface<'window>,
    config: wgpu::SurfaceConfiguration,
}

pub(super) struct Desktop<'window> {
    instance: wgpu::Instance,
    adapter: wgpu::Adapter,
    primary_origin: [f32; 2],
    secondary: Vec<Output<'window>>,
    cleared: Vec<bool>,
}

impl Desktop<'_> {
    pub(super) fn new(instance: wgpu::Instance, adapter: wgpu::Adapter) -> Self {
        Self {
            instance,
            adapter,
            primary_origin: [0.; 2],
            secondary: Vec::new(),
            cleared: vec![false],
        }
    }
}

impl<'window> CatRenderer<'window> {
    /// Rebuild secondary surfaces only on a layout change. The surface owns
    /// its window handle, so removed displays release both resources together.
    pub fn set_displays<T: Into<wgpu::SurfaceTarget<'window>>>(
        &mut self,
        primary: DisplayView,
        others: impl IntoIterator<Item = (DisplayView, T)>,
    ) -> Result<(), String> {
        let limit = self.device.limits().max_texture_dimension_2d;
        primary.validate(limit)?;
        let mut secondary = Vec::new();
        for (view, window) in others {
            view.validate(limit)?;
            let surface = self
                .desktop
                .instance
                .create_surface(window)
                .map_err(|e| e.to_string())?;
            let caps = surface.get_capabilities(&self.desktop.adapter);
            if !caps.formats.contains(&self.config.format)
                || !caps.alpha_modes.contains(&self.config.alpha_mode)
                || !caps.present_modes.contains(&self.config.present_mode)
            {
                return Err(tr!(
                    "此屏幕不支持当前的透明绘图表面",
                    "この画面では現在の透過描画サーフェスを使用できません",
                    "The display does not support the current transparent surface"
                )
                .to_owned());
            }
            let mut config = self.config.clone();
            (config.width, config.height) = view.pixels;
            surface.configure(&self.device, &config);
            secondary.push(Output {
                view,
                surface,
                config,
            });
        }
        self.resize(primary.pixels.0, primary.pixels.1, primary.scale);
        self.desktop.primary_origin = primary.origin;
        self.desktop.cleared = vec![false; 1 + secondary.len()];
        self.desktop.secondary = secondary;
        Ok(())
    }

    /// Work areas and shared-edge corridors are expressed in desktop points.
    pub fn set_work_areas(&mut self, regions: &[[f32; 4]]) {
        self.safe_area.set_regions(regions);
    }

    /// Windows must prime every surface before showing any overlay.
    #[cfg(windows)]
    pub fn present_transparent_frame(&self) -> Result<(), wgpu::SurfaceError> {
        self.present(self.surface.get_current_texture()?, None);
        for out in &self.desktop.secondary {
            match out.surface.get_current_texture() {
                Ok(frame) => self.present(frame, None),
                Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                    out.surface.configure(&self.device, &out.config);
                    self.present(out.surface.get_current_texture()?, None);
                }
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    pub(super) fn present_desktop(
        &mut self,
        state: &RenderState,
        sprite: &SpriteUniform,
        dot: &DotUniform,
        scale: f32,
    ) -> Result<(), wgpu::SurfaceError> {
        let primary = DisplayView {
            origin: self.desktop.primary_origin,
            pixels: (self.config.width, self.config.height),
            scale: self.scale_factor,
        };
        let mut error = None;
        let mut submitted = false;
        let outputs = std::iter::once((primary, &self.surface, &self.config)).chain(
            self.desktop
                .secondary
                .iter()
                .map(|o| (o.view, &o.surface, &o.config)),
        );
        let magic_bounds = self.magic.bounds();
        for (i, (view, surface, config)) in outputs.enumerate() {
            let visible = view.visible(state, sprite, dot, scale, magic_bounds)
                || (state.has_cursor
                    && state.show_cat
                    && self.trail.intersects(view.origin, view.size()));
            if !visible && self.desktop.cleared[i] {
                continue;
            }
            let frame = match surface.get_current_texture() {
                Ok(frame) => frame,
                Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                    surface.configure(&self.device, config);
                    self.desktop.cleared[i] = false;
                    continue;
                }
                Err(err) => {
                    error = Some(err);
                    continue;
                }
            };
            // Each present submits before the next origin is written, so
            // all windows share the bind groups without racing their offsets.
            if visible {
                self.upload_view(view.origin, view.size(), view.scale);
            }
            self.present(frame, visible.then_some(state));
            self.desktop.cleared[i] = !visible;
            submitted = true;
        }
        if !submitted {
            // Drain pending queue writes when every overlay is hidden.
            self.queue.submit([]);
        }
        error.map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drawable_intersections_are_in_points_on_both_sides_of_a_retina_seam() {
        let left = DisplayView {
            origin: [0., 120.],
            pixels: (1600, 900),
            scale: 1.,
        };
        let right = DisplayView {
            origin: [1600., 0.],
            pixels: (2880, 1800),
            scale: 2.,
        };
        assert_eq!(right.size(), [1440., 900.]);
        for x in [1599.5, 1600., 1600.5] {
            assert!(left.overlaps([x, 440.], [10.; 2]));
            assert!(right.overlaps([x, 440.], [10.; 2]));
        }
        assert!(!left.overlaps([1610., 440.], [10.; 2]));
        assert!(!right.overlaps([1590., 440.], [10.; 2]));
        assert!(!left.overlaps([1600., 70.], [10.; 2]));
    }
}
