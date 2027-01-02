//! Optional scene-linear attachments and fullscreen passes. Compiled once per MeshPass.
use super::{ffi, graph::Pass, BackendError, GpuContext, Handle, Raw};
use std::{ffi::c_void, ptr};

pub(super) const RGBA16_FLOAT: i32 = 0x28; // WGPUTextureFormat_RGBA16Float, v29

/// Atmospheric attenuation along the camera ray. All distances are world units.
#[derive(Debug, Clone, Copy, Default)]
pub struct Fog3D {
    /// Extinction per unit at or below the base. Zero disables exponential fog.
    pub density: f32,
    /// Distance from the camera before attenuation begins.
    pub start: f32,
    /// Nonzero selects linear distance fog instead of exponential attenuation.
    pub end: f32,
    /// World Y below which density is constant.
    pub base: f32,
    /// Exponential density decay per unit above the base. Zero gives uniform fog.
    pub falloff: f32,
}
impl Fog3D {
    fn validate(self) -> Result<(), BackendError> {
        if !(0. ..=1000.).contains(&self.density)
            || !(0. ..=1000.).contains(&self.falloff)
            || !(0. ..=1e8).contains(&self.start)
            || !(0. ..=1e8).contains(&self.end)
            || !(-1e8..=1e8).contains(&self.base)
            || (self.end != 0. && (self.end - self.start < 1e-6 || self.density != 0.))
        {
            return Err(BackendError::ConfigMismatch("fog: choose density or a linear end beyond start; require finite nonnegative distances and falloff".into()));
        }
        Ok(())
    }
    pub(super) fn packed(self) -> [f32; 4] {
        [
            if self.end > 0. {
                -1. / (self.end - self.start)
            } else {
                self.density
            },
            self.start,
            self.base,
            self.falloff,
        ]
    }
}
/// Scene-referred post-processing. Independent of the environment map's input EV.
#[derive(Debug, Clone, Copy)]
pub struct PostProcess3D {
    /// Camera EV in [-16, 16], applied after combining the scene and bloom.
    pub exposure: f32,
    /// Additive bloom gain in [0, 4]. Zero omits all bloom passes and scratch targets.
    pub bloom: f32,
    /// Peak-channel threshold in linear scene units, before camera exposure.
    pub threshold: f32,
    /// Apply spatial edge smoothing to the tone-mapped SDR image.
    pub fxaa: bool,
    /// Trace water reflections against the current opaque HDR image.
    pub ssr: bool,
    /// Capture opaque geometry behind water for refraction and RGB absorption.
    pub refraction: bool,
    /// Animate foam at visible water contacts using the shared bed depth.
    pub foam: bool,
    /// Optional distance and height fog applied before transparent blending.
    pub fog: Fog3D,
    /// Camera-reprojected temporal anti-aliasing. History belongs to the mesh pass.
    pub taa: bool,
    /// Decode opaque materials to a G-buffer, then shade in screen space.
    pub deferred: bool,
    /// Composite Forward water over the deferred dry scene. Requires deferred.
    pub hybrid: bool,
    /// Deferred diagnostics: 0 lighting, 1 base color, 2 normals, 3 metallic/roughness/AO.
    pub gbuffer: u32,
    /// Visualize screen-space motion instead of the scene (requires TAA).
    pub show_motion: bool,
}
impl Default for PostProcess3D {
    fn default() -> Self {
        Self {
            exposure: 0.,
            bloom: 0.,
            threshold: 1.,
            fxaa: false,
            ssr: false,
            refraction: false,
            foam: false,
            fog: Fog3D::default(),
            taa: false,
            deferred: false,
            hybrid: false,
            gbuffer: 0,
            show_motion: false,
        }
    }
}
impl PostProcess3D {
    pub(super) fn needs_bed(self) -> bool {
        self.refraction || self.foam
    }
    /// Check settings before creating resources, including on machines without an adapter.
    pub fn validate(&self) -> Result<(), BackendError> {
        if self.show_motion && !self.taa {
            return Err(BackendError::ConfigMismatch(
                "motion visualization requires TAA".into(),
            ));
        }
        if self.gbuffer > 3 || (self.gbuffer > 0 && !self.deferred) {
            return Err(BackendError::ConfigMismatch(
                "G-buffer diagnostic requires deferred and index 0..3".into(),
            ));
        }
        if self.hybrid && (!self.deferred || self.gbuffer != 0) {
            return Err(BackendError::ConfigMismatch(
                "hybrid requires deferred lighting without G-buffer diagnostics".into(),
            ));
        }
        if self.deferred && !self.hybrid && (self.ssr || self.needs_bed()) {
            return Err(BackendError::ConfigMismatch(
                "use --hybrid or Forward for SSR/refraction/foam".into(),
            ));
        }
        self.fog.validate()?;
        if !(-16. ..=16.).contains(&self.exposure)
            || !(0. ..=4.).contains(&self.bloom)
            || !(0. ..=65504.).contains(&self.threshold)
        {
            return Err(BackendError::ConfigMismatch(
                "post: exposure -16..16 EV, bloom 0..4, threshold 0..65504".into(),
            ));
        }
        Ok(())
    }
}
/// Ambient occlusion of visible opaque surfaces in the linear HDR path.
#[derive(Debug, Clone, Copy)]
pub struct Ssao3D {
    /// Gain in [0, 4]; zero disables SSAO and all associated attachments.
    pub strength: f32,
    /// Sampling radius in scene units, in [0.001, 1000].
    pub radius: f32,
}
impl Default for Ssao3D {
    fn default() -> Self {
        Self {
            strength: 0.,
            radius: 0.65,
        }
    }
}
impl Ssao3D {
    /// Check finite values before allocating any GPU resources.
    pub fn validate(&self) -> Result<(), BackendError> {
        if !(0. ..=4.).contains(&self.strength) || !(0.001..=1000.).contains(&self.radius) {
            return Err(BackendError::ConfigMismatch(
                "ssao: strength 0..4, radius 0.001..1000".into(),
            ));
        }
        Ok(())
    }
}
pub(super) struct Auxiliary {
    pub view: Handle,
    pub msaa: Option<Handle>,
}
struct Occlusion {
    raw: Handle,
    filtered: Handle,
    estimate: Stage,
    bilateral: Stage,
    apply: Stage,
}
struct Stage {
    pipeline: Handle,
    group: Handle,
    label: &'static str,
}
struct Temporal {
    stable: Handle,
    history: Handle,
    resolve: Stage,
    store: Stage,
}
struct Bloom {
    a: Handle,
    b: Handle,
    bright: Stage,
    horizontal: Stage,
    vertical: Stage,
}
pub(super) struct Post {
    pub settings: PostProcess3D,
    pub scene: Handle,
    pub indirect: Option<Auxiliary>,
    pub water: Option<Auxiliary>,
    pub motion: Option<Auxiliary>,
    reflection: Option<(Handle, Stage)>,
    ao: Option<Occlusion>,
    bloom: Option<Bloom>,
    temporal: Option<Temporal>,
    tone: Stage,
    fxaa: Option<(Handle, Stage)>,
}

