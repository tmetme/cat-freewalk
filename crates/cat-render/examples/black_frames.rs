//! Render a series of built-in black cat motion poses to PNG files.
//! Usage: cargo run --release --example black_frames -- <output-dir>
use cat_core::{CatAction, CatCoat, CatWorld, PhysicsParams, RenderState};
use cat_render::rig::{ProceduralCatRig, RIG_TEX_SIZE};
use std::f32::consts::{PI, TAU};
use std::path::PathBuf;

fn main() {
    let out = PathBuf::from(std::env::args().nth(1).expect("output directory"));
    std::fs::create_dir_all(&out).unwrap();
    let base = CatWorld::new(PhysicsParams::default()).snapshot();
    let mut list: Vec<(String, RenderState)> = Vec::new();

    let mut push = |name: &str, f: &dyn Fn(&mut RenderState)| {
        let mut s = base;
        s.coat = CatCoat::Black;
        // A gap wider than the rig's 0.25s transition window makes each pose
        // render as a clean snapshot instead of blending from the previous one.
        s.total_time = 1.0 + list.len() as f32;
        s.yaw = 0.75 * PI;
        f(&mut s);
        list.push((name.to_string(), s));
    };

    push("01_idle", &|s| {
        s.action = CatAction::Idle;
        s.action_progress = 0.1;
    });
    push("02_sit", &|s| {
        s.action = CatAction::Sit;
        s.action_progress = 0.3;
    });
    for (i, p) in [0.0, 0.25, 0.5, 0.75].into_iter().enumerate() {
        push(&format!("03_walk_{}", i + 1), &|s| {
            s.action = CatAction::Walk;
            s.gait = CatAction::Walk;
            s.gait_phase = p * TAU;
            s.action_progress = p;
            s.yaw = 0.0;
        });
    }
    for (i, p) in [0.0, 0.25, 0.5, 0.75].into_iter().enumerate() {
        push(&format!("04_run_{}", i + 1), &|s| {
            s.action = CatAction::Run;
            s.gait = CatAction::Run;
            s.gait_phase = p * TAU;
            s.action_progress = p;
            s.yaw = 0.0;
            s.stride_scale = 1.2;
        });
    }
    for (i, p) in [0.24, 0.4].into_iter().enumerate() {
        push(&format!("05_paw_left_{}", i + 1), &|s| {
            s.action = CatAction::PawLeft;
            s.gait = CatAction::Idle;
            s.action_progress = p;
            s.paw_offset = (0.0, 0.0);
        });
    }
    for (i, p) in [0.3, 0.55].into_iter().enumerate() {
        push(&format!("06_paw_right_wave_{}", i + 1), &|s| {
            s.action = CatAction::PawRight;
            s.gait = CatAction::Idle;
            s.action_progress = p;
            s.paw_offset = (0.0, 0.0);
        });
    }
    push("07_paw_both", &|s| {
        s.action = CatAction::PawBoth;
        s.gait = CatAction::Idle;
        s.action_progress = 0.4;
        s.paw_offset = (0.0, 0.0);
    });
    push("08_idle_stretch", &|s| {
        s.action = CatAction::IdleStretch;
        s.action_progress = 0.5;
    });
    push("09_scratch", &|s| {
        s.action = CatAction::Scratch;
        s.action_progress = 0.5;
    });
    push("10_lie_down", &|s| {
        s.action = CatAction::LieDown;
        s.action_progress = 0.7;
    });
    push("11_sleep", &|s| {
        s.action = CatAction::Sleep;
        s.action_progress = 0.0;
    });
    push("12_wake_up", &|s| {
        s.action = CatAction::WakeUp;
        s.action_progress = 0.45;
    });
    for (i, beat) in [2.4_f32, 3.0].into_iter().enumerate() {
        push(&format!("13_typing_{}", i + 1), &|s| {
            s.action = CatAction::Type;
            s.action_progress = 0.2;
            s.typing = 1.0;
            s.type_beat = beat;
        });
    }
    push("14_meow", &|s| {
        s.action = CatAction::Meow;
        s.action_progress = 0.5;
    });
    for (i, p) in [0.25, 0.5, 0.75].into_iter().enumerate() {
        push(&format!("15_roll_{}", i + 1), &|s| {
            s.action = CatAction::Roll;
            s.roll_angle = p * TAU;
            s.roll_direction = 1.0;
        });
    }
    push("16_purr_360", &|s| {
        s.action = CatAction::Purr360;
        s.action_progress = 0.5;
    });
    push("17_spin_fall", &|s| {
        s.action = CatAction::SpinFall;
        s.action_progress = 0.7;
    });
    push("18_drag_stretch", &|s| {
        s.action = CatAction::Stretch;
        s.action_progress = 0.5;
    });

    let mut rig = ProceduralCatRig::new();
    for (name, state) in &list {
        let pixels = rig.render_frame(state).to_vec();
        let img = image::RgbaImage::from_raw(RIG_TEX_SIZE, RIG_TEX_SIZE, pixels).unwrap();
        img.save(out.join(format!("{name}.png"))).unwrap();
    }
    println!("rendered {} frames to {}", list.len(), out.display());
}
