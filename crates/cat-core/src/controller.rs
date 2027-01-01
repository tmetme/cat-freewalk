use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};

use crate::attention::{
    HEAD_LEAD_SECS, RoamPace, Stimulus, WatchStance, stance_duration, stances_for,
    stance_vantage,
};
use crate::behavior::{Behavior, Event, Runtime, SleepTiming};
use crate::motion::{Motion, Point, ease, smooth};
use crate::pursuit::Pursuit;
use crate::obstacles::{WindowKind, WindowObstacle};
use crate::roam::{RoamPhase, RoamSettings, RoamState};
use crate::shake::Shake;
use crate::{
    CatAction, CatCoat, Direction8, DotMode, FollowSettings, GlobalInput, MouseButton,
    MovementProfile, PhysicsParams, RenderState, WindowEvent,
};

/// One stimulus holds the pet's gaze for a few seconds, then it gets bored.
/// The stance rotates so no single animation loops forever, and transitions
/// are staggered: the head turns first, the body follows after a short beat.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Attention {
    pub stimulus: Stimulus,
    pub started: f64,
    pub until: f64,
    pub stance: WatchStance,
    pub stance_until: f64,
    pub stance_reps: u32,
    pub transition_until: f64,
    /// Head turns first; the route/body starts moving after the transition beat.
    pub route_started: bool,
    pub gaze: Point,
    pub face: Point,
}

/// A brief curious head-turn toward a click in free-roam mode. The pet looks
/// toward the cursor without walking over or patting the ground.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CuriousGlance {
    pub at: Point,
    pub until: f64,
}

/// Short-lived reaction to a window appearing, minimizing or closing.
#[derive(Debug, Clone, Copy)]
pub(crate) enum EventReaction {
    /// New window: quick cautious step back, then observe from a distance.
    Startled { at: Point, until: f64 },
    /// Minimized window: pace back and forth where it used to be.
    Search { at: Point, until: f64, sweep: u32 },
    /// Closed window: stare at the empty spot for a moment.
    Stare { until: f64 },
}

const HIT: f32 = 0.4;
const SEATED: f32 = 0.2775;
const RISEN: f32 = 0.36;
/// 鼠标静止多久后才会吸引小猫的「串门」好奇行为（秒）。
const CURIOUS_STILL_SECS: f64 = 8.;

#[derive(Debug, Clone)]
enum AfterWake {
    Circle,
    Scroll(f32),
    Strike(CatAction, Option<crate::Reaction>),
}

#[derive(Debug, Clone, Default)]
struct Wheel {
    input: f32,
    direction: f32,
    quiet: f32,
    rate: f32,
    speed: f32,
    turns: f32,
    travelled: f32,
}

impl Wheel {
    fn input(&mut self, pixels: f32) {
        self.input += pixels.clamp(-600., 600.);
        self.direction = pixels.signum();
    }

    fn step(&mut self, dt: f32) -> bool {
        self.rate += (self.input.abs() / dt - self.rate) * ease(dt, 0.14);
        self.input = 0.;
        self.quiet = (self.quiet - dt).max(0.);
        let target = if self.quiet > 0. {
            self.direction * (1.15 + 1.85 * smooth(250., 4500., self.rate))
        } else {
            self.speed.signum() * 3.3
        };
        self.speed += (target - self.speed) * ease(dt, 0.07);
        // Finish passing the upright pose in the current direction, even
        // after a single wheel notch. Don't restart the clip on every event.
        let before = (self.turns - 0.9).floor();
        self.turns += self.speed * dt;
        self.travelled += self.speed.abs() * dt;
        self.quiet == 0. && self.travelled > 0.6 && before != (self.turns - 0.9).floor()
    }
}

#[derive(Debug, Clone, Default)]
struct Pointer {
    pos: Point,
    resting_at: Point,
    last_move: Option<f64>,
    moved: bool,
    samples: VecDeque<(f64, Point)>,
}

impl Pointer {
    /// Non-mutating cursor speed estimate over the last ~50 ms.
    fn speed_estimate(&self, time: f64) -> f32 {
        if !self.last_move.is_some_and(|t| time - t < 0.4) {
            return 0.;
        }
        let Some(&(t1, p1)) = self.samples.iter().rev().next() else {
            return 0.;
        };
        let Some(&(t0, p0)) = self.samples.iter().rev().find(|(t, _)| t1 - *t >= 0.05) else {
            return 0.;
        };
        (p1 - p0).len() / (t1 - t0).max(0.01) as f32
    }

    /// A 50 ms velocity window prevents one noisy mouse sample from
    /// reversing the cat. Interpolate the sample at the start of the window.
    fn velocity(&mut self, time: f64) -> Point {
        self.samples.push_back((time, self.pos));
        let start = time - 0.05;
        while self.samples.len() > 1 && self.samples[1].0 <= start {
            self.samples.pop_front();
        }
        let (t, mut origin) = self.samples[0];
        if t < start
            && let Some(&(next, p)) = self.samples.get(1)
        {
            origin = origin + (p - origin) * ((start - t) / (next - t)) as f32;
        }
        (self.pos - origin) * 20.
    }
}

#[derive(Debug, Clone, Default)]
struct Paws {
    queue: VecDeque<CatAction>,
    hit_at: Option<Point>,
    right_at: Option<f64>,
    drag_origin: Option<Point>,
    ripples: [Option<crate::Ripple>; 4],
}

#[derive(Debug, Clone)]
pub struct CatWorld {
    pub params: PhysicsParams,
    pub show_cat: bool,
    pub dot_mode: DotMode,
    pub coat: CatCoat,
    pointer: Pointer,
    motion: Motion,
    pursuit: Pursuit,
    watch_until: Option<f64>,
    behavior: Option<Runtime>,
    preview: Option<crate::PreviewClip>,
    wheel: Wheel,
    paws: Paws,
    shake: Shake,
    cooldown: f64,
    purr_origin: Point,
    purr_radius: f32,
    far_time: f32,
    fast_wake: bool,
    after_wake: Option<AfterWake>,
    wake_from_lie_down: Option<f32>,
    hop: f32,
    action: CatAction,
    idle_act: u8,
    anim_time: f32,
    progress: f32,
    idle: f64,
    pub(crate) clock: f64,
    dot_alpha: f32,
    typing_until: f64,
    type_beat: f32,
    typing_alpha: f32,
    pub roam: RoamSettings,
    pub(crate) roam_state: RoamState,
    /// On-screen windows in logical points. Roaming never places a waypoint
    /// inside one and steps back when a window is dragged onto the pet.
    pub(crate) obstacles: Vec<WindowObstacle>,
    /// The single stimulus the pet is watching right now, if any.
    pub(crate) attention: Option<Attention>,
    /// Short-lived reaction to a window appearing, minimizing or closing.
    pub(crate) event_reaction: Option<EventReaction>,
    /// Brief curious glance toward a click; no walking over or paw strike.
    pub(crate) curious_glance: Option<CuriousGlance>,
    /// Windows cover most of the desk. The pet then treats them as terrain
    /// and prefers the open perimeter instead of squeezing into gaps.
    pub(crate) crowded: bool,
    pub(crate) attention_cooldown_until: f64,
    /// Visible screen work areas (menu bar and Dock excluded), layout-relative
    /// `[x, y, w, h]`. Roam waypoints never leave these regions, so the pet
    /// strolls across monitors but never into dead zones.
    work_areas: Vec<[f32; 4]>,
    /// Cooldown for mouse-driven dodge / chase reactions so a stream of
    /// pointer samples never causes rapid jitter.
    mouse_react_at: f64,
    /// When video and music play at once, the pet alternates its gaze rather
    /// than locking onto one of them forever.
    alternate_to: Option<WindowKind>,
    /// Speech bubble rect + opacity supplied by the companion layer. The
    /// behaviour core never creates one; it only forwards it to the renderer
    /// so the painting stays in the render crate.
    pub bubble: Option<crate::BubbleRect>,
}

impl CatWorld {
    pub fn new(params: PhysicsParams) -> Self {
        Self {
            params,
            show_cat: true,
            dot_mode: DotMode::Off,
            coat: CatCoat::default(),
            pointer: Pointer::default(),
            motion: Motion::default(),
            pursuit: Pursuit::default(),
            watch_until: None,
            behavior: None,
            preview: None,
            wheel: Wheel::default(),
            paws: Paws::default(),
            shake: Shake::default(),
            cooldown: 0.,
            purr_origin: Point::default(),
            purr_radius: 0.,
            far_time: 0.,
            fast_wake: false,
            after_wake: None,
            wake_from_lie_down: None,
            hop: 0.,
            action: CatAction::Idle,
            idle_act: 0,
            anim_time: 0.,
            progress: 0.,
            idle: 0.,
            clock: 0.,
            dot_alpha: 0.,
            typing_until: 0.,
            type_beat: 0.,
            typing_alpha: 0.,
            roam: RoamSettings::default(),
            roam_state: RoamState::default(),
            obstacles: Vec::new(),
            attention: None,
            event_reaction: None,
            curious_glance: None,
            attention_cooldown_until: 0.,
            crowded: false,
            work_areas: Vec::new(),
            mouse_react_at: -10.,
            alternate_to: None,
            bubble: None,
        }
    }

    /// Switching skins also discards pending reactions and cooldowns.
    pub fn set_behavior(&mut self, behavior: Option<Behavior>) {
        self.preview = None;
        self.after_wake = None;
        self.watch_until = None;
        let replaced = self.behavior.as_ref().is_some_and(Runtime::replaces_scroll);
        self.motion.turn_radius = behavior.as_ref().and_then(|b| b.turn_radius);
        self.behavior = behavior.map(Runtime::new);
        if replaced || self.behavior.as_ref().is_some_and(Runtime::replaces_scroll) {
            self.wheel = Wheel::default();
            if self.action == CatAction::Roll {
                self.motion.cancel_turn();
                self.start(self.motion.gait);
            }
        }
        if self.pointer.last_move.is_some() {
            self.emit(Event::Spawn);
        }
    }

    /// Show a single clip while normal movement and input continue.
    pub fn preview_clip(&mut self, name: &str, seconds: f32) -> Result<(), String> {
        if name.trim().is_empty() || name.len() > 64 || !(0.01..=60.).contains(&seconds) {
            return Err("preview requires a 1..=64 byte name and seconds in 0.01..=60".into());
        }
        let mut bytes = [0; 64];
        bytes[..name.len()].copy_from_slice(name.as_bytes());
        self.preview = Some(crate::PreviewClip {
            name: bytes,
            len: name.len() as u8,
            seconds,
            elapsed: 0.,
        });
        Ok(())
    }

    pub fn set_movement(&mut self, movement: MovementProfile) {
        if movement.validate().is_ok() {
            self.motion.movement = movement;
        }
    }

    pub fn movement(&self) -> MovementProfile {
        self.motion.movement
    }

    /// Apply user preferences without changing skin limits or resetting the cat.
    pub fn set_follow(&mut self, settings: FollowSettings) {
        if self.motion.follow.track_path && !settings.track_path {
            self.pursuit.direct(self.guide_origin());
        }
        self.motion.follow = settings.normalized();
        if self.motion.follow.give_way_scale == 0. && self.motion.resting() {
            self.plant();
        }
    }

    /// Apply autonomous roaming preferences without touching the skin or the
    /// active chase. Turning roaming on seeds a fresh waypoint on the next tick.
    pub fn set_roam(&mut self, settings: RoamSettings) {
        let was_enabled = self.roam.enabled;
        self.roam = settings.normalized();
        if self.roam.enabled != was_enabled {
            self.roam_state.started = false;
            self.roam_state.reseed();
            if !self.roam.enabled {
                // Restore pursuit to the real pointer when leaving roam mode.
                self.pursuit.direct(self.pointer.pos);
                self.reset_idle();
            } else {
                self.roam_state.velocity = Point::default();
                self.roam_state.resting_at = self.pointer.pos;
                self.roam_state.active_since = self.clock;
            }
        }
    }

