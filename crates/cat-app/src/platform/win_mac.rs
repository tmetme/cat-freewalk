use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cat_core::{CatWorld, GlobalInput, tr, tr_format};
use cat_render::{CatRenderer, DotStyle, SkinSource};
use crossbeam_channel::{Receiver, Sender, unbounded};
use tracing::{info, warn};
use winit::{
    application::ApplicationHandler,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoop},
    window::{Window, WindowAttributes, WindowId, WindowLevel},
};

use crate::bubble::{self, BubbleFont, Rendered};
use crate::companion::{self, Companion};
use crate::config::{AppConfig, activate_skin};
use crate::tray::{TrayCommand, TrayController};

#[cfg(target_os = "windows")]
mod layered;
#[cfg(target_os = "macos")]
mod macos_display;
#[cfg(target_os = "macos")]
mod macos_windows;
#[cfg(any(windows, test))]
mod windows_display;
#[cfg(target_os = "windows")]
mod windows_renderer;
#[cfg(any(target_os = "windows", test))]
mod windows_startup;
#[cfg(target_os = "windows")]
use windows_renderer::WindowsRenderer as DesktopRenderer;
#[cfg(target_os = "macos")]
type DesktopRenderer = CatRenderer<'static>;

thread_local! {
    static LAST_POS_LOG: std::cell::Cell<u64> = const { std::cell::Cell::new(u64::MAX) };
}

fn pos_log_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("CC_LOG_POS").is_some())
}

/// CC_LOG_BUBBLE=1 logs each frame's bubble rectangle and the cat position it
/// is anchored to, which makes multi-display placement issues easy to spot.
fn bubble_log_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("CC_LOG_BUBBLE").is_some())
}

/// CC_LOG_POS 逐秒节拍使用的运行时长基准。
fn uptime_secs() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs()
}

/// Only external edges need a safety margin. Across a shared edge add
/// the intersection strip to the walkable regions, including the seam.
fn connect_work_areas(
    mut areas: Vec<[f32; 4]>,
    edges: impl Fn(usize) -> [f64; 4],
) -> Vec<[f32; 4]> {
    let count = areas.len();
    for i in 0..count {
        let [ax, ay, aw, ah] = areas[i];
        let [_, _, right, bottom] = edges(i);
        for j in 0..count {
            if i == j {
                continue;
            }
            let [bx, by, bw, bh] = areas[j];
            let [left, top, _, _] = edges(j);
            if right == left {
                let y = ay.max(by);
                let h = (ay + ah).min(by + bh) - y;
                if h > 0. {
                    areas.push([ax, y, bx + bw - ax, h]);
                }
            } else if bottom == top {
                let x = ax.max(bx);
                let w = (ax + aw).min(bx + bw) - x;
                if w > 0. {
                    areas.push([x, ay, w, by + bh - ay]);
                }
            }
        }
    }
    areas
}

struct WinMacApp {
    config: AppConfig,
    config_path: Option<PathBuf>,
    world: CatWorld,
    dot_style: DotStyle,
    input_tx: Sender<GlobalInput>,
    input_rx: Receiver<GlobalInput>,

    fatal_error: Option<String>,
    window: Option<Arc<Window>>,
    renderer: Option<DesktopRenderer>,
    tray: Option<TrayController>,
    #[cfg(target_os = "windows")]
    outputs: Vec<Arc<Window>>,
    #[cfg(windows)]
    layout: Option<windows_display::Layout>,
    #[cfg(target_os = "macos")]
    layout: Option<macos_display::Layout>,
    retry_displays_after: Option<Instant>,
    scale_factor: f32,
    last_tick: Instant,
    pacing: super::pacing::FramePacer,
    interval: Duration,
    #[cfg(target_os = "macos")]
    last_windows_sync: Option<Instant>,
    #[cfg(target_os = "macos")]
    last_windows: Vec<(cat_core::WindowObstacle, String)>,

    #[cfg(target_os = "macos")]
    _mac_monitor: Option<macos_native::GlobalMouseMonitor>,

    /// Companion bridge reader + speech bubble state. Purely additive to the
    /// existing pet loop; when disabled the pet behaves exactly as before.
    companion: Companion,
    bubble_font: Option<BubbleFont>,
    /// Cached bubble bitmap for the current reply, in physical pixels.
    bubble_image: Option<Rendered>,
    /// Screen size in logical points, for clamping the bubble inside it.
    desktop_logical: (f32, f32),
    last_bubble_tick: Instant,
    /// Smoothed height of the cat's silhouette top above its ground anchor
    /// (logical points at scale 1.0); the bubble's tail perches on it.
    bubble_head: f32,
}

impl WinMacApp {
    fn new(config: AppConfig, config_path: Option<PathBuf>) -> Self {
        let (input_tx, input_rx) = unbounded();
        let mut world = CatWorld::new(config.to_physics_params());
        world.show_cat = config.display.show_cat;
        world.dot_mode = config.resolved_dot_mode();
        let dot_style = config.to_dot_style();
        let mut companion = Companion::new();
        companion.set_enabled(config.companion.enabled);
        Self {
            config,
            config_path,
            world,
            dot_style,
            input_tx,
            input_rx,
            fatal_error: None,
            window: None,
            renderer: None,
            tray: None,
            #[cfg(target_os = "windows")]
            outputs: Vec::new(),
            layout: None,
            retry_displays_after: None,
            scale_factor: 1.0,
            last_tick: Instant::now(),
            pacing: Default::default(),
            interval: Duration::ZERO,
            #[cfg(target_os = "macos")]
            last_windows_sync: None,
            #[cfg(target_os = "macos")]
            last_windows: Vec::new(),
            #[cfg(target_os = "macos")]
            _mac_monitor: None,
            companion,
            bubble_font: BubbleFont::load(),
            bubble_image: None,
            desktop_logical: (1440., 900.),
            #[cfg(target_os = "macos")]
            last_bubble_tick: Instant::now(),
            bubble_head: companion::FALLBACK_HEAD_TOP,
        }
    }

