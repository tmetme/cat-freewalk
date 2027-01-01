//! Attention, pace and stance primitives for the autonomous pet.
//!
//! These types describe *what* the pet is watching and *how* it composes its
//! pose from the existing animation set. No new artwork or anatomy is added:
//! every stance maps to an existing `CatAction`, and the gaze/facing fields
//! drive the existing head-first easing in `motion`.
use crate::motion::Point;
use crate::obstacles::{MOUSE_PRIORITY, WindowFlags, WindowKind, WindowObstacle};
use crate::state::CatAction;

/// Three movement speeds from the behaviour spec. All stay below the skin's
/// Run threshold so the pet never sprints across the desktop or causes eye
/// strain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum RoamPace {
    #[default]
    Stroll,
    Trot,
    Startle,
}

impl RoamPace {
    pub(crate) fn factor(self) -> f32 {
        match self {
            Self::Stroll => 1.,
            Self::Trot => 1.4,
            Self::Startle => 1.65,
        }
    }
}

/// The single thing the pet is attending to right now.
#[derive(Debug, Clone, Copy)]
pub(crate) enum Stimulus {
    Window(WindowObstacle),
    Mouse { pos: Point, speed: f32 },
}

impl Stimulus {
    pub(crate) fn priority(self) -> u8 {
        match self {
            Self::Window(w) => w.attention_priority(),
            Self::Mouse { .. } => MOUSE_PRIORITY,
        }
    }

    pub(crate) fn point(self) -> Point {
        match self {
            Self::Window(w) => w.center(),
            Self::Mouse { pos, .. } => pos,
        }
    }
}

/// A composed watching pose. Each maps to an existing `CatAction` so the
/// character's appearance is never modified.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum WatchStance {
    /// Sit facing the video with its back to the user.
    WatchSit,
    /// Rest front paws on the window edge and tilt the head.
    Peek,
    /// Lie quietly at the bottom edge of a document or code editor.
    LieCompanion,
    /// Slowly nod off when there is no keyboard input.
    Doze,
    /// Nod and sway gently with the music beat.
    Bob,
    /// Keep watch from just outside a game window.
    Crouch,
    /// Approach a slow-moving cursor and sniff.
    Sniff,
    /// Confused head tilt and a light tap on a paused window edge.
    Puzzled,
    /// Look away, yawn or scratch the face out of boredom.
    Restless,
    /// Look back and forth for a window that was minimized.
    Search,
    /// Step back and observe a sudden new window cautiously.
    Wary,
    /// Pace a little when a message is left unread.
    Impatient,
    /// Quick glance at a blank tab or folder before losing interest.
    Glance,
}

impl WatchStance {
    /// Pose held while this stance is active.
    pub(crate) fn action(self) -> CatAction {
        match self {
            Self::WatchSit | Self::Crouch | Self::Wary | Self::Peek | Self::Puzzled => {
                CatAction::Sit
            }
            Self::Restless => CatAction::Scratch,
            Self::LieCompanion | Self::Doze => CatAction::LieDown,
            Self::Bob | Self::Sniff | Self::Search | Self::Impatient | Self::Glance => {
                CatAction::Idle
            }
        }
    }

    /// Light accent gesture that can be layered on after a few repetitions,
    /// so a single animation never loops indefinitely.
    pub(crate) fn accent(self, rep: u32) -> Option<CatAction> {
        match (self, rep % 3) {
            (Self::Peek | Self::Puzzled, 1) => Some(CatAction::PawLeft),
            (Self::WatchSit | Self::Crouch | Self::Wary, 2) => Some(CatAction::IdleStretch),
            (Self::Bob | Self::Sniff | Self::Search, 2) => Some(CatAction::Scratch),
            (Self::Restless, 1) => Some(CatAction::IdleStretch),
            (Self::Impatient, 1) => Some(CatAction::Scratch),
            (Self::Glance, 2) => Some(CatAction::Sit),
            _ => None,
        }
    }
}

