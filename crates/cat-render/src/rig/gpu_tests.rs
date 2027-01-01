//! Headless integration tests. Only these tests ever read the GPU sprite back.
use super::*;
use cat_core::CatWorld;
use std::time::Instant;

fn device(force_cpu: bool) -> (wgpu::Device, wgpu::Queue, wgpu::Texture) {
    let adapter = wgpu::Instance::default()
        .enumerate_adapters(wgpu::Backends::all())
        .into_iter()
        .find(|a| {
            crate::overlay_limits(
                a.limits(),
                a.get_info().device_type,
                a.get_downlevel_capabilities().flags,
                false,
            )
            .max_storage_buffers_per_shader_stage
                > 0
        })
        .expect("hardware compute adapter required");
    let info = adapter.get_info();
    eprintln!("{} {:?}", info.name, info.backend);
    let (device, queue) = pollster::block_on(adapter.request_device(
        &wgpu::DeviceDescriptor {
            required_limits: crate::overlay_limits(
                adapter.limits(),
                info.device_type,
                adapter.get_downlevel_capabilities().flags,
                force_cpu,
            ),
            ..Default::default()
        },
        None,
    ))
    .unwrap();
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: RIG_TEX_SIZE,
            height: RIG_TEX_SIZE,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    (device, queue, texture)
}

fn read(device: &wgpu::Device, queue: &wgpu::Queue, tex: &wgpu::Texture) -> Vec<u8> {
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(RIG_TEX_SIZE * RIG_TEX_SIZE * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        tex.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                bytes_per_row: Some(RIG_TEX_SIZE * 4),
                ..Default::default()
            },
        },
        tex.size(),
    );
    queue.submit([encoder.finish()]);
    buf.slice(..).map_async(wgpu::MapMode::Read, |r| r.unwrap());
    device.poll(wgpu::Maintain::Wait);
    buf.slice(..).get_mapped_range().to_vec()
}

#[test]
#[ignore = "needs a compute-capable hardware adapter"]
fn forced_cpu_skips_compute_even_on_hardware() {
    let (device, _, _) = device(true);
    assert!(GpuRig::new(&device).is_none());
}

#[test]
#[ignore = "needs a compute-capable hardware adapter"]
fn gpu_matches_cpu_across_coats_and_effects() {
    let (device, queue, tex) = device(false);
    let mut gpu = GpuRig::new(&device).expect("compute pipeline unavailable");
    let mut rig = ProceduralCatRig::new();
    let mut cpu = ProceduralCatRig::new();
    let mut s = CatWorld::new(Default::default()).snapshot();
    use CatAction::*;
    for coat in CatCoat::ALL {
        s.coat = coat;
        for (action, yaw, t) in [
            (Idle, FRAC_PI_2, 0.),
            (Sit, 1., 0.4),
            (LieDown, -1.57, 0.66),
            (Walk, 0., 0.2),
            (Run, std::f32::consts::PI, 0.75),
            (PawLeft, -1.57, 0.52),
            (PawRight, 1.9, 0.52),
            (PawBoth, 1.9, 0.25),
            (Meow, 1.2, 0.45),
            (Roll, -0.3, 0.35),
            (Sleep, 2.8, 0.6),
            (WakeUp, 1.6, 0.31),
            (Stretch, 0.7, 0.74),
            (Purr360, 1.1, 0.5),
            (SpinFall, -1.7, 0.65),
            (Loading, 1.57, 0.15),
        ] {
            s.total_time += 1.;
            s.yaw = yaw;
            s.action = action;
            s.action_progress = t;
            s.gait_phase = t * TAU;
            s.roll_angle = t * TAU;
            s.anim_time = t * s.action.duration();
            let Frame::Rig { first, end } = gpu
                .render(&device, &queue, &tex, &mut rig, &s, 1.)
                .expect("GPU fallback")
            else {
                panic!()
            };
            let actual = read(&device, &queue, &tex);
            let expected = cpu.render_frame(&s);
            let mut opaque = 0;
            let mut error = 0u64;
            let mut bad = 0;
            for (i, (a, b)) in actual
                .as_chunks::<4>()
                .0
                .iter()
                .zip(expected.as_chunks::<4>().0)
                .enumerate()
            {
                if a[3].max(b[3]) == 0 {
                    continue;
                }
                let x = i % RIG_TEX_SIZE as usize;
                let y = i / RIG_TEX_SIZE as usize;
                assert!(
                    (first[0]..end[0]).contains(&x) && (first[1]..end[1]).contains(&y),
                    "{coat:?} {action:?} clipped at {x},{y}"
                );
                opaque += 1;
                let diff = (0..4)
                    .map(|c| {
                        let premul = |v: &[u8; 4]| {
                            if c == 3 {
                                v[3] as u32
                            } else {
                                u32::from(v[c]) * u32::from(v[3]) / 255
                            }
                        };
                        premul(a).abs_diff(premul(b))
                    })
                    .max()
                    .unwrap();
                error += diff as u64;
                bad += usize::from(diff > 8);
            }
            let mean = error as f64 / opaque as f64;
            eprintln!("{coat:?}/{action:?} mean {mean:.3}, >8 levels {bad}/{opaque}");
            assert!(mean < 0.5 && bad * 500 < opaque);
        }
    }
}

#[test]
#[ignore = "release-mode hardware measurement"]
fn benchmark_rig_texture() {
    let (device, queue, tex) = device(false);
    let mut gpu = GpuRig::new(&device).unwrap();
    let mut rig = ProceduralCatRig::new();
    let mut s = CatWorld::new(Default::default()).snapshot();
    s.action = CatAction::Walk;
    for coat in [CatCoat::MaineCoon, CatCoat::Orange] {
        s.coat = coat;
        for compute in [false, true] {
            rig.reset_motion();
            let mut samples = Vec::new();
            let mut submit = Vec::new();
            for i in 0..110 {
                s.total_time = i as f32 / 60.;
                s.action_progress = (s.total_time / s.action.duration()).fract();
                s.yaw = i as f32 * 0.07;
                s.gait_phase = s.action_progress * TAU;
                let start = Instant::now();
                if compute {
                    gpu.render(&device, &queue, &tex, &mut rig, &s, 1.).unwrap();
                } else {
                    crate::write_sprite(&queue, &tex, rig.render_frame(&s));
                    queue.submit([]);
                }
                let prepare = start.elapsed().as_micros();
                device.poll(wgpu::Maintain::Wait);
                if i >= 10 {
                    samples.push(start.elapsed().as_micros());
                    submit.push(prepare);
                }
            }
            samples.sort_unstable();
            submit.sort_unstable();
            eprintln!(
                "{coat:?} compute={compute} submit median {}us, completed median {}us p95 {}us",
                submit[50], samples[50], samples[94]
            );
        }
    }
}
