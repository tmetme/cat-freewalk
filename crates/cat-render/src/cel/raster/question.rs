//! A springy punctuation mark. Draw in the same supersampled buffer as the
//! mesh, after projection, so the hook stays legible even from behind.
use super::*;

pub(super) const FOREGROUND: u8 = u8::MAX;

struct Canvas<'a> {
    pixels: &'a mut [Sample],
    base: Vec2,
    min: Vec2,
    max: Vec2,
}

impl Canvas<'_> {
    // Sweep discs with varying radii along the hook. Clip the emerging
    // stroke at the slit, leaving the front rim free to overlap the root.
    fn dot(&mut self, p: Vec2, r: f32, rgb: Rgb, clip: bool) {
        let center = self.base + vec2(p.x, -p.y) * SCALE;
        let r = r * SCALE;
        let lo = (center - r).floor().max(Vec2::ZERO);
        let mut hi = (center + r).ceil().min(Vec2::splat(SIDE as f32));
        if clip {
            hi.y = hi.y.min(self.base.y);
        }
        self.min = self.min.min(lo);
        self.max = self.max.max(hi);
        for y in lo.y as usize..hi.y as usize {
            for x in lo.x as usize..hi.x as usize {
                if (vec2(x as f32, y as f32) + 0.5).distance_squared(center) < r * r {
                    self.pixels[y * SIDE + x] = Sample {
                        z: 1e4,
                        rgb,
                        part: FOREGROUND,
                    };
                }
            }
        }
    }

    fn rim(&mut self, width: f32, thickness: f32, front: bool, rgb: Rgb) {
        if thickness < 0.1 {
            return;
        }
        for i in 0..=80 {
            let (y, x) = (PI * i as f32 / 80.).sin_cos();
            self.dot(
                vec2(width * x, width * y * if front { -0.23 } else { 0.23 }),
                thickness,
                rgb,
                false,
            );
        }
    }
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

pub(super) fn draw(
    samples: &mut [Sample],
    mut base: Vec2,
    phase: f32,
    gold: Rgb,
    ink: Rgb,
) -> (Vec2, Vec2) {
    // Keep the apex inside the texture even when the head perks up.
    base.y = base.y.max(45. * SCALE);
    let mut canvas = Canvas {
        pixels: samples,
        base,
        min: base,
        max: base,
    };
    let t = phase * 3.8;
    let enter = ease((t - 0.29) / 0.23);
    let release = ease((t - 0.86) / 0.28);
    let leave = ease((t - 3.23) / 0.43);
    let ring = enter * (1. - ease((t - 1.16) / 0.32))
        + ease((t - 3.15) / 0.24) * (1. - ease((t - 3.59) / 0.21));
    let width = ring * (6.8 + 3. * release);
    canvas.rim(width, 1.2 * ring, false, ink);
    // First the crown pushes against the opening, sinks and finally pops.
    let lift = -36. + 9. * ease((t - 0.49) / 0.23) - 2.6 * ease((t - 0.72) / 0.14) + 29.6 * release
        - 36. * leave;
    let deform = |x: f32, y: f32| {
        // The impulse travels up the stroke. Each slice lags the one
        // below it, with several smaller reflected waves after release.
        let age = (t - 0.94 - y * 0.0036).max(0.);
        let decay = (-3.45 * age).exp();
        let wave = decay * (age * 18.).sin();
        let h = lift + y * (1. + 0.34 * wave);
        let pinch = 0.32 + 0.68 * ease(h / 15.);
        let bend = (0.11 + 0.19 * decay * (age * 18. - 0.95).sin()) * y;
        (
            vec2((x * (1. - 0.26 * wave) + bend) * pinch, h),
            (0.65 + 0.35 * pinch) * (1. - 0.16 * wave),
        )
    };
    if lift > -35. {
        let hook = [
            [(-8., 22.), (-7.7, 32.6), (9., 32.2), (8.2, 22.)],
            [(8.2, 22.), (7.8, 16.), (0., 18.), (0., 12.8)],
        ];
        for (inset, color) in [(0., ink), (1.55, gold)] {
            for points in hook {
                let [a, b, c, d] = points.map(|(x, y)| vec2(x, y));
                for i in 0..=40 {
                    let u = i as f32 / 40.;
                    let v = 1. - u;
                    let pt =
                        a * v.powi(3) + b * (3. * u * v * v) + c * (3. * u * u * v) + d * u.powi(3);
                    let (pos, k) = deform(pt.x, pt.y);
                    canvas.dot(pos, (4.4 - inset) * k, color, true);
                }
            }
            let (pos, k) = deform(0., 3.95);
            canvas.dot(pos, (4. - inset) * k, color, true);
        }
        for i in 0..=8 {
            let u = i as f32 / 8.;
            let (pos, k) = deform(-6. + 4. * u, 28. + 2.25 * (2. - u) * u);
            canvas.dot(pos, 0.78 * k, [255, 249, 210], true);
        }
    }
    canvas.rim(width, 1.3 * ring, true, ink);
    for delay in [1.08, 1.36, 1.64] {
        let p = (t - delay) / 0.52;
        if (0.0..1.).contains(&p) {
            for front in [false, true] {
                canvas.rim(7. + 14. * ease(p), 1.1 * (1. - p), front, gold);
            }
        }
    }
    (canvas.min, canvas.max)
}
