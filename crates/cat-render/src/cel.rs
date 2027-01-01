//! Data-only, jointed 3D skins. Both rendering backends consume the same
//! orthographic depth buffer and ink pass, including on a CPU-only desktop.
use cat_core::{Behavior, RenderState};
use glam::{Affine3A, Mat3, Vec3, vec3};
use serde::Deserialize;
use std::{collections::HashMap, io::Read, path::Path};

use crate::{footprints::FootContact, rig::RIG_TEX_SIZE, safe_area::Frame};

mod motion;
mod raster;

const MAX_BYTES: usize = 512 * 1024;
type Rgb = [u8; 3];

/// Only the checked loaders can construct this type. A raw model has not
/// resolved its parents or verified that its geometry can be triangulated.
#[derive(Clone, Debug)]
pub struct CelModel {
    pub behavior: Option<Behavior>,
    clips: HashMap<String, Clip>,
    parts: Vec<Part>,
    elevation: f32,
    ink: Rgb,
    outline: f32,
    shade: f32,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ModelFile {
    behavior: Option<Behavior>,
    #[serde(default)]
    clips: HashMap<String, Clip>,
    parts: Vec<Part>,
    #[serde(default = "elevation")]
    elevation: f32,
    #[serde(default = "ink")]
    ink: Rgb,
    #[serde(default = "outline")]
    outline: f32,
    #[serde(default = "shade")]
    shade: f32,
}

fn elevation() -> f32 {
    12.
}
fn ink() -> Rgb {
    [39, 31, 29]
}
fn outline() -> f32 {
    1.5
}
fn shade() -> f32 {
    0.10
}
fn color() -> Rgb {
    [181, 161, 143]
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Part {
    id: String,
    parent: Option<String>,
    #[serde(skip)]
    parent_index: Option<usize>,
    #[serde(default)]
    joint: Joint,
    #[serde(default)]
    footprints: bool,
    #[serde(default)]
    footprint_dust: bool,
    #[serde(default)]
    at: [f32; 3],
    #[serde(default)]
    rotation: [f32; 3],
    #[serde(default)]
    offset: [f32; 3],
    #[serde(default = "color")]
    color: Rgb,
    ink: Option<Rgb>,
    drift: Option<Drift>,
    radius: Option<[f32; 3]>,
    #[serde(default)]
    rings: Vec<[f32; 5]>,
    rest_pose: Option<[f32; 6]>,
    reveal: Option<Reveal>,
    face: Option<Face>,
    patch: Option<Patch>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Drift {
    amplitude: [f32; 3],
    anchor: Option<[f32; 3]>,
    seconds: f32,
    #[serde(default)]
    phase: f32,
}

/// A prop scales from zero at its own pivot and carries its children with it.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Reveal {
    clip: String,
    #[serde(default)]
    also: Vec<String>,
    timing: [f32; 4],
}

fn window([a, b, c, d]: [f32; 4]) -> bool {
    0. <= a && a < b && b <= c && c < d && d <= 1.
}

fn curve(keys: &[[f32; 2]]) -> bool {
    keys.len() <= 64
        && keys.iter().flatten().all(|v| (0.0..=1.).contains(v))
        && keys.windows(2).all(|w| w[0][0] < w[1][0])
}

#[derive(Clone, Copy, Debug, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
enum Joint {
    #[default]
    Fixed,
    Body,
    Head,
    LeftArm,
    RightArm,
    LeftLeg,
    RightLeg,
    Tail,
    LeftEar,
    RightEar,
    Crest,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Face {
    eye: [f32; 2],
    eye_radius: f32,
    mouth: [f32; 2],
    #[serde(default)]
    glint: bool,
    #[serde(default)]
    profile_turn: f32,
    lip_color: Option<Rgb>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Patch {
    at: [f32; 2],
    radius: [f32; 2],
    color: Rgb,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Clip {
    seconds: f32,
    #[serde(default = "normal_tempo")]
    tempo: f32,
    #[serde(default)]
    looping: bool,
    #[serde(default)]
    eyelids: Vec<[f32; 2]>,
    #[serde(default)]
    settle: Vec<[f32; 2]>,
    #[serde(default)]
    hold: HashMap<String, [f32; 4]>,
    question: Option<Question>,
    #[serde(default)]
    tracks: HashMap<String, Vec<[f32; 7]>>,
    spin: Option<Spin>,
}

/// A camera-facing reaction pinned to the projection of a joint.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Question {
    part: String,
    offset: [f32; 2],
    color: Rgb,
}

/// Complete revolutions stay continuous across the ±180° track limit.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Spin {
    part: String,
    turns: i8,
    timing: [f32; 2],
}

fn normal_tempo() -> f32 {
    1.0
}

fn bounded(values: &[f32]) -> bool {
    values.iter().all(|v| (-180.0..=180.).contains(v))
}
fn radius(r: &[f32]) -> bool {
    r.iter().all(|v| (0.05..=120.).contains(v))
}
fn name_ok(name: &str) -> bool {
    !name.trim().is_empty() && name.len() <= 128
}

impl CelModel {
    pub fn footprints(&self) -> bool {
        self.parts.iter().any(|p| p.footprints)
    }

    pub fn has_clip(&self, name: &str) -> bool {
        self.clips.contains_key(name) || motion::builtin(name)
    }

    pub fn load(path: &Path) -> Result<Self, String> {
        let mut data = String::new();
        std::fs::File::open(path)
            .and_then(|f| f.take(MAX_BYTES as u64 + 1).read_to_string(&mut data))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Self::from_json_str(&data)
    }

    pub fn from_json_str(data: &str) -> Result<Self, String> {
        if data.len() > MAX_BYTES {
            return Err("model.json exceeds 512 KiB".into());
        }
        let mut model: ModelFile =
            serde_json::from_str(data).map_err(|e| format!("model.json: {e}"))?;
        if !(1..=64).contains(&model.parts.len())
            || !(0.0..=45.).contains(&model.elevation)
            || !(0.5..=3.).contains(&model.outline)
            || !(0.0..=0.5).contains(&model.shade)
        {
            return Err("invalid part count, elevation, outline or shade".into());
        }
        let mut ids = HashMap::new();
        for (idx, p) in model.parts.iter_mut().enumerate() {
            if let Some(parent) = &p.parent {
                p.parent_index = Some(
                    *ids.get(parent)
                        .ok_or_else(|| format!("{}: missing or forward parent {parent}", p.id))?,
                );
            }
            let geometry = match p.radius {
                Some(r) => p.rings.is_empty() && radius(&r),
                None => {
                    (2..=32).contains(&p.rings.len())
                        && p.rings.iter().all(|v| bounded(v) && radius(&v[1..=2]))
                        && p.rings.windows(2).all(|v| v[0][0] < v[1][0])
                }
            };
            if !geometry
                || (p.footprint_dust && !p.footprints)
                || (p.footprints && !matches!(p.joint, Joint::Body))
                || !name_ok(&p.id)
                || ids.insert(p.id.clone(), idx).is_some()
                || !bounded(&p.at)
                || !bounded(&p.rotation)
                || !bounded(&p.offset)
                || p.drift.as_ref().is_some_and(|d| {
                    !bounded(&d.amplitude)
                        || d.anchor.is_some_and(|v| p.parent.is_some() || !bounded(&v))
                        || !(0.1..=60.).contains(&d.seconds)
                        || !(0.0..=1.).contains(&d.phase)
                })
                || p.rest_pose.is_some_and(|v| !bounded(&v))
                || p.reveal.as_ref().is_some_and(|reveal| {
                    !model.clips.contains_key(&reveal.clip)
                        || reveal.also.iter().any(|c| !model.clips.contains_key(c))
                        || !window(reveal.timing)
                })
                || !p
                    .patch
                    .as_ref()
                    .is_none_or(|x| bounded(&x.at) && radius(&x.radius))
                || !p.face.as_ref().is_none_or(|x| {
                    bounded(&x.eye)
                        && bounded(&x.mouth)
                        && (0.0..=60.).contains(&x.profile_turn)
                        && x.eye[0] > 0.
                        && x.mouth[0] > 0.
                        && (0.1..=16.).contains(&x.eye_radius)
                })
            {
                return Err(format!("invalid or duplicate model part {}", p.id));
            }
        }
        for (name, c) in &model.clips {
            if !name_ok(name)
                || !(0.01..=60.).contains(&c.seconds)
                || !(0.1..=3.).contains(&c.tempo)
                || (c.tracks.is_empty()
                    && c.eyelids.is_empty()
                    && c.settle.is_empty()
                    && c.hold.is_empty()
                    && c.question.is_none()
                    && c.spin.is_none()
                    && !motion::builtin(name))
                || c.spin.as_ref().is_some_and(|s| {
                    let [a, b] = s.timing;
                    !ids.contains_key(&s.part)
                        || !(1..=8).contains(&s.turns.unsigned_abs())
                        || !(0. <= a && a < b && b <= 1.)
                })
                || !curve(&c.eyelids)
                || !curve(&c.settle)
                || c.question
                    .as_ref()
                    .is_some_and(|q| !ids.contains_key(&q.part) || !bounded(&q.offset))
                || c.hold.iter().any(|(part, &timing)| {
                    !window(timing)
                        || ids.get(part).is_none_or(|&i| {
                            model.parts[i]
                                .drift
                                .as_ref()
                                .and_then(|d| d.anchor)
                                .is_none()
                        })
                })
            {
                return Err(format!("invalid clip {name}"));
            }
            for (id, keys) in &c.tracks {
                if !ids.contains_key(id)
                    || !(1..=64).contains(&keys.len())
                    || !keys
                        .iter()
                        .all(|k| (0.0..=1.).contains(&k[0]) && bounded(&k[1..]))
                    || !keys.windows(2).all(|v| v[0][0] < v[1][0])
                {
                    return Err(format!("invalid track {name}/{id}"));
                }
            }
        }
        let model = Self {
            behavior: model.behavior,
            clips: model.clips,
            parts: model.parts,
            elevation: model.elevation,
            ink: model.ink,
            outline: model.outline,
            shade: model.shade,
        };
        if let Some(b) = &model.behavior {
            b.validate_clips(|name| model.has_clip(name))?;
        }
        Ok(model)
    }
}

fn angles(degrees: Vec3) -> Mat3 {
    let v = degrees * std::f32::consts::PI / 180.;
    Mat3::from_rotation_y(v.y) * Mat3::from_rotation_x(v.x) * Mat3::from_rotation_z(v.z)
}

pub struct CelRig {
    model: CelModel,
    surface: raster::Surface,
    output: tiny_skia::Pixmap,
}

impl CelRig {
    pub fn footprints(&self) -> bool {
        self.model.footprints()
    }

    /// Project the sole at the exact landing phase, even if the last frame
    /// skipped over the contact. Only evaluate joints, no texture redraw.
    /// Values are relative to the ground anchor, in unscaled logical points.
    pub(crate) fn foot_contact(
        &self,
        left: bool,
        phase: f32,
        state: &RenderState,
    ) -> Option<FootContact> {
        let i = self.model.parts.iter().position(|p| {
            matches!(
                (left, p.joint),
                (true, Joint::LeftLeg) | (false, Joint::RightLeg)
            )
        })?;
        let part = &self.model.parts[i];
        // Use the planted sole, not the wide ankle or the tiny rounded cap.
        // A round foot sinks by 10% of its height (radius sqrt(1 - 0.8²)).
        // Sculpted feet already have flat soles, so sample just above the cap.
        let (bottom, width, depth) = if let Some([x, y, z]) = part.radius {
            (-Vec3::Y * y, 0.6 * x, 0.6 * z)
        } else {
            let rings = &part.rings;
            let floor = rings[0][0];
            let y = floor + (rings.last()?[0] - floor) / 32.;
            let k = rings
                .partition_point(|r| r[0] < y)
                .clamp(1, rings.len() - 1);
            let (a, b) = (rings[k - 1], rings[k]);
            let t = (y - a[0]) / (b[0] - a[0]);
            let at = |j: usize| a[j] + (b[j] - a[j]) * t;
            (vec3(at(3), floor, at(4)), at(1), at(2))
        };
        let mut joints = Vec::with_capacity(self.model.parts.len());
        motion::pose(
            &self.model,
            &RenderState {
                gait_phase: phase,
                ..*state
            },
            &mut joints,
        );
        let joint = joints.get(i)?;
        let point = joint.transform_point3(bottom + Vec3::from(part.offset));
        let screen = Mat3::from_rotation_x(self.model.elevation.to_radians()) * point;
        // The pit stays on the walking plane when the foot pitches. Project
        // the two axes of its ellipse after heading and inherited scale.
        let u = joint.matrix3.x_axis * width;
        let v = joint.matrix3.z_axis * depth;
        let size = [
            2. * u.x.hypot(v.x),
            2. * u.z.hypot(v.z) * cat_core::ELEV_SIN,
        ];
        size.iter().all(|d| *d > 0.).then_some(FootContact {
            center: [screen.x, -screen.y],
            dust: self.model.parts.iter().any(|p| p.footprint_dust),
            size,
        })
    }

    pub fn new(model: CelModel) -> Self {
        Self {
            surface: raster::Surface::new(&model),
            model,
            output: tiny_skia::Pixmap::new(RIG_TEX_SIZE, RIG_TEX_SIZE).expect("cel texture"),
        }
    }
    pub fn render_frame(&mut self, s: &RenderState) -> &[u8] {
        self.render(s, false).0
    }
    pub(crate) fn render(&mut self, s: &RenderState, bgra: bool) -> (&[u8], Frame) {
        let frame = self.surface.draw(&self.model, s, &mut self.output, bgra);
        (self.output.data(), frame)
    }

    #[cfg(any(target_os = "windows", test))]
    pub(crate) fn rendered_image(&self) -> tiny_skia::PixmapRef<'_> {
        self.output.as_ref()
    }
}