    fn load_skin(&mut self) -> SkinSource {
        self.config
            .load_skin(&mut self.world, self.config_path.as_deref())
    }

    #[cfg(target_os = "macos")]
    fn start_overlays(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let mut attrs = overlay_attributes();
        if let Some(m) = event_loop
            .primary_monitor()
            .or_else(|| event_loop.available_monitors().next())
        {
            attrs = attrs.with_position(m.position()).with_inner_size(m.size());
        }
        let window = create_overlay_window(event_loop, attrs)?;
        let gpu = create_gpu_renderer(&window, || self.load_skin())?;
        self.scale_factor = window.scale_factor() as f32;
        self.window = Some(window);
        self.renderer = Some(gpu);
        self._mac_monitor = Some(macos_native::GlobalMouseMonitor::install(
            self.input_tx.clone(),
        ));
        Ok(())
    }

    #[cfg(windows)]
    fn start_overlays(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        self.sync_displays(event_loop)?;
        windows_native::spawn_rdev_listener(self.input_tx.clone());
        Ok(())
    }

    fn redraw(&mut self, event_loop: &ActiveEventLoop) {
        if let Err(err) = self.sync_displays(event_loop) {
            self.retry_displays_after = Some(Instant::now() + Duration::from_secs(5));
            warn!(%err, "{}", tr!(
                "无法更新桌面屏幕布局",
                "ディスプレイの配置を更新できませんでした",
                "Could not update display layout"
            ));
        }
        self.poll_platform_input();
        let cmds = self
            .tray
            .as_mut()
            .map(|t| t.poll_commands(&self.config, &mut self.config_path, &mut self.world))
            .unwrap_or_default();
        for cmd in cmds {
            match cmd {
                TrayCommand::ToggleCat => {
                    self.world.show_cat = !self.world.show_cat;
                    if let Some(tray) = &mut self.tray {
                        tray.set_visible(self.world.show_cat);
                    }
                }
                TrayCommand::Preview(input) => self.world.push_input(input),
                TrayCommand::SetLanguage(language) => {
                    self.config.set_language(language, &mut self.config_path);
                    if let Some(tray) = &mut self.tray {
                        tray.set_active_language(language, self.world.params.cat_scale);
                        tray.sync_skin(&self.config);
                    }
                }
                TrayCommand::SetScale(scale) => {
                    let active = self.config.set_scale(scale, &mut self.config_path);
                    self.world.set_scale(active);
                    if let Some(tray) = self.tray.as_ref() {
                        tray.set_active_scale(active);
                    }
                }
                TrayCommand::ToggleRoam => {
                    let enabled = !self.world.roam.enabled;
                    self.world.set_roam_enabled(enabled);
                    AppConfig::set_roam_enabled(&mut self.config, enabled, &mut self.config_path);
                    if let Some(tray) = &mut self.tray {
                        tray.set_active_roam(enabled);
                    }
                    info!(
                        enabled,
                        "{}",
                        tr!(
                            "切换自由溜达模式",
                            "自由散歩モードを切り替えました",
                            "Toggled free-roam mode"
                        )
                    );
                }
                TrayCommand::ToggleBubble => {
                    let enabled = !self.companion.enabled;
                    self.companion.set_enabled(enabled);
                    if !enabled {
                        // Drop whatever is on screen immediately: turning it
                        // off should be instant, not a fade-out.
                        self.companion.active = None;
                        self.bubble_image = None;
                    }
                    if let Some(tray) = self.tray.as_ref() {
                        tray.set_active_bubble(enabled);
                    }
                    info!(
                        enabled,
                        "{}",
                        tr!(
                            "切换头顶气泡",
                            "頭上のふきだしを切り替えました",
                            "Toggled the head bubble"
                        )
                    );
                }
                TrayCommand::SetDotMode(mode) => {
                    self.world.dot_mode = mode;
                    if let Some(tray) = self.tray.as_ref() {
                        tray.set_active_dot_mode(mode);
                    }
                    info!(
                        ?mode,
                        "{}",
                        tr!(
                            "切换定位圆点模式",
                            "カーソルマーカーの表示方法を変更しました",
                            "Changed the cursor marker mode"
                        )
                    );
                }
                TrayCommand::SetCoat(coat) => {
                    let skin = activate_skin(&mut self.world, coat, SkinSource::ProceduralVector);
                    if let Some(renderer) = self.renderer.as_mut() {
                        renderer.reload_skin(skin);
                    }
                    if let Some(tray) = self.tray.as_mut() {
                        tray.use_temporary_coat(&mut self.config, coat);
                    }
                    info!(
                        coat = coat.id(),
                        "{}",
                        tr!(
                            "切换猫咪皮肤",
                            "猫の種類を変更しました",
                            "Changed the cat’s coat"
                        )
                    );
                }
                TrayCommand::ReloadConfig => self.reload_config(),
                TrayCommand::Quit => {
                    event_loop.exit();
                    return;
                }
            }
        }

        let now = Instant::now();
        let dt = (now - self.last_tick).as_secs_f32();
        self.last_tick = now;
        // The pet plans around windows, so it needs a fresh picture of where
        // they are while it roams. Following the pointer needs none of this.
        #[cfg(target_os = "macos")]
        if self.world.roam.enabled
            && self
                .last_windows_sync
                .is_none_or(|last| now.duration_since(last) > Duration::from_millis(700))
        {
            self.last_windows_sync = Some(now);
            self.sync_windows();
        }
        self.world.step(dt);

        // Companion: pull any new cat-language reply, drive one existing
        // pet action, and keep the bubble timer running. Entirely additive:
        // with no bridge folder this is a cheap stat plus a no-op.
        self.pump_companion(now);
        let mut snap = self.world.snapshot();
        // Attach the bubble rectangle + fade so the renderer composites it on
        // top of the cat. Coordinates are the same desktop space as cat_pos.
        snap.bubble = self.companion.active.as_ref().and_then(|b| {
            if !self.world.show_cat {
                return None;
            }
            let image = self.bubble_image.as_ref()?;
            let scale = self.scale_factor.max(0.5);
            let w = image.width as f32 / scale;
            let h = image.height as f32 / scale;
            // `cat_pos` already lives in the desktop's union-local points
            // (world bounds are the layout size), the same space the cat
            // sprite is drawn in. Do not add the layout origin again.
            let rect = companion::bubble_rect(
                snap.cat_pos,
                self.world.params.cat_scale,
                self.bubble_head,
                w,
                h,
                self.desktop_logical,
            );
            let alpha = b.alpha(companion::FADE);
            if bubble_log_enabled() {
                info!(
                    cat_pos = ?snap.cat_pos,
                    desktop = ?self.desktop_logical,
                    head = self.bubble_head,
                    rect = ?rect,
                    alpha,
                    "bubble placement"
                );
            }
            (alpha > 0.005).then_some((rect, alpha))
        });
        // CC_LOG_POS=1 逐秒记录猫咪坐标与动作，便于排错与验证自由溜达。
        if pos_log_enabled() {
            let secs = uptime_secs();
            LAST_POS_LOG
                .with(|last| {
                    let seen = last.get();
                    if secs != seen {
                        last.set(secs);
                        true
                    } else {
                        false
                    }
                })
                .then(|| {
                    info!(
                        x = snap.cat_pos.0,
                        y = snap.cat_pos.1,
                        action = ?snap.action,
                        roam = self.world.roam.enabled,
                        "cat position"
                    );
                });
        }
        let fx_active = self
            .renderer
            .as_ref()
            .is_some_and(|r| r.has_active_fx());
        self.interval = self.pacing.interval_with_fx(
            &self.config.display,
            &snap,
            now,
            fx_active,
        );
        if let Some(renderer) = self.renderer.as_mut() {
            if let Some(image) = self.bubble_image.as_ref() {
                renderer.upload_bubble(&image.pixels, image.width, image.height);
            }
            match renderer.render(&snap, &self.dot_style, self.world.params.cat_scale) {
                Ok(()) => {}
                Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                    renderer.reconfigure_surface();
                }
                Err(wgpu::SurfaceError::Timeout) => {}
                Err(err) => {
                    warn!(%err, "{}", tr!(
                        "渲染帧异常",
                        "フレームを描画できませんでした",
                        "Could not render the frame",
                    ))
                }
            }
        }
    }

    /// Polls the companion bridge, rasterises a fresh reply once, and pushes
    /// its intent into the pet as an existing `GlobalInput`.
    fn pump_companion(&mut self, now: Instant) {
        let elapsed = now.saturating_duration_since(self.last_bubble_tick);
        self.last_bubble_tick = now;
        // Adopt the logical desktop size so the bubble can be clamped inside
        // the visible desktop. On macOS `layout` already carries the true
        // union of all displays; fall back to the primary window otherwise.
        if let Some(layout) = self.layout.as_ref() {
            self.desktop_logical = layout.size;
        } else if let Some(window) = self.window.as_ref() {
            let size = window.inner_size();
            let scale = self.scale_factor.max(0.5);
            self.desktop_logical = (
                size.width as f32 / scale,
                size.height as f32 / scale,
            );
        }
        // Follow the silhouette top of the last rendered frame so the tail
        // rests on the head whatever pose the cat is in (idle, meow, stretch).
        let target = self
            .renderer
            .as_ref()
            .and_then(|r| r.head_top_logical())
            .unwrap_or(companion::FALLBACK_HEAD_TOP);
        self.bubble_head = companion::approach(self.bubble_head, target, elapsed, 12.);
        for input in self.companion.poll() {
            self.world.push_input(input);
        }
        if self.companion.rasterize_needed {
            self.companion.rasterize_needed = false;
            if let (Some(font), Some(bubble)) = (self.bubble_font.as_ref(), self.companion.active.as_ref())
            {
                let scale = self.scale_factor.max(0.5);
                let image = bubble::render(font, &bubble.text, scale, 260.);
                info!(
                    text = %bubble.text,
                    width = image.width,
                    height = image.height,
                    scale,
                    "{}",
                    tr!(
                        "头顶气泡已生成",
                        "頭上のふきだしを描画しました",
                        "Rendered the head bubble",
                    )
                );
                self.bubble_image = Some(image);
            }
        }
        if !self.companion.tick(elapsed) {
            // Bubble just expired: drop the cached bitmap so nothing is drawn.
            self.bubble_image = None;
        }
    }

    fn reload_config(&mut self) {
        let (reloaded, path) = AppConfig::load(self.config_path.as_deref());
        self.config_path = path;
        self.config = reloaded;
        self.world.params = self.config.to_physics_params();
        self.world.set_scale(self.world.params.cat_scale);
        self.world.show_cat = self.config.display.show_cat;
        self.world.dot_mode = self.config.resolved_dot_mode();
        self.dot_style = self.config.to_dot_style();
        let skin = self.load_skin();
        if let Some(renderer) = self.renderer.as_mut() {
            renderer.reload_skin(skin);
        }
        if let Some(tray) = self.tray.as_mut() {
            tray.set_visible(self.world.show_cat);
            tray.set_active_coat(self.world.coat);
            tray.set_active_dot_mode(self.world.dot_mode);
            tray.set_active_roam(self.world.roam.enabled);
            tray.set_active_language(self.config.display.language, self.world.params.cat_scale);
            tray.sync_skin(&self.config);
        }
    }

    /// Feed the current on-screen windows to the behaviour core and emit
    /// window events (appeared / minimized / closed / topmost / fullscreen).
    #[cfg(target_os = "macos")]
    fn sync_windows(&mut self) {
        let Some(layout) = &self.layout else {
            return;
        };
        let origin = layout.origin;
        let desk = [
            origin[0],
            origin[1],
            origin[0] + layout.size.0,
            origin[1] + layout.size.1,
        ];
        let displays: Vec<[f32; 4]> = layout.displays.iter().map(|d| d.global_rect()).collect();
        let windows = macos_windows::obstacles_with_owners(origin, desk, &displays);
        let events = macos_windows::events_since(&self.last_windows, &windows);
        for event in events {
            self.world.push_input(GlobalInput::WindowEvent(event));
        }
        self.last_windows = windows;
        let obstacles: Vec<cat_core::WindowObstacle> =
            self.last_windows.iter().map(|(w, _)| *w).collect();
        info!(count = obstacles.len(), "window obstacles");
        self.world.set_obstacles(obstacles);
    }

    fn poll_platform_input(&mut self) {
        // Deliver the event's own position before its button state, even
        // when a click and the crossing land in the same redraw interval.
        while let Ok(input) = self.input_rx.try_recv() {
            match input {
                GlobalInput::PointerMove { x, y } => self.pointer_moved(x, y),
                other => self.world.push_input(other),
            }
        }
        #[cfg(target_os = "macos")]
        let pos = macos_native::query_cursor_top_left_logical();
        #[cfg(target_os = "windows")]
        let pos = windows_native::query_cursor_physical();
        if let Some((x, y)) = pos {
            self.pointer_moved(x, y);
        }
    }

    #[cfg(target_os = "windows")]
    fn pointer_moved(&mut self, x: f32, y: f32) {
        if let Some(layout) = &self.layout {
            let (x, y) = layout.point(x, y);
            self.world.push_input(GlobalInput::PointerMove { x, y });
        }
    }

    #[cfg(target_os = "macos")]
    fn pointer_moved(&mut self, x: f32, y: f32) {
        if let Some((x, y)) = self.layout.as_ref().and_then(|l| l.point(x, y)) {
            self.world.push_input(GlobalInput::PointerMove { x, y });
        }
    }

    #[cfg(target_os = "macos")]
    fn sync_displays(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        // Keep the primary usable while a newly connected monitor is still
        // negotiating a drawable. Don't probe a failed surface every frame.
        let primary_only = self
            .retry_displays_after
            .is_some_and(|t| t > Instant::now());
        let Some(layout) = macos_display::Layout::current(primary_only) else {
            return Ok(());
        };
        if self.layout.as_ref() == Some(&layout) {
            return Ok(());
        }
        let (Some(window), Some(renderer)) = (&self.window, &mut self.renderer) else {
            return Ok(());
        };
        // Changing the pointer's screen never changes this layout. In
        // particular, don't resize, re-anchor or restart an animation on a
        // click or on any of the samples either side of a shared edge.
        if self
            .layout
            .as_ref()
            .is_none_or(|l| l.displays != layout.displays)
        {
            let primary = layout.displays[0];
            macos_native::fit_overlay(window, primary.frame);
            let mut others = Vec::new();
            for &display in &layout.displays[1..] {
                let attrs = overlay_attributes().with_visible(false);
                let extra = create_overlay_window(event_loop, attrs)?;
                macos_native::fit_overlay(&extra, display.frame);
                others.push((layout.view(display), extra));
            }
            renderer.set_displays(
                layout.view(primary),
                others
                    .iter()
                    .map(|(view, window)| (*view, Arc::clone(window))),
            )?;
            for (_, window) in others {
                macos_native::show_overlay(&window);
            }
            self.world.set_bounds(layout.size.0, layout.size.1);
            self.desktop_logical = layout.size;
            // A new coordinate origin is possible on hot-plug, e.g. when
            // removing the leftmost display. Old coordinates then refer to
            // a different part of the desktop, including any old footprints.
            if self
                .layout
                .as_ref()
                .is_some_and(|old| old.origin != layout.origin)
                && let Some((x, y)) = macos_native::query_cursor_top_left_logical()
                && let Some((x, y)) = layout.point(x, y)
            {
                self.world.switch_screen(layout.size.0, layout.size.1, x, y);
                renderer.reset_motion();
            }
        }
        renderer.set_work_areas(&layout.work_areas());
        self.world.set_work_areas(&layout.work_areas());
        self.layout = Some(layout);
        Ok(())
    }
}

