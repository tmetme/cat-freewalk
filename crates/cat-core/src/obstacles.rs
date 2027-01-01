//! Window awareness for the autonomous pet.
//!
//! The host app reports the on-screen windows as rectangles in the same
//! logical coordinate space the pet walks in. Roaming treats every rectangle
//! as a solid obstacle, while the window *kind* and *flags* feed the attention
//! system so the pet can choose what is worth watching and how to watch it.
use crate::motion::Point;

/// Best-effort classification from the owning application name. Only used to
/// pick an attention target; every kind is an obstacle for path planning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowKind {
    Video,
    Messaging,
    Music,
    Game,
    Editor,
    Browser,
    Other,
}

impl WindowKind {
    /// Higher numbers catch the eye first. One stimulus wins at a time.
    ///
    /// Matches the behaviour spec:
    /// `消息弹窗 > 正在播放视频 > 鼠标靠近/快速移动 > 音乐 > 代码文档 > 普通网页 > 空白桌面`.
    /// The mouse is a synthetic stimulus with priority `MOUSE_PRIORITY = 5`,
    /// sitting between Video (6) and Music (4).
    pub fn priority(self) -> u8 {
        match self {
            Self::Messaging => 7,
            Self::Video => 6,
            Self::Music => 4,
            Self::Game => 4,
            Self::Editor => 3,
            Self::Browser => 2,
            Self::Other => 1,
        }
    }

    /// Classify a window from its owner (application) name.
    pub fn from_app_name(name: &str) -> Self {
        let name = name.to_lowercase();
        let has = |needles: &[&str]| needles.iter().any(|n| name.contains(n));
        if has(&[
            "quicktime", "iina", "vlc", "mpv", "potplayer", "infuse", "elmedia", "splayer",
            "movie", "bilibili", "youtube", "腾讯视频", "爱奇艺", "优酷",
        ]) {
            Self::Video
        } else if has(&[
            "music", "spotify", "netease", "网易云", "qq音乐", "listen1", "yesplaymusic",
            "apple music", "music player",
        ]) {
            Self::Music
        } else if has(&[
            "steam", "game", "games", "world of warcraft", "genshin", "原神", "dota", "league",
            "minecraft", "cyberpunk", "balatro", "stardew", " Hollow", " epic",
        ]) {
            Self::Game
        } else if has(&[
            "wechat", "微信", "qq", "discord", "messenger", "telegram", "slack", "飞书", "lark",
            "钉钉", "dingtalk", "企业微信", "wecom", "whatsapp", "messages", "信息", "chatgpt",
            "claude", "豆包", "kimi", "deepseek", "chatbox", "notification", "通知",
        ]) {
            Self::Messaging
        } else if has(&[
            "code", "cursor", "xcode", "intellij", "zed", "sublime", "typora", "word", "excel",
            "antigravity", "windsurf", "neovim",
            "wps", "pages", "numbers", "keynote", "terminal", "iterm", "warp", "notion",
            "obsidian",
        ]) {
            Self::Editor
        } else if has(&[
            "safari", "chrome", "arc", "firefox", "edge", "brave", "chromium",
        ]) {
            Self::Browser
        } else {
            Self::Other
        }
    }
}

/// Priority assigned to the mouse when it is close or moving fast.
pub(crate) const MOUSE_PRIORITY: u8 = 5;

/// Extra properties observed by the platform layer that refine what a window
/// is doing. All are best-effort; absence simply falls back to the base kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WindowFlags {
    /// Video or music is actively playing / a game is in active play.
    pub playing: bool,
    /// Video or music is paused.
    pub paused: bool,
    /// Has audible sound (used to pick among multiple videos).
    pub audio: bool,
    /// Occupies the whole display.
    pub fullscreen: bool,
    /// Floating above other windows.
    pub topmost: bool,
    /// A small notification / message popup rather than a full window.
    pub popup: bool,
    /// A browser window showing a shopping page (title-based heuristic).
    pub shopping: bool,
}

impl WindowFlags {
    /// Topmost windows attract the pet more readily than ordinary ones.
    pub(crate) fn priority_bonus(self) -> u8 {
        u8::from(self.topmost) + u8::from(self.popup)
    }
}

/// `[x0, y0, x1, y1]` in logical desktop points, plus what the window is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowObstacle {
    pub rect: [f32; 4],
    pub kind: WindowKind,
    /// Stable CoreGraphics window number, used to diff window events.
    pub id: u32,
    pub flags: WindowFlags,
}