fn attachment(ctx: &GpuContext, [w, h]: [u32; 2]) -> Result<Handle, BackendError> {
    color_target(ctx, [w, h], RGBA16_FLOAT, 1)
}
pub(super) fn color_target(
    ctx: &GpuContext,
    [w, h]: [u32; 2],
    format: i32,
    samples: u32,
) -> Result<Handle, BackendError> {
    let api = ctx.api();
    let desc = ffi::TextureDescriptor {
        usage: ffi::WGPU_TEXTURE_USAGE_RENDER_ATTACHMENT
            | if samples == 1 {
                ffi::WGPU_TEXTURE_USAGE_TEXTURE_BINDING
            } else {
                0
            },
        dimension: ffi::WGPU_TEXTURE_DIMENSION_2D,
        size: ffi::Extent3D::rect(w, h),
        format,
        mip_level_count: 1,
        sample_count: samples,
        ..Default::default()
    };
    // SAFETY: view creation retains the texture; the local descriptor is read synchronously.
    unsafe {
        let tex = Handle::new(
            (api.device_create_texture)(ctx.device(), &desc),
            api.texture_release,
            "HDR target",
        )?;
        Handle::new(
            (api.texture_create_view)(tex.0, ptr::null()),
            api.texture_view_release,
            "HDR view",
        )
    }
}
impl Post {
    pub fn has_ao(&self) -> bool {
        self.ao.is_some()
    }
    pub fn final_hdr(&self) -> Raw {
        self.reflection
            .as_ref()
            .map_or(self.scene.0, |(view, _)| view.0)
    }
    pub fn new(
        ctx: &GpuContext,
        size: [u32; 2],
        settings: PostProcess3D,
        ssao: Ssao3D,
        depth: &Handle,
        frame: &Handle,
        graph: &super::graph::Graph,
    ) -> Result<Self, BackendError> {
        let samples = if graph.steps.iter().any(|s| s.resolve_color) {
            4
        } else {
            1
        };
        let keep_samples = graph.steps.iter().any(|s| s.keep_samples);
        let api = ctx.api();
        let device = ctx.device();
        let scene = attachment(ctx, size)?;
        let params = [
            settings.exposure.exp2(),
            settings.bloom,
            settings.threshold,
            ssao.strength,
            ssao.radius,
            f32::from(settings.show_motion),
            0.,
            0.,
        ];
        let bd = ffi::BufferDescriptor {
            size: 32,
            usage: ffi::WGPU_BUFFER_USAGE_UNIFORM | ffi::WGPU_BUFFER_USAGE_COPY_DST,
            ..Default::default()
        };
        // SAFETY: exactly two vec4f; queue_write_buffer copies its source before returning.
        let uniform = unsafe {
            let b = Handle::new(
                (api.device_create_buffer)(device, &bd),
                api.buffer_release,
                "post settings",
            )?;
            (api.queue_write_buffer)(ctx.queue(), b.0, 0, params.as_ptr().cast(), 32);
            b
        };
        let visibility = ffi::WGPU_SHADER_STAGE_FRAGMENT;
        let tex = |binding| ffi::BindGroupLayoutEntry {
            binding,
            visibility,
            texture: ffi::TextureBindingLayout {
                sample_type: ffi::WGPU_TEXTURE_SAMPLE_TYPE_FLOAT,
                view_dimension: ffi::WGPU_TEXTURE_VIEW_DIMENSION_2D,
                ..Default::default()
            },
            ..Default::default()
        };
        let enabled = ssao.strength > 0. || settings.ssr || settings.taa;
        let auxiliary = || -> Result<Auxiliary, BackendError> {
            Ok(Auxiliary {
                view: attachment(ctx, size)?,
                msaa: (samples > 1)
                    .then(|| color_target(ctx, size, RGBA16_FLOAT, samples))
                    .transpose()?,
            })
        };
        let indirect = (ssao.strength > 0. || settings.ssr)
            .then(auxiliary)
            .transpose()?;
        let water = settings.ssr.then(auxiliary).transpose()?;
        let motion = settings.taa.then(auxiliary).transpose()?;
        let mut entries = vec![
            tex(0),
            tex(1),
            ffi::BindGroupLayoutEntry {
                binding: 2,
                visibility,
                buffer: ffi::BufferBindingLayout {
                    binding_type: ffi::WGPU_BUFFER_BINDING_TYPE_UNIFORM,
                    min_binding_size: 32,
                    ..Default::default()
                },
                ..Default::default()
            },
        ];
        if enabled {
            let mut depth_entry = tex(3);
            depth_entry.texture.multisampled = u32::from(samples > 1);
            depth_entry.texture.sample_type = 4; // WGPUTextureSampleType_Depth, v29
            entries.push(depth_entry);
            entries.push(ffi::BindGroupLayoutEntry {
                binding: 4,
                visibility,
                buffer: ffi::BufferBindingLayout {
                    binding_type: ffi::WGPU_BUFFER_BINDING_TYPE_UNIFORM,
                    min_binding_size: super::FRAME_BYTES,
                    ..Default::default()
                },
                ..Default::default()
            });
        }
        if settings.ssr {
            entries.push(tex(5));
        }
        if settings.taa {
            entries.push(tex(6));
        }
        let layout_desc = ffi::BindGroupLayoutDescriptor {
            entries: entries.as_ptr(),
            entry_count: entries.len(),
            ..Default::default()
        };
        let src = ffi::ShaderSourceWgsl {
            chain: ffi::ChainedStruct {
                next: ptr::null_mut(),
                s_type: ffi::WGPU_STYPE_SHADER_SOURCE_WGSL,
            },
            code: ffi::StringView::from_static(if enabled && samples > 1 {
                concat!(
                    include_str!("mesh3d_post.wgsl"),
                    "\n",
                    include_str!("mesh3d_msaa_depth.wgsl"),
                    "\n",
                    include_str!("mesh3d_ssao.wgsl"),
                    "\n",
                    include_str!("mesh3d_ssr.wgsl"),
                    "\n",
                    include_str!("mesh3d_taa.wgsl")
                )
            } else if enabled {
                concat!(
                    include_str!("mesh3d_post.wgsl"),
                    "\n@group(0) @binding(3) var depth_map: texture_depth_2d;\nfn scene_depth(p:vec2i)->f32 {return textureLoad(depth_map,p,0);}\n",
                    include_str!("mesh3d_ssao.wgsl"), "\n", include_str!("mesh3d_ssr.wgsl"), "\n", include_str!("mesh3d_taa.wgsl")
                )
            } else {
                include_str!("mesh3d_post.wgsl")
            }),
        };
        let sd = ffi::ShaderModuleDescriptor {
            next_in_chain: &src as *const _ as *mut c_void,
            label: ffi::StringView::from_static("nes-post"),
        };
        // SAFETY: descriptor pointers borrow the arrays and chained WGSL above until creation returns.
        let (layout, pl, shader) = unsafe {
            let layout = Handle::new(
                (api.device_create_bind_group_layout)(device, &layout_desc),
                api.bind_group_layout_release,
                "post layout",
            )?;
            let pd = ffi::PipelineLayoutDescriptor {
                bind_group_layout_count: 1,
                bind_group_layouts: &layout.0,
                ..Default::default()
            };
            let pl = Handle::new(
                (api.device_create_pipeline_layout)(device, &pd),
                api.pipeline_layout_release,
                "post pipeline layout",
            )?;
            let shader = Handle::new(
                (api.device_create_shader_module)(device, &sd),
                api.shader_module_release,
                "post shader",
            )?;
            (layout, pl, shader)
        };
        let stage = |label: &'static str,
                     format,
                     input: &Handle,
                     glow: &Handle,
                     blend: Option<&ffi::BlendState>|
         -> Result<Stage, BackendError> {
            let bind = |binding, texture_view| ffi::BindGroupEntry {
                binding,
                texture_view,
                ..Default::default()
            };
            let mut entries = vec![
                bind(0, input.0),
                bind(1, glow.0),
                ffi::BindGroupEntry {
                    binding: 2,
                    buffer: uniform.0,
                    size: 32,
                    ..Default::default()
                },
            ];
            if enabled {
                entries.push(bind(3, depth.0));
                entries.push(ffi::BindGroupEntry {
                    binding: 4,
                    buffer: frame.0,
                    size: super::FRAME_BYTES,
                    ..Default::default()
                });
            }
            if let Some(water) = &water {
                entries.push(bind(5, water.view.0));
            }
            if let Some(m) = &motion {
                entries.push(bind(6, m.view.0));
            }
            let group_desc = ffi::BindGroupDescriptor {
                layout: layout.0,
                entry_count: entries.len(),
                entries: entries.as_ptr(),
                ..Default::default()
            };
            let name = ffi::StringView::from_static(label);
            let target = ffi::ColorTargetState {
                next_in_chain: ptr::null_mut(),
                format,
                blend: blend.map_or(ptr::null(), |b| b as *const _),
                write_mask: ffi::WGPU_COLOR_WRITE_MASK_ALL,
            };
            let fragment = ffi::FragmentState {
                next_in_chain: ptr::null_mut(),
                module: shader.0,
                entry_point: name,
                constant_count: 0,
                constants: ptr::null(),
                target_count: 1,
                targets: &target,
            };
            let desc = ffi::RenderPipelineDescriptor {
                next_in_chain: ptr::null_mut(),
                label: name,
                layout: pl.0,
                vertex: ffi::VertexState {
                    next_in_chain: ptr::null_mut(),
                    module: shader.0,
                    entry_point: ffi::StringView::from_static("fullscreen"),
                    constant_count: 0,
                    constants: ptr::null(),
                    buffer_count: 0,
                    buffers: ptr::null(),
                },
                primitive: ffi::PrimitiveState {
                    next_in_chain: ptr::null_mut(),
                    topology: ffi::WGPU_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST,
                    strip_index_format: ffi::WGPU_INDEX_FORMAT_UNDEFINED,
                    front_face: ffi::WGPU_FRONT_FACE_CCW,
                    cull_mode: ffi::WGPU_CULL_MODE_NONE,
                    unclipped_depth: 0,
                },
                depth_stencil: ptr::null(),
                multisample: ffi::MultisampleState {
                    next_in_chain: ptr::null_mut(),
                    count: if matches!(label, "apply_ao" | "water_ssr_msaa") {
                        samples
                    } else {
                        1
                    },
                    mask: u32::MAX,
                    alpha_to_coverage_enabled: 0,
                },
                fragment: &fragment,
            };
            // SAFETY: descriptors stay in scope, and groups retain the referenced views and uniform.
            unsafe {
                Ok(Stage {
                    group: Handle::new(
                        (api.device_create_bind_group)(device, &group_desc),
                        api.bind_group_release,
                        "post group",
                    )?,
                    pipeline: Handle::new(
                        (api.device_create_render_pipeline)(device, &desc),
                        api.render_pipeline_release,
                        label,
                    )?,
                    label,
                })
            }
        };
        let ao = if ssao.strength > 0. {
            let indirect = &indirect.as_ref().expect("AO auxiliary").view;
            let half = size.map(|n| n.div_ceil(2));
            let raw = attachment(ctx, half)?;
            let filtered = attachment(ctx, half)?;
            // HDR -= indirect * occlusion. Fixed-function blending avoids sampling the
            // active color target and keeps alpha untouched for the later BLEND pass.
            let subtract = ffi::BlendState {
                color: ffi::BlendComponent {
                    operation: ffi::WGPU_BLEND_OPERATION_REVERSE_SUBTRACT,
                    src_factor: ffi::WGPU_BLEND_FACTOR_ONE,
                    dst_factor: ffi::WGPU_BLEND_FACTOR_ONE,
                },
                alpha: ffi::BlendComponent {
                    operation: ffi::WGPU_BLEND_OPERATION_ADD,
                    src_factor: ffi::WGPU_BLEND_FACTOR_ZERO,
                    dst_factor: ffi::WGPU_BLEND_FACTOR_ONE,
                },
            };
            Some(Occlusion {
                estimate: stage("estimate_ao", RGBA16_FLOAT, indirect, indirect, None)?,
                bilateral: stage("bilateral_ao", RGBA16_FLOAT, &raw, &raw, None)?,
                apply: stage(
                    "apply_ao",
                    RGBA16_FLOAT,
                    &filtered,
                    indirect,
                    Some(&subtract),
                )?,

                raw,
                filtered,
            })
        } else {
            None
        };
        let reflection = if settings.ssr {
            let rays = &indirect.as_ref().expect("SSR auxiliary").view;
            Some((
                attachment(ctx, size)?,
                stage(
                    if keep_samples {
                        "water_ssr_msaa"
                    } else {
                        "water_ssr"
                    },
                    RGBA16_FLOAT,
                    &scene,
                    rays,
                    None,
                )?,
            ))
        } else {
            None
        };
        let hdr = reflection.as_ref().map_or(&scene, |(view, _)| view);
        let temporal = if settings.taa {
            let history = attachment(ctx, size)?;
            let stable = attachment(ctx, size)?;
            let resolve = stage("taa_resolve", RGBA16_FLOAT, hdr, &history, None)?;
            let store = stage("store_history", RGBA16_FLOAT, &stable, &stable, None)?;
            Some(Temporal {
                history,
                stable,
                resolve,
                store,
            })
        } else {
            None
        };
        let hdr = temporal.as_ref().map_or(hdr, |t| &t.stable);
        // For single-input filters alias the read-only input,
        // never the output attachment. The graph verifies Bright and Bloom do not overlap.
        let bloom = if settings.bloom > 0. {
            let small = size.map(|dim| dim.div_ceil(4));
            let a = attachment(ctx, small)?;
            let b = attachment(ctx, small)?;
            Some(Bloom {
                bright: stage("bright_pass", RGBA16_FLOAT, hdr, hdr, None)?,
                horizontal: stage("blur_x", RGBA16_FLOAT, &a, &a, None)?,
                vertical: stage("blur_y", RGBA16_FLOAT, &b, &b, None)?,
                a,
                b,
            })
        } else {
            None
        };
        let fxaa = if settings.fxaa {
            let format = ffi::WGPU_TEXTURE_FORMAT_RGBA8_UNORM;
            let input = color_target(ctx, size, format, 1)?;
            let filter = stage("fxaa", format, &input, &input, None)?;
            Some((input, filter))
        } else {
            None
        };
        let tone = stage(
            "tone_map",
            ffi::WGPU_TEXTURE_FORMAT_RGBA8_UNORM,
            hdr,
            bloom.as_ref().map_or(hdr, |b| &b.a),
            None,
        )?;
        Ok(Self {
            settings,
            scene,
            water,
            motion,
            indirect,
            reflection,
            temporal,
            ao,
            bloom,
            tone,
            fxaa,
        })
    }
    pub fn encode(
        &self,
        ctx: &GpuContext,
        encoder: Raw,
        step: super::graph::Step,
        output: Raw,
        msaa: Option<&Handle>,
    ) -> Result<(), BackendError> {
        let (stage, view) = match (step.pass, &self.bloom) {
            (Pass::Ssao | Pass::Bilateral | Pass::ApplyAo, _) => {
                let a = self.ao.as_ref().expect("compiled SSAO");
                match step.pass {
                    Pass::Ssao => (&a.estimate, a.raw.0),
                    Pass::Bilateral => (&a.bilateral, a.filtered.0),
                    _ => (&a.apply, msaa.map_or(self.scene.0, |v| v.0)),
                }
            }
            (Pass::WaterSsr, _) => (
                &self.reflection.as_ref().expect("compiled SSR").1,
                if step.load_color {
                    msaa.expect("preserved samples").0
                } else {
                    self.final_hdr()
                },
            ),
            (Pass::TaaResolve | Pass::StoreHistory, _) => {
                let t = self.temporal.as_ref().expect("compiled TAA");
                if step.pass == Pass::TaaResolve {
                    (&t.resolve, t.stable.0)
                } else {
                    (&t.store, t.history.0)
                }
            }
            (Pass::BloomExtract, Some(b)) => (&b.bright, b.a.0),
            (Pass::BlurX, Some(b)) => (&b.horizontal, b.b.0),
            (Pass::BlurY, Some(b)) => (&b.vertical, b.a.0),
            (Pass::ToneMap, _) => (
                &self.tone,
                self.fxaa.as_ref().map_or(output, |(input, _)| input.0),
            ),
            (Pass::Fxaa, _) => (&self.fxaa.as_ref().expect("compiled FXAA").1, output),
            _ => unreachable!("post graph and attachments must agree"),
        };
        let api = ctx.api();
        let color = ffi::ColorAttachment {
            next_in_chain: ptr::null_mut(),
            view,
            depth_slice: ffi::WGPU_DEPTH_SLICE_UNDEFINED,
            resolve_target: if step.resolve_color {
                self.scene.0
            } else {
                ptr::null_mut()
            },
            load_op: if step.load_color {
                ffi::WGPU_LOAD_OP_LOAD
            } else {
                ffi::WGPU_LOAD_OP_CLEAR
            },
            store_op: if step.resolve_color && !step.keep_samples {
                ffi::WGPU_STORE_OP_DISCARD
            } else {
                ffi::WGPU_STORE_OP_STORE
            },
            clear_value: ffi::ClearColor {
                r: 0.,
                g: 0.,
                b: 0.,
                a: 1.,
            },
        };
        let desc = ffi::RenderPassDescriptor {
            next_in_chain: ptr::null_mut(),
            label: ffi::StringView::from_static(stage.label),
            color_attachment_count: 1,
            color_attachments: &color,
            depth_stencil_attachment: ptr::null(),
            occlusion_query_set: ptr::null_mut(),
            timestamp_writes: ptr::null(),
        };
        // SAFETY: the graph ends the preceding pass first. No vertex buffers or depth attachment.
        unsafe {
            let pass = Handle::new(
                (api.command_encoder_begin_render_pass)(encoder, &desc),
                api.render_pass_encoder_release,
                stage.label,
            )?;
            (api.render_pass_encoder_set_pipeline)(pass.0, stage.pipeline.0);
            (api.render_pass_encoder_set_bind_group)(pass.0, 0, stage.group.0, 0, ptr::null());
            (api.render_pass_encoder_draw)(pass.0, 3, 1, 0, 0);
            (api.render_pass_encoder_end)(pass.0);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn deferred_validates_diagnostics_and_water_options() {
        let base = PostProcess3D {
            deferred: true,
            ..Default::default()
        };
        for gbuffer in 0..4 {
            assert!(PostProcess3D { gbuffer, ..base }.validate().is_ok());
        }
        for p in [
            PostProcess3D { gbuffer: 4, ..base },
            PostProcess3D {
                deferred: false,
                gbuffer: 1,
                ..base
            },
            PostProcess3D { ssr: true, ..base },
            PostProcess3D {
                refraction: true,
                ..base
            },
            PostProcess3D { foam: true, ..base },
        ] {
            assert!(p.validate().is_err());
        }
    }

    use super::*;
    #[test]
    fn fog_modes_are_exclusive_and_finite() {
        let zero = Fog3D::default();
        assert_eq!(zero.packed(), [0.; 4]);
        let linear = Fog3D {
            start: 3.,
            end: 7.,
            base: -2.,
            falloff: 0.25,
            ..zero
        };
        assert_eq!(linear.packed(), [-0.25, 3., -2., 0.25]);
        assert!(linear.validate().is_ok());
        for fog in [
            Fog3D {
                start: 7.,
                ..linear
            },
            Fog3D { end: 1e-40, ..zero },
            Fog3D {
                density: 1.,
                ..linear
            },
            Fog3D {
                density: -1.,
                ..zero
            },
            Fog3D {
                base: f32::INFINITY,
                ..zero
            },
            Fog3D {
                falloff: f32::NAN,
                ..zero
            },
        ] {
            assert!(PostProcess3D {
                fog,
                ..Default::default()
            }
            .validate()
            .is_err());
        }
    }
    #[test]
    fn ssao_limits() {
        for (strength, radius) in [
            (f32::NAN, 1.),
            (-0.1, 1.),
            (5., 1.),
            (1., 0.),
            (1., f32::INFINITY),
            (1., 1001.),
        ] {
            assert!(Ssao3D { strength, radius }.validate().is_err());
        }
        assert_eq!(Ssao3D::default().strength, 0.);
        assert!(Ssao3D::default().validate().is_ok());
    }
    #[test]
    fn validate_camera_and_bloom_ranges() {
        for (exposure, bloom, threshold) in [
            (f32::NAN, 0., 1.),
            (-17., 1., 1.),
            (0., f32::INFINITY, 1.),
            (0., -0.01, 1.),
            (0., 0., -1.),
            (0., 0., 65505.),
        ] {
            assert!(PostProcess3D {
                exposure,
                bloom,
                threshold,
                ..Default::default()
            }
            .validate()
            .is_err());
        }
        assert!(PostProcess3D::default().validate().is_ok());
    }
}