fn overlay_attributes() -> WindowAttributes {
    let attrs = WindowAttributes::default()
        .with_title("Custom Cursor")
        .with_transparent(true)
        .with_decorations(false)
        .with_resizable(false)
        .with_window_level(WindowLevel::AlwaysOnTop);
    #[cfg(target_os = "windows")]
    let attrs = attrs.with_window_icon(
        winit::window::Icon::from_rgba(crate::tray::app_icon_pixels(), 32, 32).ok(),
    );
    #[cfg(target_os = "macos")]
    let attrs = {
        use winit::platform::macos::WindowAttributesExtMacOS;
        attrs.with_has_shadow(false).with_active(false)
    };
    attrs
}

fn create_overlay_window(
    event_loop: &ActiveEventLoop,
    attrs: WindowAttributes,
) -> Result<Arc<Window>, String> {
    let window = event_loop.create_window(attrs).map_err(|err| {
        tr_format!(
            "创建透明悬浮窗口失败：{err}",
            "透明なオーバーレイウィンドウを作成できませんでした：{err}",
            "Could not create the transparent overlay window: {err}"
        )
    })?;
    window.set_cursor_hittest(false).map_err(|err| {
        tr_format!(
            "无法启用鼠标穿透：{err}",
            "マウスのクリック透過を有効にできませんでした：{err}",
            "Could not enable mouse click-through: {err}"
        )
    })?;
    #[cfg(target_os = "macos")]
    macos_native::configure_overlay_window(&window);
    Ok(Arc::new(window))
}

