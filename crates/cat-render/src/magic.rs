//! Full-desktop magic effects: luminous trails, soft click glows and starlight
//! dust, plus switchable fire / ice / lightning / starlight elements.
//!
//! Everything is drawn into a procedural 8x1 sprite atlas and submitted as one
//! instanced draw split into a behind-cat and an in-front-of-cat pass, so the
//! effects are resolution independent and cost a single extra draw call.
use super::{SpriteUniform, sprite_buffer, make_sprite_texture, write_sprite};
use bytemuck::Zeroable;
use cat_core::{CatAction, RenderState};
use glam::{Vec2, vec2};
use std::f32::consts::PI;
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

/// Must match `array<SpriteUniform, N>` in shader.wgsl.
pub(super) const CAPACITY: usize = 256;
const COLS: u32 = 8;
const ROWS: u32 = 1;
const TILE: f32 = 128.;

// Atlas tile indices.
const GLOW: u8 = 0;
const STAR4: u8 = 1;
const SOFT: u8 = 2;
const RIBBON: u8 = 3;
const DUST: u8 = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Element {
    Fire,
    Ice,
    Lightning,
    Starlight,
}

impl Element {
    const ALL: [Self; 4] = [Self::Fire, Self::Ice, Self::Lightning, Self::Starlight];

    fn next(self) -> Self {
        let i = Self::ALL.iter().position(|e| *e == self).unwrap_or(0);
        Self::ALL[(i + 1) % Self::ALL.len()]
    }

    fn label(self) -> &'static str {
        match self {
            Self::Fire => "fire",
            Self::Ice => "ice",
            Self::Lightning => "lightning",
            Self::Starlight => "starlight",
        }
    }
}

#[derive(Clone, Copy)]
struct Particle {
    pos: Vec2,
    vel: Vec2,
    born: f32,
    life: f32,
    size: f32,
    tile: u8,
    front: bool,
    gravity: f32,
    drag: f32,
    grow: f32,
    opacity: f32,
    /// Whether this particle is fading quickly enough to need full frame rate.
    smooth: bool,
}

impl Particle {
    fn sprite(&self, now: f32) -> Option<SpriteUniform> {
        let age = now - self.born;
        if age < 0. || age >= self.life {
            return None;
        }
        let t = age / self.life;
        let fade_in = (t / 0.12).min(1.);
        let fade_out = (1. - t) * (1. - t);
        let alpha = self.opacity * fade_in * fade_out;
        if alpha <= 0.005 {
            return None;
        }
        let size = self.size * (1. + self.grow * t);
        Some(SpriteUniform {
            center_logical: self.pos.to_array(),
            size_logical: [size, size],
            uv_rect: uv_rect(self.tile),
            opacity: alpha,
            ..SpriteUniform::zeroed()
        })
    }
}

fn uv_rect(index: u8) -> [f32; 4] {
    let i = index as u32;
    let col = i % COLS;
    let row = i / COLS;
    [
        col as f32 / COLS as f32,
        row as f32 / ROWS as f32,
        (col + 1) as f32 / COLS as f32,
        (row + 1) as f32 / ROWS as f32,
    ]
}

fn tile_origin(index: u8) -> Vec2 {
    let i = index as u32;
    vec2((i % COLS) as f32 * TILE, (i / COLS) as f32 * TILE)
}

