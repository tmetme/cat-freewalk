//! Project with the CPU rig, then bin volumes in draw order. The first compute
//! pass solves depth / distance, the second shades with neighbouring samples.
//! Decals need just a few hundred point queries, never a GPU readback.
use super::*;
use bytemuck::{Pod, Zeroable};

const TILE: usize = 16;
const GRID: usize = SIDE.div_ceil(TILE);
const MAX_SHAPES: usize = 640;
const MAX_INDICES: usize = 65536;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Shape {
    center: [f32; 2],
    extent: [f32; 2],
    inv: [f32; 4],
    slope: [f32; 2],
    depth: f32,
    chord: f32,
    part: u32,
    along: f32,
    fade: f32,
    alpha: f32,
}

pub(super) struct Tiles {
    bins: Vec<Vec<u32>>,
    indices: Vec<u32>,
    shapes: Vec<Shape>,
    volumes: Vec<Option<Ellipsoid>>,
    first: Vec2,
    end: Vec2,
}

impl Tiles {
    fn new() -> Self {
        Self {
            bins: vec![Vec::new(); GRID * GRID],
            indices: Vec::new(),
            shapes: Vec::new(),
            volumes: Vec::new(),
            first: Vec2::ZERO,
            end: Vec2::ZERO,
        }
    }

    fn clear(&mut self) {
        self.bins.iter_mut().for_each(Vec::clear);
        self.shapes.clear();
        self.volumes.clear();
        self.first = Vec2::splat(SIDE as f32);
        self.end = Vec2::ZERO;
    }

    fn add(&mut self, shape: Shape, volume: Option<Ellipsoid>) {
        let center = Vec2::from(shape.center);
        let extent = Vec2::from(shape.extent);
        let x = Surface::span(center.x, extent.x);
        let y = Surface::span(center.y, extent.y);
        if x.is_empty() || y.is_empty() {
            return;
        }
        for row in y.start / TILE..y.end.div_ceil(TILE) {
            for col in x.start / TILE..x.end.div_ceil(TILE) {
                self.bins[row * GRID + col].push(self.shapes.len() as u32);
            }
        }
        self.first = self.first.min(center - extent);
        self.end = self.end.max(center + extent);
        self.shapes.push(shape);
        self.volumes.push(volume);
    }

    pub(super) fn ellipsoid(&mut self, e: Ellipsoid) {
        self.add(
            Shape {
                center: e.c.to_array(),
                extent: e.extent.to_array(),
                inv: e.inv.to_cols_array(),
                slope: e.slope.to_array(),
                depth: e.depth,
                chord: e.chord,
                part: match e.part {
                    Part::Body => 0,
                    Part::Head => 1,
                    Part::Ruff => 2,
                    Part::Ear => 3,
                    Part::Tail => 4,
                    Part::Leg(i) => 5 + i as u32,
                },
                along: e.along,
                fade: 0.,
                alpha: 0.,
            },
            Some(e),
        );
    }

    pub(super) fn shadow(&mut self, c: Vec2, r: f32, fade: f32, alpha: f32) {
        let extent = (r + fade) * PIXELS;
        self.add(
            Shape {
                center: c.to_array(),
                extent: [extent, extent * ELEV_SIN],
                depth: r,
                fade,
                alpha,
                ..Shape::zeroed()
            },
            None,
        );
    }

    pub(super) fn sample(&self, index: usize, longhair: bool) -> Pixel {
        let (x, y) = (index % SIDE, index / SIDE);
        let xy = vec2(x as f32, y as f32);
        let mut pixel = EMPTY;
        for &id in &self.bins[y / TILE * GRID + x / TILE] {
            if let Some(e) = &self.volumes[id as usize] {
                let d = xy - e.c;
                if d.abs().cmple(e.extent + 1.).all() {
                    e.sample(d / PIXELS, longhair, &mut pixel);
                }
            }
        }
        pixel
    }

    fn pack(&mut self) {
        // Header is an offset per tile plus one end sentinel.
        self.indices.clear();
        self.indices.resize(self.bins.len() + 1, 0);
        for (i, bin) in self.bins.iter().enumerate() {
            self.indices[i] = self.indices.len() as u32;
            self.indices.extend_from_slice(bin);
        }
        self.indices[self.bins.len()] = self.indices.len() as u32;
    }
}