fn create_gpu_renderer(
    window: &Arc<Window>,
    load_skin: impl FnOnce() -> SkinSource,
) -> Result<CatRenderer<'static>, String> {
    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor::default());
    let surface = instance.create_surface(Arc::clone(window)).map_err(|err| {
        tr_format!(
            "创建 wgpu 表面失败：{err}",
            "wgpu サーフェスを作成できませんでした：{err}",
            "Could not create the wgpu surface: {err}"
        )
    })?;
    let size = window.inner_size();
    CatRenderer::with_skin_loader(
        &instance,
        surface,
        size.width,
        size.height,
        window.scale_factor() as f32,
        load_skin,
    )
}

impl ApplicationHandler for WinMacApp {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }

        if let Err(err) = self.start_overlays(event_loop) {
            self.fatal_error = Some(err);
            event_loop.exit();
            return;
        }
        let inner = self
            .window
            .as_ref()
            .expect("initialized primary window")
            .inner_size();
        self.tray = Some(TrayController::try_new(
            self.world.coat,
            self.world.dot_mode,
            self.world.params.cat_scale,
            &self.config,
        ));
        if let Some(tray) = self.tray.as_ref() {
            tray.set_active_bubble(self.companion.enabled);
        }
        self.last_tick = Instant::now();
        info!(
            width = inner.width,
            height = inner.height,
            scale = self.scale_factor,
            "{}",
            tr!(
                "Custom Cursor 透明置顶穿透窗口已启动",
                "Custom Cursor のクリックを透過する最前面ウィンドウを表示しました",
                "Opened the always-on-top, click-through Custom Cursor overlay"
            )
        );
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        #[cfg(windows)]
        if matches!(
            event,
            WindowEvent::Moved(_)
                | WindowEvent::Resized(_)
                | WindowEvent::ScaleFactorChanged { .. }
        ) && let Some(win) = self.outputs.iter().find(|w| w.id() == id)
        {
            // Process the complete monitor layout at the next tick. Queued
            // per-window geometry must never change pointer coordinates.
            if matches!(event, WindowEvent::ScaleFactorChanged { .. }) {
                windows_native::configure_overlay_window(win);
            }
            self.retry_displays_after = None;
        }
        // Secondary overlays are clipped views. Only the primary advances time.
        if self.window.as_ref().is_none_or(|win| win.id() != id) {
            return;
        }
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::RedrawRequested => self.redraw(event_loop),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let interval = self.interval;
        let mut next = self.last_tick + interval;
        let now = Instant::now();
        if now >= next
            && let Some(win) = self.window.as_ref()
        {
            #[cfg(target_os = "macos")]
            win.request_redraw();
            #[cfg(windows)]
            if win.is_visible() == Some(false) {
                // The pointer can start on any display. A hidden primary
                // cannot be relied upon to receive WM_PAINT.
                self.redraw(event_loop);
            } else {
                win.request_redraw();
            }
            next = now + self.interval;
        }
        event_loop.set_control_flow(ControlFlow::WaitUntil(next));
    }
}