/// Default stance pool for a window, used to rotate watching poses.
pub(crate) fn stances_for(kind: WindowKind, flags: WindowFlags) -> &'static [WatchStance] {
    match kind {
        WindowKind::Video if flags.paused => &[
            WatchStance::Puzzled,
            WatchStance::Peek,
            WatchStance::Restless,
            WatchStance::Glance,
        ],
        WindowKind::Video => &[
            WatchStance::WatchSit,
            WatchStance::Peek,
            WatchStance::WatchSit,
            WatchStance::Restless,
        ],
        WindowKind::Messaging if flags.popup => &[
            WatchStance::Wary,
            WatchStance::Peek,
            WatchStance::Impatient,
            WatchStance::Restless,
        ],
        WindowKind::Messaging => &[
            WatchStance::Peek,
            WatchStance::Impatient,
            WatchStance::WatchSit,
            WatchStance::Restless,
        ],
        WindowKind::Music => &[
            WatchStance::Bob,
            WatchStance::WatchSit,
            WatchStance::Bob,
            WatchStance::Restless,
        ],
        WindowKind::Game => &[
            WatchStance::Crouch,
            WatchStance::WatchSit,
            WatchStance::LieCompanion,
            WatchStance::Restless,
        ],
        WindowKind::Editor => &[
            WatchStance::LieCompanion,
            WatchStance::Doze,
            WatchStance::LieCompanion,
            WatchStance::Restless,
        ],
        WindowKind::Browser if flags.shopping => &[
            WatchStance::Peek,
            WatchStance::WatchSit,
            WatchStance::Glance,
            WatchStance::Restless,
        ],
        WindowKind::Browser => &[
            WatchStance::Glance,
            WatchStance::WatchSit,
            WatchStance::Restless,
        ],
        WindowKind::Other => &[
            WatchStance::Search,
            WatchStance::Glance,
            WatchStance::Wary,
            WatchStance::Restless,
        ],
    }
}

/// How long one stance lasts before the pet softly shifts to another.
pub(crate) fn stance_duration(stance: WatchStance) -> (f32, f32) {
    match stance {
        WatchStance::Doze => (3.0, 6.0),
        WatchStance::Wary | WatchStance::Search | WatchStance::Glance => (1.2, 2.8),
        WatchStance::Puzzled | WatchStance::Peek | WatchStance::Impatient => (1.6, 3.4),
        _ => (2.2, 4.6),
    }
}

/// Where the pet should stand to watch a window of this kind.
pub(crate) fn stance_vantage(
    stance: WatchStance,
    window: WindowObstacle,
    bounds: Point,
    from: Point,
) -> Point {
    if window.flags.fullscreen {
        return window.bottom_center_vantage(bounds);
    }
    match stance {
        WatchStance::Peek | WatchStance::Puzzled | WatchStance::Glance => window.vantage(),
        WatchStance::Bob | WatchStance::Sniff | WatchStance::Crouch | WatchStance::Wary => {
            window.side_vantage(from)
        }
        WatchStance::Search | WatchStance::Impatient => window.center(),
        _ => window.vantage(),
    }
}

/// Soft transition: head turns first, then after a short beat the body follows.
pub(crate) const HEAD_LEAD_SECS: f64 = 0.22;

/// Window events emitted by the platform layer's window-list diff.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WindowEvent {
    /// A window appeared (new popup / launch).
    Appeared { rect: [f32; 4], kind: WindowKind },
    /// A window was minimized; `center` is where it used to be.
    Minimized { center: (f32, f32) },
    /// A window closed; `center` is where it used to be.
    Closed { center: (f32, f32) },
    /// A window became topmost or was brought to front.
    Topmost { rect: [f32; 4], kind: WindowKind },
    /// A window entered fullscreen.
    Fullscreen { rect: [f32; 4], kind: WindowKind },
}