fn fill_circle(pm: &mut Pixmap, origin: Vec2, cx: f32, cy: f32, r: f32, rgba: [u8; 4]) {
    let mut pb = PathBuilder::new();
    pb.push_circle(origin.x + cx, origin.y + cy, r);
    let Some(path) = pb.finish() else { return };
    let mut paint = Paint::default();
    paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
    pm.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

fn fill_poly(pm: &mut Pixmap, origin: Vec2, points: &[(f32, f32)], rgba: [u8; 4]) {
    let mut pb = PathBuilder::new();
    pb.move_to(origin.x + points[0].0, origin.y + points[0].1);
    for &(x, y) in &points[1..] {
        pb.line_to(origin.x + x, origin.y + y);
    }
    pb.close();
    let Some(path) = pb.finish() else { return };
    let mut paint = Paint::default();
    paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
    pm.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

fn stroke(pm: &mut Pixmap, origin: Vec2, points: &[(f32, f32)], width: f32, rgba: [u8; 4]) {
    let mut pb = PathBuilder::new();
    pb.move_to(origin.x + points[0].0, origin.y + points[0].1);
    for &(x, y) in &points[1..] {
        pb.line_to(origin.x + x, origin.y + y);
    }
    let Some(path) = pb.finish() else { return };
    let mut paint = Paint::default();
    paint.set_color_rgba8(rgba[0], rgba[1], rgba[2], rgba[3]);
    let style = Stroke {
        width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        ..Default::default()
    };
    pm.stroke_path(
        &path,
        &paint,
        &style,
        Transform::identity(),
        None,
    );
}

fn glow(pm: &mut Pixmap, origin: Vec2, rgb: [u8; 3], max_alpha: u8, radius: f32) {
    for step in (1..=10).rev() {
        let r = radius * step as f32 / 10.;
        let a = (max_alpha as f32 * (1. - step as f32 / 11.).powi(2)) as u8;
        fill_circle(pm, origin, 64., 64., r, [rgb[0], rgb[1], rgb[2], a]);
    }
}

fn star(pm: &mut Pixmap, origin: Vec2, points: usize, outer: f32, inner: f32, rgb: [u8; 3]) {
    glow(pm, origin, rgb, 90, outer * 1.15);
    let mut poly = Vec::with_capacity(points * 2);
    for i in 0..points * 2 {
        let a = i as f32 * PI / points as f32 - PI / 2.;
        let r = if i % 2 == 0 { outer } else { inner };
        poly.push((64. + r * a.cos(), 64. + r * a.sin()));
    }
    fill_poly(pm, origin, &poly, [rgb[0], rgb[1], rgb[2], 245]);
    fill_circle(pm, origin, 64., 64., inner * 0.55, [255, 255, 250, 240]);
    if points == 4 {
        stroke(pm, origin, &[(6., 64.), (122., 64.)], 1.6, [rgb[0], rgb[1], rgb[2], 130]);
        stroke(pm, origin, &[(64., 6.), (64., 122.)], 1.6, [rgb[0], rgb[1], rgb[2], 130]);
    }
}

fn magic_atlas() -> Pixmap {
    let mut pm = Pixmap::new(COLS * TILE as u32, ROWS * TILE as u32).unwrap();
    let o = |i: u8| tile_origin(i);

    glow(&mut pm, o(GLOW), [214, 186, 255], 220, 60.);
    glow(&mut pm, o(GLOW), [255, 240, 210], 140, 32.);

    star(&mut pm, o(STAR4), 4, 54., 10., [255, 228, 150]);
    glow(&mut pm, o(SOFT), [255, 246, 220], 190, 40.);
    fill_circle(&mut pm, o(SOFT), 64., 64., 14., [255, 255, 248, 235]);

    // Horizontal luminous ribbon segment for the cat's trail.
    for step in (1..=10).rev() {
        let k = step as f32 / 10.;
        fill_circle(
            &mut pm,
            o(RIBBON),
            64.,
            64.,
            56. * k,
            [206, 162, 255, (28. * (1. - k)).max(1.) as u8],
        );
    }
    glow(&mut pm, o(RIBBON), [255, 214, 160], 120, 34.);
    fill_circle(&mut pm, o(RIBBON), 64., 64., 12., [255, 240, 220, 190]);

    glow(&mut pm, o(DUST), [242, 220, 255], 150, 26.);

    pm
}

#[derive(Default)]
pub(super) struct MagicFx {
    particles: Vec<Particle>,
    time: f32,
    element: Option<Element>,
    trail_at: f32,
    dust_at: f32,
    last_click_at: f32,
    last_click_pos: Option<Vec2>,
    prev_roll: f32,
    element_switch_at: f32,
    last_trail_pos: Option<Vec2>,
    rng: u64,
}

impl MagicFx {
    pub(super) fn enabled() -> bool {
        match std::env::var("CC_MAGIC").as_deref() {
            Ok("0" | "off" | "false" | "no") => false,
            _ => true,
        }
    }

    /// Ambient dust fades slowly and looks fine at the idle frame rate;
    /// trails and bursts need a steady active frame rate until they vanish.
    pub(super) fn active(&self) -> bool {
        Self::enabled() && self.particles.iter().any(|p| p.smooth)
    }

    fn rand(&mut self) -> f32 {
        self.rng ^= self.rng << 13;
        self.rng ^= self.rng >> 7;
        self.rng ^= self.rng << 17;
        (self.rng as f32 / u64::MAX as f32).abs()
    }

    fn element(&mut self) -> Element {
        *self.element.get_or_insert_with(|| {
            let chosen = match std::env::var("CC_MAGIC_ELEMENT").as_deref() {
                Ok("fire") => Element::Fire,
                Ok("ice") => Element::Ice,
                Ok("lightning") => Element::Lightning,
                Ok("starlight" | "star") => Element::Starlight,
                _ => Element::Fire,
            };
            tracing::info!(element = chosen.label(), "魔法特效已启用");
            chosen
        })
    }

    fn cycle_element(&mut self) {
        self.element_switch_at = self.time;
        let next = self.element().next();
        self.element = Some(next);
        tracing::info!(element = next.label(), "切换魔法元素");
    }

    pub(super) fn update(&mut self, state: &RenderState) {
        if !Self::enabled() || !state.has_cursor {
            return;
        }
        let dt = (state.total_time - self.time).clamp(0.001, 0.1);
        self.time = state.total_time;
        self.element();
        let cat = Vec2::from(state.cat_pos);

        // New click detected from a freshly born ripple.
        let fresh_click = state.ripples[0].filter(|r| r.1 <= dt * 0.6);
        if let Some(((rx, ry), _, _)) = fresh_click {
            let pos = vec2(rx, ry);
            let double = self.last_click_pos.is_some_and(|p| {
                p.distance(pos) < 28. && self.time - self.last_click_at < 0.4
            });
            self.last_click_at = self.time;
            self.last_click_pos = Some(pos);

            // A single soft glow instead of a ring of elemental particles.
            self.particles.push(Particle {
                pos,
                vel: Vec2::ZERO,
                born: self.time,
                life: if double { 0.6 } else { 0.45 },
                size: if double { 108. } else { 76. },
                tile: GLOW,
                front: true,
                gravity: 0.,
                drag: 0.,
                grow: 0.7,
                opacity: if double { 0.85 } else { 0.6 },
                smooth: true,
            });
            if double {
                self.last_click_at = -10.;
            }
        }

        if state.action == CatAction::PawBoth
            && state.anim_time <= dt + 0.002
            && self.time - self.element_switch_at > 0.6
        {
            self.cycle_element();
        }
        if (state.roll_angle - self.prev_roll).abs() > 1.2
            && self.time - self.element_switch_at > 0.6
        {
            self.cycle_element();
        }
        self.prev_roll = state.roll_angle;

        // Luminous trail that follows the cat's real position (safe-area aware).
        // Emit at fixed arc-length intervals along the path so a fast sweep
        // stays a continuous ribbon instead of widely spaced dots.
        let speed = Vec2::from(state.cat_vel).length();
        if speed > 30. {
            const SPACING: f32 = 10.;
            let anchor = cat + vec2(0., -8.);
            let from = self.last_trail_pos.unwrap_or(anchor);
            let dist = anchor.distance(from);
            if dist > 90. {
                // Screen switch or teleport: don't draw a streak across displays.
                self.last_trail_pos = Some(anchor);
                self.trail_at = self.time;
            } else {
                let mut traveled = 0.;
                let mut emitted = 0;
                while dist - traveled >= SPACING && emitted < 6 {
                    traveled += SPACING;
                    let pos = from.lerp(anchor, traveled / dist);
                    self.particles.push(Particle {
                        pos,
                        vel: Vec2::ZERO,
                        born: self.time,
                        life: 3.0,
                        size: 32. + (speed / 650.).clamp(0., 1.) * 22.,
                        tile: RIBBON,
                        front: false,
                        gravity: 0.,
                        drag: 0.,
                        grow: 0.05,
                        opacity: 0.42,
                        smooth: true,
                    });
                    if self.rand() < 0.35 {
                        let pos = pos + vec2((self.rand() - 0.5) * 28., -6. - self.rand() * 20.);
                        let vel = vec2((self.rand() - 0.5) * 24., -22. - self.rand() * 26.);
                        let life = 0.7 + self.rand() * 0.5;
                        let size = 10. + self.rand() * 10.;
                        self.particles.push(Particle {
                            pos,
                            vel,
                            born: self.time,
                            life,
                            size,
                            tile: DUST,
                            front: true,
                            gravity: -4.,
                            drag: 1.5,
                            grow: 0.1,
                            opacity: 0.7,
                            smooth: false,
                        });
                    }
                    emitted += 1;
                }
                if emitted > 0 {
                    self.last_trail_pos = Some(from.lerp(anchor, traveled / dist));
                    self.trail_at = self.time;
                } else if dist > 2. && self.time - self.trail_at > 0.020 {
                    self.last_trail_pos = Some(anchor);
                    self.trail_at = self.time;
                    self.particles.push(Particle {
                        pos: anchor,
                        vel: Vec2::ZERO,
                        born: self.time,
                        life: 3.0,
                        size: 32. + (speed / 650.).clamp(0., 1.) * 22.,
                        tile: RIBBON,
                        front: false,
                        gravity: 0.,
                        drag: 0.,
                        grow: 0.05,
                        opacity: 0.42,
                        smooth: true,
                    });
                }
            }
        } else {
            self.last_trail_pos = None;
        }

        // Ambient sparkles while idle.
        if self.time - self.dust_at > 0.22 {
            self.dust_at = self.time;
            let pos = cat + vec2((self.rand() - 0.5) * 52., -12. - self.rand() * 32.);
            let vel = vec2((self.rand() - 0.5) * 12., -12. - self.rand() * 12.);
            let life = 0.9 + self.rand() * 0.6;
            let size = 8. + self.rand() * 9.;
            let tile = if self.rand() < 0.5 { DUST } else { STAR4 };
            self.particles.push(Particle {
                pos,
                vel,
                born: self.time,
                life,
                size,
                tile,
                front: true,
                gravity: -3.,
                drag: 0.8,
                grow: -0.15,
                opacity: 0.55,
                smooth: false,
            });
        }

        let mut i = 0;
        while i < self.particles.len() {
            let p = &mut self.particles[i];
            let age = self.time - p.born;
            if age < 0. || age >= p.life {
                self.particles.swap_remove(i);
                continue;
            }
            p.pos += p.vel * dt;
            p.vel.y += p.gravity * dt;
            p.vel *= (-p.drag * dt).exp();
            i += 1;
        }
        if self.particles.len() > CAPACITY {
            self.particles.drain(..self.particles.len() - CAPACITY);
        }
    }

    pub(super) fn bounds(&self) -> Option<([f32; 2], [f32; 2])> {
        if !Self::enabled() || self.particles.is_empty() {
            return None;
        }
        let mut min = Vec2::splat(f32::MAX);
        let mut max = Vec2::splat(f32::MIN);
        for p in &self.particles {
            let half = p.size * (1. + p.grow.max(0.)) * 0.5 + 4.;
            min = min.min(p.pos - Vec2::splat(half));
            max = max.max(p.pos + Vec2::splat(half));
        }
        Some((min.to_array(), max.to_array()))
    }

    /// Returns (all instances, index where the in-front-of-cat pass starts).
    fn instances(&self) -> ([SpriteUniform; CAPACITY], u32, u32) {
        let mut items = [SpriteUniform::zeroed(); CAPACITY];
        let mut back = Vec::with_capacity(CAPACITY);
        let mut front = Vec::with_capacity(CAPACITY);
        for p in &self.particles {
            if let Some(s) = p.sprite(self.time) {
                if p.front {
                    front.push(s);
                } else {
                    back.push(s);
                }
            }
        }
        let mut count = 0;
        for s in back {
            if count >= CAPACITY {
                break;
            }
            items[count] = s;
            count += 1;
        }
        let front_start = count as u32;
        for s in front {
            if count >= CAPACITY {
                break;
            }
            items[count] = s;
            count += 1;
        }
        (items, front_start, count as u32)
    }
}

pub(super) struct MagicGpu {
    pub(super) group: wgpu::BindGroup,
    pub(super) front_start: u32,
    pub(super) instances: u32,
    buffer: wgpu::Buffer,
}

impl MagicGpu {
    pub(super) fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layout: &wgpu::BindGroupLayout,
        sampler: &wgpu::Sampler,
        output: wgpu::TextureFormat,
    ) -> Self {
        let buffer = sprite_buffer(device);
        let image = magic_atlas();
        let (texture, group) = make_sprite_texture(
            device,
            layout,
            &buffer,
            sampler,
            output,
            (image.width(), image.height()),
        );
        write_sprite(queue, &texture, &image.take_demultiplied());
        Self {
            buffer,
            group,
            front_start: 0,
            instances: 0,
        }
    }

    pub(super) fn upload(&mut self, queue: &wgpu::Queue, fx: &MagicFx) {
        let (items, front_start, instances) = fx.instances();
        self.front_start = front_start;
        self.instances = instances;
        queue.write_buffer(
            &self.buffer,
            0,
            bytemuck::cast_slice(&items[..instances as usize]),
        );
    }
}