type V4 = [f32; 4];
type Matrix = [V4; 3];
fn matrix(m: Mat3) -> Matrix {
    [m.x_axis, m.y_axis, m.z_axis].map(|v| v.extend(0.).to_array())
}

// Same 16-byte columns as the WGSL structure, including the padded mat3s.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Scene {
    coat: u32,
    side: u32,
    grid: u32,
    tile: u32,
    center: V4,
    view: V4,
    base: V4,
    rim: V4,
    decals: [u32; 4],
    head: V4,
    pelvis: V4,
    back: V4,
    spine: V4,
    head_inverse: Matrix,
    ears: [Matrix; 2],
    tail: [V4; 13],
    tail_frame: [Matrix; 13],
    legs: [[V4; 5]; 4],
    bands: [[V4; 2]; 5],
}

impl Scene {
    fn new(ink: &Fur<'_>, decals: [u32; 4], rear: bool) -> Self {
        let b = ink.b;
        let mut scene = Self {
            coat: match ink.coat {
                CatCoat::Black | CatCoat::White => 0,
                CatCoat::MaineCoon => 1,
                CatCoat::Orange => 2,
                CatCoat::Tuxedo => 3,
                CatCoat::Calico => 4,
                CatCoat::Siamese => 5,
            },
            side: SIDE as u32,
            grid: GRID as u32,
            tile: TILE as u32,
            center: [CENTER.x, CENTER.y, PIXELS, OUTLINE],
            view: [ELEV_SIN, ELEV_COS, ink.p.spinner.alpha, f32::from(rear)],
            base: ink.base.extend(0.).to_array(),
            rim: ink.rim.extend(0.).to_array(),
            decals,
            head: b.head.extend(0.).to_array(),
            pelvis: b.pelvis.extend(0.).to_array(),
            back: b.back.extend(0.).to_array(),
            spine: (b.chest - b.pelvis)
                .normalize_or(Vec3::Z)
                .extend(0.)
                .to_array(),
            head_inverse: matrix(ink.head_inverse),
            legs: std::array::from_fn(|i| {
                let l = &b.legs[i];
                let d = l.shoulder - l.paw;
                let outside = l.shoulder - if i < 2 { b.chest } else { b.pelvis };
                [
                    l.paw.extend(d.length()).to_array(),
                    l.foot.extend(0.).to_array(),
                    l.toe_dir.extend(0.).to_array(),
                    d.normalize_or_zero().extend(0.).to_array(),
                    outside.normalize_or_zero().extend(0.).to_array(),
                ]
            }),
            bands: std::array::from_fn(|i| {
                let band = &ink.bands[i];
                [
                    band.center.extend(band.width).to_array(),
                    band.tangent.extend(band.extent).to_array(),
                ]
            }),
            ..Self::zeroed()
        };
        if let Some(frame) = &ink.longhair {
            scene.ears = frame.ear_inverse.map(matrix);
            scene.tail = b.tail.map(|v| v.extend(0.).to_array());
            scene.tail_frame = frame.tail_frame.map(matrix);
        }
        scene
    }
}

pub(crate) struct GpuRig {
    surface: Surface,
    rear: Pixmap,
    scene: wgpu::Buffer,
    shapes: wgpu::Buffer,
    indices: wgpu::Buffer,
    output: wgpu::Buffer,
    layers: [wgpu::Texture; 2],
    passes: [(wgpu::ComputePipeline, wgpu::BindGroup); 2],
}

// Catch backend compiler errors and allocation failures as well as validation
// errors. Check pipeline creation separately before asking for its layout.
fn checked<T>(device: &wgpu::Device, create: impl FnOnce() -> T) -> Option<T> {
    use wgpu::ErrorFilter::{Internal, OutOfMemory, Validation};
    let filters = [Internal, OutOfMemory, Validation];
    for filter in filters {
        device.push_error_scope(filter);
    }
    let value = create();
    let mut ok = true;
    for _ in filters {
        if let Some(error) = pollster::block_on(device.pop_error_scope()) {
            tracing::warn!(%error, "Using CPU cat rasterizer");
            ok = false;
        }
    }
    ok.then_some(value)
}

