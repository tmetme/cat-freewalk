//! AppKit uses global points with the origin at the lower left of the
//! primary display. Input and drawing use top-left coordinates. Only the
//! Metal surface dimensions are expressed in physical pixels.
use objc2_app_kit::NSScreen;
use objc2_foundation::{MainThreadMarker, NSRect};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Display {
    pub frame: NSRect,
    top: f32,
    pub scale: f32,
}

impl Display {
    fn new(frame: NSRect, primary_height: f64, scale: f32) -> Self {
        Self {
            frame,
            top: (primary_height - frame.max().y) as f32,
            scale,
        }
    }

    /// Half-open bounds give each point along a shared edge a single owner.
    fn local(self, x: f32, y: f32) -> Option<(f32, f32)> {
        let x = x - self.frame.origin.x as f32;
        let y = y - self.top;
        ((0.0..self.frame.size.width as f32).contains(&x)
            && (0.0..self.frame.size.height as f32).contains(&y))
        .then_some((x, y))
    }

    /// Global top-left `[x, y, w, h]` in points, used to detect fullscreen windows.
    pub fn global_rect(self) -> [f32; 4] {
        [
            self.frame.origin.x as f32,
            self.top,
            self.frame.size.width as f32,
            self.frame.size.height as f32,
        ]
    }

    pub fn pixel_size(self) -> (u32, u32) {
        let size = self.frame.size;
        (
            (size.width * f64::from(self.scale)).round() as u32,
            (size.height * f64::from(self.scale)).round() as u32,
        )
    }

    fn safe_area(self, visible: NSRect) -> (f32, f32, f32, f32) {
        (
            (visible.origin.x - self.frame.origin.x) as f32,
            (self.frame.max().y - visible.max().y) as f32,
            visible.size.width as f32,
            visible.size.height as f32,
        )
    }
}

/// All input, animation and effects use nonnegative points relative to one
/// origin. A backing scale changes pixel density, never the walking distance.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Layout {
    pub displays: Vec<Display>,
    pub origin: [f32; 2],
    pub size: (f32, f32),
    visible: Vec<NSRect>,
}

impl Layout {
    pub fn current(primary_only: bool) -> Option<Self> {
        let screens = NSScreen::screens(MainThreadMarker::new()?);
        let height = screens.firstObject()?.frame().size.height;
        let count = if primary_only { 1 } else { screens.len() };
        Self::new(screens.iter().take(count).map(|screen| {
            (
                Display::new(screen.frame(), height, screen.backingScaleFactor() as f32),
                screen.visibleFrame(),
            )
        }))
    }

    fn new(screens: impl Iterator<Item = (Display, NSRect)>) -> Option<Self> {
        let mut displays = Vec::new();
        let mut visible = Vec::new();
        let mut min = [f32::INFINITY; 2];
        let mut max = [f32::NEG_INFINITY; 2];
        for (display, area) in screens {
            // Ignore transient zero-sized outputs and mirrored duplicates.
            if display.frame.size.width <= 0.
                || display.frame.size.height <= 0.
                || display.scale <= 0.
                || displays.iter().any(|d: &Display| d.frame == display.frame)
            {
                continue;
            }
            let x = display.frame.origin.x as f32;
            min[0] = min[0].min(x);
            min[1] = min[1].min(display.top);
            max[0] = max[0].max(x + display.frame.size.width as f32);
            max[1] = max[1].max(display.top + display.frame.size.height as f32);
            displays.push(display);
            visible.push(area);
        }
        (!displays.is_empty()).then_some(Self {
            displays,
            visible,
            origin: min,
            size: (max[0] - min[0], max[1] - min[1]),
        })
    }

    pub fn view(&self, display: Display) -> cat_render::DisplayView {
        cat_render::DisplayView {
            origin: [
                display.frame.origin.x as f32 - self.origin[0],
                display.top - self.origin[1],
            ],
            pixels: display.pixel_size(),
            scale: display.scale,
        }
    }

    pub fn point(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        self.displays
            .iter()
            .any(|d| d.local(x, y).is_some())
            .then_some((x - self.origin[0], y - self.origin[1]))
    }