pub fn run(config: AppConfig, config_path: Option<PathBuf>) -> Result<(), String> {
    let mut builder = EventLoop::builder();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        builder.with_activation_policy(ActivationPolicy::Accessory);
    }
    let event_loop = builder.build().map_err(|e| {
        tr_format!(
            "创建事件循环失败: {e}",
            "イベントループを作成できませんでした: {e}",
            "Could not create the event loop: {e}"
        )
    })?;
    let mut app = WinMacApp::new(config, config_path);
    event_loop.run_app(&mut app).map_err(|e| {
        tr_format!(
            "运行事件循环失败: {e}",
            "イベントループを実行できませんでした: {e}",
            "Could not run the event loop: {e}"
        )
    })?;
    match app.fatal_error {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

#[cfg(target_os = "windows")]
mod windows_native {
    use crate::platform::mouse::{self, Buttons, NOTCH};
    use cat_core::{GlobalInput, MouseButton, tr};
    use crossbeam_channel::Sender;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use tracing::{info, warn};
    use windows_sys::Win32::{
        Foundation::{HWND, POINT},
        UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL},
        UI::WindowsAndMessaging::{
            GWL_EXSTYLE, GetCursorPos, GetWindowLongPtrW, HWND_TOPMOST, SWP_FRAMECHANGED,
            SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowLongPtrW, SetWindowPos,
            WS_EX_APPWINDOW, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST,
            WS_EX_TRANSPARENT,
        },
    };
    use winit::window::Window;

    /// 设置 WS_EX_TOOLWINDOW（隐藏任务栏和 Alt-Tab）与 WS_EX_TRANSPARENT | WS_EX_LAYERED（穿透）
    pub fn configure_overlay_window(window: &Window) {
        let Ok(handle) = window.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(win32) = handle.as_raw() else {
            return;
        };
        let hwnd = win32.hwnd.get() as HWND;
        unsafe {
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            let next = (ex & !(WS_EX_APPWINDOW as isize))
                | (WS_EX_TOOLWINDOW
                    | WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE) as isize;
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, next);
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
            );
        }
        info!(
            "{}",
            tr!(
                "Windows 扩展样式已设置（WS_EX_TOOLWINDOW + 置顶穿透）",
                "Windows の拡張スタイルを設定しました（WS_EX_TOOLWINDOW、最前面表示、クリック透過）",
                "Applied Windows extended styles (WS_EX_TOOLWINDOW, always on top, click-through)"
            )
        );
    }

    pub fn query_cursor_physical() -> Option<(f32, f32)> {
        let mut pt = POINT { x: 0, y: 0 };
        let ok = unsafe { GetCursorPos(&mut pt) };
        (ok != 0).then_some((pt.x as f32, pt.y as f32))
    }

    fn ctrl_pressed() -> bool {
        unsafe { GetAsyncKeyState(i32::from(VK_CONTROL)) < 0 }
    }

    pub fn spawn_rdev_listener(tx: Sender<GlobalInput>) {
        std::thread::Builder::new()
            .name("cat-rdev-win".into())
            .spawn(move || {
                let buttons = Buttons::default();
                let res = rdev::listen(move |event| match event.event_type {
                    rdev::EventType::MouseMove { x, y } => {
                        let _ = tx.send(GlobalInput::PointerMove {
                            x: x as f32,
                            y: y as f32,
                        });
                    }
                    rdev::EventType::ButtonPress(b) => {
                        if let Some(btn) = map_button(b) {
                            if let Some((x, y)) = query_cursor_physical() {
                                let _ = tx.send(GlobalInput::PointerMove { x, y });
                            }
                            let _ = tx.send(buttons.event(btn, true, ctrl_pressed()));
                        }
                    }
                    rdev::EventType::ButtonRelease(b) => {
                        if let Some(btn) = map_button(b) {
                            let _ = tx.send(buttons.event(btn, false, false));
                        }
                    }
                    rdev::EventType::Wheel { delta_x, delta_y } => {
                        if let Some(input) = mouse::wheel(
                            delta_x as f32 * NOTCH,
                            delta_y as f32 * NOTCH,
                            ctrl_pressed(),
                        ) {
                            let _ = tx.send(input);
                        }
                    }
                    rdev::EventType::KeyPress(key) => {
                        let modifier = matches!(
                            key,
                            rdev::Key::ShiftLeft
                                | rdev::Key::ShiftRight
                                | rdev::Key::ControlLeft
                                | rdev::Key::ControlRight
                                | rdev::Key::Alt
                                | rdev::Key::AltGr
                                | rdev::Key::MetaLeft
                                | rdev::Key::MetaRight
                                | rdev::Key::CapsLock
                                | rdev::Key::NumLock
                                | rdev::Key::ScrollLock
                        );
                        if !modifier {
                            let _ = tx.send(GlobalInput::KeyStroke);
                        }
                    }
                    _ => {}
                });
                if let Err(err) = res {
                    warn!(
                        ?err,
                        "{}",
                        tr!(
                            "rdev::listen 退出，已保留 GetCursorPos 光标同步",
                            "rdev::listen が終了しました。GetCursorPos でカーソルの追跡を続けます",
                            "rdev::listen stopped. Cursor tracking continues with GetCursorPos"
                        )
                    );
                }
            })
            .ok();
    }

    fn map_button(b: rdev::Button) -> Option<MouseButton> {
        match b {
            rdev::Button::Left => Some(MouseButton::Left),
            rdev::Button::Right => Some(MouseButton::Right),
            rdev::Button::Middle => Some(MouseButton::Middle),
            _ => None,
        }
    }

    #[test]
    fn only_the_three_primary_windows_buttons_are_mapped() {
        assert_eq!(map_button(rdev::Button::Left), Some(MouseButton::Left));
        assert_eq!(map_button(rdev::Button::Right), Some(MouseButton::Right));
        assert_eq!(map_button(rdev::Button::Middle), Some(MouseButton::Middle));
        assert_eq!(map_button(rdev::Button::Unknown(1)), None);
        assert_eq!(map_button(rdev::Button::Unknown(2)), None);
    }
}

