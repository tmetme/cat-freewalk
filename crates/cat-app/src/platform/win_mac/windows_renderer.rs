//! One animation clock for all HWNDs. The GPU and layered paths both draw in
//! virtual desktop coordinates, then clip to the monitors they actually own.
use super::{
    WinMacApp, create_gpu_renderer, create_overlay_window, layered::LayeredWindow,
    overlay_attributes, windows_display::Layout, windows_native, windows_startup,
};
use cat_core::{RenderState, tr, tr_format};
use cat_render::{CatRenderer, DisplayView, DotStyle, SkinSource, software::SoftwareRenderer};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use tracing::warn;
use wgpu::SurfaceError;
use winit::{
    dpi::{PhysicalPosition, PhysicalSize},
    event_loop::ActiveEventLoop,
    window::Window,
};

pub(super) struct Layer {
    view: DisplayView,
    window: Arc<Window>,
    bitmap: LayeredWindow,
    state: windows_startup::LayerState,
}

impl Layer {
    fn update(&mut self) -> Result<(), SurfaceError> {
        use windows_startup::LayerUpdate;
        let update = self.state.next(self.bitmap.pixels());
        if update != LayerUpdate::Skip {
            self.bitmap.present().map_err(layer_error)?;
            if update == LayerUpdate::Reveal {
                self.window.set_visible(true);
                windows_native::configure_overlay_window(&self.window);
            }
            self.state.submitted(update);
        }
        Ok(())
    }
}

pub(super) enum WindowsRenderer {
    Gpu(Box<CatRenderer<'static>>),
    Layered {
        layers: Vec<Layer>,
        raster: Box<SoftwareRenderer>,
    },
}

impl WindowsRenderer {
    pub(super) fn reload_skin(&mut self, skin: SkinSource) {
        match self {
            Self::Gpu(gpu) => gpu.reload_skin(skin),
            Self::Layered { raster, .. } => raster.reload_skin(skin),
        }
    }

    pub(super) fn reconfigure_surface(&self) {
        if let Self::Gpu(gpu) = self {
            gpu.reconfigure_surface();
        }
    }

    pub(super) fn has_active_fx(&self) -> bool {
        match self {
            Self::Gpu(gpu) => gpu.has_active_fx(),
            Self::Layered { .. } => false,
        }
    }

    /// Height of the cat's silhouette top above its ground anchor for the
    /// last rendered frame, in logical points at scale 1.0.
    pub(super) fn head_top_logical(&self) -> Option<f32> {
        match self {
            Self::Gpu(gpu) => gpu.head_top_logical(),
            Self::Layered { .. } => None,
        }
    }

    fn present_transparent_frame(&self) -> Result<(), SurfaceError> {
        match self {
            Self::Gpu(gpu) => gpu.present_transparent_frame(),
            // LayeredWindow initializes the DIB with transparent black.
            Self::Layered { layers, .. } => layers
                .iter()
                .try_for_each(|layer| layer.bitmap.present().map_err(layer_error)),
        }
    }