    /// Work areas protect outer edges. Where physical frames touch, add a
    /// shared strip spanning both work areas so even a vertical seam with a
    /// menu bar doesn't become two opposing safety margins.
    pub fn work_areas(&self) -> Vec<[f32; 4]> {
        let mut areas = Vec::new();
        for (&d, &visible) in self.displays.iter().zip(&self.visible) {
            let [x, y] = self.view(d).origin;
            let (left, top, w, h) = d.safe_area(visible);
            let area = if w > 0. && h > 0. {
                [x + left, y + top, w, h]
            } else {
                [x, y, d.frame.size.width as f32, d.frame.size.height as f32]
            };
            areas.push(area);
        }
        super::connect_work_areas(areas, |i| {
            let d = self.displays[i];
            [
                d.frame.origin.x,
                f64::from(d.top),
                d.frame.max().x,
                f64::from(d.top) + d.frame.size.height,
            ]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_foundation::{NSPoint, NSRect, NSSize};

    fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
        NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
    }

    #[test]
    fn left_monitor_has_negative_global_but_positive_local_coordinates() {
        let left = Display::new(rect(-1920., 0., 1920., 1080.), 1080., 2.);
        let right = Display::new(rect(0., 0., 1920., 1080.), 1080., 2.);
        assert_eq!(left.local(-1020., 440.), Some((900., 440.)));
        assert_eq!(right.local(-1020., 440.), None);
        assert_eq!(left.local(-0.25, 0.), Some((1919.75, 0.)));
        assert_eq!(left.local(0., 0.), None);
        assert_eq!(right.local(0., 0.), Some((0., 0.)));
    }

    #[test]
    fn screens_above_and_below_use_points_regardless_of_backing_scale() {
        let upper = Display::new(rect(-300., 1080., 1440., 900.), 1080., 1.);
        let lower = Display::new(rect(300., -1200., 1920., 1200.), 1080., 2.);
        assert_eq!(upper.local(200., -750.), Some((500., 150.)));
        assert_eq!(upper.local(0., 0.), None);
        assert_eq!(lower.local(400., 1080.), Some((100., 0.)));
        assert_eq!(lower.local(400., 2279.5), Some((100., 1199.5)));
        assert_eq!(lower.local(400., 2280.), None);
        assert_eq!(upper.pixel_size(), (1440, 900));
        assert_eq!(lower.pixel_size(), (3840, 2400));
    }

    #[test]
    fn menu_and_dock_reservations_are_local_to_the_current_display() {
        let left = Display::new(rect(-1600., -100., 1600., 1200.), 1080., 2.);
        assert_eq!(
            left.safe_area(rect(-1536., -50., 1536., 1126.)),
            (64., 24., 1536., 1126.)
        );
        assert_eq!(left.safe_area(left.frame), (0., 0., 1600., 1200.));
    }

    #[test]
    fn staggered_screens_bridge_only_the_shared_height() {
        let right = Display::new(rect(0., 0., 1920., 1080.), 1080., 2.);
        let left = Display::new(rect(-1600., -100., 1600., 900.), 1080., 1.);
        let layout = Layout::new(
            [
                (right, rect(0., 60., 1920., 996.)),
                (left, rect(-1600., -100., 1600., 876.)),
                (right, right.frame), // Duplicate mirrored output.
            ]
            .into_iter(),
        )
        .unwrap();
        assert_eq!(layout.origin, [-1600., 0.]);
        assert_eq!(layout.size, (3520., 1180.));
        assert_eq!(layout.view(right).pixels, (3840, 2160));
        assert_eq!(layout.view(left).pixels, (1600, 900));
        assert_eq!(layout.view(left).origin, [0., 280.]);
        assert_eq!(layout.point(-30., 100.), None);
        assert_eq!(layout.point(-0.25, 400.), Some((1599.75, 400.)));
        assert_eq!(layout.point(0., 400.), Some((1600., 400.)));
        assert!(layout.work_areas().contains(&[0., 304., 3520., 716.]));
    }

    #[test]
    fn stacked_screens_allow_crossing_the_internal_menu_bar() {
        let primary = Display::new(rect(0., 0., 1920., 1080.), 1080., 2.);
        let upper = Display::new(rect(-300., 1080., 1440., 900.), 1080., 1.);
        let layout = Layout::new(
            [
                (primary, rect(0., 40., 1920., 1016.)),
                (upper, rect(-300., 1080., 1440., 876.)),
            ]
            .into_iter(),
        )
        .unwrap();
        assert_eq!(layout.origin, [-300., -900.]);
        assert_eq!(layout.view(primary).origin, [300., 900.]);
        assert_eq!(layout.point(13., -0.5), Some((313., 899.5)));
        assert_eq!(layout.point(13., 0.), Some((313., 900.)));
        assert!(layout.work_areas().contains(&[300., 24., 1140., 1916.]));
    }

    #[test]
    fn crossing_never_changes_the_pursuit_or_the_skin_speed_limit() {
        use super::super::WinMacApp;
        use cat_core::MovementProfile;
        let left = Display::new(rect(-1600., 0., 1600., 900.), 1080., 1.);
        let right = Display::new(rect(0., 0., 1920., 1080.), 1080., 2.);
        let layout = Layout::new([(right, right.frame), (left, left.frame)].into_iter()).unwrap();
        let mut app = WinMacApp::new(Default::default(), None);
        let profile = MovementProfile {
            slow: 46.,
            brisk: 82.,
            run: 155.,
            reverse: 31.,
        };
        app.world.set_movement(profile);
        app.world.set_bounds(layout.size.0, layout.size.1);
        app.layout = Some(layout);
        let mut previous = None;
        let mut crossed = false;
        for i in 0..300 {
            app.pointer_moved(if i == 0 { -180. } else { 260. }, 425.);
            app.world.step(1. / 60.);
            let s = app.world.snapshot();
            if i > 0 {
                assert_eq!(s.cursor_pos, (1860., 425.));
            }
            if let Some((px, py)) = previous {
                assert!(
                    f32::hypot(s.cat_pos.0 - px, s.cat_pos.1 - py) <= profile.run / 60. + 0.002
                );
                crossed |= px < 1600. && s.cat_pos.0 >= 1600.;
            }
            previous = Some(s.cat_pos);
        }
        assert!(crossed);
    }
}