impl GpuRig {
    pub(crate) fn new(device: &wgpu::Device) -> Option<Self> {
        if device.limits().max_storage_buffers_per_shader_stage < 4 {
            return None;
        }
        let (raster, shade) = checked(device, || {
            let shader = device.create_shader_module(wgpu::include_wgsl!("gpu.wgsl"));
            let pipeline = |name| {
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some(name),
                    layout: None,
                    module: &shader,
                    entry_point: Some(name),
                    compilation_options: Default::default(),
                    cache: None,
                })
            };
            (pipeline("raster"), pipeline("shade"))
        })?;
        checked(device, || Self::allocate(device, raster, shade))?
    }

    fn allocate(
        device: &wgpu::Device,
        raster: wgpu::ComputePipeline,
        shade: wgpu::ComputePipeline,
    ) -> Option<Self> {
        let buffer = |label, size, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: wgpu::BufferUsages::STORAGE | usage,
                mapped_at_creation: false,
            })
        };
        use wgpu::BufferUsages as U;
        let scene = buffer("cat scene", size_of::<Scene>(), U::COPY_DST);
        let shapes = buffer("cat shapes", MAX_SHAPES * size_of::<Shape>(), U::COPY_DST);
        let indices = buffer("cat tiles", MAX_INDICES * 4, U::COPY_DST);
        let field = buffer("cat surface", SIDE * SIDE * 20, U::empty());
        let output = buffer("cat pixels", SIDE * SIDE * 4, U::COPY_SRC);
        let layers = std::array::from_fn(|_| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("cat decals"),
                size: wgpu::Extent3d {
                    width: RIG_TEX_SIZE,
                    height: RIG_TEX_SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        });
        let bind = |pipeline: wgpu::ComputePipeline, entries: &[wgpu::BindGroupEntry<'_>]| {
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cat compute"),
                layout: &pipeline.get_bind_group_layout(0),
                entries,
            });
            (pipeline, group)
        };
        use wgpu::BindGroupEntry as Entry;
        let raster = bind(
            raster,
            &[
                Entry {
                    binding: 0,
                    resource: scene.as_entire_binding(),
                },
                Entry {
                    binding: 1,
                    resource: shapes.as_entire_binding(),
                },
                Entry {
                    binding: 2,
                    resource: indices.as_entire_binding(),
                },
                Entry {
                    binding: 3,
                    resource: field.as_entire_binding(),
                },
            ],
        );
        let shade = bind(
            shade,
            &[
                Entry {
                    binding: 0,
                    resource: scene.as_entire_binding(),
                },
                Entry {
                    binding: 3,
                    resource: field.as_entire_binding(),
                },
                Entry {
                    binding: 4,
                    resource: output.as_entire_binding(),
                },
                Entry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(
                        &layers[0].create_view(&Default::default()),
                    ),
                },
                Entry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(
                        &layers[1].create_view(&Default::default()),
                    ),
                },
            ],
        );
        Some(Self {
            surface: Surface {
                tiles: Some(Tiles::new()),
                ..Surface::new()
            },
            rear: Pixmap::new(RIG_TEX_SIZE, RIG_TEX_SIZE)?,
            scene,
            shapes,
            indices,
            output,
            layers,
            passes: [raster, shade],
        })
    }

    pub(crate) fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        texture: &wgpu::Texture,
        rig: &mut ProceduralCatRig,
        state: &RenderState,
        scale: f32,
    ) -> Option<Frame> {
        // Commit animation only after packing succeeds. A larger future model
        // can use CPU rendering for this frame without advancing contacts twice.
        let mut animator = rig.animator.clone();
        let p = animator.update(state, scale);
        let bones = Skeleton::solve(&p, state.coat);
        let ink = Fur::new(&bones, state.coat, &p);
        self.surface.longhair = ink.longhair.is_some();
        self.surface.tiles.as_mut()?.clear();
        self.surface.shapes(&ink);
        let tiles = self.surface.tiles.as_mut()?;
        tiles.pack();
        if tiles.shapes.len() > MAX_SHAPES || tiles.indices.len() > MAX_INDICES {
            return None;
        }
        rig.animator = animator;
        queue.write_buffer(&self.shapes, 0, bytemuck::cast_slice(&tiles.shapes));
        queue.write_buffer(&self.indices, 0, bytemuck::cast_slice(&tiles.indices));
        let (first, end) = (tiles.first, tiles.end);

        rig.output.data_mut().fill(0);
        let rear = p.fx.stars > 0.01 || p.fx.impact_l.max(p.fx.impact_r) > 0.01;
        if rear {
            self.rear.data_mut().fill(0);
        }
        let [min, max] = effects::draw_layers(
            &mut rig.output,
            rear.then_some(&mut self.rear),
            &self.surface,
            &bones,
            &p,
            state.coat,
        );
        let [x, y] = min.max(Vec2::ZERO).as_uvec2().to_array();
        let [right, bottom] = max
            .ceil()
            .min(Vec2::splat(SIDE as f32))
            .as_uvec2()
            .to_array();
        if right > x && bottom > y {
            for (tex, pm) in self
                .layers
                .iter()
                .zip([&rig.output, &self.rear])
                .take(1 + usize::from(rear))
            {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        origin: wgpu::Origin3d { x, y, z: 0 },
                        ..tex.as_image_copy()
                    },
                    pm.data(),
                    wgpu::TexelCopyBufferLayout {
                        offset: u64::from((y * RIG_TEX_SIZE + x) * 4),
                        bytes_per_row: Some(RIG_TEX_SIZE * 4),
                        rows_per_image: None,
                    },
                    wgpu::Extent3d {
                        width: right - x,
                        height: bottom - y,
                        depth_or_array_layers: 1,
                    },
                );
            }
        }
        let scene = Scene::new(&ink, [x, y, right, bottom], rear);
        queue.write_buffer(&self.scene, 0, bytemuck::bytes_of(&scene));
        let mut encoder = device.create_command_encoder(&Default::default());
        for (pipeline, group) in &self.passes {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[]);
            pass.dispatch_workgroups(RIG_TEX_SIZE.div_ceil(8), RIG_TEX_SIZE.div_ceil(8), 1);
        }
        // Raw copy preserves straight RGBA on sRGB and linear sprite views.
        encoder.copy_buffer_to_texture(
            wgpu::TexelCopyBufferInfo {
                buffer: &self.output,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(RIG_TEX_SIZE * 4),
                    rows_per_image: None,
                },
            },
            texture.as_image_copy(),
            texture.size(),
        );
        queue.submit([encoder.finish()]);
        Some(Frame::Rig {
            first: first.min(min).to_array().map(|v| v as usize),
            end: end
                .max(max)
                .ceil()
                .to_array()
                .map(|v| (v as usize).min(SIDE)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // A compute-only session mustn't allocate a second full-resolution depth
    // field. When CPU rendering is actually needed, the first frame must work.
    #[test]
    fn decal_queries_match_the_full_depth_buffer_without_allocating_one() {
        let mut state = cat_core::CatWorld::new(Default::default()).snapshot();
        state.action = CatAction::PawBoth;
        state.action_progress = 0.25;
        state.yaw = FRAC_PI_2;
        let mut rig = ProceduralCatRig::new();
        assert_eq!(rig.surface.field.capacity(), 0);
        let mut sparse = Surface {
            tiles: Some(Tiles::new()),
            ..Surface::new()
        };
        for coat in [CatCoat::MaineCoon, CatCoat::Orange] {
            state.coat = coat;
            rig.reset_motion();
            rig.render_frame(&state);
            let p = Animator::default().update(&state, 1.);
            let b = Skeleton::solve(&p, coat);
            let ink = Fur::new(&b, coat, &p);
            sparse.longhair = ink.longhair.is_some();
            sparse.tiles.as_mut().unwrap().clear();
            sparse.shapes(&ink);
            let tiles = sparse.tiles.as_mut().unwrap();
            tiles.pack();
            assert!(tiles.shapes.len() <= MAX_SHAPES && tiles.indices.len() <= MAX_INDICES);
            for i in (0..SIDE * SIDE).step_by(7) {
                let point = tiles.sample(i, sparse.longhair);
                let full = rig.surface.field[i];
                assert!(
                    point.part == full.part && (point.depth - full.depth).abs() < 0.001,
                    "{coat:?} decal occlusion at pixel {i}"
                );
            }
        }
        assert_eq!(sparse.field.capacity(), 0);
    }
}