    pub fn set_roam_enabled(&mut self, enabled: bool) {
        let mut settings = self.roam;
        settings.enabled = enabled;
        self.set_roam(settings);
    }

    pub fn mood(&self) -> &str {
        self.behavior.as_ref().map_or("calm", |b| &b.mood)
    }

    fn emit(&mut self, event: Event) {
        let origin = self.guide_origin();
        let distance = (origin - self.motion.pos).len();
        if let Some(runtime) = &mut self.behavior {
            let energy = self
                .pursuit
                .energy(runtime.personality(), self.motion.follow.fatigue);
            runtime.fire(event, self.clock, origin, energy, distance);
        }
    }

    /// 逻辑屏幕尺寸，用于停下后选择能看到猫脸的朝向。
    pub fn set_bounds(&mut self, width: f32, height: f32) {
        self.motion.bounds = (width > 0. && height > 0.).then_some(Point(width, height));
    }

    /// 记录每块屏幕的工作区（去掉菜单栏和 Dock 后的可见区域），坐标相对
    /// 布局原点。自由溜达的路点只会落在这些区域内。
    pub fn set_work_areas(&mut self, areas: &[[f32; 4]]) {
        self.work_areas = areas
            .iter()
            .filter(|area| area[2] > 0. && area[3] > 0.)
            .copied()
            .collect();
    }

    /// Replace the window list. A watched window that vanished (closed,
    /// hidden or moved to another Space) ends the current attention span.
    pub fn set_obstacles(&mut self, obstacles: Vec<WindowObstacle>) {
        let was_inside = self.obstacle_at(self.motion.pos, 0.).is_some();
        let covered_now = obstacles.iter().any(|w| w.contains(self.motion.pos, 0.));
        self.obstacles = obstacles;
        self.crowded = self.compute_crowded();
        // Only a window that *newly* covers the pet makes it step aside; on a
        // desk that is simply full of windows it keeps strolling as before.
        if !was_inside && covered_now && self.roam.enabled && self.roam_state.started {
            self.escape_squeeze();
        }
        if let Some(a) = self.attention
            && let Stimulus::Window(watched) = a.stimulus
            && !self.obstacles.iter().any(|w| {
                (watched.id != 0 && w.id == watched.id)
                    || (w.center() - watched.center()).len() < 80.
            })
        {
            self.attention = None;
            self.event_reaction = None;
            self.attention_cooldown_until = self.clock + 3.;
        }
    }

    fn obstacle_at(&self, p: Point, pad: f32) -> Option<WindowObstacle> {
        self.obstacles.iter().copied().find(|w| w.contains(p, pad))
    }

    /// Gap to the closest window edge; `0` when inside one.
    fn obstacle_distance(&self, p: Point) -> f32 {
        self.obstacles
            .iter()
            .map(|w| w.distance(p))
            .fold(f32::INFINITY, f32::min)
    }

    /// Less than 30% of the roam area free of windows counts as crowded.
    fn compute_crowded(&self) -> bool {
        if self.obstacles.is_empty() {
            return false;
        }
        let bounds = self.motion.bounds.unwrap_or(Point(1440., 900.));
        let margin = self.roam.margin.min((bounds.0 * 0.35).min(bounds.1 * 0.35));
        let (mut free, mut total) = (0u32, 0u32);
        for area in self.roam_areas(bounds, margin) {
            for i in 0..12u32 {
                for j in 0..12u32 {
                    let p = Point(
                        area[0] + area[2] * (i as f32 + 0.5) / 12.,
                        area[1] + area[3] * (j as f32 + 0.5) / 12.,
                    );
                    total += 1;
                    free += self.obstacle_at(p, 0.).is_none() as u32;
                }
            }
        }
        total > 0 && (free as f32) < 0.3 * total as f32
    }

    /// A point in the open band along the screen border, for crowded desks.
    fn sample_perimeter(&mut self, areas: &[[f32; 4]], band: f32) -> Point {
        let total: f32 = areas.iter().map(|a| a[2] * a[3]).sum();
        let mut pick = self.roam_state.between(0., total.max(0.001));
        let area = areas
            .iter()
            .find(|a| {
                pick -= a[2] * a[3];
                pick <= 0.
            })
            .or(areas.last())
            .copied()
            .unwrap_or([0., 0., 1., 1.]);
        let band = band.min(area[2] * 0.45).min(area[3] * 0.45);
        let [x0, y0, w, h] = area;
        let along = self.roam_state.between(0., 1.);
        let inset = self.roam_state.between(0., band);
        match (self.roam_state.between(0., 4.) as u32).min(3) {
            0 => Point(x0 + w * along, y0 + inset),
            1 => Point(x0 + w * along, y0 + h - inset),
            2 => Point(x0 + inset, y0 + h * along),
            _ => Point(x0 + w - inset, y0 + h * along),
        }
    }

