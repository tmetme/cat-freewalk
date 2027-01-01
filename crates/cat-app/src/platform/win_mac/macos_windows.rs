//! On-screen windows as roaming obstacles, from the CoreGraphics window list.
//!
//! Window bounds come back in global top-left points, the same space the
//! pointer uses, so only the layout origin has to be subtracted. Window
//! *titles* need Screen Recording permission, so classification relies on the
//! owning application name, which is always available.
use cat_core::{WindowEvent, WindowFlags, WindowKind, WindowObstacle};
use tracing::info;

#[repr(C)]
struct CGRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFArrayGetCount(array: *const std::ffi::c_void) -> isize;
    fn CFArrayGetValueAtIndex(
        array: *const std::ffi::c_void,
        index: isize,
    ) -> *const std::ffi::c_void;
    fn CFDictionaryGetValue(
        dict: *const std::ffi::c_void,
        key: *const std::ffi::c_void,
    ) -> *const std::ffi::c_void;
    fn CFNumberGetValue(
        number: *const std::ffi::c_void,
        the_type: isize,
        value: *mut std::ffi::c_void,
    ) -> bool;
    fn CFStringGetCString(
        s: *const std::ffi::c_void,
        buffer: *mut std::os::raw::c_char,
        buffer_size: isize,
        encoding: u32,
    ) -> bool;
    fn CFRelease(cf: *const std::ffi::c_void);
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    static kCGWindowBounds: *const std::ffi::c_void;
    static kCGWindowLayer: *const std::ffi::c_void;
    static kCGWindowOwnerName: *const std::ffi::c_void;
    static kCGWindowNumber: *const std::ffi::c_void;
    static kCGWindowName: *const std::ffi::c_void;
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> *const std::ffi::c_void;
    fn CGRectMakeWithDictionaryRepresentation(
        dict: *const std::ffi::c_void,
        rect: *mut CGRect,
    ) -> bool;
}

/// `kCGWindowListOptionOnScreenOnly`; `kCGNullWindowID` is `0`.
const ON_SCREEN_ONLY: u32 = 0;
const K_CF_NUMBER_FLOAT_64_TYPE: isize = 6;
const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
/// Smaller entries are desktop icons, badges, thumbnails and tooltips: not
/// something a pet needs to walk around.
const MIN_SIZE: f64 = 120.;
/// Window-list entries are front-to-back. A window whose sample grid is
/// completely covered by entries in front of it is invisible and skipped.
const GRID: usize = 8;
/// Keep the pet this far from a window edge, in logical points.
const PAD: f32 = 10.;

/// Normal-mode windows (`layer == 0`) are the ones a pet could bump into;
/// everything else is menu bars, overlays and our own transparent surface.
/// (`kCGWindowPID` is gone from newer SDKs, so the layer filter is what keeps
/// the pet's own window out of the list.)
struct RawWindow {
    rect: CGRect,
    owner: String,
    id: u32,
    name: Option<String>,
}

fn number(dict: *const std::ffi::c_void, key: *const std::ffi::c_void) -> Option<f64> {
    // # Safety
    // `dict` comes from a live CFArray entry and `key` is a static CFString.
    unsafe {
        let value = CFDictionaryGetValue(dict, key);
        if value.is_null() {
            return None;
        }
        let mut out = 0f64;
        let ok = CFNumberGetValue(
            value,
            K_CF_NUMBER_FLOAT_64_TYPE,
            &mut out as *mut f64 as *mut _,
        );
        ok.then_some(out)
    }
}

