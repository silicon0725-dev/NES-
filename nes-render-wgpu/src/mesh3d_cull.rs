//! GPU visibility for rigid batches. One source record per stable host slot.
use super::*;
use std::mem::{size_of, size_of_val};
const STORAGE: u64 = 128;
const INDIRECT: u64 = 256;
const COPY_SRC: u64 = 4;
const CHUNK: usize = 64;
const STRIDE: u64 = 48;
#[repr(C)]
struct Chunk {
    center: [f32; 4],
    extent: [f32; 4],
    span: [u32; 4],
    bases: [u32; 4],
    params: [f32; 4],
    lod: [f32; 4],
}
const _: () = assert!(size_of::<Chunk>() == 96);
struct Draw {
    base: u32,
    capacity: u32,
    command: u64,
    layer: Option<usize>,
}
pub(super) struct Cull {
    pipelines: [Handle; 3],
    group: Handle,
    input: Handle,
    output: Handle,
    previous_offset: Option<u64>,
    args: Handle,
    staging: Option<Handle>,
    draws: Vec<Draw>,
    chunks: u32,
    slices: u32,
    arg_bytes: u64,
    models: Vec<MatrixRows>,
    dirty: Vec<usize>,
    initial: bool,
}
impl Cull {
    pub(super) fn new(
        ctx: &GpuContext,
        state: &Instances,
        frame: &Handle,
        measure: bool,
    ) -> Result<Self, BackendError> {
        let api = ctx.api();
        let device = ctx.device();
        let mut models = Vec::with_capacity(state.stats.instances);
        let mut commands = Vec::new();
        let mut draws = Vec::new();
        let mut chunks = Vec::new();
        // Dispatch Y=0 classifies the camera and the first shadow map. Extra
        // rows scan casters only, each with independent scratch and arguments.
        let slices = state.layers.max(1);
        let mut next = 1u32; // identity at zero for sky
        for (index, b) in state.batches.iter().enumerate() {
            let start = models.len();
            let n = b.items.len();
            models.extend(b.items.iter().map(|item| item.0));
            let mut bases = [0; 4];
            for i in 0..3 + slices {
                let caster = i >= 3;
                if let Some(l) = if caster {
                    (state.layers > 0).then_some(&b.levels[0])
                } else {
                    b.levels.get(i)
                } {
                    if let Some(base) = bases.get_mut(i) {
                        *base = next;
                    }
                    draws.push(Draw {
                        base: next,
                        capacity: n as u32,
                        command: commands.len() as u64 * 16,
                        layer: i.checked_sub(3),
                    });
                    next += n as u32;
                    // firstInstance must stay zero on devices without INDIRECT_FIRST_INSTANCE.
                    commands.push([l.len, 0, l.start, 0]);
                } else {
                    commands.push([0; 4]);
                }
            }
            let first = chunks.len();
            let end = first + n.div_ceil(CHUNK);
            let [x, y, z] = b.local.center;
            let [a, b1, c] = b.local.extent;
            let [w, h] = state.size;
            for slot in (start..start + n).step_by(CHUNK) {
                chunks.push(Chunk {
                    center: [x, y, z, 1.],
                    extent: [a, b1, c, 0.],
                    span: [slot as u32, (start + n) as u32, first as u32, end as u32],
                    bases,
                    params: [w as f32, h as f32, state.band, state.layers as f32],
                    lod: [
                        b.levels.get(1).map_or(0., |l| l.below_px),
                        b.levels.get(2).map_or(0., |l| l.below_px),
                        index as f32,
                        n as f32,
                    ],
                });
            }
        }
        // [current compact rows][previous compact rows][history in stable source order]
        let previous_offset = state.previous.as_ref().map(|_| u64::from(next) * STRIDE);
        let output_size = previous_offset.map_or(u64::from(next) * STRIDE, |offset| {
            2 * offset + models.len() as u64 * STRIDE
        });
        if chunks.is_empty() || chunks.len() > 65535 || output_size > 128 * 1024 * 1024 {
            return Err(BackendError::ConfigMismatch("compute requires rigid batches, <=65535 chunks and <=128 MiB compact storage; use CPU culling".into()));
        }
        let buffer = |size, usage| {
            Handle::new(
                unsafe {
                    (api.device_create_buffer)(
                        device,
                        &ffi::BufferDescriptor {
                            size,
                            usage,
                            ..Default::default()
                        },
                    )
                },
                api.buffer_release,
                "culling buffer",
            )
        };
        let n = models.len() as u64;
        let dst = ffi::WGPU_BUFFER_USAGE_COPY_DST;
        let job_bytes = size_of_val(chunks.as_slice()) as u64;
        let arg_bytes = size_of_val(commands.as_slice()) as u64;
        let chunk_bytes = chunks.len() as u64 * 16 * slices as u64;
        let input = buffer(n * STRIDE, STORAGE | dst)?;
        let jobs = buffer(job_bytes, STORAGE | dst)?;
        let rank_bytes = n * 16 * slices as u64;
        let ranks = buffer(rank_bytes, STORAGE)?; // WebGPU zero initialization supplies empty history.
        let offsets = buffer(chunk_bytes, STORAGE)?;
        let args = buffer(arg_bytes, STORAGE | INDIRECT | COPY_SRC | dst)?;
        let output = buffer(output_size, STORAGE | ffi::WGPU_BUFFER_USAGE_VERTEX | dst)?;
        let staging = measure
            .then(|| buffer(arg_bytes, ffi::WGPU_BUFFER_USAGE_MAP_READ | dst))
            .transpose()?;
        // SAFETY: all uploaded records are tightly packed numeric arrays, alive until return.
        unsafe {
            (api.queue_write_buffer)(
                ctx.queue(),
                jobs.0,
                0,
                chunks.as_ptr().cast(),
                job_bytes as usize,
            );
            (api.queue_write_buffer)(
                ctx.queue(),
                args.0,
                0,
                commands.as_ptr().cast(),
                arg_bytes as usize,
            );
            (api.queue_write_buffer)(
                ctx.queue(),
                output.0,
                0,
                rows_of(ID).as_ptr().cast(),
                STRIDE as usize,
            );
        }
        let bindings = [
            (frame.0, FRAME_BYTES),
            (input.0, n * STRIDE),
            (jobs.0, job_bytes),
            (ranks.0, rank_bytes),
            (offsets.0, chunk_bytes),
            (args.0, arg_bytes),
            (output.0, output_size),
        ];
        let mut entries = Vec::new();
        let mut layouts = Vec::new();
        for (i, (buffer, size)) in bindings.into_iter().enumerate() {
            let binding = i as u32;
            let binding_type = match i {
                0 => ffi::WGPU_BUFFER_BINDING_TYPE_UNIFORM,
                1 | 2 => 4,
                _ => 3,
            }; // read-only storage / storage
            layouts.push(ffi::BindGroupLayoutEntry {
                binding,
                visibility: 4,
                buffer: ffi::BufferBindingLayout {
                    binding_type,
                    min_binding_size: size,
                    ..Default::default()
                },
                ..Default::default()
            });
            entries.push(ffi::BindGroupEntry {
                binding,
                buffer,
                size,
                ..Default::default()
            });
        }
        // SAFETY: all descriptors reference live handles and arrays for synchronous creation.
        // The group keeps its resources alive after local handle references are released.
        unsafe {
            let layout = Handle::new(
                (api.device_create_bind_group_layout)(
                    device,
                    &ffi::BindGroupLayoutDescriptor {
                        entry_count: layouts.len(),
                        entries: layouts.as_ptr(),
                        ..Default::default()
                    },
                ),
                api.bind_group_layout_release,
                "cull layout",
            )?;
            let group = Handle::new(
                (api.device_create_bind_group)(
                    device,
                    &ffi::BindGroupDescriptor {
                        layout: layout.0,
                        entry_count: entries.len(),
                        entries: entries.as_ptr(),
                        ..Default::default()
                    },
                ),
                api.bind_group_release,
                "cull group",
            )?;
            let layout = Handle::new(
                (api.device_create_pipeline_layout)(
                    device,
                    &ffi::PipelineLayoutDescriptor {
                        bind_group_layout_count: 1,
                        bind_group_layouts: &layout.0,
                        ..Default::default()
                    },
                ),
                api.pipeline_layout_release,
                "cull pipeline layout",
            )?;
            let source = ffi::ShaderSourceWgsl {
                chain: ffi::ChainedStruct {
                    next: ptr::null_mut(),
                    s_type: ffi::WGPU_STYPE_SHADER_SOURCE_WGSL,
                },
                code: ffi::StringView::from_static(include_str!("mesh3d_cull.wgsl")),
            };
            let module = Handle::new(
                (api.device_create_shader_module)(
                    device,
                    &ffi::ShaderModuleDescriptor {
                        next_in_chain: &source as *const ffi::ShaderSourceWgsl as Raw,
                        label: ffi::StringView::from_static("rigid culling"),
                    },
                ),
                api.shader_module_release,
                "culling shader",
            )?;
            MeshPass::check(ctx)?;
            let pipeline = |name| {
                Handle::new(
                    (api.device_create_compute_pipeline)(
                        device,
                        &ffi::ComputePipelineDescriptor {
                            next_in_chain: ptr::null_mut(),
                            label: ffi::StringView::from_static(name),
                            layout: layout.0,
                            compute: ffi::ComputeState {
                                next_in_chain: ptr::null_mut(),
                                module: module.0,
                                entry_point: ffi::StringView::from_static(name),
                                constant_count: 0,
                                constants: ptr::null(),
                            },
                        },
                    ),
                    api.compute_pipeline_release,
                    "compute pipeline",
                )
            };
            let pipelines = [
                pipeline("classify")?,
                pipeline("prefix")?,
                pipeline("scatter")?,
            ];
            MeshPass::check(ctx)?;
            Ok(Self {
                pipelines,
                group,
                input,
                output,
                previous_offset,
                args,
                staging,
                draws,
                chunks: chunks.len() as u32,
                slices: slices as u32,
                arg_bytes,
                models,
                dirty: Vec::new(),
                initial: true,
            })
        }
    }
    pub(super) fn update(&mut self, index: usize, m: MatrixRows) {
        if self.models[index] != m {
            self.models[index] = m;
            if !self.initial {
                self.dirty.push(index);
            }
        }
    }
    pub(super) fn encode(
        &mut self,
        ctx: &GpuContext,
        encoder: Raw,
        stats: &mut DrawStats3D,
    ) -> Result<(), BackendError> {
        let api = ctx.api();
        stats.indirect_commands = self.draws.len();
        stats.counts_available = self.staging.is_some();
        stats.instance_bytes = 0;
        let mut upload = |start: usize, end: usize| {
            let data = &self.models[start..end];
            let bytes = size_of_val(data);
            unsafe {
                (api.queue_write_buffer)(
                    ctx.queue(),
                    self.input.0,
                    start as u64 * STRIDE,
                    data.as_ptr().cast(),
                    bytes,
                )
            };
            stats.instance_bytes += bytes;
        };
        if self.initial {
            upload(0, self.models.len());
            self.initial = false;
        } else {
            self.dirty.sort_unstable();
            self.dirty.dedup();
            let mut pending = self.dirty.iter().copied().peekable();
            while let Some(start) = pending.next() {
                let mut end = start + 1;
                while pending.next_if_eq(&end).is_some() {
                    end += 1;
                }
                upload(start, end);
            }
            self.dirty.clear();
        }
        // Dispatch boundaries synchronize storage access. Indirect arguments and
        // compacted rows become render inputs only after ending the compute pass.
        unsafe {
            let pass = Handle::new(
                (api.command_encoder_begin_compute_pass)(encoder, ptr::null()),
                api.compute_pass_encoder_release,
                "cull pass",
            )?;
            (api.compute_pass_encoder_set_bind_group)(pass.0, 0, self.group.0, 0, ptr::null());
            for (pipeline, count) in
                self.pipelines
                    .iter()
                    .zip([self.chunks, self.chunks.div_ceil(64), self.chunks])
            {
                (api.compute_pass_encoder_set_pipeline)(pass.0, pipeline.0);
                (api.compute_pass_encoder_dispatch_workgroups)(pass.0, count, self.slices, 1);
            }
            (api.compute_pass_encoder_end)(pass.0);
            if let Some(staging) = &self.staging {
                (api.command_encoder_copy_buffer_to_buffer)(
                    encoder,
                    self.args.0,
                    0,
                    staging.0,
                    0,
                    self.arg_bytes,
                );
            }
        }
        Ok(())
    }
    pub(super) fn bind(&self, ctx: &GpuContext, p: Raw) {
        unsafe {
            if let Some(offset) = self.previous_offset {
                (ctx.api().render_pass_encoder_set_vertex_buffer)(
                    p,
                    4,
                    self.output.0,
                    offset,
                    STRIDE,
                );
            }
            (ctx.api().render_pass_encoder_set_vertex_buffer)(p, 1, self.output.0, 0, STRIDE)
        }
    }
    pub(super) fn draw(&self, ctx: &GpuContext, p: Raw, layer: Option<usize>) {
        for d in self.draws.iter().filter(|d| d.layer == layer) {
            unsafe {
                (ctx.api().render_pass_encoder_set_vertex_buffer)(
                    p,
                    1,
                    self.output.0,
                    u64::from(d.base) * STRIDE,
                    u64::from(d.capacity) * STRIDE,
                );
                if let Some(offset) = self.previous_offset {
                    (ctx.api().render_pass_encoder_set_vertex_buffer)(
                        p,
                        4,
                        self.output.0,
                        offset + u64::from(d.base) * STRIDE,
                        u64::from(d.capacity) * STRIDE,
                    );
                }
                (ctx.api().render_pass_encoder_draw_indirect)(p, self.args.0, d.command);
            }
        }
    }
    pub(super) fn measure(
        &self,
        ctx: &GpuContext,
        stats: &mut DrawStats3D,
    ) -> Result<(), BackendError> {
        let Some(staging) = &self.staging else {
            return Ok(());
        };
        // SAFETY: queue submission precedes this mapping; staging is unmapped after each read.
        unsafe {
            ctx.with_readback(
                staging.0,
                self.arg_bytes as usize,
                crate::gpu::ReadbackKind::Copy,
                |data| {
                    for (i, arg) in data.chunks_exact(16).enumerate() {
                        let vertices = u32::from_le_bytes(arg[..4].try_into().unwrap()) as usize;
                        let n = u32::from_le_bytes(arg[4..8].try_into().unwrap()) as usize;
                        if n == 0 {
                            continue;
                        }
                        let slot = i % (3 + self.slices as usize);
                        if slot >= 3 {
                            stats.casters_per_map[slot - 3] += n;
                            stats.shadow_instances += n;
                            stats.shadow_draws += 1;
                            stats.shadow_triangles += n * (vertices / 3);
                        } else {
                            stats.visible += n;
                            stats.lod_counts[slot] += n;
                            stats.draws += 1;
                            stats.triangles += n * (vertices / 3);
                        }
                    }
                },
            )
        }
    }
}
