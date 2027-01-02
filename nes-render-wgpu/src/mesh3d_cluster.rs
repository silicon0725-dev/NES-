//! Finite-range lights. Separate compute and draw groups alias the mask buffer
//! with write and read access respectively, never within the same pass.
use super::*;
use nes_render_api::frame3d::MAX_LOCAL_LIGHTS;
const STORAGE: u64 = 128;
const COPY_SRC: u64 = 4;
const TILE: u32 = 32;
const SLICES: u32 = 24;
const MASK_BYTES: u64 = 32;
const LIGHT_BYTES: u64 = 16 + MAX_LOCAL_LIGHTS as u64 * 48;
const _: () = assert!(MAX_LOCAL_LIGHTS == 256);

/// Select once per mesh pass. Small scenes need no storage bindings by default.
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum LightMode3D {
    /// Original uniform path; rejects more than two local lights.
    #[default]
    Forward,
    /// Per-fragment exhaustive reference, without a compute pass.
    Reference,
    /// GPU-built 3D grid. Optional mask readback is for diagnostics only.
    Clustered {
        /// Collect membership counts after submission.
        measure: bool,
    },
}
/// Counts over the whole frustum, not depth-weighted fragment or timing data.
#[derive(Default, Clone, Copy, Debug)]
pub struct ClusterStats3D {
    /// Number of input emitters.
    pub lights: usize,
    /// Grid dimensions in tiles and logarithmic slices.
    pub grid: [u32; 3],
    /// Number of cells containing at least one candidate.
    pub occupied: usize,
    /// Sum of mask populations across the grid.
    pub memberships: usize,
    /// Largest number of candidates in a single cell.
    pub peak: usize,
}
struct Compute {
    pipeline: Handle,
    group: Handle,
    staging: Option<Handle>,
}
pub(super) struct Grid {
    size: [u32; 2],
    dims: [u32; 3],
    lights: Handle,
    masks: Handle,
    bytes: u64,
    compute: Option<Compute>,
    upload: Vec<[u32; 4]>,
    pub(super) stats: Option<ClusterStats3D>,
}

// Group 1 for drawing (including plain Forward), group 0 for light assignment.
pub(super) fn bindings(
    ctx: &GpuContext,
    frame: &Handle,
    grid: Option<&Grid>,
    compute: bool,
) -> Result<(Handle, Handle), BackendError> {
    frame_bindings(ctx, frame, grid, compute, None)
}

pub(super) fn frame_bindings(
    ctx: &GpuContext,
    frame: &Handle,
    grid: Option<&Grid>,
    compute: bool,
    bed: Option<(&Handle, &Handle)>,
) -> Result<(Handle, Handle), BackendError> {
    let api = ctx.api();
    let mut layouts = Vec::new();
    let mut entries = Vec::new();
    let mut add = |buffer: &Handle, size, binding_type, visibility| {
        let binding = entries.len() as u32;
        layouts.push(ffi::BindGroupLayoutEntry {
            binding,
            visibility,
            buffer: ffi::BufferBindingLayout {
                binding_type,
                min_binding_size: size,
                ..Default::default()
            },
            ..Default::default()
        });
        entries.push(ffi::BindGroupEntry {
            binding,
            buffer: buffer.0,
            size,
            ..Default::default()
        });
    };
    let stage = if compute {
        4
    } else {
        ffi::WGPU_SHADER_STAGE_FRAGMENT
    };
    let vertex = if compute {
        0
    } else {
        ffi::WGPU_SHADER_STAGE_VERTEX
    };
    add(
        frame,
        FRAME_BYTES,
        ffi::WGPU_BUFFER_BINDING_TYPE_UNIFORM,
        vertex | stage, // CSM receivers also read projection rows in Forward.
    );
    if let Some(g) = grid {
        // WGPUBufferBindingType_ReadOnlyStorage=4, Storage=3.
        add(&g.lights, LIGHT_BYTES, 4, stage);
        add(&g.masks, g.bytes, if compute { 3 } else { 4 }, stage);
    }
    if let Some((color, depth)) = bed {
        // Slots 1/2 are reserved for Forward+ even on the small-light path.
        for (binding, view, sample_type) in [
            (3, color, ffi::WGPU_TEXTURE_SAMPLE_TYPE_FLOAT),
            (4, depth, 4),
        ] {
            layouts.push(ffi::BindGroupLayoutEntry {
                binding,
                visibility: ffi::WGPU_SHADER_STAGE_FRAGMENT,
                texture: ffi::TextureBindingLayout {
                    sample_type,
                    view_dimension: ffi::WGPU_TEXTURE_VIEW_DIMENSION_2D,
                    ..Default::default()
                },
                ..Default::default()
            });
            entries.push(ffi::BindGroupEntry {
                binding,
                texture_view: view.0,
                ..Default::default()
            });
        }
    }
    // SAFETY: all referenced arrays are stable for synchronous creation.
    unsafe {
        let layout = Handle::new(
            (api.device_create_bind_group_layout)(
                ctx.device(),
                &ffi::BindGroupLayoutDescriptor {
                    entry_count: layouts.len(),
                    entries: layouts.as_ptr(),
                    ..Default::default()
                },
            ),
            api.bind_group_layout_release,
            "frame layout",
        )?;
        let group = Handle::new(
            (api.device_create_bind_group)(
                ctx.device(),
                &ffi::BindGroupDescriptor {
                    layout: layout.0,
                    entry_count: entries.len(),
                    entries: entries.as_ptr(),
                    ..Default::default()
                },
            ),
            api.bind_group_release,
            "frame group",
        )?;
        Ok((layout, group))
    }
}