    pub(super) fn render(
        &mut self,
        state: &RenderState,
        dot: &DotStyle,
        scale: f32,
    ) -> Result<(), SurfaceError> {
        match self {
            Self::Gpu(gpu) => gpu.render(state, dot, scale),
            Self::Layered { layers, raster } => {
                raster.render_desktop(
                    layers
                        .iter_mut()
                        .map(|layer| (layer.view, layer.bitmap.pixels())),
                    state,
                    dot,
                    scale,
                );
                layers.iter_mut().try_for_each(Layer::update)
            }
        }
    }
}

fn layer_error(err: String) -> SurfaceError {
    warn!("{err}");
    SurfaceError::Other
}

fn create_windows(
    event_loop: &ActiveEventLoop,
    layout: &Layout,
) -> Result<Vec<Arc<Window>>, String> {
    layout
        .monitors
        .iter()
        .map(|&m| {
            let [x, y, _, _] = m.rect;
            let (w, h) = layout.view(m).pixels;
            let attrs = windows_startup::attributes(overlay_attributes())
                .with_position(PhysicalPosition::new(x, y))
                .with_inner_size(PhysicalSize::new(w, h));
            create_overlay_window(event_loop, attrs)
        })
        .collect()
}

impl WinMacApp {
    fn build_overlays(
        &mut self,
        event_loop: &ActiveEventLoop,
        layout: &Layout,
        gpu: bool,
    ) -> Result<(Vec<Arc<Window>>, WindowsRenderer), String> {
        let windows = create_windows(event_loop, layout)?;
        let renderer = if gpu {
            let views = layout.monitors.iter().map(|&m| layout.view(m));
            let mut renderer = create_gpu_renderer(&windows[0], || self.load_skin())?;
            renderer.set_displays(
                layout.view(layout.monitors[0]),
                views.zip(windows.iter().cloned()).skip(1),
            )?;
            renderer.set_work_areas(&layout.work_areas());
            WindowsRenderer::Gpu(Box::new(renderer))
        } else {
            let mut raster = Box::new(SoftwareRenderer::new(self.load_skin()));
            raster.set_work_areas(&layout.work_areas());
            let layers = layout
                .monitors
                .iter()
                .zip(&windows)
                .map(|(&monitor, win)| {
                    // DisplayView origins are normalized logical coordinates.
                    // Win32 needs the signed physical monitor origin instead.
                    let [x, y, ..] = monitor.rect;
                    let view = layout.view(monitor);
                    Ok::<_, String>(Layer {
                        view,
                        window: Arc::clone(win),
                        bitmap: LayeredWindow::new(win, [x, y], view.pixels)?,
                        state: Default::default(),
                    })
                })
                .collect::<Result<_, _>>()?;
            WindowsRenderer::Layered { layers, raster }
        };
        windows_startup::present_then_show(
            |reset| {
                if reset {
                    renderer.reconfigure_surface();
                }
                renderer.present_transparent_frame()
            },
            || {
                // Layered windows are revealed individually by Layer::update.
                if gpu {
                    for window in &windows {
                        window.set_visible(true);
                    }
                }
            },
            || {
                for window in &windows {
                    windows_native::configure_overlay_window(window);
                }
            },
        )
        .map_err(|err| {
            tr_format!(
                "无法提交首帧透明画面：{err}",
                "透明な初期フレームを表示できませんでした：{err}",
                "Could not present the first transparent frame: {err}"
            )
        })?;
        Ok((windows, renderer))
    }

    pub(super) fn sync_displays(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let now = Instant::now();
        if self
            .retry_displays_after
            .is_some_and(|deadline| deadline > now)
        {
            return Ok(());
        }
        self.retry_displays_after = Some(now + Duration::from_secs(1));
        let layout = Layout::current(event_loop).ok_or_else(|| {
            tr!(
                "未找到可用显示器",
                "利用可能なディスプレイがありません",
                "No available displays"
            )
            .to_owned()
        })?;
        if self.layout.as_ref() == Some(&layout)
            && self.outputs.iter().zip(&layout.monitors).all(|(win, &m)| {
                let pos = win.inner_position().ok();
                pos == Some(PhysicalPosition::new(m.rect[0], m.rect[1]))
                    && win.inner_size() == PhysicalSize::from(layout.view(m).pixels)
            })
        {
            return Ok(());
        }

        // Build and prime all replacements before retiring the old outputs.
        // A failed GPU probe can leave child surfaces on any of its HWNDs.
        let (windows, renderer) =
            self.build_overlays(event_loop, &layout, true)
                .or_else(|err| {
                    warn!(%err, "{}", tr!(
                        "改用 Windows 分层窗口绘制桌宠",
                        "Windows のレイヤードウィンドウで描画します",
                        "Using a Windows layered bitmap for transparency"
                    ));
                    self.build_overlays(event_loop, &layout, false)
                })?;
        self.scale_factor = layout.scale;
        self.world.set_bounds(layout.size.0, layout.size.1);
        self.world.set_work_areas(&layout.work_areas());
        // Only a physical layout change can change the coordinate system.
        // Crossing the seam is just another pointer sample.
        if self
            .layout
            .as_ref()
            .is_some_and(|old| old.origin != layout.origin || old.scale != layout.scale)
            && let Some((x, y)) = windows_native::query_cursor_physical()
        {
            let (x, y) = layout.point(x, y);
            self.world.switch_screen(layout.size.0, layout.size.1, x, y);
        }
        self.window = Some(Arc::clone(&windows[0]));
        self.renderer = Some(renderer);
        self.outputs = windows;
        self.layout = Some(layout);
        Ok(())
    }
}
