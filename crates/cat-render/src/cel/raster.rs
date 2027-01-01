use super::*;
use crate::rig::GROUND_Y;
use glam::{Vec2, vec2};
use std::f32::consts::{FRAC_PI_2, PI, TAU};

mod question;

// Four samples per texture pixel. The texture itself has two pixels per point.
const SIDE: usize = RIG_TEX_SIZE as usize * 2;
const SCALE: f32 = 4.;
const SEG: usize = 28;
const EMPTY: f32 = -1e5;

#[derive(Clone, Copy)]
struct Sample {
    z: f32,
    rgb: Rgb,
    part: u8,
}

struct Mesh {
    points: Vec<Vec3>,
    normals: Vec<Vec3>,
    triangles: Vec<[usize; 3]>,
}

impl Mesh {
    fn build(part: &Part) -> Self {
        let mut rings = if let Some([w, h, d]) = part.radius {
            (1..16)
                .map(|i| {
                    let a = PI * i as f32 / 16. - FRAC_PI_2;
                    [h * a.sin(), w * a.cos(), d * a.cos(), 0., 0.]
                })
                .collect()
        } else {
            part.rings.clone()
        };
        let cap = |r: [f32; 5], y: f32| [y, 0., 0., r[3], r[4]];
        let bottom = part.radius.map_or(rings[0][0], |r| -r[1]);
        let last = rings[rings.len() - 1];
        let top = part.radius.map_or(last[0], |r| r[1]);
        rings.insert(0, cap(rings[0], bottom));
        rings.push(cap(last, top));
        let mut points = Vec::new();
        let mut triangles = Vec::new();
        for [y, w, d, x, z] in rings {
            for j in 0..SEG {
                let a = TAU * j as f32 / SEG as f32;
                let n = points.len();
                points.push(vec3(x + a.sin() * w, y, z + a.cos() * d));
                if n >= SEG {
                    let next = if j + 1 == SEG { n + 1 - SEG } else { n + 1 };
                    triangles.push([n - SEG, next - SEG, n]);
                    triangles.push([next - SEG, next, n]);
                }
            }
        }
        // Interpolate the light value across triangles before quantizing it
        // into bands so a turn never flashes the individual facets.
        let mut normals = vec![Vec3::ZERO; points.len()];
        for &[i, j, k] in &triangles {
            let n = (points[j] - points[i])
                .cross(points[k] - points[i])
                .normalize_or_zero();
            for v in [i, j, k] {
                normals[v] += n;
            }
        }
        Self {
            points,
            normals,
            triangles,
        }
    }
}

// Turn the face markings around the vertical axis of the head at a
// three-quarter view. Retain depth testing and taper the shift on the back.
#[derive(Clone, Copy, Default)]
struct Profile {
    right: Vec2,
    left: Vec2,
    side: f32,
    mouth: Vec2,
}
impl Profile {
    fn new(part: &Part, basis: Mat3) -> Self {
        let angle = part.face.as_ref().map_or(0., |face| face.profile_turn);
        let side = basis.x_axis.normalize_or_zero().z;
        let turn = angle.to_radians() * side.powi(3);
        let far = turn * (1. - side * side) * 0.7;
        Self {
            // Only turn the near eye around the cheek. The far eye should
            // disappear naturally behind the muzzle in a side view.
            right: Vec2::from_angle(turn.max(far)),
            left: Vec2::from_angle(turn.min(far)),
            side: turn.abs(),
            mouth: Vec2::from_angle(turn * 0.82),
        }
    }
}