#[cfg(target_os = "macos")]
mod macos_native {
    use crate::platform::mouse::{self, Buttons};
    use std::ptr::NonNull;

    use block2::RcBlock;
    use cat_core::{GlobalInput, MouseButton, tr};
    use crossbeam_channel::Sender;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_app_kit::{
        NSColor, NSEvent, NSEventMask, NSEventModifierFlags, NSEventType, NSScreen, NSView,
        NSWindow, NSWindowCollectionBehavior,
    };
    use objc2_foundation::MainThreadMarker;
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use tracing::info;
    use winit::window::Window;

    fn ns_window(window: &Window) -> Option<Retained<NSWindow>> {
        let handle = window.window_handle().ok()?;
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return None;
        };
        // SAFETY: winit owns the NSView for the lifetime of this handle.
        // Both callers run in the main-thread event loop.
        let view = unsafe { &*appkit.ns_view.cast::<NSView>().as_ptr() };
        view.window()
    }

    pub fn fit_overlay(window: &Window, frame: objc2_foundation::NSRect) {
        if let Some(window) = ns_window(window)
            && window.frame() != frame
        {
            window.setFrame_display(frame, false);
        }
    }

    pub fn show_overlay(window: &Window) {
        if let Some(window) = ns_window(window) {
            // Winit's set_visible(true) would also take keyboard focus.
            window.orderFront(None);
        }
    }

    /// 配置 macOS NSWindow 跨所有 Space 与全屏应用置顶、完全透明、忽略鼠标事件
    pub fn configure_overlay_window(window: &Window) {
        if let Some(ns_window) = ns_window(window) {
            ns_window.setOpaque(false);
            ns_window.setBackgroundColor(Some(&NSColor::clearColor()));
            ns_window.setHasShadow(false);
            ns_window.setIgnoresMouseEvents(true);
            ns_window.setLevel(1000);
            ns_window.setCollectionBehavior(
                NSWindowCollectionBehavior::CanJoinAllSpaces
                    | NSWindowCollectionBehavior::FullScreenAuxiliary
                    | NSWindowCollectionBehavior::Stationary
                    | NSWindowCollectionBehavior::IgnoresCycle,
            );
            info!(
                "{}",
                tr!(
                    "macOS NSWindow 已启用跨 Space / 全屏置顶与完全鼠标穿透",
                    "macOS の全デスクトップとフルスクリーンで NSWindow の最前面表示とクリック透過を有効にしました",
                    "Enabled an always-on-top, click-through NSWindow across macOS Spaces and full-screen apps"
                )
            );
        }
    }

    /// 通过 AppKit NSEvent::mouseLocation 查询全局光标逻辑坐标（无需辅助功能权限即可零漂移对齐）
    pub fn query_cursor_top_left_logical() -> Option<(f32, f32)> {
        top_left(NSEvent::mouseLocation())
    }

    fn top_left(loc: objc2_foundation::NSPoint) -> Option<(f32, f32)> {
        let mtm = MainThreadMarker::new()?;
        let screens = NSScreen::screens(mtm);
        let primary = screens.firstObject()?;
        let primary_height = primary.frame().size.height;
        let x = loc.x as f32;
        let y = (primary_height - loc.y) as f32;
        Some((x, y))
    }

    fn physical_button(kind: NSEventType, number: isize) -> Option<(MouseButton, bool)> {
        match kind {
            NSEventType::LeftMouseDown => Some((MouseButton::Left, true)),
            NSEventType::LeftMouseUp => Some((MouseButton::Left, false)),
            NSEventType::RightMouseDown => Some((MouseButton::Right, true)),
            NSEventType::RightMouseUp => Some((MouseButton::Right, false)),
            NSEventType::OtherMouseDown if number == 2 => Some((MouseButton::Middle, true)),
            NSEventType::OtherMouseUp if number == 2 => Some((MouseButton::Middle, false)),
            _ => None,
        }
    }

    fn wheel(dx: f32, dy: f32, precise: bool, ctrl: bool) -> Option<GlobalInput> {
        // AppKit 横向增量向左为正。触控板直接给出点数，普通滚轮给出行数。
        let unit = if precise { 1.0 } else { 16.0 };
        mouse::wheel(-dx * unit, dy * unit, ctrl)
    }

    fn forward(event: &NSEvent, buttons: &Buttons, tx: &Sender<GlobalInput>) {
        let kind = event.r#type();
        if kind == NSEventType::KeyDown {
            // Ignore auto-repeat and bare modifier keys; only real typing drives the cat.
            if !event.isARepeat()
                && event
                    .charactersIgnoringModifiers()
                    .is_some_and(|chars| !chars.is_empty())
            {
                let _ = tx.send(GlobalInput::KeyStroke);
            }
            return;
        }
        let ctrl = event
            .modifierFlags()
            .contains(NSEventModifierFlags::Control);
        if kind == NSEventType::ScrollWheel {
            if let Some(input) = wheel(
                event.scrollingDeltaX() as f32,
                event.scrollingDeltaY() as f32,
                event.hasPreciseScrollingDeltas(),
                ctrl,
            ) {
                let _ = tx.send(input);
            }
        } else if let Some((button, down)) = physical_button(kind, event.buttonNumber()) {
            // 使用事件发生时的坐标，避免快速点击、拖动结束时取到下一帧的位置。
            let mut loc = event.locationInWindow();
            if let Some(mtm) = MainThreadMarker::new()
                && let Some(window) = event.window(mtm)
            {
                loc = window.convertPointToScreen(loc);
            }
            if let Some((x, y)) = top_left(loc) {
                let _ = tx.send(GlobalInput::PointerMove { x, y });
            }
            let _ = tx.send(buttons.event(button, down, ctrl));
        }
    }

    /// 使用 AppKit 主线程全局监听器捕获左/右/中键、滚轮与键盘敲击（避免 rdev 在 macOS 后台线程触碰键盘 TSM 崩溃）
    pub struct GlobalMouseMonitor {
        token: Option<Retained<AnyObject>>,
    }

    impl GlobalMouseMonitor {
        pub fn install(tx: Sender<GlobalInput>) -> Self {
            let mask = NSEventMask::LeftMouseDown
                | NSEventMask::LeftMouseUp
                | NSEventMask::RightMouseDown
                | NSEventMask::RightMouseUp
                | NSEventMask::OtherMouseDown
                | NSEventMask::OtherMouseUp
                | NSEventMask::ScrollWheel
                | NSEventMask::KeyDown;

            let buttons = Buttons::default();
            let block = RcBlock::new(move |event_ptr: NonNull<NSEvent>| {
                let event = unsafe { event_ptr.as_ref() };
                forward(event, &buttons, &tx);
            });

            let token = NSEvent::addGlobalMonitorForEventsMatchingMask_handler(mask, &block);
            if token.is_some() {
                info!(
                    "{}",
                    tr!(
                        "macOS 全局鼠标点击、滚轮与键盘监听已注册",
                        "macOS でグローバルなマウスクリック、スクロールとキー入力の監視を開始しました",
                        "Registered global mouse click, scroll and key events on macOS"
                    )
                );
            }
            Self { token }
        }
    }

    impl Drop for GlobalMouseMonitor {
        fn drop(&mut self) {
            if let Some(token) = self.token.take() {
                unsafe {
                    NSEvent::removeMonitor(&token);
                }
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        use cat_core::{CatAction, CatWorld};
        use cat_render::rig::ProceduralCatRig;
        use objc2_core_graphics::{
            CGEvent, CGEventFlags, CGEventType, CGMouseButton, CGScrollEventUnit,
        };

        // CGEvent 保留了 OtherMouse 的真实键号。事件只在进程内转成 NSEvent，
        // 经实际监听回调、控制器和骨骼渲染器回放，不向桌面发出鼠标操作。
        #[test]
        fn appkit_button_events_reach_the_correct_paw_and_impact_frame() {
            let mut raised = Vec::new();
            for (button, ctrl, action, hit) in [
                (0, false, CatAction::PawLeft, 11),
                (1, false, CatAction::PawRight, 11),
                (2, false, CatAction::PawBoth, 13),
                (0, true, CatAction::PawRight, 11),
                (3, false, CatAction::Idle, 0),
                (4, false, CatAction::Idle, 0),
            ] {
                let (tx, rx) = crossbeam_channel::unbounded();
                let buttons = Buttons::default();
                let kinds = match button {
                    0 => [CGEventType::LeftMouseDown, CGEventType::LeftMouseUp],
                    1 => [CGEventType::RightMouseDown, CGEventType::RightMouseUp],
                    _ => [CGEventType::OtherMouseDown, CGEventType::OtherMouseUp],
                };
                for (i, kind) in kinds.into_iter().enumerate() {
                    let event = CGEvent::new_mouse_event(
                        None,
                        kind,
                        objc2_foundation::NSPoint::new(300., 300.),
                        CGMouseButton(button),
                    )
                    .unwrap();
                    CGEvent::set_flags(
                        Some(&event),
                        if i == 0 && ctrl {
                            CGEventFlags::MaskControl
                        } else {
                            CGEventFlags::empty()
                        },
                    );
                    forward(&NSEvent::eventWithCGEvent(&event).unwrap(), &buttons, &tx);
                }
                let mut world = CatWorld::new(Default::default());
                world.push_input(GlobalInput::PointerMove { x: 300., y: 300. });
                let mut rig = ProceduralCatRig::new();
                rig.render_frame(&world.snapshot());
                for input in rx.try_iter() {
                    world.push_input(input);
                }
                assert_eq!(
                    world.snapshot().action,
                    action,
                    "button {button}, ctrl {ctrl}"
                );
                if hit == 0 {
                    continue;
                }
                for frame in 1..=hit {
                    world.step(1. / 60.);
                    let state = world.snapshot();
                    assert_eq!(state.click_ripple.is_some(), frame == hit);
                    let image = rig.render_frame(&state);
                    if frame == 7 {
                        raised.push(image.to_vec());
                    }
                }
            }
            assert!(raised[0] != raised[1] && raised[0] != raised[2] && raised[1] != raised[2]);
            assert!(raised[1] == raised[3], "Ctrl+左键应和右键显示同一帧");
        }

        #[test]
        fn appkit_key_down_drives_the_typing_input() {
            let (tx, rx) = crossbeam_channel::unbounded();
            let buttons = Buttons::default();
            let event = CGEvent::new_keyboard_event(None, 12, true).unwrap();
            forward(&NSEvent::eventWithCGEvent(&event).unwrap(), &buttons, &tx);
            let inputs: Vec<_> = rx.try_iter().collect();
            assert!(inputs.contains(&GlobalInput::KeyStroke), "{inputs:?}");
        }

        #[test]
        fn appkit_scroll_reverses_the_roll_and_excludes_zoom() {
            let (tx, rx) = crossbeam_channel::unbounded();
            let buttons = Buttons::default();
            for (dx, dy, ctrl, expected) in
                [(0, 90, false, -1.), (-90, 1, false, 1.), (0, 90, true, 0.)]
            {
                let e =
                    CGEvent::new_scroll_wheel_event2(None, CGScrollEventUnit::Pixel, 2, dy, dx, 0)
                        .unwrap();
                CGEvent::set_flags(
                    Some(&e),
                    if ctrl {
                        CGEventFlags::MaskControl
                    } else {
                        CGEventFlags::empty()
                    },
                );
                forward(&NSEvent::eventWithCGEvent(&e).unwrap(), &buttons, &tx);
                let mut world = CatWorld::new(Default::default());
                world.push_input(GlobalInput::PointerMove { x: 300., y: 300. });
                for input in rx.try_iter() {
                    world.push_input(input);
                }
                world.step(1. / 60.);
                assert_eq!(world.snapshot().roll_direction, expected);
            }
        }

        #[test]
        fn appkit_wheel_normalizes_direction_and_line_units() {
            assert_eq!(
                wheel(-1.0, 2.0, false, false),
                Some(GlobalInput::Scroll {
                    delta_x: 16.0,
                    delta_y: 32.0
                })
            );
            assert_eq!(
                wheel(1.0, -2.0, true, false),
                Some(GlobalInput::Scroll {
                    delta_x: -1.0,
                    delta_y: -2.0
                })
            );
            assert_eq!(wheel(0.0, 4.0, true, true), None);
        }
    }
}