impl Grid {
    pub(super) fn new(
        ctx: &GpuContext,
        frame: &Handle,
        size: [u32; 2],
        mode: LightMode3D,
    ) -> Result<Option<Self>, BackendError> {
        if mode == LightMode3D::Forward {
            return Ok(None);
        }
        let api = ctx.api();
        let [x, y] = size.map(|n| n.div_ceil(TILE));
        let bytes = if mode == LightMode3D::Reference {
            MASK_BYTES
        } else {
            u64::from(x)
                .saturating_mul(u64::from(y))
                .saturating_mul(u64::from(SLICES) * MASK_BYTES)
        };
        if bytes == 0 || bytes > 128 * 1024 * 1024 {
            return Err(BackendError::ConfigMismatch(
                "cluster mask storage must be nonempty and at most 128 MiB".into(),
            ));
        }
        let buffer = |size, usage| {
            Handle::new(
                unsafe {
                    (api.device_create_buffer)(
                        ctx.device(),
                        &ffi::BufferDescriptor {
                            size,
                            usage,
                            ..Default::default()
                        },
                    )
                },
                api.buffer_release,
                "light buffer",
            )
        };
        let dst = ffi::WGPU_BUFFER_USAGE_COPY_DST;
        let mut grid = Self {
            size,
            dims: [x, y, SLICES],
            bytes,
            lights: buffer(LIGHT_BYTES, STORAGE | dst)?,
            masks: buffer(bytes, STORAGE | COPY_SRC)?,
            compute: None,
            upload: Vec::with_capacity(1 + 3 * MAX_LOCAL_LIGHTS),
            stats: None,
        };
        if let LightMode3D::Clustered { measure } = mode {
            let staging = measure
                .then(|| buffer(bytes, ffi::WGPU_BUFFER_USAGE_MAP_READ | dst))
                .transpose()?;
            let (layout, group) = bindings(ctx, frame, Some(&grid), true)?;
            // SAFETY: native descriptors borrow live handles and static WGSL only during creation.
            unsafe {
                let pl = Handle::new(
                    (api.device_create_pipeline_layout)(
                        ctx.device(),
                        &ffi::PipelineLayoutDescriptor {
                            bind_group_layout_count: 1,
                            bind_group_layouts: &layout.0,
                            ..Default::default()
                        },
                    ),
                    api.pipeline_layout_release,
                    "light pipeline layout",
                )?;
                let source = ffi::ShaderSourceWgsl {
                    chain: ffi::ChainedStruct {
                        next: ptr::null_mut(),
                        s_type: ffi::WGPU_STYPE_SHADER_SOURCE_WGSL,
                    },
                    code: ffi::StringView::from_static(concat!(
                        include_str!("mesh3d_grid.wgsl"),
                        include_str!("mesh3d_cluster.wgsl")
                    )),
                };
                let name = ffi::StringView::from_static("cluster");
                let module = Handle::new(
                    (api.device_create_shader_module)(
                        ctx.device(),
                        &ffi::ShaderModuleDescriptor {
                            next_in_chain: &source as *const _ as Raw,
                            label: name,
                        },
                    ),
                    api.shader_module_release,
                    "cluster shader",
                )?;
                MeshPass::check(ctx)?;
                let pipeline = Handle::new(
                    (api.device_create_compute_pipeline)(
                        ctx.device(),
                        &ffi::ComputePipelineDescriptor {
                            next_in_chain: ptr::null_mut(),
                            label: name,
                            layout: pl.0,
                            compute: ffi::ComputeState {
                                next_in_chain: ptr::null_mut(),
                                module: module.0,
                                entry_point: name,
                                constant_count: 0,
                                constants: ptr::null(),
                            },
                        },
                    ),
                    api.compute_pipeline_release,
                    "cluster pipeline",
                )?;
                MeshPass::check(ctx)?;
                grid.compute = Some(Compute {
                    pipeline,
                    group,
                    staging,
                });
            }
        }
        Ok(Some(grid))
    }
    pub(super) fn mode(&self) -> LightMode3D {
        self.compute
            .as_ref()
            .map_or(LightMode3D::Reference, |c| LightMode3D::Clustered {
                measure: c.staging.is_some(),
            })
    }
    pub(super) fn update(
        &mut self,
        ctx: &GpuContext,
        local: &[LocalLight],
        near: f32,
    ) -> Result<(), BackendError> {
        if local.len() > MAX_LOCAL_LIGHTS || !near.is_finite() || near <= 0. {
            return Err(BackendError::ConfigMismatch(
                "expected positive near and at most 256 local lights".into(),
            ));
        }
        let [w, h] = self.size;
        self.stats = None;
        self.upload.clear();
        self.upload
            .push([w, h, local.len() as u32, u32::from(self.compute.is_none())]);
        // Exact powers of two in the spare lane avoid a variable shift in the
        // compute kernel (some virtualized llvmpipe hosts JIT unsupported SHLX).
        for (index, l) in local.iter().enumerate() {
            for ([x, y, z], v) in [
                (l.position, l.range),
                (l.radiance, l.cutoff_cos),
                (l.axis, (1u32 << (index % 32)) as f32),
            ] {
                let row = [x, y, z, v];
                if !row.iter().all(|x| x.is_finite()) || l.range < 0. {
                    return Err(BackendError::ConfigMismatch("invalid local light".into()));
                }
                self.upload.push(row.map(f32::to_bits));
            }
        }
        // SAFETY: a 16-byte header and three 16-byte rows per light, bounded above.
        unsafe {
            (ctx.api().queue_write_buffer)(
                ctx.queue(),
                self.lights.0,
                0,
                self.upload.as_ptr().cast(),
                self.upload.len() * 16,
            )
        };
        Ok(())
    }
    pub(super) fn encode(&self, ctx: &GpuContext, encoder: Raw) -> Result<(), BackendError> {
        let c = self.compute.as_ref().expect("compiled cluster pass");
        let api = ctx.api();
        let [x, y, z] = self.dims;
        // SAFETY: all storage writes finish before copying or binding for fragment reads.
        unsafe {
            let pass = Handle::new(
                (api.command_encoder_begin_compute_pass)(encoder, ptr::null()),
                api.compute_pass_encoder_release,
                "cluster pass",
            )?;
            (api.compute_pass_encoder_set_pipeline)(pass.0, c.pipeline.0);
            (api.compute_pass_encoder_set_bind_group)(pass.0, 0, c.group.0, 0, ptr::null());
            (api.compute_pass_encoder_dispatch_workgroups)(pass.0, x.div_ceil(8), y.div_ceil(4), z);
            (api.compute_pass_encoder_end)(pass.0);
            if let Some(s) = &c.staging {
                (api.command_encoder_copy_buffer_to_buffer)(
                    encoder,
                    self.masks.0,
                    0,
                    s.0,
                    0,
                    self.bytes,
                );
            }
        }
        Ok(())
    }
    pub(super) fn measure(&mut self, ctx: &GpuContext) -> Result<(), BackendError> {
        let Some(s) = self.compute.as_ref().and_then(|c| c.staging.as_ref()) else {
            return Ok(());
        };
        let mut stats = ClusterStats3D {
            grid: self.dims,
            lights: self.upload[0][2] as usize,
            ..Default::default()
        };
        // SAFETY: staging copy is complete after image readback; mapping cannot escape the callback.
        unsafe {
            ctx.with_readback(
                s.0,
                self.bytes as usize,
                crate::gpu::ReadbackKind::Copy,
                |data| {
                    for mask in data.chunks_exact(MASK_BYTES as usize) {
                        let n = mask.iter().map(|v| v.count_ones() as usize).sum::<usize>();
                        stats.occupied += usize::from(n != 0);
                        stats.memberships += n;
                        stats.peak = stats.peak.max(n);
                    }
                },
            )?;
        }
        self.stats = Some(stats);
        Ok(())
    }
}