fn string(dict: *const std::ffi::c_void, key: *const std::ffi::c_void) -> Option<String> {
    // # Safety
    // Same as `number`; the CFString outlives the window list we iterate.
    unsafe {
        let value = CFDictionaryGetValue(dict, key);
        if value.is_null() {
            return None;
        }
        let mut buffer = vec![0 as std::os::raw::c_char; 256];
        if !CFStringGetCString(
            value,
            buffer.as_mut_ptr(),
            buffer.len() as isize,
            K_CF_STRING_ENCODING_UTF8,
        ) {
            return None;
        }
        let bytes: Vec<u8> = buffer
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| c as u8)
            .collect();
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// Every normal window currently on screen, owned by another process.
fn raw_windows() -> Vec<RawWindow> {
    let mut windows = Vec::new();
    unsafe {
        let list = CGWindowListCopyWindowInfo(ON_SCREEN_ONLY, 0);
        if list.is_null() {
            return windows;
        }
        for index in 0..CFArrayGetCount(list) {
            let dict = CFArrayGetValueAtIndex(list, index);
            if dict.is_null() {
                continue;
            }
            let layer = number(dict, kCGWindowLayer).unwrap_or(-1.);
            if layer != 0. {
                continue;
            }
            let mut rect = CGRect { x: 0., y: 0., w: 0., h: 0. };
            if !CGRectMakeWithDictionaryRepresentation(
                CFDictionaryGetValue(dict, kCGWindowBounds),
                &mut rect,
            ) || rect.w < MIN_SIZE || rect.h < MIN_SIZE {
                continue;
            }
            let Some(owner) = string(dict, kCGWindowOwnerName) else {
                continue;
            };
            let id = number(dict, kCGWindowNumber).unwrap_or(0.) as u32;
            let name = string(dict, kCGWindowName);
            windows.push(RawWindow { rect, owner, id, name });
        }
        CFRelease(list);
    }
    windows
}

/// Convert a global top-left rect into a padded obstacle in the pet's
/// logical desktop space (`[x0, y0, x1, y1]`).
pub(super) fn to_obstacle(rect: &[f64; 4], owner: &str, origin: [f32; 2]) -> WindowObstacle {
    let [x, y, w, h] = rect.map(|v| v as f32);
    WindowObstacle::new(
        [
            x - origin[0] - PAD,
            y - origin[1] - PAD,
            x + w - origin[0] + PAD,
            y + h - origin[1] + PAD,
        ],
        WindowKind::from_app_name(owner),
    )
}

/// Best-effort window flags from bounds, kind and (when Screen Recording
/// permission is granted) the window title.
fn flags_for(
    kind: WindowKind,
    rect: [f64; 4],
    displays: &[[f32; 4]],
    name: Option<&str>,
) -> WindowFlags {
    let [x, y, w, h] = rect;
    let fullscreen = displays.iter().any(|d| {
        (x - f64::from(d[0])).abs() < 12.
            && (y - f64::from(d[1])).abs() < 12.
            && (w - f64::from(d[2])).abs() < 12.
            && (h - f64::from(d[3])).abs() < 12.
    });
    let popup = kind == WindowKind::Messaging && w < 460. && h < 300.;
    let shopping = kind == WindowKind::Browser
        && name.is_some_and(|n| {
            let n = n.to_lowercase();
            [
                "taobao", "淘宝", "jd.com", "京东", "amazon", "shop", "购物", "pdd", "拼多多",
                "etsy",
            ]
            .iter()
            .any(|k| n.contains(k))
        });
    WindowFlags {
        playing: matches!(kind, WindowKind::Video | WindowKind::Music | WindowKind::Game),
        paused: false,
        audio: false,
        fullscreen,
        topmost: false,
        popup,
        shopping,
    }
}

/// `desk` is the global `[x0, y0, x1, y1]` bounding box of all displays.
/// Returns each obstacle together with its owning app name for event diffing.
pub(super) fn obstacles_with_owners(
    origin: [f32; 2],
    desk: [f32; 4],
    displays: &[[f32; 4]],
) -> Vec<(WindowObstacle, String)> {
    // The list is front-to-back: drop exact duplicates and anything that is
    // completely hidden behind windows in front of it.
    let raw = raw_windows();
    let mut kept: Vec<([f64; 4], String, u32, Option<String>)> = Vec::new();
    for w in &raw {
        let rect = [w.rect.x, w.rect.y, w.rect.w, w.rect.h];
        if mostly_off_screen(rect, desk) {
            continue;
        }
        let rects: Vec<[f64; 4]> = kept.iter().map(|(r, _, _, _)| *r).collect();
        if rects.contains(&rect) || covered(&rects, rect) {
            continue;
        }
        kept.push((rect, w.owner.clone(), w.id, w.name.clone()));
    }
    // CC_LOG_WINDOWS=1 prints the surviving list once, with owner names.
    if std::env::var_os("CC_LOG_WINDOWS").is_some() {
        static ONCE: std::sync::Once = std::sync::Once::new();
        ONCE.call_once(|| {
            for (rect, owner, _, _) in &kept {
                info!(rect = ?rect, owner, "kept window");
            }
        });
    }
    kept.iter()
        .map(|(rect, owner, id, name)| {
            let obstacle = to_obstacle(rect, owner, origin);
            let flags = flags_for(obstacle.kind, *rect, displays, name.as_deref());
            (obstacle.with_identity(*id, flags), owner.clone())
        })
        .collect()
}

/// Diff two window snapshots into discrete window events for the behaviour core.
/// A window whose owner still has another window on screen is treated as
/// minimized; when the owner has none left it is treated as closed.
pub(super) fn events_since(
    prev: &[(WindowObstacle, String)],
    curr: &[(WindowObstacle, String)],
) -> Vec<WindowEvent> {
    let mut events = Vec::new();
    for (w, _) in curr {
        if prev.iter().any(|(p, _)| p.id == w.id) {
            continue;
        }
        let rect = w.rect;
        if w.flags.fullscreen {
            events.push(WindowEvent::Fullscreen {
                rect,
                kind: w.kind,
            });
        } else if w.flags.topmost {
            events.push(WindowEvent::Topmost {
                rect,
                kind: w.kind,
            });
        } else {
            events.push(WindowEvent::Appeared {
                rect,
                kind: w.kind,
            });
        }
    }
    for (p, owner) in prev {
        if curr.iter().any(|(c, _)| c.id == p.id) {
            continue;
        }
        let center = p.center_xy();
        let owner_alive = curr.iter().any(|(_, o)| o == owner);
        if owner_alive {
            events.push(WindowEvent::Minimized { center });
        } else {
            events.push(WindowEvent::Closed { center });
        }
    }
    events
}

/// Windows parked beside or beyond every display (Stage Manager strips,
/// windows slid off an edge) are not part of the walkable desk.
fn mostly_off_screen(rect: [f64; 4], desk: [f32; 4]) -> bool {
    let [x, y, w, h] = rect.map(f64::from);
    let [dx0, dy0, dx1, dy1] = desk.map(f64::from);
    let ix = (x + w).min(dx1) - x.max(dx0);
    let iy = (y + h).min(dy1) - y.max(dy0);
    let visible = ix.max(0.) * iy.max(0.);
    visible < 0.3 * w * h
}

/// True when every cell of `rect`'s sample grid lies inside one of the
/// windows in front of it, i.e. the window is not visible anywhere.
fn covered(front: &[[f64; 4]], rect: [f64; 4]) -> bool {
    let [x, y, w, h] = rect;
    (0..GRID).all(|i| {
        (0..GRID).all(|j| {
            let px = x + w * (i as f64 + 0.5) / GRID as f64;
            let py = y + h * (j as f64 + 0.5) / GRID as f64;
            front
                .iter()
                .any(|r| px >= r[0] && px <= r[0] + r[2] && py >= r[1] && py <= r[1] + r[3])
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_parked_beside_the_displays_are_ignored() {
        let desk = [0., 0., 2560., 1440.];
        assert!(!mostly_off_screen([100., 100., 800., 600.], desk));
        // Half on, half off: still part of the desk.
        assert!(!mostly_off_screen([2360., 100., 400., 600.], desk));
        assert!(mostly_off_screen([-1412., 33., 1324., 833.], desk));
        assert!(mostly_off_screen([-291., 894., 133., 152.], desk));
    }

    #[test]
    fn hidden_windows_are_dropped_but_partly_visible_ones_stay() {
        let front = [[100., 100., 500., 400.]];
        assert!(covered(&front, [150., 150., 200., 200.]));
        assert!(!covered(&front, [150., 450., 200., 200.]));
        assert!(!covered(&front, [50., 150., 200., 200.]));
        // Two windows that together hide the third.
        let pair = [[0., 0., 100., 100.], [100., 0., 100., 100.]];
        assert!(covered(&pair, [20., 20., 160., 60.]));
    }

    #[test]
    fn rects_shift_by_the_layout_origin_and_keep_their_size() {
        let obstacle = to_obstacle(&[100., 50., 800., 600.], "Safari", [-200., 40.]);
        assert_eq!(obstacle.kind, WindowKind::Browser);
        assert_eq!(obstacle.rect, [290., 0., 1110., 620.]);
    }

    #[test]
    fn negative_origins_move_windows_right_and_down() {
        let obstacle = to_obstacle(&[1600., 0., 400., 300.], "WeChat", [1600., 0.]);
        assert_eq!(obstacle.kind, WindowKind::Messaging);
        assert_eq!(obstacle.rect, [-10., -10., 410., 310.]);
    }
}
