use super::*;
use cat_core::CatAction;
use std::f32::consts::{FRAC_PI_2, PI, TAU};

pub(super) fn builtin(name: &str) -> bool {
    matches!(
        name,
        "idle"
            | "walk"
            | "run"
            | "probe"
            | "backstep"
            | "rest"
            | "sit"
            | "sleep"
            | "wake"
            | "grin"
            | "dance"
            | "blink"
            | "bristle"
            | "click_left"
            | "click_right"
            | "click_middle"
            | "stretch"
            | "shake"
            | "scroll_up"
            | "scroll_down"
            | "loading"
            | "meow"
    )
}

pub(super) struct Expression<'a> {
    pub grin: f32,
    pub tongue: f32,
    pub eyes: f32,
    pub question: Option<(&'a Question, f32)>,
}

fn ramp(v: f32) -> f32 {
    let t = v.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn envelope([a, b, c, d]: [f32; 4], phase: f32) -> f32 {
    ramp((phase - a) / (b - a)) * ramp((d - phase) / (d - c))
}

fn sample(keys: &[[f32; 2]], phase: f32) -> f32 {
    let ([_, a], [_, b], t) = between(keys, phase);
    a + (b - a) * t
}

// An island crossing from one side to the other travels around the torso.
// Interpolate the horizontal radius and the shortest angle independently,
// preserving the exact joint position at both ends of the hand-off.
fn around_body(from: Vec3, to: Vec3, t: f32) -> Vec3 {
    let a = from.x.hypot(from.z);
    let b = to.x.hypot(to.z);
    if t <= 0. || t >= 1. || a.min(b) < 0.01 {
        return from.lerp(to, t);
    }
    let start = from.x.atan2(from.z);
    let turn = (to.x.atan2(to.z) - start + PI).rem_euclid(TAU) - PI;
    let (x, z) = (start + t * turn).sin_cos();
    let r = a + (b - a) * t;
    vec3(x * r, from.y + (to.y - from.y) * t, z * r)
}

fn between<const N: usize>(keys: &[[f32; N]], phase: f32) -> ([f32; N], [f32; N], f32) {
    let k = keys.partition_point(|k| k[0] < phase);
    let a = keys[k.saturating_sub(1)];
    let b = keys[k.min(keys.len() - 1)];
    let t = ramp((phase - a[0]) / (b[0] - a[0]).max(1e-6));
    (a, b, t)
}

fn track(keys: &[[f32; 7]], phase: f32) -> (Vec3, Vec3) {
    let (a, b, t) = between(keys, phase);
    let xyz = |v: [f32; 7], i: usize| vec3(v[i], v[i + 1], v[i + 2]);
    (xyz(a, 1).lerp(xyz(b, 1), t), xyz(a, 4).lerp(xyz(b, 4), t))
}

pub(super) fn pose<'a>(
    model: &'a CelModel,
    s: &RenderState,
    transforms: &mut Vec<Affine3A>,
) -> Expression<'a> {
    use CatAction::*;
    let reaction = s
        .preview
        .as_ref()
        .map(|p| (p.name(), p.elapsed))
        .or_else(|| {
            s.reaction
                .and_then(|r| Some((model.behavior.as_ref()?.clip(r)?, r.elapsed)))
        });
    let (name, time) = reaction.unwrap_or_else(|| {
        let key = match s.action {
            Walk if s.retreat_progress == Some(0.) => "probe",
            Walk if s.retreat_progress.is_some() => "backstep",
            Walk => "walk",
            Run => "run",
            Sit => "sit",
            Sleep => "sleep",
            WakeUp => "wake",
            Roll if s.roll_direction > 0. => "scroll_down",
            _ => s.action.anim_key(s.direction),
        };
        (key, s.anim_time)
    });
    // Tempo affects built-in cycles only. Authored tracks and their durations
    // use seconds, while live footsteps stay phase-locked to the ground.
    let custom = model.clips.get(name);
    let elapsed = time;
    let time = elapsed * custom.map_or(1., |c| c.tempo);
    let progress = if reaction.is_some() {
        (time / 2.8).min(1.)
    } else {
        s.action_progress
    };
    let breath = (s.total_time * 2.3).sin();
    // Input reactions change the upper body, but must not replace a live
    // ground stride with their own clock (including between chained clips).
    let live = s.preview.is_none() && matches!(s.gait, Walk | Run);
    let gait = if !live {
        name
    } else if s.retreat_progress.is_some() {
        "backstep"
    } else if s.gait == Run {
        "run"
    } else {
        "walk"
    };
    let stride = match gait {
        _ if live => s.gait_phase,
        "walk" | "backstep" => time * TAU * 1.8,
        "run" => time * TAU * 3.,
        _ => 0.,
    };
    let run = gait == "run";
    let retreat = gait == "backstep";
    let probe = if live || reaction.is_none() {
        s.retreat_probe
    } else if name == "probe" {
        (time / 0.24).min(1.)
    } else {
        0.
    };
    let moving = if matches!(gait, "walk" | "backstep" | "run") {
        if let Some(p) = s.retreat_progress.filter(|_| live) {
            ramp(p / 0.10) * ramp((1. - p) / 0.10)
        } else if live {
            1.
        } else {
            ramp(time / 0.08)
        }
    } else {
        0.
    };
    let step = stride.sin() * moving;
    let bob = stride.cos().abs()
        * moving
        * if run {
            5.4
        } else if retreat {
            1.2
        } else {
            2.5
        };
    let dance = name == "dance";
    let wave = if dance { (time * TAU).sin() } else { 0. };
    let startle = if matches!(name, "bristle" | "shake") {
        ramp(time / 0.23) * (1. - ramp((time - 0.77) / 0.23))
    } else {
        0.
    };
    let sit = match name {
        "sit" => ramp(time / 0.25),
        "rest" | "sleep" => 1.,
        "wake" => 1. - ramp(progress / 0.2),
        _ => 0.,
    };
    let interrupted = s
        .wake_from_lie_down
        .filter(|_| name == "wake" && reaction.is_none());
    let rest_clip = model.clips.get("rest");
    let nap = match name {
        "rest" => ramp(time / 0.75),
        "sleep" => 1.,
        "wake" => {
            let from =
                interrupted.map_or(1., |t| ramp(t * rest_clip.map_or(1., |c| c.tempo) / 0.75));
            from * (1. - ramp(progress / 0.2))
        }
        _ => 0.,
    };
    let strike = (PI * ramp(time / 0.35)).sin().max(0.);
    let grin = if name == "grin" {
        ramp(time / 0.12) * (1. - ramp((time - 0.82) / 0.16))
    } else {
        0.
    };
    let tongue = if dance || name == "stretch" || name == "meow" {
        1.
    } else {
        startle
    };
    let blink = if name == "blink" {
        (time * TAU).sin().max(0.).sqrt()
    } else {
        (1. - ((s.total_time + 0.3) % 4.1 - 2.05).abs() * 11.).clamp(0., 1.)
    };
    let phase = custom.map_or(0., |c| {
        let p = elapsed / c.seconds;
        if c.looping { p.fract() } else { p.min(1.) }
    });
    let mut open = if let Some(c) = custom.filter(|c| !c.eyelids.is_empty()) {
        sample(&c.eyelids, phase)
    } else {
        (1. - blink) * (1. - nap)
    };
    let hover = if name == "click_middle" {
        9. * strike
    } else {
        0.
    };
    let spin = if name == "loading" { time * TAU } else { 0. };
    let roll = if matches!(name, "scroll_up" | "scroll_down") {
        if reaction.is_some() {
            time * TAU * if name == "scroll_down" { 1. } else { -1. }
        } else {
            s.roll_angle
        }
    } else {
        0.
    };
    let facing = Mat3::from_rotation_y(FRAC_PI_2 - s.yaw + spin);
    let bank = Mat3::from_rotation_z(roll);
    let pivot = Vec3::Y * 57.;
    let root = Affine3A::from_mat3_translation(
        facing * bank,
        facing * (pivot - bank * pivot) + Vec3::Y * (hover + s.lift * 0.5),
    );
    transforms.clear();
    let authored = custom.filter(|c| !c.settle.is_empty());
    let mut settled = authored.map_or(0.24 * sit + 0.76 * nap, |c| sample(&c.settle, phase));
    let waking = interrupted.zip(rest_clip).map(|(time, c)| {
        let t = (time / c.seconds).min(1.);
        let weight = if authored.is_some() { settled } else { sit };
        if !c.settle.is_empty() {
            settled *= sample(&c.settle, t);
        }
        if !c.eyelids.is_empty() && authored.is_some() {
            open += (1. - open) * sample(&c.eyelids, t);
        }
        (c, t, weight)
    });
    let eyes = open * s.eye_open;
    let base = (live && gait != name)
        .then(|| model.clips.get(gait))
        .flatten();
    for p in &model.parts {
        let parent = p.parent_index.map_or(root, |i| transforms[i]);
        let mut xyz = Vec3::from(p.at);
        let mut rot = Vec3::from(p.rotation);
        let mut scale = Vec3::ONE;
        let sign = if matches!(p.joint, Joint::LeftArm | Joint::LeftLeg | Joint::LeftEar) {
            1.
        } else {
            -1.
        };
        // An explicit resting transform replaces the default compression.
        // Blend along the same route for sitting, lying down and waking up.
        let keys = custom.and_then(|c| c.tracks.get(&p.id));
        let revolution = custom
            .and_then(|c| c.spin.as_ref())
            .filter(|a| a.part == p.id);
        let keyed = if keys.is_some() {
            ramp(phase / 0.18) * ramp((1. - phase) / 0.18)
        } else {
            0.
        };
        let (sit, nap) = if let Some([x, y, z, rx, ry, rz]) = p.rest_pose {
            xyz += vec3(x, y, z) * settled;
            rot += vec3(rx, ry, rz) * settled;
            (0., 0.)
        } else {
            (sit, nap)
        };
        match p.joint {
            Joint::Body => {
                xyz.y +=
                    bob + 0.52 * breath + wave.abs() * 4. + startle * 6. - sit * 7. - nap * 14.;
                scale.y += 0.009 * breath - 0.42 * nap;
                scale.x += 0.16 * nap;
                rot.x += if run { 11. } else { 0. } + 5. * probe + 8. * nap - 3. * startle;
                rot.z += step * 2.7 + wave * 12. + s.bank_roll.to_degrees() * 0.28;
            }
            Joint::Head => {
                rot.y += s.head_yaw.to_degrees() * 0.7;
                scale.y += 0.58 * nap;
                rot.x += s.body_pitch.to_degrees() * 0.48 + 4. * nap - 5. * probe - 5. * startle;
                rot.z += -2. * breath - 6. * wave;
                if name == "shake" {
                    rot.y += (time * 29.).sin() * 12.
                }
            }
            Joint::LeftArm | Joint::RightArm => {
                let tap = name == "click_middle"
                    || (name == "click_left" && sign > 0.)
                    || (name == "click_right" && sign < 0.);
                let swing = step * sign * if run { 48. } else { 18. };
                rot.x += swing * (1. - keyed) - if tap { 95. * strike } else { 0. };
                rot.z += sign
                    * (12. * probe
                        + startle * 3.
                        + if dance {
                            76. + 35. * wave * sign
                        } else if name == "stretch" {
                            128. + 7. * (time * 12.).sin()
                        } else {
                            0.
                        });
                rot.x -= if dance { 28. } else { 0. };
            }
            Joint::LeftLeg | Joint::RightLeg => {
                let lift = (stride.cos() * sign).max(0.).powi(2) * moving;
                // Mirror the controller's 40/100/32-unit gait cycles. The
                // planted sole travels backwards at constant speed against
                // the body. A running foot lifts early for the flight phase.
                let planted = stride.cos() * sign <= 0.;
                let advance = if planted {
                    stride.sin().asin() / FRAC_PI_2
                } else {
                    stride.sin()
                };
                let reach = cat_core::MODEL_SCALE
                    * if run {
                        20.
                    } else if retreat {
                        8.
                    } else {
                        10.
                    };
                let length = if live {
                    s.stride_scale.clamp(1., if run { 1.15 } else { 1.5 })
                } else {
                    1.
                };
                xyz.z += advance * moving * sign * reach * length + sit * 8.;
                xyz.y += lift * if run { 12. } else { 7. } + sit * 6.;
                rot.x -= step * sign * if run { 20. } else { 12. * lift };
                if sign > 0. {
                    xyz.z -= probe * 8.;
                    xyz.y += (probe * PI).sin() * 5.;
                }
                let kick = (wave * sign).max(0.);
                rot.x -= kick * 52. + sit * 28.;
                xyz.y += kick * 11.;
            }
            Joint::LeftEar | Joint::RightEar => {
                rot.z -= sign * (nap * 26. + probe * 9. - startle * 8.);
            }
            Joint::Tail => {
                rot.y += 12. * breath + 16. * step + 22. * s.tail_sway;
                rot.x += 5. * breath + 32. * startle;
            }
            Joint::Crest => scale.y = startle,
            Joint::Fixed => {}
        }
        if let Some(keys) = base.and_then(|c| c.tracks.get(&p.id)) {
            let (move_by, rotate_by) = track(keys, stride.rem_euclid(TAU) / TAU);
            xyz += move_by;
            rot += rotate_by;
        }
        if let Some(keys) = keys {
            let (move_by, rotate_by) = track(keys, phase);
            xyz += move_by;
            rot += rotate_by;
        }
        // Unwind the part of the embrace already reached if the user scrolls
        // midway through lying down. Don't jump ahead to the sleeping pose.
        if let Some((c, rest_phase, weight)) = waking
            && let Some(track_keys) = c.tracks.get(&p.id)
        {
            let (move_by, rotate_by) = track(track_keys, rest_phase);
            xyz += move_by * weight;
            rot += rotate_by * weight;
        }
        if let Some(d) = &p.drift {
            // Free props can hover in clear space around the silhouette.
            // Blend to their actual 3D joints when the character reaches out.
            let (y, x) = (TAU * (s.total_time / d.seconds + d.phase)).sin_cos();
            let offset = Vec3::from(d.amplitude) * vec3(x, y, -x);
            if let Some(anchor) = d.anchor {
                let held = if keys.is_some() && !matches!(name, "rest" | "sleep" | "wake") {
                    if let Some(a) = revolution {
                        let [start, end] = a.timing;
                        ramp(phase / start.max(0.01)) * ramp((end - phase) / (end - start))
                    } else {
                        ramp(phase / 0.36) * ramp((1. - phase) / 0.36)
                    }
                } else {
                    0.
                };
                let free = facing.transpose() * (Vec3::from(anchor) + offset);
                xyz = if let Some(&window) = custom.and_then(|c| c.hold.get(&p.id)) {
                    around_body(free, xyz, envelope(window, phase))
                } else {
                    free.lerp(xyz, settled.max(held))
                };
            } else {
                xyz += offset * ((1. - settled) * (1. - keyed));
            }
        }
        if let Some(spin) = revolution {
            let [start, end] = spin.timing;
            let t = ((phase - start) / (end - start)).clamp(0., 1.);
            // Brief acceleration at contact, then coast to a stop. Both end
            // velocities are zero, so a subsequent swipe can start anywhere.
            rot.y += 360. * f32::from(spin.turns) * t * t * (6. - 8. * t + 3. * t * t);
        }
        if let Some(reveal) = &p.reveal {
            scale *= if name == reveal.clip || reveal.also.iter().any(|clip| name == clip) {
                envelope(reveal.timing, phase)
            } else {
                0.
            };
        }
        transforms.push(
            parent * Affine3A::from_mat3_translation(angles(rot) * Mat3::from_diagonal(scale), xyz),
        );
    }
    let question = custom.and_then(|c| Some((c.question.as_ref()?, phase)));
    Expression {
        grin,
        tongue,
        eyes,
        question,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cat_core::{CatWorld, GlobalInput, MouseButton};

    fn galleon() -> CelModel {
        CelModel::from_json_str(include_str!("../../../../examples/galleon-cel/model.json"))
            .unwrap()
    }

    fn part(model: &CelModel, id: &str) -> usize {
        model.parts.iter().position(|p| p.id == id).unwrap()
    }

    #[test]
    fn tea_is_taken_from_the_island_and_meets_the_lips() {
        let model = galleon();
        let mut w = CatWorld::new(Default::default());
        let mut joints = Vec::new();
        let cup = part(&model, "teacup");
        let ground = part(&model, "island");
        let head = part(&model, "head");
        let dust = part(&model, "poof_l");
        let sneeze = part(&model, "sneeze_0");
        for name in ["tea", "sneeze_tea"] {
            w.preview_clip(name, 11.8).unwrap();
            let mut s = w.snapshot();
            for t in [0.93, 1.76, 2.32, 3.38, 6.63, 7., 7.6, 9.8, 10.56, 11.74] {
                s.total_time = t;
                s.preview.as_mut().unwrap().elapsed = t;
                s.yaw = std::f32::consts::PI;
                pose(&model, &s, &mut joints);
                let size = |i: usize| joints[i].matrix3.x_axis.length();
                if t < 1. {
                    assert!(size(dust) > 0.95);
                }
                if t > 1.7 && t < 1.8 {
                    assert_eq!(size(sneeze) > 0.95, name == "sneeze_tea");
                }
                if t < 2.8 || t > 10.2 {
                    assert_eq!(size(cup), 0.);
                }
                let island = joints[ground].translation;
                assert!(
                    island.x.hypot(island.z) > 44.,
                    "island went through body at {t}: {island}"
                );
                if (3.0..4.).contains(&t) || (9.7..10.).contains(&t) {
                    let delta = joints[cup].translation - island;
                    assert!(delta.x.hypot(delta.z) < 4. && delta.y > 0.);
                }
                if (6.6..7.8).contains(&t) {
                    let lip = joints[head].transform_point3(vec3(0., -4.9, 38.));
                    let rim = joints[cup].transform_point3(vec3(0., 10., -13.));
                    assert!(
                        rim.distance(lip) < 2.,
                        "{name} missed by {}",
                        rim.distance(lip)
                    );
                }
            }
        }
    }

    #[test]
    fn props_can_surface_from_an_island_in_two_different_clips() {
        let model = CelModel::from_json_str(r#"{
          "parts":[
            {"id":"isle","radius":[8,6,5],"drift":{"anchor":[60,25,0],"amplitude":[0,0,0],"seconds":2}},
            {"id":"cup","parent":"isle","radius":[2,2,2],"reveal":{"clip":"idle","also":["sit"],"timing":[0,0.2,0.8,1]}}
          ],
          "clips":{"idle":{"seconds":1},"sit":{"seconds":1,"hold":{"isle":[0,0.2,0.4,0.6]}}}
        }"#).unwrap();
        let mut w = CatWorld::new(Default::default());
        let mut joints = Vec::new();
        for name in ["idle", "sit"] {
            w.preview_clip(name, 1.).unwrap();
            let mut s = w.snapshot();
            s.preview.as_mut().unwrap().elapsed = 0.3;
            pose(&model, &s, &mut joints);
            assert!(joints[1].matrix3.x_axis.length() > 0.99);
            let x = joints[1].translation.x;
            assert!((x - if name == "idle" { 60. } else { 0. }).abs() < 0.01);
            s.preview.as_mut().unwrap().elapsed = 0.7;
            pose(&model, &s, &mut joints);
            assert!((joints[1].translation.x - 60.).abs() < 0.01);
        }
    }

    #[test]
    fn feet_pat_in_turn_before_lying_down_and_waking_takes_the_whole_clip() {
        let model = galleon();
        let mut s = CatWorld::new(Default::default()).snapshot();
        s.yaw = FRAC_PI_2;
        s.action = CatAction::LieDown;
        let mut joints = vec![];
        let mut lifts = vec![];
        let mut side = 0;
        let head = part(&model, "head");
        for i in 0..=30 {
            s.anim_time = i as f32 * 0.05;
            pose(&model, &s, &mut joints);
            let delta = joints[part(&model, "left_foot")].translation.y
                - joints[part(&model, "right_foot")].translation.y;
            if delta.abs() > 4. && side != delta.signum() as i32 {
                side = delta.signum() as i32;
                lifts.push(side);
            }
            assert!(joints[head].translation.y > 76., "dropped before patting");
        }
        assert!(lifts.len() >= 2);
        s.anim_time = 3.5;
        pose(&model, &s, &mut joints);
        let low = joints[head].translation.y;
        assert!(low < 60.);
        s.action = CatAction::WakeUp;
        for t in [0., 0.55, 1.2, 1.8, 2.29] {
            s.anim_time = t;
            s.action_progress = t / 2.3;
            pose(&model, &s, &mut joints);
            let y = joints[head].translation.y;
            if t < 0.6 {
                assert!(y < low + 9., "rose too soon: {y}");
            }
            if t > 1.1 && t < 1.3 {
                assert!(y > low + 5. && y < 82., "mid-rise: {y}");
            }
            if t > 2.2 {
                assert!(y > 82.);
            }
        }
    }

    #[test]
    fn right_click_overlays_the_face_without_restarting_the_stride() {
        let model = galleon();
        let mut w = CatWorld::new(Default::default());
        w.set_behavior(model.behavior.clone());
        w.push_input(GlobalInput::PointerMove { x: 100., y: 300. });
        w.push_input(GlobalInput::MouseDown(MouseButton::Right));
        w.push_input(GlobalInput::MouseUp(MouseButton::Right));
        let mut joints = vec![];
        let foot = part(&model, "left_foot");
        for expected in ["idle", "grin", "blink"] {
            for _ in 0..40 {
                let r = w.snapshot().reaction.unwrap();
                if model.behavior.as_ref().unwrap().clip(r) == Some(expected) {
                    break;
                }
                w.step(0.05);
            }
            let mut s = w.snapshot();
            assert_eq!(
                model.behavior.as_ref().unwrap().clip(s.reaction.unwrap()),
                Some(expected)
            );
            s.gait = CatAction::Run;
            s.retreat_progress = None;
            s.yaw = FRAC_PI_2;
            s.gait_phase = FRAC_PI_2;
            pose(&model, &s, &mut joints);
            let forward = joints[foot].translation.z;
            s.gait_phase += PI;
            pose(&model, &s, &mut joints);
            assert!(
                forward - joints[foot].translation.z > 20.,
                "{expected} froze the feet"
            );
        }
    }

    #[test]
    fn eyes_close_as_she_lies_down_and_stay_closed_in_sleep() {
        let model = galleon();
        let mut s = CatWorld::new(Default::default()).snapshot();
        let mut joints = vec![];
        s.action = CatAction::LieDown;
        let mut last = 1.;
        for i in 0..=15 {
            s.anim_time = 1.5 + i as f32 * 0.1;
            let eyes = pose(&model, &s, &mut joints).eyes;
            assert!(eyes <= last);
            if i == 3 {
                assert!(eyes > 0.5 && eyes < 0.99)
            }
            last = eyes;
        }
        assert_eq!(last, 0.);
        s.action = CatAction::Sleep;
        for i in 0..=50 {
            s.anim_time = i as f32 * 0.5;
            assert_eq!(pose(&model, &s, &mut joints).eyes, 0.);
        }
    }

    #[test]
    fn swipes_make_contact_then_spin_only_the_selected_island() {
        let m = galleon();
        let mut world = CatWorld::new(Default::default());
        let mut joints = vec![];
        let islands = ["west", "east", "island"];
        for target in islands {
            for direction in ["up", "down"] {
                let clip = format!("swipe_{target}_{direction}");
                let c = &m.clips[&clip];
                let spin = c.spin.as_ref().unwrap();
                assert_eq!(spin.part, target);
                assert_eq!(spin.turns, if direction == "up" { 1 } else { -1 });
                world.preview_clip(&clip, c.seconds).unwrap();
                let mut s = world.snapshot();
                s.yaw = FRAC_PI_2;
                let arm = if target == "west" || (target == "island" && direction == "down") {
                    "right_arm"
                } else {
                    "left_arm"
                };
                let joint = part(&m, arm);
                let islet = part(&m, target);
                s.preview.as_mut().unwrap().elapsed = c.seconds * spin.timing[0];
                pose(&m, &s, &mut joints);
                let hand = joints[joint].transform_point3(vec3(
                    if arm == "left_arm" { 4. } else { -4. },
                    -31.,
                    7.,
                ));
                let distance = hand.distance(joints[islet].transform_point3(Vec3::ZERO));
                assert!(distance < 23., "{clip} misses by {distance}");
                s.preview.as_mut().unwrap().elapsed = c.seconds * 0.61;
                pose(&m, &s, &mut joints);
                for id in islands {
                    let x = joints[part(&m, id)].matrix3.x_axis.x;
                    assert!(
                        if id == target { x < -0.8 } else { x > 0.99 },
                        "{clip}: {id} orientation {x}"
                    );
                }
                s.preview.as_mut().unwrap().elapsed = c.seconds;
                pose(&m, &s, &mut joints);
                assert!(joints[islet].matrix3.x_axis.x > 0.999);
            }
        }
    }

    #[test]
    fn islands_clear_the_body_then_gather_between_the_paws() {
        let m = galleon();
        let mut joints = vec![];
        let mut s = CatWorld::new(Default::default()).snapshot();
        for i in 0..16 {
            s.yaw = i as f32 * TAU / 16.;
            pose(&m, &s, &mut joints);
            for id in ["east", "west", "island"] {
                assert!(joints[part(&m, id)].translation.x.abs() > 52.);
            }
        }
        s.yaw = FRAC_PI_2;
        s.action = CatAction::Sleep;
        pose(&m, &s, &mut joints);
        let chin = joints[part(&m, "head")].transform_point3(vec3(0., -24., 6.));
        for id in ["east", "west", "island"] {
            let root = joints[part(&m, id)].translation;
            assert!(root.x.abs() < 30. && root.y < chin.y && root.z > 40.);
        }
        s.action = CatAction::LieDown;
        s.anim_time = 2.18;
        let eyes = pose(&m, &s, &mut joints).eyes;
        let mid = joints.clone();
        s.wake_from_lie_down = Some(s.anim_time);
        s.action = CatAction::WakeUp;
        s.action_progress = 0.;
        s.anim_time = 0.;
        assert!((eyes - pose(&m, &s, &mut joints).eyes).abs() < 0.005);
        assert!(joints.iter().zip(mid).all(|(a, b)| a.abs_diff_eq(b, 0.001)));
    }

    #[test]
    fn sole_dimensions_follow_the_actual_mesh_and_heading() {
        let mut m = galleon();
        assert!(m.footprints());
        let mut s = CatWorld::new(Default::default()).snapshot();
        s.gait = CatAction::Walk;
        s.yaw = FRAC_PI_2;
        let rig = CelRig::new(m.clone());
        let front = rig.foot_contact(true, FRAC_PI_2, &s).unwrap();
        s.yaw = 0.;
        let side = rig.foot_contact(true, FRAC_PI_2, &s).unwrap();
        assert!((side.size[0] * cat_core::ELEV_SIN - front.size[1]).abs() < 0.001);
        assert!((side.size[1] - front.size[0] * cat_core::ELEV_SIN).abs() < 0.001);
        let i = part(&m, "left_foot");
        for r in &mut m.parts[i].rings {
            r[2] *= 1.5;
        }
        let wider = CelRig::new(m).foot_contact(true, FRAC_PI_2, &s).unwrap();
        assert!((wider.size[0] - side.size[0] * 1.5).abs() < 0.001);
        assert_eq!(wider.center, side.center);
    }
}