fn cover(part: &Part, local: Vec3, ink: Rgb, e: &motion::Expression, profile: Profile) -> Rgb {
    if let Some(patch) = &part.patch
        && local.z > 0.
    {
        let uv = (local.truncate() - Vec2::from(patch.at)) / Vec2::from(patch.radius);
        if uv.length_squared() < 1. {
            return patch.color;
        }
    }
    if let Some(face) = &part.face {
        let horizontal = vec2(local.x, -local.z);
        // Each eye lives on its own forward hemisphere. A stylized eye
        // may legitimately straddle the widest point in a side view.
        let right = if horizontal.perp_dot(profile.right) > 0. {
            horizontal.dot(profile.right)
        } else {
            f32::NEG_INFINITY
        };
        let left = if horizontal.perp_dot(profile.left) > 0. {
            -horizontal.dot(profile.left)
        } else {
            f32::NEG_INFINITY
        };
        let eye = vec2(right.max(left), local.y) - Vec2::from(face.eye);
        let eyelid = vec2(
            face.eye_radius + (1. - e.eyes) * 2.35,
            0.62 + e.eyes * face.eye_radius,
        );
        if (eye / eyelid).length_squared() < 1. {
            if face.glint && e.eyes > 0.3 {
                let glint = ((e.eyes - 0.3) / 0.7).min(1.);
                let light = (eye / eyelid - vec2(-0.11, 0.38)) / (vec2(0.54, 0.25) * glint);
                if light.length_squared() < 1. {
                    return [255, 254, 249];
                }
            }
            if !face.glint && e.tongue > 0.5 && (eye - vec2(0.45, 0.85)).length() < 0.65 {
                return [255, 254, 239];
            }
            return ink;
        }
        if local.z <= 0. || horizontal.perp_dot(profile.mouth) <= 0. {
            return part.color;
        }
        let x = horizontal.dot(profile.mouth) / (face.mouth[0] * (1. + profile.side * 0.52));
        if let Some(lip) = face.lip_color
            && e.grin == 0.
            && x.abs() <= 1.
        {
            // Shallow open mouth with short, slightly upturned corners.
            let y = local.y - face.mouth[1];
            let center = (1. - x.abs() / 0.49).max(0.);
            let upper = (2.2 - 1.35 * profile.side) * center + 0.35 * x.powi(4);
            let lower = -(1.9 + e.tongue * 3.4) * center * (2. - center);
            return if y > upper + 0.62 || y < lower - 0.62 {
                part.color
            } else if y > upper - 0.62 || y < lower + 0.62 {
                ink
            } else {
                lip
            };
        }
        let y = local.y - face.mouth[1] - e.tongue * 1.2 * (x * 4.).cos();
        let curve = (1. - x * x).max(0.);
        let bottom = -(7.6 * e.grin + 2.7 * e.tongue) * curve;
        if x.abs() <= 1. && y <= 0.74 && y >= bottom - 0.74 {
            if y > -0.65 || y < bottom + 0.65 {
                return ink;
            }
            if e.grin > 0. {
                return if (x * 2.5).rem_euclid(1.) < 0.15 {
                    ink
                } else {
                    [255, 250, 237]
                };
            }
            return [233, 136, 120];
        }
    }
    part.color
}

pub(super) struct Surface {
    samples: Vec<Sample>,
    meshes: Vec<Mesh>,
    joints: Vec<Affine3A>,
    positions: Vec<Vec3>,
    light: Vec<f32>,
}

impl Surface {
    pub(super) fn new(model: &CelModel) -> Self {
        Self {
            samples: vec![
                Sample {
                    z: EMPTY,
                    part: 0,
                    rgb: [0; 3]
                };
                SIDE * SIDE
            ],
            meshes: model.parts.iter().map(Mesh::build).collect(),
            joints: Vec::with_capacity(model.parts.len()),
            positions: Vec::with_capacity(SEG * 34),
            light: Vec::with_capacity(SEG * 34),
        }
    }