    /// Next waypoint while patrolling the outer perimeter of a crowded desk.
    /// Walk a fixed arc along the border ring from the current position in a
    /// stable direction, wrapping around corners, instead of jumping to a
    /// random point across the middle of the screen.
    fn perimeter_step(&mut self, areas: &[[f32; 4]], band: f32) -> Point {
        let area = areas
            .iter()
            .copied()
            .max_by(|a, b| (a[2] * a[3]).total_cmp(&(b[2] * b[3])))
            .unwrap_or([0., 0., 1440., 900.]);
        let [x0, y0, w, h] = area;
        let inset = band.min(w * 0.35).min(h * 0.35);
        let (left, right, top, bottom) = (x0 + inset, x0 + w - inset, y0 + inset, y0 + h - inset);
        let rw = (right - left).max(1.);
        let rh = (bottom - top).max(1.);
        let ring = 2. * (rw + rh);
        // Project the pet onto the border ring, parametrised clockwise from
        // the top-left corner, then advance by one walking leg.
        let p = self.motion.pos;
        let px = p.0.clamp(left, right);
        let py = p.1.clamp(top, bottom);
        let dist = [
            (px - left).abs(),     // top edge
            (right - px).abs(),    // right edge
            (py - top).abs(),      // left edge
            (bottom - py).abs(),   // bottom edge
        ];
        let nearest = dist
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(b.1))
            .map_or(0, |(i, _)| i);
        let s = match nearest {
            0 => px - left,
            1 => rw + (py - top),
            2 => ring - (bottom - py),
            _ => rw + rh + (right - px),
        };
        let leg = self.roam_state.between(220., 420.);
        // Rarely reverse direction so the patrol does not get stuck on one edge.
        if self.roam_state.next_f32() < 0.08 {
            self.roam_state.perimeter_dir = -self.roam_state.perimeter_dir;
        }
        let s = (s + self.roam_state.perimeter_dir * leg).rem_euclid(ring);
        let (x, y) = if s < rw {
            (left + s, top)
        } else if s < rw + rh {
            (right, top + (s - rw))
        } else if s < 2. * rw + rh {
            (right - (s - rw - rh), bottom)
        } else {
            (left, bottom - (s - 2. * rw - rh))
        };
        Point(x, y)
    }

    /// Nudge a point out of every window and back onto a visible screen.
    fn clear_of_obstacles(&self, mut p: Point, areas: &[[f32; 4]]) -> Point {
        for _ in 0..4 {
            let Some(w) = self.obstacle_at(p, 16.) else {
                break;
            };
            p = self.free_spot(p, w);
        }
        let clamped = Self::nearest_area_point(p, areas);
        // A window can cover the whole roam area; staying visible slightly
        // outside the margin beats standing inside a window.
        match self.obstacle_at(clamped, 16.) {
            Some(w) => self.free_spot(clamped, w),
            None => clamped,
        }
    }

    /// Nearest spot outside `w` that is still on a visible screen and not
    /// inside another window. The plain nearest edge could point off-screen
    /// when the window reaches the desk border.
    fn free_spot(&self, p: Point, w: WindowObstacle) -> Point {
        let [x0, y0, x1, y1] = w.rect;
        let pad = 36.;
        let bounds = self.motion.bounds.unwrap_or(Point(1440., 900.));
        let screen: Vec<[f32; 4]> = if self.work_areas.is_empty() {
            vec![[0., 0., bounds.0, bounds.1]]
        } else {
            self.work_areas.clone()
        };
        [
            Point(x0 - pad, p.1),
            Point(x1 + pad, p.1),
            Point(p.0, y0 - pad),
            Point(p.0, y1 + pad),
        ]
        .into_iter()
        .filter(|c| {
            let on = Self::nearest_area_point(*c, &screen);
            (on - *c).len() < 0.5 && self.obstacle_at(*c, 16.).is_none()
        })
        .min_by(|a, b| (*a - p).len().total_cmp(&(*b - p).len()))
        .unwrap_or_else(|| Self::nearest_area_point(w.push_out(p, pad), &screen))
    }

    /// 新屏幕的坐标没有与上一帧相连的运动轨迹。仅延续仍然按住的拖动。
    pub fn switch_screen(&mut self, width: f32, height: f32, x: f32, y: f32) {
        if ![width, height, x, y].iter().all(|value| value.is_finite())
            || width <= 0.
            || height <= 0.
        {
            return;
        }
        let mut next = Self {
            clock: self.clock,
            pursuit: std::mem::take(&mut self.pursuit),
            coat: self.coat,
            show_cat: self.show_cat,
            dot_mode: self.dot_mode,
            roam: self.roam,
            obstacles: self.obstacles.clone(),
            work_areas: self.work_areas.clone(),
            ..Self::new(self.params.clone())
        };
        next.motion.movement = self.motion.movement;
        next.motion.follow = self.motion.follow;
        next.motion.turn_radius = self.motion.turn_radius;
        next.roam_state.reseed();
        next.set_bounds(width, height);
        let local = Point(x, y);
        next.move_pointer(local);
        next.behavior = self.behavior.take();
        if self.pointer.last_move.is_none() {
            next.emit(Event::Spawn);
        } else if let Some(runtime) = &mut next.behavior {
            runtime.reset_screen();
        }
        if self.paws.drag_origin.is_some() {
            next.paws.drag_origin = Some(local);
            if self.action == CatAction::Stretch {
                next.action = self.action;
                next.anim_time = self.anim_time;
                next.progress = self.progress;
            }
        }
        *self = next;
    }

    /// 以落爪点为中心缩放，坐下或睡眠时也能立即对齐。
    pub fn set_scale(&mut self, scale: f32) {
        if scale.is_finite() && scale > 0. {
            self.params.cat_scale = scale.clamp(0.35, 3.);
            self.motion.rescale(self.params.scale());
        }
    }

    /// Origin that drives the pursuit pipeline: the autonomous waypoint while
    /// roaming, or the real cursor in classic follow mode.
    fn guide_origin(&self) -> Point {
        if self.roam.enabled {
            self.roam_state.goal
        } else {
            self.pointer.pos
        }
    }

    /// Where the paws aim when walking. This is the roam waypoint in roam mode.
    fn target(&self) -> Point {
        self.guide_origin() + self.motion.anchor(&self.params)
    }

    /// Where the paws aim for clicks, drags and ripples. Always the real cursor,
    /// so the pet still reacts to the user's actual pointer in roam mode.
    fn interaction_target(&self) -> Point {
        self.pointer.pos + self.motion.anchor(&self.params)
    }

    fn last_activity(&self) -> Option<f64> {
        if self.roam.enabled {
            Some(self.roam_state.active_since)
        } else {
            self.pointer.last_move
        }
    }

    fn last_resting_at(&self) -> Point {
        if self.roam.enabled {
            self.roam_state.resting_at
        } else {
            self.pointer.resting_at
        }
    }

    fn effective_velocity(&self, real: Point) -> Point {
        if self.roam.enabled {
            self.roam_state.velocity
        } else {
            real
        }
    }

    fn start_roam(&mut self) {
        let bounds = self.motion.bounds.unwrap_or(Point(1440., 900.));
        let center = Point(bounds.0 * 0.5, bounds.1 * 0.5);
        self.pointer.pos = center;
        self.pointer.last_move = Some(self.clock);
        self.pointer.resting_at = center;
        self.pointer.samples.push_back((self.clock, center));
        self.pursuit.reset(center);
        self.motion.start(center, &self.params);
        self.shake.reset(center, self.clock);
        self.roam_state.started = true;
        self.roam_state.goal = center;
        self.roam_state.resting_at = center;
        self.roam_state.active_since = self.clock;
        self.roam_state.velocity = Point::default();
        self.reset_idle();
        self.emit(Event::Spawn);
        self.choose_roam_goal();
    }

    /// 漫游可用的候选区域：工作区内缩 `margin`；未提供工作区时回退到
    /// 包围盒。内缩保证小屏幕下区域仍为正。
    fn roam_areas(&self, bounds: Point, margin: f32) -> Vec<[f32; 4]> {
        let shrink = |area: [f32; 4]| {
            let x0 = (area[0] + margin).min(area[0] + area[2] * 0.45);
            let y0 = (area[1] + margin).min(area[1] + area[3] * 0.45);
            let x1 = (area[0] + area[2] - margin).max(area[0] + area[2] * 0.55);
            let y1 = (area[1] + area[3] - margin).max(area[1] + area[3] * 0.55);
            [x0, y0, x1 - x0, y1 - y0]
        };
        if self.work_areas.is_empty() {
            vec![shrink([0., 0., bounds.0, bounds.1])]
        } else {
            self.work_areas.iter().map(|&area| shrink(area)).collect()
        }
    }

    /// 按面积加权随机挑一块屏幕区域，在内部均匀取点。
    fn sample_in_areas(&mut self, areas: &[[f32; 4]]) -> Point {
        let total: f32 = areas.iter().map(|area| area[2] * area[3]).sum();
        if !(total > 0.) {
            return Point(0., 0.);
        }
        let mut pick = self.roam_state.between(0., total);
        let area = areas
            .iter()
            .find(|area| {
                pick -= area[2] * area[3];
                pick <= 0.
            })
            .unwrap_or(areas.last().expect("non-empty"));
        Point(
            area[0] + self.roam_state.between(0., area[2]),
            area[1] + self.roam_state.between(0., area[3]),
        )
    }

    /// 把点投影到最近的可漫游区域（死区外的点吸附到屏幕上）。
    fn nearest_area_point(p: Point, areas: &[[f32; 4]]) -> Point {
        let mut best = p;
        let mut best_d = f32::INFINITY;
        for area in areas {
            let dx = (area[0] - p.0).max(p.0 - (area[0] + area[2])).max(0.);
            let dy = (area[1] - p.1).max(p.1 - (area[1] + area[3])).max(0.);
            let d = dx * dx + dy * dy;
            if d < best_d {
                best_d = d;
                best = Point(
                    p.0.clamp(area[0], area[0] + area[2]),
                    p.1.clamp(area[1], area[1] + area[3]),
                );
            }
        }
        best
    }

    /// Pick a fresh waypoint away from the current position and start strolling.
    ///
    /// Short neighbourhood strolls dominate; every so often the cat commits to
    /// a long crossing that may hop to another display. Trips drift along the
    /// desk like a real cat patrolling a room because the vertical component
    /// of each heading is compressed.
    pub(crate) fn choose_roam_goal(&mut self) {
        let bounds = self.motion.bounds.unwrap_or(Point(1440., 900.));
        let settings = self.roam;
        let margin = settings
            .margin
            .min((bounds.0 * 0.35).min(bounds.1 * 0.35));
        let areas = self.roam_areas(bounds, margin);
        let scale = self.params.scale().max(1.);
        let previous = self.roam_state.goal;
        let min_trip = (130. * scale).min((bounds.0 * 0.4).min(bounds.1 * 0.4));
        let long_trip = self.roam_state.next_f32() < 0.15;
        let mut goal = None;
        for _ in 0..8 {
            // On a crowded desk, circle the outer perimeter instead of
            // wandering through the middle of overlapping windows.
            let candidate = if self.crowded {
                self.perimeter_step(&areas, 170. * scale)
            } else if long_trip {
                // Cross the desk: pick a screen weighted by its area and
                // sample uniformly inside it, hopping displays when set up.
                self.sample_in_areas(&areas)
            } else {
                let reach = self.roam_state.between(150. * scale, 430. * scale);
                let angle =
                    self.roam_state.between(-std::f32::consts::PI, std::f32::consts::PI);
                let wander = Point(
                    self.motion.pos.0 + angle.cos() * reach,
                    self.motion.pos.1 + angle.sin() * reach * 0.62,
                );
                Self::nearest_area_point(wander, &areas)
            };
            let dist = (candidate - self.motion.pos).len();
            if dist >= min_trip
                && (candidate - previous).len() >= 40. * scale
                && (self.crowded || self.obstacle_at(candidate, 14.).is_none())
            {
                goal = Some(candidate);
                break;
            }
        }
        // A crowded desk: circle the outer perimeter instead of forcing a
        // way between windows.
        let goal = goal.unwrap_or_else(|| {
            if self.crowded {
                return self.perimeter_step(&areas, 170. * scale);
            }
            let mut open = None;
            for _ in 0..12 {
                let candidate = self.sample_in_areas(&areas);
                if self.obstacle_at(candidate, 14.).is_none() {
                    open = Some(candidate);
                    break;
                }
            }
            open.unwrap_or_else(|| {
                let sampled = self.sample_in_areas(&areas);
                self.clear_of_obstacles(sampled, &areas)
            })
        });
        self.roam_state.goal = goal;
        self.roam_state.detour = None;
        self.roam_state.resting_at = goal;
        self.roam_state.active_since = self.clock;
        self.roam_state.phase = RoamPhase::Walk;
        // The guide speed is capped, so budget the walk from the trip length
        // instead of a fixed window: long crossings stay uninterrupted.
        let speed = settings.speed_limit().max(1.);
        let expected = (goal - self.motion.pos).len() / speed + 0.9;
        self.roam_state.timer = expected
            .clamp(settings.step_min, settings.step_max.max(expected));
        self.pursuit.direct(goal);
        self.roam_wake();
    }

    /// 鼠标安静太久时，小猫小概率凑过来「串门」看一眼再离开。
    /// 睡觉中的小猫不会被这股好奇心吵醒；`visit_chance = 0` 关闭。
    fn maybe_curious_visit(&mut self, dt: f32) {
        if self.roam.visit_chance <= 0. || self.action.is_resting() {
            return;
        }
        let Some(last) = self.pointer.last_move else {
            return;
        };
        if self.clock - last < CURIOUS_STILL_SECS {
            return;
        }
        let scale = self.params.scale().max(1.);
        if (self.pointer.pos - self.motion.pos).len() < 220. * scale {
            return;
        }
        if self.roam_state.between(0., 1.) >= self.roam.visit_chance * dt {
            return;
        }
        let bounds = self.motion.bounds.unwrap_or(Point(1440., 900.));
        let margin = self.roam.margin.min((bounds.0 * 0.35).min(bounds.1 * 0.35));
        let areas = self.roam_areas(bounds, margin);
        let angle = self.roam_state.between(-std::f32::consts::PI, std::f32::consts::PI);
        let offset = 90. * scale;
        let near = Point(
            self.pointer.pos.0 + angle.cos() * offset,
            self.pointer.pos.1 + angle.sin() * offset * 0.8,
        );
        let goal = Self::nearest_area_point(near, &areas);
        self.roam_state.visits += 1;
        self.roam_state.goal = goal;
        self.roam_state.resting_at = goal;
        self.roam_state.active_since = self.clock;
        self.roam_state.phase = RoamPhase::Walk;
        let speed = self.roam.speed_limit().max(1.);
        let expected = (goal - self.motion.pos).len() / speed + 0.9;
        self.roam_state.timer =
            expected.clamp(self.roam.step_min, self.roam.step_max.max(expected));
        self.pursuit.direct(goal);
        self.roam_wake();
    }

    /// Wake the pet from sitting or sleeping when a new stroll begins.
    fn roam_wake(&mut self) {
        self.wake_for_input();
        if matches!(
            self.action,
            CatAction::Sit | CatAction::IdleStretch | CatAction::Scratch | CatAction::Loading
        ) {
            self.start(CatAction::Idle);
        }
        self.reset_idle();
        self.motion.cancel_turn();
    }

    /// Advance the autonomous waypoint state machine by one tick.
    fn advance_roam(&mut self, dt: f32) {
        let before = self.roam_state.goal;
        self.roam_state.timer -= dt;
        if self.curious_glance.is_some_and(|g| self.clock >= g.until) {
            self.curious_glance = None;
        }
        self.advance_event_reaction();
        self.update_attention(dt);
        // Recover if the pet slowly drifted inside a window (spring overshoot)
        // without a fresh set_obstacles() event.
        if !self.crowded
            && self.roam_state.phase == RoamPhase::Pause
            && self.clock >= self.roam_state.squeeze_until
            && self.obstacle_at(self.motion.pos, 0.).is_some()
        {
            self.escape_squeeze();
        }
        match self.roam_state.phase {
            RoamPhase::Pause => {
                self.maybe_curious_visit(dt);
                self.maybe_idle_behavior(dt);
                if self.roam_state.timer <= 0. {
                    if self.attention.is_some() || self.event_reaction.is_some() {
                        // Hold the watching spot until the attention span or
                        // window reaction finishes, instead of wandering off.
                        self.roam_state.timer = 1.;
                    } else {
                        self.choose_roam_goal();
                    }
                }
            }
            RoamPhase::Walk => {
                self.route_around_windows();
                // Use the body, not the virtual guide: pursuit.direct() places
                // the guide at the goal immediately, so "arrived" must mean the
                // cat itself actually got there (and out of a squeezed window).
                let arrived = (self.motion.pos - self.roam_state.goal).len() < 24.;
                let still_squeezed = !self.crowded
                    && self.clock < self.roam_state.squeeze_until
                    && self.obstacle_at(self.motion.pos, 0.).is_some();
                if self.roam_state.timer <= 0. && still_squeezed {
                    self.roam_state.timer = 2.;
                }
                if (arrived && !still_squeezed) || (self.roam_state.timer <= 0. && !still_squeezed) {
                    self.roam_state.phase = RoamPhase::Pause;
                    // Some arrivals turn into a proper sit-down or a nap: the
                    // idle pipeline plays those poses once the guide stops.
                    let (lo, hi) = if self.attention.is_some() || self.event_reaction.is_some() {
                        (1., 1.5)
                    } else if self.roam_state.next_f32() < self.roam.nap_chance {
                        (self.roam.pause_max * 2.2, self.roam.pause_max * 5.)
                    } else {
                        (self.roam.pause_min, self.roam.pause_max)
                    };
                    self.roam_state.timer = self.roam_state.between(lo, hi);
                    self.pursuit.reset(self.roam_state.goal);
                    self.reset_idle();
                }
            }
        }
        self.roam_state.velocity = (self.roam_state.goal - before) * (1. / dt);
    }

    /// A window dragged or resized over the pet makes it step back to the
    /// nearest free spot instead of being covered.
    fn escape_squeeze(&mut self) {
        let Some(window) = self.obstacle_at(self.motion.pos, 0.) else {
            return;
        };
        let bounds = self.motion.bounds.unwrap_or(Point(1440., 900.));
        let margin = self.roam.margin.min((bounds.0 * 0.35).min(bounds.1 * 0.35));
        let areas = self.roam_areas(bounds, margin);
        // Step well clear of the window edge: the arrival threshold (24px)
        // plus the spring's easing mean a 36px goal can stop just outside the
        // border, so leave a wider margin to fully get out from underneath.
        let out = self.clear_of_obstacles(window.push_out(self.motion.pos, 60.), &areas);
        if (out - self.motion.pos).len() < 2. {
            return;
        }
        self.roam_state.goal = out;
        self.roam_state.resting_at = out;
        self.roam_state.active_since = self.clock;
        self.roam_state.phase = RoamPhase::Walk;
        self.roam_state.detour = None;
        self.roam_state.squeeze_until = self.clock + 3.;
        let speed = (self.roam.pace_limit(self.roam_state.pace) * 0.6).max(1.);
        let expected = (out - self.motion.pos).len() / speed + 0.9;
        self.roam_state.timer = expected.clamp(1.5, expected.max(4.));
        self.pursuit.direct(out);
        // Drop any competing attention/ glance so it cannot immediately route
        // the pet back under the window that just squeezed it.
        self.attention = None;
        self.event_reaction = None;
        self.curious_glance = None;
        self.attention_cooldown_until = self.clock + 2.;
        self.roam_wake();
    }

    /// Walk around a window that sits between the pet and its waypoint: pick
    /// the clear corner with the shortest detour and head there first.
    fn route_around_windows(&mut self) {
        // When a window has just squeezed the pet, walk straight out of it
        // instead of detouring around the very rectangle we are inside.
        if self.crowded || self.obstacle_at(self.motion.pos, 0.).is_some() {
            self.roam_state.detour = None;
            return;
        }
        let goal = self.roam_state.goal;
        let pos = self.motion.pos;
        if let Some(corner) = self.roam_state.detour {
            if (self.pursuit.position() - corner).len() < 12. {
                self.roam_state.detour = None;
                self.pursuit.direct(goal);
            }
            return;
        }
        let Some(window) = self
            .obstacles
            .iter()
            .copied()
            .filter(|w| w.blocks_segment(pos, goal, 18.))
            .min_by(|a, b| a.distance(pos).total_cmp(&b.distance(pos)))
        else {
            return;
        };
        let [x0, y0, x1, y1] = window.rect;
        let pad = 34.;
        let corners = [
            Point(x0 - pad, y0 - pad),
            Point(x1 + pad, y0 - pad),
            Point(x0 - pad, y1 + pad),
            Point(x1 + pad, y1 + pad),
        ];
        let best = corners
            .into_iter()
            .filter(|c| self.obstacle_at(*c, 14.).is_none() && !window.blocks_segment(pos, *c, 18.))
            .min_by(|a, b| {
                ((*a - pos).len() + (*a - goal).len())
                    .total_cmp(&((*b - pos).len() + (*b - goal).len()))
            });
        if let Some(corner) = best {
            self.roam_state.detour = Some(corner);
            self.pursuit.direct(corner);
            // The longer route needs a longer time budget.
            let extra = ((corner - pos).len() + (goal - corner).len())
                / self.roam.speed_limit().max(1.)
                + 0.9;
            self.roam_state.timer = self.roam_state.timer.max(extra);
        }
    }

    /// Set a movement speed tier for a short window of time.
    pub(crate) fn set_pace(&mut self, pace: RoamPace, secs: f32) {
        if pace == RoamPace::Stroll {
            self.roam_state.pace = RoamPace::Stroll;
            self.roam_state.pace_until = 0.;
            return;
        }
        if pace == RoamPace::Startle || self.roam_state.pace != RoamPace::Startle {
            self.roam_state.pace = pace;
        }
        self.roam_state.pace_until = self.roam_state.pace_until.max(self.clock + f64::from(secs));
    }

    /// Notice one stimulus at a time, watch it for 3–12 s, rotate stances so
    /// no single animation loops forever, then get bored and move on.
    fn update_attention(&mut self, dt: f32) {
        if let Some(mut a) = self.attention {
            self.advance_attention(&mut a);
            if self.attention.is_some() {
                self.attention = Some(a);
            }
            return;
        }
        if self.clock < self.attention_cooldown_until
            || self.roam_state.phase != RoamPhase::Pause
            || self.roam_state.timer < 1.
            || self.event_reaction.is_some()
            || (self.alternate_to.is_none() && self.roam_state.next_f32() >= 1.2 * dt)
        {
            return;
        }
        let Some(stimulus) = self.pick_stimulus() else {
            return;
        };
        // A light nap does not ignore high-priority stimuli (popups / videos),
        // but quieter windows do not wake a sleeping pet.
        if self.action.is_resting() {
            if stimulus.priority() < WindowKind::Video.priority() {
                return;
            }
            self.wake_for_input();
        }
        self.begin_attention(stimulus);
    }

    /// Start attending to one stimulus, with a soft head-first transition.
    pub(crate) fn begin_attention(&mut self, stimulus: Stimulus) {
        self.alternate_to = None;
        let (duration, stance, pace) = match stimulus {
            Stimulus::Window(w) => {
                let pool = stances_for(w.kind, w.flags);
                let index = (self.roam_state.next_f32() * pool.len() as f32) as usize;
                let stance = pool[index.min(pool.len() - 1)];
                let duration = if w.flags.paused || w.kind == WindowKind::Other {
                    self.roam_state.between(2., 4.5)
                } else if w.kind == WindowKind::Messaging || w.flags.popup {
                    self.roam_state.between(4., 9.)
                } else {
                    self.roam_state.between(3., 12.)
                };
                let pace = if w.flags.popup || w.kind == WindowKind::Messaging {
                    RoamPace::Trot
                } else {
                    RoamPace::Stroll
                };
                (duration, stance, pace)
            }
            Stimulus::Mouse { speed, .. } => {
                let pace = if speed > 350. {
                    RoamPace::Trot
                } else {
                    RoamPace::Stroll
                };
                (self.roam_state.between(3., 7.), WatchStance::Sniff, pace)
            }
        };
        let (lo, hi) = stance_duration(stance);
        let now = self.clock;
        self.attention = Some(Attention {
            stimulus,
            started: now,
            until: now + f64::from(duration),
            stance,
            stance_until: now + f64::from(self.roam_state.between(lo, hi)),
            stance_reps: 0,
            transition_until: now + HEAD_LEAD_SECS,
            route_started: false,
            gaze: stimulus.point(),
            face: stimulus.point(),
        });
        self.set_pace(pace, 3.);
    }

    /// Advance the active stimulus: gently track motion, rotate stances, and
    /// get bored when the attention span ends or the stimulus disappears.
    fn advance_attention(&mut self, a: &mut Attention) {
        // Keep the watched window's live position: if the user drags a video
        // window, the pet adjusts its gaze and watching spot in step.
        if let Stimulus::Window(w) = a.stimulus
            && let Some(mut live) = self.obstacles.iter().copied().find(|o| {
                (w.id != 0 && o.id == w.id) || (o.center() - w.center()).len() < 80.
            })
        {
            live.flags = w.flags;
            a.stimulus = Stimulus::Window(live);
        }
        let t = (self.clock - a.started) as f32;
        a.gaze = match a.stimulus {
            Stimulus::Window(w) => {
                let c = w.center();
                match a.stance {
                    // Browse left/right or tap a paused video in confusion.
                    WatchStance::Peek | WatchStance::Puzzled => {
                        Point(c.0 + (t * 0.9).sin() * 70., c.1 - 30.)
                    }
                    // Nod gently with the beat.
                    WatchStance::Bob => Point(c.0, c.1 + (t * 2.2).sin() * 55.),
                    // Search / pace back and forth.
                    WatchStance::Search | WatchStance::Impatient => {
                        Point(c.0 + (t * 1.4).sin() * 110., c.1)
                    }
                    WatchStance::Doze => Point(c.0, c.1 + 40.),
                    // Tiny slow head motion as if following moving elements.
                    _ => Point(c.0 + (t * 0.7).sin() * 26., c.1 + (t * 0.53).sin() * 18.),
                }
            }
            Stimulus::Mouse { .. } => self.pointer.pos,
        };
        a.face = a.stimulus.point();

        // Head turns first; the body follows after the transition beat.
        if !a.route_started && self.clock >= a.transition_until {
            a.route_started = true;
            match a.stimulus {
                Stimulus::Window(w) => self.head_to_vantage(w, a.stance),
                Stimulus::Mouse { pos, .. } => {
                    let scale = self.params.scale().max(1.);
                    let angle = self.roam_state.between(-std::f32::consts::PI, std::f32::consts::PI);
                    let near = Point(
                        pos.0 + angle.cos() * 95. * scale,
                        pos.1 + angle.sin() * 80. * scale,
                    );
                    self.step_toward(near, 0.8);
                }
            }
        }

        // Compose the watching pose from the stance. Typing wakes a dozing
        // document companion; head gaze is already tracking the stimulus.
        let pose = if matches!(a.stance, WatchStance::LieCompanion | WatchStance::Doze)
            && self.clock < self.typing_until
        {
            CatAction::Sit
        } else {
            a.stance.action()
        };
        if self.roam_state.phase == RoamPhase::Pause
            && matches!(
                self.action,
                CatAction::Idle
                    | CatAction::Sit
                    | CatAction::Scratch
                    | CatAction::IdleStretch
                    | CatAction::LieDown
                    | CatAction::Sleep
                    | CatAction::WakeUp
            )
            && self.action != pose
        {
            self.start(pose);
        }

        let still_there = match a.stimulus {
            Stimulus::Window(w) => self
                .obstacles
                .iter()
                .any(|o| (o.center() - w.center()).len() < 80.),
            Stimulus::Mouse { .. } => self.pointer.last_move.is_some_and(|t| self.clock - t < 6.),
        };
        if self.clock >= a.until || !still_there {
            self.finish_attention(a);
            return;
        }

        // Rotate watching poses so a single animation never loops forever.
        if self.clock >= a.stance_until {
            a.stance_reps += 1;
            let Stimulus::Window(w) = a.stimulus else {
                a.stance_until = self.clock + f64::from(self.roam_state.between(2., 4.));
                return;
            };
            let pool = stances_for(w.kind, w.flags);
            let offset = (self.roam_state.next_f32() * 2.) as usize;
            a.stance = pool[(a.stance_reps as usize + offset) % pool.len()];
            let (lo, hi) = stance_duration(a.stance);
            a.stance_until = self.clock + f64::from(self.roam_state.between(lo, hi));
            a.transition_until = self.clock + HEAD_LEAD_SECS;
            if let Some(accent) = a.stance.accent(a.stance_reps)
                && (self.action == CatAction::Idle || self.action == CatAction::Sit)
            {
                self.start(accent);
            }
        }
    }

    fn finish_attention(&mut self, a: &Attention) {
        let kind = match a.stimulus {
            Stimulus::Window(w) => Some(w.kind),
            Stimulus::Mouse { .. } => None,
        };
        self.attention = None;
        self.set_pace(RoamPace::Stroll, 0.);
        self.attention_cooldown_until = self.clock + f64::from(self.roam_state.between(6., 18.));
        // Video + music at once: alternate gaze instead of locking onto one.
        self.alternate_to = match kind {
            Some(WindowKind::Video)
                if self.obstacles.iter().any(|w| w.kind == WindowKind::Music) =>
            {
                Some(WindowKind::Music)
            }
            Some(WindowKind::Music)
                if self.obstacles.iter().any(|w| w.kind == WindowKind::Video) =>
            {
                Some(WindowKind::Video)
            }
            _ => None,
        };
        if self.alternate_to.is_some() {
            self.attention_cooldown_until = self.clock + 1.;
            self.roam_state.phase = RoamPhase::Pause;
            self.roam_state.timer = self.roam_state.timer.max(3.);
            self.pursuit.reset(self.motion.pos);
        }
        // Boredom: look away, yawn or scratch the face.
        let restless = self.roam_state.next_f32();
        let scratch = self.roam_state.next_f32();
        if matches!(self.action, CatAction::Idle | CatAction::Sit) && restless < 0.6 {
            self.start(if scratch < 0.5 {
                CatAction::Scratch
            } else {
                CatAction::IdleStretch
            });
        }
        // Blank tabs, folders and pause-lost-interest: stroll away.
        if matches!(kind, Some(WindowKind::Other | WindowKind::Browser)) {
            self.choose_roam_goal();
        }
    }

    /// Highest-priority stimulus within notice range; ties go to the closest.
    /// The mouse is a single candidate between Video and Music, so only one
    /// thing is ever in focus.
    pub(crate) fn pick_stimulus(&self) -> Option<Stimulus> {
        let scale = self.params.scale().max(1.);
        let pos = self.motion.pos;
        let window = self
            .obstacles
            .iter()
            .copied()
            .filter(|w| w.distance(pos) < 1100. * scale)
            .max_by(|a, b| {
                let pa = if self.alternate_to == Some(a.kind) {
                    8
                } else {
                    a.attention_priority()
                };
                let pb = if self.alternate_to == Some(b.kind) {
                    8
                } else {
                    b.attention_priority()
                };
                pa.cmp(&pb)
                    .then(b.distance(pos).total_cmp(&a.distance(pos)))
            })
            .map(Stimulus::Window);
        let mouse = self.mouse_stimulus();
        match (window, mouse) {
            (Some(w), Some(m)) => Some(if m.priority() > w.priority() { m } else { w }),
            (Some(w), None) => Some(w),
            (None, Some(m)) => Some(m),
            (None, None) => None,
        }
    }

    /// The mouse becomes a stimulus when it is close or moving fast. A slow
    /// still cursor is handled by `maybe_curious_visit` instead.
    fn mouse_stimulus(&self) -> Option<Stimulus> {
        let scale = self.params.scale().max(1.);
        let pos = self.pointer.pos;
        let speed = self.pointer.speed_estimate(self.clock);
        let dist = (pos - self.motion.pos).len();
        let fast = speed > 380. && dist < 620. * scale;
        let close = speed > 20. && speed < 180. && dist < self.roam.react_radius * scale;
        (fast || close).then_some(Stimulus::Mouse { pos, speed })
    }

    /// Walk to a chosen watching position for this window type and stance.
    fn head_to_vantage(&mut self, window: WindowObstacle, stance: WatchStance) {
        let bounds = self.motion.bounds.unwrap_or(Point(1440., 900.));
        // Watching spots may sit closer to the screen edge than roam waypoints
        // (e.g. bottom-centre for fullscreen video).
        let margin = (self.roam.margin * 0.4)
            .min(60.)
            .min((bounds.0 * 0.35).min(bounds.1 * 0.35));
        let areas = self.roam_areas(bounds, margin);
        let base = stance_vantage(stance, window, bounds, self.motion.pos);
        let base = Self::nearest_area_point(base, &areas);
        let goal = if self.crowded {
            base
        } else {
            self.clear_of_obstacles(base, &areas)
        };
        // No usable seat nearby: watch from where it stands instead.
        if (goal - window.center()).len() > 900. || (goal - self.motion.pos).len() < 24. {
            return;
        }
        let speed = self.roam.pace_limit(self.roam_state.pace).max(1.);
        let expected = (goal - self.motion.pos).len() / speed + 0.9;
        self.roam_state.goal = goal;
        self.roam_state.resting_at = goal;
        self.roam_state.active_since = self.clock;
        self.roam_state.phase = RoamPhase::Walk;
        self.roam_state.detour = None;
        self.roam_state.timer =
            expected.clamp(self.roam.step_min, self.roam.step_max.max(expected));
        self.pursuit.direct(goal);
        self.roam_wake();
    }

    /// Short guided walk to an arbitrary point, still avoiding windows.
    fn step_toward(&mut self, goal: Point, min_secs: f32) {
        let bounds = self.motion.bounds.unwrap_or(Point(1440., 900.));
        let margin = self.roam.margin.min((bounds.0 * 0.35).min(bounds.1 * 0.35));
        let areas = self.roam_areas(bounds, margin);
        let base = Self::nearest_area_point(goal, &areas);
        let goal = if self.crowded {
            base
        } else {
            self.clear_of_obstacles(base, &areas)
        };
        if (goal - self.motion.pos).len() < 20. {
            return;
        }
        let speed = self.roam.pace_limit(self.roam_state.pace).max(1.);
        let expected = (goal - self.motion.pos).len() / speed + 0.9;
        self.roam_state.goal = goal;
        self.roam_state.resting_at = goal;
        self.roam_state.active_since = self.clock;
        self.roam_state.phase = RoamPhase::Walk;
        self.roam_state.detour = None;
        self.roam_state.timer = expected.clamp(min_secs, self.roam.step_max.max(expected));
        self.pursuit.direct(goal);
        self.roam_wake();
    }

    /// Idle random behaviours when no higher-priority event is active.
    fn maybe_idle_behavior(&mut self, dt: f32) {
        if self.attention.is_some()
            || self.event_reaction.is_some()
            || self.action.is_resting()
            || self.roam_state.timer > 1.2
            || self.roam_state.next_f32() >= 0.06 * dt
        {
            return;
        }
        let pick = (self.roam_state.next_f32() * 5.) as u32;
        match pick {
            // Groom / lick paws, stretch, or shake the body to relax.
            0..=2 => {
                if matches!(self.action, CatAction::Sit | CatAction::Idle) {
                    let action = match pick {
                        0 => CatAction::Scratch,
                        1 => CatAction::IdleStretch,
                        _ => CatAction::Stretch,
                    };
                    self.start(action);
                }
            }
            // Zone out staring into space.
            3 => self.reset_idle(),
            // Walk to the screen edge and gaze outward.
            _ => {
                let bounds = self.motion.bounds.unwrap_or(Point(1440., 900.));
                let margin = self.roam.margin.min((bounds.0 * 0.35).min(bounds.1 * 0.35));
                let areas = self.roam_areas(bounds, margin);
                let edge = self.sample_perimeter(&areas, 60. * self.params.scale().max(1.));
                self.step_toward(edge, 1.);
            }
        }
    }

    /// Respond to a window appearing, minimizing, closing or going topmost.
    fn handle_window_event(&mut self, event: WindowEvent) {
        if !self.roam.enabled || !self.roam_state.started {
            return;
        }
        let scale = self.params.scale().max(1.);
        let pos = self.motion.pos;
        let bounds = self.motion.bounds.unwrap_or(Point(1440., 900.));
        let margin = self.roam.margin.min((bounds.0 * 0.35).min(bounds.1 * 0.35));
        let areas = self.roam_areas(bounds, margin);
        match event {
            WindowEvent::Appeared { rect, kind } => {
                let w = WindowObstacle::new(rect, kind);
                if w.distance(pos) > 420. * scale {
                    return;
                }
                let away = pos - w.center();
                let dir = if away.len() > 1. {
                    away * (1. / away.len())
                } else {
                    Point(0., 1.)
                };
                let back = Self::nearest_area_point(pos + dir * 90. * scale, &areas);
                self.attention = None;
                self.event_reaction = Some(EventReaction::Startled {
                    at: back,
                    until: self.clock + 3.5,
                });
                self.set_pace(RoamPace::Startle, 1.4);
                self.step_toward(back, 0.6);
            }
            WindowEvent::Minimized { center } => {
                let at = Point(center.0, center.1);
                self.attention = None;
                self.event_reaction = Some(EventReaction::Search {
                    at,
                    until: self.clock + 5.,
                    sweep: 0,
                });
                self.step_toward(at, 1.2);
            }
            WindowEvent::Closed { center } => {
                self.attention = None;
                self.event_reaction = Some(EventReaction::Stare {
                    until: self.clock + 2.5,
                });
                self.pursuit.reset(pos);
                self.roam_state.phase = RoamPhase::Pause;
                self.roam_state.timer = self.roam_state.timer.max(2.5);
                let _ = center;
            }
            WindowEvent::Topmost { rect, kind } => {
                let w = WindowObstacle::new(rect, kind).with_identity(
                    0,
                    crate::WindowFlags {
                        topmost: true,
                        ..Default::default()
                    },
                );
                if w.distance(pos) < 1100. * scale {
                    self.attention_cooldown_until = 0.;
                    self.begin_attention(Stimulus::Window(w));
                }
            }
            WindowEvent::Fullscreen { rect, kind } => {
                let w = WindowObstacle::new(rect, kind).with_identity(
                    0,
                    crate::WindowFlags {
                        fullscreen: true,
                        playing: true,
                        ..Default::default()
                    },
                );
                self.attention_cooldown_until = 0.;
                self.begin_attention(Stimulus::Window(w));
            }
        }
    }

    /// Advance a short-lived reaction to a window event.
    fn advance_event_reaction(&mut self) {
        let scale = self.params.scale().max(1.);
        match self.event_reaction {
            Some(EventReaction::Startled { at, until }) => {
                if self.clock >= until || (self.pursuit.position() - at).len() < 24. {
                    self.event_reaction = None;
                    self.set_pace(RoamPace::Stroll, 0.);
                    // Cautious observation after stepping back.
                    if self.action == CatAction::Idle {
                        self.start(CatAction::Sit);
                    }
                }
            }
            Some(EventReaction::Search { at, until, sweep }) => {
                if self.clock >= until || sweep >= 3 {
                    self.event_reaction = None;
                    self.attention_cooldown_until = self.clock + 3.;
                    // Confused head scratch, then resume roaming.
                    if matches!(self.action, CatAction::Idle | CatAction::Sit) {
                        self.start(CatAction::Scratch);
                    }
                    self.choose_roam_goal();
                } else if self.roam_state.phase == RoamPhase::Pause {
                    let side = 70. * scale * if sweep % 2 == 0 { 1. } else { -1. };
                    let target = Point(at.0 + side, at.1 + 40. * scale);
                    self.event_reaction =
                        Some(EventReaction::Search { at, until, sweep: sweep + 1 });
                    self.step_toward(target, 0.8);
                }
            }
            Some(EventReaction::Stare { until }) => {
                if self.clock >= until {
                    self.event_reaction = None;
                    self.choose_roam_goal();
                }
            }
            None => {}
        }
    }

    /// A click in free-roam mode makes the pet turn its head toward the cursor
    /// with a curious pause. It does not walk over or pat the ground.
    fn roam_curious_glance(&mut self, pos: Point) {
        if self.action.is_resting() {
            self.wake_for_input();
        }
        let secs = self.roam_state.between(1.6, 2.6);
        self.curious_glance = Some(CuriousGlance {
            at: pos,
            until: self.clock + f64::from(secs),
        });
        // Hold the feet in place so only the head turns; the roam walk
        // resumes naturally once the curious glance is over.
        if self.roam_state.phase == RoamPhase::Walk {
            self.roam_state.phase = RoamPhase::Pause;
            self.roam_state.timer = secs;
            self.pursuit.reset(self.motion.pos);
        } else {
            self.roam_state.timer = self.roam_state.timer.max(secs);
        }
        if !matches!(
            self.action,
            CatAction::WakeUp | CatAction::Stretch | CatAction::SpinFall | CatAction::Purr360
        ) {
            self.start(CatAction::Idle);
        }
    }

    fn plant(&mut self) {
        let paw = self.motion.plant();
        self.pursuit.reset(paw - self.motion.anchor(&self.params));
    }

    fn sleep_timing(&self) -> Option<SleepTiming> {
        self.behavior.as_ref().and_then(Runtime::sleep_timing)
    }

    fn start(&mut self, action: CatAction) {
        let changed = self.action != action;
        self.wake_from_lie_down = (self.action == CatAction::LieDown
            && action == CatAction::WakeUp)
            .then_some(self.anim_time);
        if self.action == CatAction::WakeUp {
            self.after_wake = None;
        }
        if matches!(self.action, CatAction::Purr360 | CatAction::SpinFall) {
            self.cooldown = self.clock + 1.2;
            self.shake.reset(self.pointer.pos, self.clock);
        }
        self.action = action;
        self.anim_time = 0.;
        self.progress = if action == CatAction::LieDown && self.sleep_timing().is_none() {
            SEATED
        } else {
            0.
        };
        self.paws.hit_at = None;
        if (changed || matches!(action, CatAction::Loading | CatAction::Meow))
            && !(action == CatAction::Walk && self.motion.resting())
            && let Some(event) = Event::for_action(action)
        {
            self.emit(event);
        }
    }

    fn reset_idle(&mut self) {
        if let Some(runtime) = &mut self.behavior {
            runtime.reset_hover();
        }
        self.idle = 0.;
        self.pointer.resting_at = self.pointer.pos;
        if self.roam.enabled {
            self.roam_state.resting_at = self.roam_state.goal;
        }
    }

    pub fn push_input(&mut self, input: GlobalInput) {
        use CatAction::*;
        if !matches!(input, GlobalInput::PointerMove { .. }) {
            self.watch_until = None;
            if let Some(runtime) = &mut self.behavior {
                runtime.reset_circle();
            }
        }
        match input {
            GlobalInput::PointerMove { x, y } if x.is_finite() && y.is_finite() => {
                self.move_pointer(Point(x, y))
            }
            GlobalInput::MouseUp(MouseButton::Left) => {
                if self.paws.drag_origin.take().is_some() {
                    self.reset_idle();
                }
                if self.action == Stretch {
                    self.emit(Event::DragEnd);
                    self.start(self.motion.gait);
                }
            }
            _ if self.action == SpinFall => {}
            GlobalInput::MouseDown(button) if self.action != Stretch => self.press(button),
            GlobalInput::Scroll { delta_x, delta_y } if self.action != Stretch => {
                let amount = if delta_y.abs() >= delta_x.abs() {
                    -delta_y
                } else {
                    delta_x
                };
                if amount.is_finite() && amount.abs() > 0.01 {
                    self.scroll(amount);
                }
            }
            GlobalInput::Loading(false) if self.action == Loading => {
                self.reset_idle();
                self.start(Sit);
            }
            GlobalInput::Meow | GlobalInput::Loading(true) => {
                self.typing_until = 0.;
                self.reset_idle();
                self.paws.queue.clear();
                self.paws.drag_origin = None;
                self.wheel = Wheel::default();
                self.start(if input == GlobalInput::Meow {
                    Meow
                } else {
                    Loading
                });
            }
            GlobalInput::KeyStroke => {
                self.typing_until = self.clock + 0.65;
                self.type_beat += 1.;
            }
            GlobalInput::WindowEvent(event) => self.handle_window_event(event),
            _ => {}
        }
    }

    fn wake_for_input(&mut self) {
        if self.action.is_resting() {
            if let Some(runtime) = &mut self.behavior {
                runtime.resume_motion();
            }
            self.fast_wake = false;
            self.start(CatAction::WakeUp);
        }
    }

    fn scroll(&mut self, amount: f32) {
        use CatAction::*;
        self.typing_until = 0.;
        self.reset_idle();
        let event = if amount < 0. {
            Event::ScrollUp
        } else {
            Event::ScrollDown
        };
        let new_gesture = self.wheel.quiet == 0.;
        self.wheel.quiet = 0.16;
        let replaces = self.behavior.as_ref().is_some_and(Runtime::replaces_scroll);
        if (replaces || self.sleep_timing().is_some())
            && matches!(self.action, LieDown | Sleep | WakeUp)
        {
            if new_gesture && matches!(self.after_wake, None | Some(AfterWake::Circle)) {
                self.wake_for_input();
                self.after_wake = Some(AfterWake::Scroll(amount));
            }
            return;
        }
        if replaces {
            // Momentum packets and reversals belong to the first gesture.
            if !new_gesture || self.behavior.as_ref().is_some_and(Runtime::playing_scroll) {
                return;
            }
            if self.action == Sit {
                self.start(Idle);
            }
            self.emit(event);
            return;
        }
        if new_gesture || self.wheel.direction != amount.signum() {
            self.emit(event);
        }
        self.wheel.input(amount);
        if !self.action.is_striking() && self.paws.queue.is_empty() && self.action != Roll {
            self.start_roll();
        }
    }

    fn move_pointer(&mut self, pos: Point) {
        if self.roam.enabled {
            self.roam_pointer(pos);
            return;
        }
        use CatAction::*;
        let previous = self.pointer.pos;
        self.pointer.pos = pos;
        let Some(last) = self.pointer.last_move else {
            self.pointer.last_move = Some(self.clock);
            self.pointer.samples.push_back((self.clock, pos));
            self.pursuit.reset(pos);
            self.motion.start(pos, &self.params);
            self.shake.reset(pos, self.clock);
            self.reset_idle();
            self.emit(Event::Spawn);
            return;
        };
        if pos == previous {
            return;
        }
        self.pointer.last_move = Some(self.clock);
        if self.action == SpinFall {
            return;
        }
        if self.behavior.as_ref().is_some_and(Runtime::playing_circle) {
            // Keep only the latest destination. Neither the eyes nor the
            // route should replay all those turns after the reaction.
            self.pursuit.reset(self.pursuit.position());
            self.pursuit.record(pos);
            self.shake.reset(pos, self.clock);
            return;
        }
        let drift = (pos - self.pointer.resting_at).len();
        if let Some(paw) = self.motion.leave_rest(pos) {
            self.pursuit.reset(paw - self.motion.anchor(&self.params));
        }
        if self.motion.follow.track_path {
            self.pursuit.record(pos);
        } else {
            self.pursuit.direct(pos);
        }
        // A watch belongs to one departure, not to each sample. Keep the
        // real trail and focus while the feet stay planted on the ground.
        if self.watch_until.is_none()
            && (matches!(self.action, Idle | Sit)
                || (matches!(self.action, LieDown | Sleep | WakeUp)
                    && self.sleep_timing().is_none()))
            && self.motion.settled()
            && !self.motion.resting()
            && !self.pursuit.active()
            && self.paws.drag_origin.is_none()
            && self.paws.queue.is_empty()
            && (pos - self.pursuit.position()).len() > 10.
            && let Some(runtime) = &self.behavior
            && runtime.personality().watch_secs > 0.
        {
            self.watch_until = Some(self.clock + f64::from(runtime.personality().watch_secs));
        }
        let jump =
            (pos - previous).len() > 150. && (self.clock - last > 0.07 || !self.pointer.moved);
        self.pointer.moved = true;
        if jump {
            self.pointer.samples.clear();
            self.shake.reset(pos, self.clock);
            if let Some(runtime) = &mut self.behavior {
                runtime.reset_circle();
            }
        } else if self.clock - last > 0.6 {
            self.shake.reset(previous, self.clock);
        }
        let threshold = match self.action {
            Sleep | LieDown => 5.,
            Sit => 3.5,
            _ => 2.5,
        };
        if drift > threshold {
            if let Some(runtime) = &mut self.behavior {
                runtime.resume_motion();
            }
            self.motion.cancel_turn();
            match self.action {
                Loading | Sit => self.start(Idle),
                LieDown if self.sleep_timing().is_none() && self.progress < SEATED + 0.12 => {
                    self.start(Idle)
                }
                Sleep | LieDown => {
                    self.fast_wake = drift > 26. && self.sleep_timing().is_none();
                    self.hop = if self.fast_wake && self.watch_until.is_none() {
                        0.3
                    } else {
                        0.
                    };
                    self.start(WakeUp);
                }
                WakeUp if drift > 26. && self.sleep_timing().is_none() => self.fast_wake = true,
                _ => {}
            }
            if self.action != WakeUp {
                self.reset_idle();
            }
        }
        let rising = self.action == WakeUp && self.sleep_timing().is_some();
        if (rising || matches!(self.action, Idle | Walk | Run))
            && self.clock >= self.cooldown
            && self.after_wake.is_none()
            && self.paws.drag_origin.is_none()
            && self.paws.queue.is_empty()
            && let Some(runtime) = &mut self.behavior
        {
            match runtime.circle_at(pos, self.clock) {
                // Two halves of an ellipse can resemble alternating strokes.
                1 => self.shake.reset(pos, self.clock),
                2 => {
                    if rising {
                        self.after_wake = Some(AfterWake::Circle);
                    } else {
                        self.react_to_circle();
                    }
                    return;
                }
                _ => {}
            }
        }
        if rising {
            return;
        }
        if self.dragging() && self.action != Stretch {
            self.paws.queue.clear();
            self.wheel = Wheel::default();
            self.start(Stretch);
        }
        if self.action == Stretch || self.clock < self.cooldown {
            return;
        }
        if let Some(action) = self.shake.push(pos, self.clock) {
            if self.action == Purr360 && action == Purr360 {
                return;
            }
            self.purr_origin = self.motion.steady_target(pos);
            self.purr_radius = (1.2 * self.shake.amplitude).max(80. * self.params.scale());
            self.far_time = 0.;
            self.paws.queue.clear();
            self.paws.drag_origin = None;
            self.wheel = Wheel::default();
            self.start(action);
        }
    }

    /// Real cursor input while roaming. It never hijacks the roam route, but
    /// still drives clicks, drags, scrolls, shakes and nearby attention.
    fn roam_pointer(&mut self, pos: Point) {
        use CatAction::*;
        let previous = self.pointer.pos;
        self.pointer.pos = pos;
        let Some(last) = self.pointer.last_move else {
            self.pointer.last_move = Some(self.clock);
            self.pointer.samples.push_back((self.clock, pos));
            self.reset_idle();
            return;
        };
        if pos == previous || self.action == SpinFall {
            return;
        }
        self.pointer.last_move = Some(self.clock);
        if self.action == Stretch || self.clock < self.cooldown {
            return;
        }
        let drift = (pos - self.pointer.resting_at).len();
        let near = (pos - self.motion.pos).len()
            < self.roam.react_radius * self.params.scale().max(1.);
        if near {
            if let Some(paw) = self.motion.leave_rest(pos) {
                self.pursuit.reset(paw - self.motion.anchor(&self.params));
            }
            let threshold = match self.action {
                Sleep | LieDown => 18.,
                Sit => 10.,
                _ => f32::MAX,
            };
            if drift > threshold && (self.action.is_resting() || self.action == Sit) {
                self.wake_for_input();
                if self.action == Sit {
                    self.start(Idle);
                }
                self.reset_idle();
            }
            if matches!(self.action, Idle | Sit)
                && self.watch_until.is_none()
                && self.motion.settled()
                && self.paws.drag_origin.is_none()
                && self.paws.queue.is_empty()
                && let Some(runtime) = &self.behavior
                && runtime.personality().watch_secs > 0.
            {
                self.watch_until = Some(self.clock + f64::from(runtime.personality().watch_secs));
            }
        }
        let jump =
            (pos - previous).len() > 150. && (self.clock - last > 0.07 || !self.pointer.moved);
        self.pointer.moved = true;
        if jump {
            self.pointer.samples.clear();
            self.shake.reset(pos, self.clock);
        } else if self.clock - last > 0.6 {
            self.shake.reset(previous, self.clock);
        }
        if self.dragging() {
            self.paws.queue.clear();
            self.wheel = Wheel::default();
            self.start(Stretch);
            return;
        }
        // Mouse interactions (gentle dodge / fast-drag trot) are throttled so
        // a stream of pointer samples never causes jitter or clinging.
        let scale_now = self.params.scale().max(1.);
        let dist = (pos - self.motion.pos).len();
        let speed = self.pointer.speed_estimate(self.clock);
        if self.clock - self.mouse_react_at > 0.8
            && self.event_reaction.is_none()
            && self.action != Stretch
            && self.paws.drag_origin.is_none()
        {
            if dist < 46. * scale_now && speed > 120. {
                // Cursor passes over the pet: gentle sidestep and head tilt.
                let away = self.motion.pos - pos;
                if away.len() > 1. {
                    let bounds = self.motion.bounds.unwrap_or(Point(1440., 900.));
                    let margin = self.roam.margin.min((bounds.0 * 0.35).min(bounds.1 * 0.35));
                    let areas = self.roam_areas(bounds, margin);
                    let dodge = Self::nearest_area_point(
                        self.motion.pos + away * (60. * scale_now / away.len()),
                        &areas,
                    );
                    self.set_pace(RoamPace::Stroll, 0.);
                    self.step_toward(dodge, 0.7);
                    self.mouse_react_at = self.clock;
                }
            } else if speed > 420. && dist < 620. * scale_now {
                // Fast cursor drag: playful trot, but stop to inspect and
                // never cling to the cursor.
                self.attention = None;
                self.attention_cooldown_until = self.clock + 2.;
                self.set_pace(RoamPace::Trot, 1.6);
                if dist > 100. * scale_now && self.roam_state.phase == RoamPhase::Pause {
                    self.step_toward(pos, 0.8);
                }
                self.mouse_react_at = self.clock;
            }
        }
        if let Some(action) = self.shake.push(pos, self.clock) {
            if self.action == Purr360 && action == Purr360 {
                return;
            }
            self.purr_origin = self.motion.steady_target(pos);
            self.purr_radius = (1.2 * self.shake.amplitude).max(80. * self.params.scale());
            self.far_time = 0.;
            self.paws.queue.clear();
            self.paws.drag_origin = None;
            self.wheel = Wheel::default();
            self.start(action);
        }
    }

    fn react_to_circle(&mut self) {
        self.emit(Event::Circle);
        if self.behavior.as_ref().is_some_and(Runtime::playing_circle) {
            self.watch_until = None;
            self.shake.reset(self.pointer.pos, self.clock);
            self.plant();
            self.pursuit.record(self.pointer.pos);
        }
    }

    fn dragging(&self) -> bool {
        self.paws
            .drag_origin
            .is_some_and(|p| (self.pointer.pos - p).len() > 10.)
    }

    fn press(&mut self, button: MouseButton) {
        use CatAction::*;
        let strike = match button {
            MouseButton::Left => {
                self.paws.drag_origin = Some(self.pointer.pos);
                PawLeft
            }
            MouseButton::Right => {
                if self.paws.right_at.is_some_and(|t| self.clock - t < 0.06) {
                    return;
                }
                self.paws.right_at = Some(self.clock);
                PawRight
            }
            MouseButton::Middle => PawBoth,
        };
        self.typing_until = 0.;
        let defer =
            self.sleep_timing().is_some() && matches!(self.action, Sleep | LieDown | WakeUp);
        if defer {
            self.wake_for_input();
        }
        let waking = self.behavior.as_ref().and_then(|b| b.reaction);
        self.emit(match button {
            MouseButton::Left => Event::ClickLeft,
            MouseButton::Right => Event::ClickRight,
            MouseButton::Middle => Event::ClickMiddle,
        });
        self.reset_idle();
        self.motion.cancel_turn();
        if self.roam.enabled {
            // Free roam: a click is a curious head-turn, not a summons to
            // walk over and pat the ground.
            self.roam_curious_glance(self.pointer.pos);
            return;
        }
        if defer {
            // Resolve double-click timing at input time. Only the newest
            // gesture is played after rising, from the start of its clip.
            let clip = self
                .behavior
                .as_mut()
                .and_then(|b| std::mem::replace(&mut b.reaction, waking));
            self.after_wake = Some(AfterWake::Strike(strike, clip));
            return;
        }
        self.begin_strike(strike);
    }

    fn begin_strike(&mut self, strike: CatAction) {
        let scale = self.params.scale();
        // A skin with a slow sprint may need to approach even from rest.
        // Never shorten that trip by speeding up to meet the strike timer.
        let aim = self.interaction_target();
        let miss = self.motion.miss(aim, scale);
        let reachable = self.motion.run_limit(&self.params) * strike.duration() * HIT;
        if !self.roam.enabled
            && !self.action.is_striking()
            && self.paws.queue.is_empty()
            && (miss > reachable
                || !self.motion.resting()
                    && self.motion.follow.keep_distance == 0.
                    && (aim - self.motion.pos).floor(scale).len()
                        > crate::PAW_REACH + 30.)
        {
            self.motion.dash_to_target();
        }
        if self.action == CatAction::Roll {
            self.wheel = Wheel::default();
        }
        if self.action.is_striking() || self.motion.delay_strike(aim, self.params.scale())
        {
            if self.paws.queue.len() == 3 {
                self.paws.queue.pop_back();
            }
            self.paws.queue.push_back(strike);
            if !self.action.is_striking() {
                self.start(self.motion.gait);
            }
        } else {
            self.start(strike);
        }
    }

    fn strike(&mut self, dt: f32) {
        let queued = !self.paws.queue.is_empty();
        let speed = if queued { 1.7 } else { 1. } * if self.progress < HIT { 1. } else { 1.25 };
        self.progress += dt * speed / self.action.duration();
        if self.progress >= HIT && self.paws.hit_at.is_none() {
            // Capture the target at contact. The paw stays planted while the
            // cursor moves on, and the ripple starts on that same frame.
            self.paws.hit_at = Some(self.interaction_target());
            self.paws.ripples.rotate_right(1);
            let scale = if self.action == CatAction::PawBoth {
                1.4
            } else {
                1.
            };
            self.paws.ripples[0] = Some((self.pointer.pos.tuple(), 0., scale));
        } else if queued && self.progress > HIT + 0.08 {
            let next = self.paws.queue.pop_front().unwrap();
            self.start(next);
            self.progress = 0.10;
        } else if self.progress >= 1. {
            self.reset_idle();
            if self.wheel.quiet > 0. && self.wheel.direction != 0. {
                self.start_roll();
            } else {
                self.start(self.motion.gait);
            }
        }
    }

    fn paw_offset(&self) -> Point {
        use CatAction::*;
        let side = match self.action {
            PawLeft => 5.,
            PawRight => -5.,
            PawBoth | Stretch => 0.,
            _ => return Point::default(),
        };
        let target = self.paws.hit_at.unwrap_or_else(|| self.interaction_target());
        let weight = if self.action == Stretch {
            1.
        } else {
            smooth(0.12, HIT, self.progress) * (1. - smooth(0.56, 0.86, self.progress))
        };
        self.motion.correction(target, self.params.scale(), side) * weight
    }

    fn start_roll(&mut self) {
        self.wheel.turns = 0.;
        self.wheel.travelled = 0.;
        self.wheel.speed = 0.;
        self.motion.roll_turn();
        self.start(CatAction::Roll);
    }

    fn finish_wake(&mut self) {
        let pending = self.after_wake.take();
        self.reset_idle();
        self.start(CatAction::Idle);
        match pending {
            Some(AfterWake::Circle) => self.react_to_circle(),
            Some(AfterWake::Scroll(amount)) => {
                self.wheel.quiet = 0.;
                self.scroll(amount);
            }
            Some(AfterWake::Strike(_, _)) if self.dragging() => self.start(CatAction::Stretch),
            Some(AfterWake::Strike(strike, clip)) => {
                if let Some(runtime) = &mut self.behavior {
                    runtime.reaction = clip;
                }
                self.begin_strike(strike);
            }
            None => {}
        }
    }

    fn advance_action(&mut self, dt: f32, speed: f32) {
        use CatAction::*;
        self.anim_time += dt;
        if self.action.is_striking() {
            self.strike(dt);
            return;
        }
        let timing = self.sleep_timing();
        let duration = match (self.action, timing) {
            (LieDown, Some(t)) => t.rest,
            (WakeUp, Some(t)) => t.wake,
            _ => self.action.duration(),
        };
        self.progress += dt / duration;
        match self.action {
            Idle | Walk | Run => {
                self.progress = self.progress.fract();
                if self.paws.drag_origin.is_none()
                    && self.paws.queue.is_empty()
                    && !self.pursuit.active()
                    && self.motion.settled()
                    && self.shake.center.is_none()
                    && (self.motion.resting() || self.motion.follow.give_way_scale == 0.)
                    && self.idle >= f64::from(self.params.sit_after_secs)
                    && !self.behavior.as_ref().is_some_and(Runtime::blocks_rest)
                {
                    self.start(Sit);
                }
            }
            Sit if self.behavior.as_ref().is_some_and(Runtime::blocks_rest) => {
                // The sequence has its own clock. Once it ends, return to
                // the first frame of Sit without selecting another rule.
                self.anim_time = 0.;
                self.progress = 0.;
            }
            Sit if self.anim_time >= 0.2
                && self.idle >= f64::from(self.params.idle_sleep_secs)
                && self.clock >= self.typing_until =>
            {
                if !self.params.idle_variety || self.behavior.is_some() {
                    self.start(LieDown);
                } else {
                    let pick = [IdleStretch, Scratch, LieDown][self.idle_act as usize % 3];
                    self.idle_act = self.idle_act.wrapping_add(1);
                    self.start(pick);
                }
            }
            IdleStretch | Scratch if self.progress >= 1. => self.start(Sit),
            Type => self.progress = self.progress.fract(),
            LieDown if self.progress >= 1. => self.start(Sleep),
            WakeUp if timing.is_some() => {
                if self.progress >= 1. {
                    self.finish_wake();
                }
            }
            WakeUp => {
                let drift = (self.guide_origin() - self.last_resting_at()).len();
                if speed > 260. && drift > 8. {
                    self.fast_wake = true;
                }
                if self.fast_wake {
                    self.progress += dt * (RISEN / 0.26 - 1. / WakeUp.duration());
                }
                let stand_only = self.fast_wake || self.after_wake.is_some();
                if self.progress >= if stand_only { RISEN } else { 1. } {
                    self.finish_wake();
                }
            }
            SpinFall | Purr360 => {
                self.reset_idle();
                let gesture_origin = if self.roam.enabled {
                    self.interaction_target()
                } else {
                    self.pointer.pos
                };
                if self.action == SpinFall {
                    self.motion.spin_turn(self.progress, dt, &self.params);
                } else if (gesture_origin - self.purr_origin)
                    .floor(self.params.scale())
                    .len()
                    * self.params.scale()
                    > self.purr_radius
                {
                    self.far_time += dt;
                } else {
                    self.far_time = 0.;
                }
                if self.progress >= 1. || self.far_time > 0.14 {
                    if self.action == Purr360 {
                        // The shake held the guide at the gesture's center.
                        // Catch up along a fresh route instead of teleporting
                        // to the latest sample when the gesture releases.
                        self.pursuit.reset(self.purr_origin);
                        self.pursuit.record(self.guide_origin());
                    } else if (self.target() - self.motion.pos)
                        .floor(self.params.scale())
                        .len()
                        > crate::PAW_REACH + 30.
                    {
                        self.motion.dash_to_target();
                    }
                    self.start(Idle);
                }
            }
            Roll => {
                self.reset_idle();
                if self.wheel.step(dt) {
                    self.start(Idle);
                } else {
                    self.progress = self.wheel.turns.rem_euclid(1.);
                }
            }
            Loading | Meow if self.progress >= 1. => {
                self.reset_idle();
                self.start(if self.action == Loading {
                    Sit
                } else {
                    self.motion.gait
                });
            }
            Stretch | Sit | Sleep => self.progress = self.progress.fract(),
            _ => {}
        }
    }

    pub fn step(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0. {
            return;
        }
        if self.roam.enabled {
            if !self.roam_state.started {
                self.start_roam();
            }
            self.advance_roam(dt);
        } else if self.pointer.last_move.is_none() {
            return;
        }
        // A 15 Hz display still advances 1/15 s per frame. Limit catch-up
        // after suspension, without slowing clips at supported frame rates.
        let dt = dt.min(0.1);
        let steps = (dt * 60.).round().max(1.) as u32;
        for _ in 0..steps {
            self.tick(dt / steps as f32);
        }
    }

    /// Choose a moving paw target independently of the gaze and click point.
    fn steer(&mut self, dt: f32, velocity: Point, hold: f32) -> (Point, Point) {
        use CatAction::*;
        let scale = self.params.scale();
        let origin = self.guide_origin();
        let roaming = self.roam.enabled;
        self.pursuit.update_mood(
            dt,
            matches!(self.action, Sleep | LieDown),
            velocity.len() > 40. || self.action.is_striking(),
        );
        let pause = (self.params.sit_after_secs * 0.32).min(0.32) as f64;
        let arriving = self.pursuit.active()
            && self.pursuit.near_end(scale)
            && self.motion.gait != Run
            && self.motion.velocity.len() < 72. * scale.sqrt()
            && self
                .last_activity()
                .is_some_and(|time| self.clock - time > pause);
        if !roaming
            && matches!(self.action, Idle | Walk | Run)
            && !self.motion.resting()
            && self.motion.follow.give_way_scale > 0.
            && self.paws.drag_origin.is_none()
            && self.paws.queue.is_empty()
            && self.shake.center.is_none()
            && hold == 0.
            && self.motion.ready_to_retreat(self.target(), scale)
            && (arriving || (!self.pursuit.active() && self.idle > pause && self.motion.settled()))
        {
            self.motion
                .step_aside(self.pointer.pos, scale, self.params.max_speed);
            self.emit(Event::Retreat);
        }
        let (guide, speed) = if self.motion.resting()
            || self.action.is_striking()
            || !self.paws.queue.is_empty()
            || matches!(self.action, Stretch | Purr360 | SpinFall)
            || hold > 0.
        {
            self.pursuit.reset(origin);
            if self.action == Purr360 {
                (self.purr_origin, Point::default())
            } else {
                (
                    self.motion.steady_target(origin),
                    velocity * (1. - hold),
                )
            }
        } else if self.motion.frozen {
            // A slow wake-up holds the feet in place. Keep the trail for
            // the first step after the stretch instead of running it unseen.
            (self.pursuit.position(), Point::default())
        } else {
            let personality = self
                .behavior
                .as_ref()
                .map(Runtime::personality)
                .unwrap_or_default();
            let follow = if roaming {
                FollowSettings {
                    speed: self.roam.pace_limit(self.roam_state.pace),
                    ..self.motion.follow
                }
                .normalized()
            } else {
                self.motion.follow
            };
            let guide_speed = if roaming { 0. } else { velocity.len() };
            let (at, guide_velocity) = self.pursuit.advance(
                dt,
                &self.params,
                self.motion.movement,
                follow,
                guide_speed,
                personality,
            );
            if roaming {
                self.roam_state.velocity = guide_velocity;
            }
            if self.pursuit.active() {
                self.idle = 0.;
            }
            (at, guide_velocity)
        };
        (self.target() + (guide - origin), speed)
    }

    fn tick(&mut self, dt: f32) {
        use CatAction::*;
        self.clock += f64::from(dt);
        if let Some(preview) = &mut self.preview {
            preview.elapsed += dt;
            if preview.elapsed >= preview.seconds {
                self.preview = None;
            }
        }
        if let Some(runtime) = &mut self.behavior {
            runtime.advance(dt);
        }
        self.idle += f64::from(dt);
        self.hop = (self.hop - dt).max(0.);
        for ripple in &mut self.paws.ripples {
            *ripple = ripple.and_then(|(pos, age, scale)| {
                let next = age + dt / 0.5;
                (next < 1.).then_some((pos, next, scale))
            });
        }
        if self.action != Roll {
            self.wheel.quiet = (self.wheel.quiet - dt).max(0.);
            if self.wheel.quiet == 0. {
                self.wheel.input = 0.;
            }
        }
        if self.clock - self.shake.last_turn > 0.35 {
            self.shake.center = None;
        }
        let real_velocity = self.pointer.velocity(self.clock);
        let velocity = self.effective_velocity(real_velocity);
        let scale = self.params.scale();
        let center = self.shake.center.filter(|center| {
            !matches!(self.action, Stretch | SpinFall | Purr360)
                && !self.action.is_striking()
                && (*center - self.pointer.pos).floor(scale).len()
                    <= 1.25 * self.shake.amplitude / scale + 40.
        });
        let hold = self.motion.steady(center, dt);
        if hold > 0. || !matches!(self.action, Idle | WakeUp) {
            self.watch_until = None;
        }
        let watching = self.watch_until.is_some_and(|until| self.clock <= until);
        let puzzled = self.behavior.as_ref().is_some_and(Runtime::playing_circle);
        if watching || puzzled {
            self.idle = 0.;
        } else if self.idle > 0.2 || self.pursuit.active() {
            self.watch_until = None;
        }
        let glancing = self.curious_glance.is_some_and(|g| self.clock < g.until);
        self.motion.frozen = watching
            || glancing
            || puzzled
            || matches!(self.action, Sit | LieDown | Sleep | SpinFall | Type)
            || (self.action == WakeUp && !self.fast_wake);
        // Typing only takes over when the pointer is genuinely at rest, so it
        // never fights click gestures, dragging, or cursor pursuit.
        let typing_now = self.clock < self.typing_until
            && self.idle >= 0.18
            && self.pointer.last_move.is_some()
            && velocity.len() < 55.
            && self.paws.queue.is_empty()
            && !matches!(
                self.action,
                SpinFall | Purr360 | Roll | Stretch | Loading | Meow | WakeUp
                    | PawLeft | PawRight | PawBoth
            );
        if typing_now && self.action != Type {
            self.start(Type);
        } else if !typing_now && self.action == Type {
            self.reset_idle();
            self.start(Sit);
        }
        let target_typing = f32::from(self.action == Type);
        self.typing_alpha += (target_typing - self.typing_alpha) * ease(dt, 0.11);
        if target_typing == 0. && self.typing_alpha < 0.01 {
            self.typing_alpha = 0.;
        }
        let (target, speed) = self.steer(dt, velocity, hold);
        let cursor = if puzzled {
            None
        } else if self.roam.enabled {
            let reach = self.roam.react_radius * self.params.scale().max(1.);
            let mouse =
                ((self.pointer.pos - self.motion.pos).len() < reach).then_some(self.pointer.pos);
            self.curious_glance
                .map(|g| g.at)
                .or_else(|| self.attention.map(|a| a.gaze))
                .or_else(|| self.event_reaction.map(|_| self.motion.pos))
                .or(mouse)
        } else {
            Some(self.pointer.pos)
        };
        // During a slow start the wake animation can play, but the eyes
        // should already use the idle tracking pose rather than sleeping.
        let pose = if watching || glancing { Idle } else { self.action };
        // Roaming also caps the body, not just the route: the spring may
        // otherwise overshoot the guide and turn a stroll into a sprint.
        let saved_follow_speed = self.motion.follow.speed;
        if self.roam.enabled {
            if self.clock >= self.roam_state.pace_until {
                self.roam_state.pace = RoamPace::Stroll;
            }
            let mut cap = self.roam.pace_limit(self.roam_state.pace);
            // Ease off beside windows so a turn never clips an edge.
            if self.obstacle_distance(self.motion.pos) < 90. * scale {
                cap *= 0.6;
            }
            if saved_follow_speed == 0. || saved_follow_speed > cap {
                self.motion.follow.speed = cap;
            }
        }
        self.motion
            .update(dt, &self.params, target, speed, cursor, pose);
        self.motion.follow.speed = saved_follow_speed;
        if !self.action.is_striking()
            && !self.motion.delay_strike(self.interaction_target(), scale)
            && let Some(strike) = self.paws.queue.pop_front()
        {
            self.start(strike);
        }
        self.advance_action(dt, velocity.len());
        if matches!(self.action, Idle | Walk | Run) && self.motion.gait != self.action {
            self.start(self.motion.gait);
        }
        if self.paws.drag_origin.is_none()
            && self.paws.queue.is_empty()
            && self.motion.retreat_pose().1.is_none()
            && matches!(self.action, Idle | Walk | Run | Sit | LieDown | Sleep)
            && self
                .behavior
                .as_mut()
                .is_some_and(|b| b.hover_due(self.idle))
        {
            self.emit(Event::Hover);
        }
        let threshold = if matches!(self.action, SpinFall | Purr360) {
            16.
        } else {
            70.
        };
        let visible = match self.dot_mode {
            DotMode::Off => false,
            DotMode::Always => true,
            // The marker belongs to the real cursor, so its "cat fell behind"
            // heuristic only makes sense while actually following the cursor.
            DotMode::Smart => {
                !self.roam.enabled
                    && !self.motion.resting()
                    && self.motion.miss(self.target(), scale) > threshold
            }
        };
        self.dot_alpha += (u8::from(visible) as f32 - self.dot_alpha)
            * ease(dt, if visible { 0.10 } else { 0.06 });
        if !visible && self.dot_alpha < 0.02 {
            self.dot_alpha = 0.;
        }
    }

    pub fn snapshot(&self) -> RenderState {
        let m = &self.motion;
        let (retreat_probe, retreat_progress) = if self.action == CatAction::Walk {
            m.retreat_pose()
        } else {
            (0., None)
        };
        let mut head_yaw = m.head_yaw;
        if let Some(g) = self.curious_glance
            && self.clock < g.until
        {
            // A gentle inquisitive tilt once the head has turned toward the click.
            let age = (g.until - self.clock) as f32;
            head_yaw += 0.08 * (age * 2.4).sin();
        }
        RenderState {
            cursor_pos: self.pointer.pos.tuple(),
            has_cursor: self.pointer.last_move.is_some(),
            cat_pos: m.pos.tuple(),
            cat_vel: m.velocity.tuple(),
            yaw: m.yaw,
            direction: Direction8::from_yaw(m.yaw),
            bank_roll: m.bank,
            body_pitch: m.pitch,
            tail_sway: m.tail,
            eye_look: m.gaze.tuple(),
            head_yaw,
            eye_open: 1.,
            gait_phase: m.phase,
            retreat_probe,
            retreat_progress,
            gait: m.gait,
            movement_mode: m.mode,
            stride_scale: m.stride.max(1.),
            lift: m.lift + 11. * (self.hop / 0.3 * PI).sin(),
            paw_offset: self.paw_offset().tuple(),
            roll_angle: self.wheel.turns * TAU,
            roll_direction: self.wheel.direction,
            action: self.action,
            reaction: self.behavior.as_ref().and_then(|b| b.reaction),
            preview: self.preview,
            anim_time: self.anim_time,
            wake_from_lie_down: self.wake_from_lie_down,
            action_progress: self.progress,
            total_time: self.clock as f32,
            dot_alpha: self.dot_alpha,
            dot_mode: self.dot_mode,
            click_ripple: self.paws.ripples[0].map(|(pos, age, _)| (pos, age)),
            ripples: self.paws.ripples,
            show_cat: self.show_cat,
            show_dot: self.dot_mode != DotMode::Off && self.dot_alpha > 0.01,
            coat: self.coat,
            typing: self.typing_alpha,
            type_beat: self.type_beat,
            bubble: self.bubble,
        }
    }
}