impl WindowObstacle {
    pub fn new(rect: [f32; 4], kind: WindowKind) -> Self {
        Self {
            rect,
            kind,
            id: 0,
            flags: WindowFlags::default(),
        }
    }

    pub fn with_identity(mut self, id: u32, flags: WindowFlags) -> Self {
        self.id = id;
        self.flags = flags;
        self
    }

    /// Effective attention priority, including topmost / popup bonuses.
    pub(crate) fn attention_priority(self) -> u8 {
        self.kind.priority() + self.flags.priority_bonus()
    }

    pub(crate) fn center(self) -> Point {
        Point((self.rect[0] + self.rect[2]) * 0.5, (self.rect[1] + self.rect[3]) * 0.5)
    }

    /// Public centre as `(x, y)`, for host-side window event diffing.
    pub fn center_xy(self) -> (f32, f32) {
        self.center().tuple()
    }

    /// True when `p` lies inside the rectangle grown by `pad` on every side.
    pub(crate) fn contains(self, p: Point, pad: f32) -> bool {
        p.0 >= self.rect[0] - pad
            && p.0 <= self.rect[2] + pad
            && p.1 >= self.rect[1] - pad
            && p.1 <= self.rect[3] + pad
    }

    /// Zero inside the rectangle, otherwise the gap to the closest edge.
    pub(crate) fn distance(self, p: Point) -> f32 {
        let dx = (self.rect[0] - p.0).max(p.0 - self.rect[2]).max(0.);
        let dy = (self.rect[1] - p.1).max(p.1 - self.rect[3]).max(0.);
        (dx * dx + dy * dy).sqrt()
    }

    /// Nearest point outside the rectangle grown by `pad`. Used when a dragged
    /// or resized window squeezes the pet so it can step back instead of being
    /// covered.
    pub(crate) fn push_out(self, p: Point, pad: f32) -> Point {
        if !self.contains(p, pad) {
            return p;
        }
        let [x0, y0, x1, y1] = self.rect;
        let candidates = [
            Point(x0 - pad, p.1),
            Point(x1 + pad, p.1),
            Point(p.0, y0 - pad),
            Point(p.0, y1 + pad),
        ];
        candidates
            .into_iter()
            .min_by(|a, b| (*a - p).len().total_cmp(&(*b - p).len()))
            .unwrap_or(p)
    }

    /// True when the segment `a → b` crosses the rectangle grown by `pad`.
    pub(crate) fn blocks_segment(self, a: Point, b: Point, pad: f32) -> bool {
        // Liang–Barsky clipping.
        let [x0, y0, x1, y1] = [
            self.rect[0] - pad,
            self.rect[1] - pad,
            self.rect[2] + pad,
            self.rect[3] + pad,
        ];
        let (dx, dy) = (b.0 - a.0, b.1 - a.1);
        let (mut t0, mut t1) = (0f32, 1f32);
        for (p, q) in [
            (-dx, a.0 - x0),
            (dx, x1 - a.0),
            (-dy, a.1 - y0),
            (dy, y1 - a.1),
        ] {
            if p == 0. {
                if q < 0. {
                    return false;
                }
            } else {
                let r = q / p;
                if p < 0. {
                    t0 = t0.max(r);
                } else {
                    t1 = t1.min(r);
                }
                if t0 > t1 {
                    return false;
                }
            }
        }
        true
    }

    /// A spot just below the window where the pet can sit and watch without
    /// covering the content. Falls back to the side when the desk is short.
    pub(crate) fn vantage(self) -> Point {
        Point(self.center().0, self.rect[3] + 48.)
    }

    /// A spot just beside the window, on the side closest to the pet.
    pub(crate) fn side_vantage(self, from: Point) -> Point {
        let c = self.center();
        if (from.0 - c.0).abs() >= (from.1 - c.1).abs() {
            let x = if from.0 < c.0 {
                self.rect[0] - 52.
            } else {
                self.rect[2] + 52.
            };
            Point(x, c.1)
        } else {
            let y = if from.1 < c.1 {
                self.rect[1] - 52.
            } else {
                self.rect[3] + 52.
            };
            Point(c.0, y)
        }
    }

    /// Fullscreen video: bottom centre of the display, well below the picture.
    pub(crate) fn bottom_center_vantage(self, bounds: Point) -> Point {
        Point(bounds.0 * 0.5, bounds.1 - 64.)
    }
}