    pub(super) fn draw(
        &mut self,
        model: &CelModel,
        s: &RenderState,
        output: &mut tiny_skia::Pixmap,
        bgra: bool,
    ) -> Frame {
        let expression = motion::pose(model, s, &mut self.joints);
        self.samples.fill(Sample {
            z: EMPTY,
            part: 0,
            rgb: [0; 3],
        });
        // X points right, Y up, Z toward the camera. Screen Y points down.
        let camera = Mat3::from_rotation_x(model.elevation.to_radians());
        let origin = vec3(SIDE as f32 * 0.5, GROUND_Y * SCALE, 0.);
        let mut min = Vec2::splat(SIDE as f32);
        let mut max = Vec2::ZERO;
        for (idx, ((part, mesh), joint)) in model
            .parts
            .iter()
            .zip(&self.meshes)
            .zip(&self.joints)
            .enumerate()
        {
            if joint.matrix3.x_axis == glam::Vec3A::ZERO {
                continue;
            }
            self.positions.clear();
            self.light.clear();
            let basis = Mat3::from(joint.matrix3);
            let profile = Profile::new(part, basis);
            let x = basis.x_axis;
            let y = basis.y_axis;
            let z = basis.z_axis;
            let normals = camera * Mat3::from_cols(y.cross(z), z.cross(x), x.cross(y));
            for (point, normal) in mesh.points.iter().zip(&mesh.normals) {
                self.light.push(
                    (normals * *normal)
                        .normalize_or_zero()
                        .dot(vec3(-0.45, 0.75, 0.48)),
                );
                let p = camera * joint.transform_point3(*point + Vec3::from(part.offset));
                let projected = origin + p * vec3(SCALE, -SCALE, 1.);
                self.positions.push(projected);
                min = min.min(projected.truncate());
                max = max.max(projected.truncate());
            }
            for &[i, j, k] in &mesh.triangles {
                let a = self.positions[i];
                let b = self.positions[j];
                let c = self.positions[k];
                let ab = (b - a).truncate();
                let ac = (c - a).truncate();
                let area = ab.perp_dot(ac);
                if area >= -0.0001 {
                    continue;
                }
                let lo = a.min(b).min(c).max(Vec3::ZERO);
                let hi = a.max(b).max(c).ceil().min(Vec3::splat(SIDE as f32));
                let ab = ab / area;
                let ac = ac / area;
                for y in lo.y as usize..hi.y as usize {
                    for x in lo.x as usize..hi.x as usize {
                        let delta = vec2(x as f32 + 0.5, y as f32 + 0.5) - a.truncate();
                        let v = delta.perp_dot(ac);
                        let w = ab.perp_dot(delta);
                        let u = 1. - v - w;
                        if u < 0. || v < 0. || w < 0. {
                            continue;
                        }
                        let z = u * a.z + v * b.z + w * c.z;
                        let sample = &mut self.samples[y * SIDE + x];
                        if sample.z >= z {
                            continue;
                        }
                        let lambert = self.light[i] * u + self.light[j] * v + self.light[k] * w;
                        let brightness = if lambert < 0.02 {
                            1. - model.shade
                        } else if lambert > 0.82 {
                            1. + 0.21 * model.shade
                        } else {
                            1.
                        };
                        let base = if part.face.is_some() || part.patch.is_some() {
                            let local =
                                mesh.points[i] * u + mesh.points[j] * v + mesh.points[k] * w;
                            cover(part, local, model.ink, &expression, profile)
                        } else {
                            part.color
                        };
                        *sample = Sample {
                            z,
                            part: idx as u8,
                            rgb: base.map(|b| (b as f32 * brightness).round() as u8),
                        };
                    }
                }
            }
        }
        if let Some((q, phase)) = expression.question {
            let idx = model.parts.iter().position(|p| p.id == q.part).unwrap();
            let joint = camera * Vec3::from(self.joints[idx].translation);
            let base =
                origin.truncate() + (joint.truncate() + Vec2::from(q.offset)) * vec2(SCALE, -SCALE);
            let (start, end) = question::draw(&mut self.samples, base, phase, q.color, model.ink);
            min = min.min(start);
            max = max.max(end);
        }
        output.data_mut().fill(0);
        let lo = (min * 0.5).floor().max(Vec2::ZERO);
        let hi = (max * 0.5).ceil().min(Vec2::splat((SIDE / 2) as f32));
        let mut first = [SIDE / 2; 2];
        let mut end = [0; 2];
        let r = (model.outline * SCALE).round() as usize;
        let d = (r as f32 * 0.707).round() as usize;
        let taps = [r, r * SIDE, d * SIDE + d, d * SIDE - d];
        let pixels = output.data_mut().as_chunks_mut::<4>().0;
        for y in lo.y as usize..hi.y as usize {
            for x in lo.x as usize..hi.x as usize {
                let mut color = [0u16; 3];
                let mut count = 0;
                for offset in [0, 1, SIDE, SIDE + 1] {
                    let i = (y * SIDE + x) * 2 + offset;
                    let a = self.samples[i];
                    if a.z == EMPTY {
                        continue;
                    }
                    // An outline belongs on the nearer silhouette only.
                    let discontinuity =
                        |b: Sample| a.z - b.z > if a.part != b.part { 2.6 } else { 10. };
                    let edge = x * 2 < r
                        || y * 2 < r
                        || (x + 1) * 2 + r > SIDE
                        || (y + 1) * 2 + r > SIDE
                        || taps.iter().any(|&t| {
                            discontinuity(self.samples[i + t]) || discontinuity(self.samples[i - t])
                        });
                    let rgb = if edge && a.part != question::FOREGROUND {
                        model.parts[a.part as usize].ink.unwrap_or(model.ink)
                    } else {
                        a.rgb
                    };
                    for c in 0..3 {
                        color[c] += rgb[c] as u16;
                    }
                    count += 1;
                }
                if count == 0 {
                    continue;
                }
                first[0] = first[0].min(x);
                first[1] = first[1].min(y);
                end[0] = end[0].max(x + 1);
                end[1] = end[1].max(y + 1);
                let [r, g, b] = color.map(|v| (v / if bgra { 4 } else { count }) as u8);
                let alpha = ((count * 255 + 2) / 4) as u8;
                pixels[y * SIDE / 2 + x] = if bgra {
                    [b, g, r, alpha]
                } else {
                    [r, g, b, alpha]
                };
            }
        }
        if end[0] == 0 {
            first = [0; 2]
        }
        Frame::Rig { first, end }
    }
}
