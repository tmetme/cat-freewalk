//! Win32 reports physical virtual-desktop coordinates. Use one desktop scale
//! so a step across a mixed-DPI seam is continuous along *both* axes.
use cat_render::DisplayView;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Monitor {
    pub rect: [i32; 4],
    pub work: [i32; 4],
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Layout {
    pub monitors: Vec<Monitor>,
    pub origin: [i32; 2],
    pub scale: f32,
    pub size: (f32, f32),
}

impl Layout {
    #[cfg(windows)]
    pub fn current(event_loop: &winit::event_loop::ActiveEventLoop) -> Option<Self> {
        use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
        use winit::platform::windows::MonitorHandleExtWindows;
        let monitors = event_loop
            .primary_monitor()
            .into_iter()
            .chain(event_loop.available_monitors());
        let mut screens = Vec::new();
        let mut scale = None;
        for monitor in monitors {
            let mut data = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            // SAFETY: winit owns the HMONITOR. The system fills a correctly sized
            // structure or fails if that monitor was just unplugged.
            if unsafe { GetMonitorInfoW(monitor.hmonitor() as _, &mut data) } == 0 {
                continue;
            }
            scale.get_or_insert_with(|| monitor.scale_factor() as f32);
            let rect = |r: windows_sys::Win32::Foundation::RECT| [r.left, r.top, r.right, r.bottom];
            screens.push(Monitor {
                rect: rect(data.rcMonitor),
                work: rect(data.rcWork),
            });
        }
        Self::new(screens, scale?)
    }

    fn new(monitors: Vec<Monitor>, scale: f32) -> Option<Self> {
        let mut outputs = Vec::new();
        let (mut left, mut top, mut right, mut bottom) = (i32::MAX, i32::MAX, i32::MIN, i32::MIN);
        for mut m in monitors {
            let [x, y, r, b] = m.rect;
            if x >= r || y >= b || outputs.iter().any(|v: &Monitor| v.rect == m.rect) {
                continue;
            }
            let [l, t, u, v] = m.work;
            if l >= u || t >= v || l < x || t < y || u > r || v > b {
                m.work = m.rect;
            }
            outputs.push(m);
            left = left.min(x);
            top = top.min(y);
            right = right.max(r);
            bottom = bottom.max(b);
        }
        if outputs.is_empty() || !scale.is_finite() || scale < 0.5 {
            return None;
        }
        // Keep the primary at index zero, and make enumeration order immaterial.
        outputs[1..].sort_by_key(|m| m.rect);
        Some(Self {
            monitors: outputs,
            origin: [left, top],
            scale,
            size: ((right - left) as f32 / scale, (bottom - top) as f32 / scale),
        })
    }

    pub fn point(&self, x: f32, y: f32) -> (f32, f32) {
        (
            (x - self.origin[0] as f32) / self.scale,
            (y - self.origin[1] as f32) / self.scale,
        )
    }

    pub fn view(&self, monitor: Monitor) -> DisplayView {
        let [left, top, right, bottom] = monitor.rect;
        let (x, y) = self.point(left as f32, top as f32);
        DisplayView {
            origin: [x, y],
            pixels: ((right - left) as u32, (bottom - top) as u32),
            scale: self.scale,
        }
    }

    pub fn work_areas(&self) -> Vec<[f32; 4]> {
        let areas = self
            .monitors
            .iter()
            .map(|m| {
                let [l, t, r, b] = m.work;
                let (x, y) = self.point(l as f32, t as f32);
                [
                    x,
                    y,
                    (r - l) as f32 / self.scale,
                    (b - t) as f32 / self.scale,
                ]
            })
            .collect();
        super::connect_work_areas(areas, |i| self.monitors[i].rect.map(f64::from))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn screen(rect: [i32; 4]) -> Monitor {
        Monitor { rect, work: rect }
    }

    #[test]
    fn portrait_on_the_left_is_walkable_without_resetting_at_zero() {
        let primary = screen([0, 0, 1920, 1080]);
        let left = screen([-1080, 0, 0, 1920]);
        let layout = Layout::new(vec![primary, left, left, screen([0; 4])], 1.).unwrap();
        assert_eq!(layout.monitors.len(), 2);
        assert_eq!(layout.size, (3000., 1920.));
        assert_eq!(layout.view(primary).origin, [1080., 0.]);
        assert_eq!(layout.view(left).pixels, (1080, 1920));
        assert_eq!(layout.point(-540., 1470.), (540., 1470.));
        assert!(layout.work_areas().contains(&[0., 0., 3000., 1080.]));
        assert!(!layout.work_areas().contains(&[0., 0., 3000., 1920.]));
        let mut world = cat_core::CatWorld::new(cat_core::PhysicsParams {
            idle_variety: false,
            ..Default::default()
        });
        world.set_bounds(layout.size.0, layout.size.1);
        world.set_movement(cat_core::MovementProfile {
            slow: 46.,
            brisk: 82.,
            run: 155.,
            reverse: 31.,
        });
        let mut samples = 0;
        for x in [300., -540.] {
            let (x, y) = layout.point(x, 540.);
            world.push_input(cat_core::GlobalInput::PointerMove { x, y });
            for _ in 0..420 {
                let p = world.snapshot().cat_pos;
                world.step(1. / 60.);
                let q = world.snapshot().cat_pos;
                assert!((q.0 - p.0).hypot(q.1 - p.1) <= 155. / 60. + 0.01);
                if (q.0 - 1080.).abs() < 25. {
                    samples += 1;
                }
            }
        }
        assert!(samples > 15 && world.snapshot().cat_pos.0 < 850.);
    }

    #[test]
    fn upper_screen_uses_the_same_plane_even_at_fractional_scale() {
        let upper = screen([100, -1200, 1700, 0]);
        let mut primary = screen([0, 0, 1920, 1080]);
        primary.work[3] = 1020;
        let layout = Layout::new(vec![primary, upper], 1.5).unwrap();
        assert_eq!(layout.point(600., -3.), (400., 798.));
        assert_eq!(layout.point(600., 0.), (400., 800.));
        assert_eq!(layout.view(primary).origin, [0., 800.]);
        assert_eq!(layout.size, (1280., 1520.));
        assert!(
            layout
                .work_areas()
                .iter()
                .any(|a| a[1] == 0. && a[3] == 1480.)
        );
        assert!(Layout::new(vec![screen([0; 4])], 1.).is_none());
    }
}
