//! Fixed-size material attachments and the full-screen lighting pipeline.
use super::*;
pub(super) struct Deferred {
    pub material: [Handle; 3],
    pub geometry: Handle,
    lighting: Handle,
    group: Handle,
    shadow: Handle,
}
impl Deferred {
    pub fn new(
        ctx: &GpuContext,
        size: [u32; 2],
        depth: &Handle,
        layouts: &[Raw],
        desc: &ffi::RenderPipelineDescriptor,
        features: [bool; 2],
        shadow: Option<&ShadowMap>,
    ) -> Result<Self, BackendError> {
        let [taa, ao] = features;
        let api = ctx.api();
        let device = ctx.device();
        let material = [
            post::color_target(ctx, size, post::RGBA16_FLOAT, 1)?,
            post::color_target(ctx, size, post::RGBA16_FLOAT, 1)?,
            post::color_target(ctx, size, post::RGBA16_FLOAT, 1)?,
        ];
        let entries = [0, 1, 2, 3].map(|binding| ffi::BindGroupLayoutEntry {
            binding,
            visibility: ffi::WGPU_SHADER_STAGE_FRAGMENT,
            texture: ffi::TextureBindingLayout {
                sample_type: if binding == 3 {
                    4
                } else {
                    ffi::WGPU_TEXTURE_SAMPLE_TYPE_FLOAT
                },
                view_dimension: ffi::WGPU_TEXTURE_VIEW_DIMENSION_2D,
                ..Default::default()
            },
            ..Default::default()
        });
        // SAFETY: creation calls consume descriptors synchronously, views retain textures.
        unsafe {
            let layout = Handle::new(
                (api.device_create_bind_group_layout)(
                    device,
                    &ffi::BindGroupLayoutDescriptor {
                        entry_count: 4,
                        entries: entries.as_ptr(),
                        ..Default::default()
                    },
                ),
                api.bind_group_layout_release,
                "G-buffer layout",
            )?;
            let views = [material[0].0, material[1].0, material[2].0, depth.0];
            let entries = [0, 1, 2, 3].map(|binding| ffi::BindGroupEntry {
                binding,
                texture_view: views[binding as usize],
                ..Default::default()
            });
            let group = Handle::new(
                (api.device_create_bind_group)(
                    device,
                    &ffi::BindGroupDescriptor {
                        layout: layout.0,
                        entry_count: 4,
                        entries: entries.as_ptr(),
                        ..Default::default()
                    },
                ),
                api.bind_group_release,
                "G-buffer textures",
            )?;
            let shadow_entries = [0, 1, 2].map(|binding| ffi::BindGroupLayoutEntry {
                binding,
                visibility: ffi::WGPU_SHADER_STAGE_FRAGMENT,
                texture: ffi::TextureBindingLayout {
                    sample_type: 4,
                    view_dimension: ffi::WGPU_TEXTURE_VIEW_DIMENSION_2D,
                    ..Default::default()
                },
                ..Default::default()
            });
            let shadow_layout = Handle::new(
                (api.device_create_bind_group_layout)(
                    device,
                    &ffi::BindGroupLayoutDescriptor {
                        entry_count: 3,
                        entries: shadow_entries.as_ptr(),
                        ..Default::default()
                    },
                ),
                api.bind_group_layout_release,
                "deferred shadow layout",
            )?;
            let dummy = if shadow.is_none() {
                Some(post::color_target(ctx, [1, 1], DEPTH32_FLOAT, 1)?)
            } else {
                None
            };
            let shadow_entries = [0, 1, 2].map(|binding| ffi::BindGroupEntry {
                binding,
                texture_view: shadow.map_or_else(
                    || dummy.as_ref().unwrap().0,
                    |s| s.views.get(binding as usize).unwrap_or(&s.views[0]).0,
                ),
                ..Default::default()
            });
            let shadow_group = Handle::new(
                (api.device_create_bind_group)(
                    device,
                    &ffi::BindGroupDescriptor {
                        layout: shadow_layout.0,
                        entry_count: 3,
                        entries: shadow_entries.as_ptr(),
                        ..Default::default()
                    },
                ),
                api.bind_group_release,
                "deferred shadow group",
            )?;
            let targets = [ffi::ColorTargetState {
                format: post::RGBA16_FLOAT,
                blend: ptr::null(),
                write_mask: ffi::WGPU_COLOR_WRITE_MASK_ALL,
                ..Default::default()
            }; 4];
            let fragment = ffi::FragmentState {
                entry_point: ffi::StringView::from_static(if taa {
                    "fs_gbuffer_motion"
                } else {
                    "fs_gbuffer"
                }),
                target_count: 3 + usize::from(taa),
                targets: targets.as_ptr(),
                ..*desc.fragment
            };
            let geometry = Handle::new(
                (api.device_create_render_pipeline)(
                    device,
                    &ffi::RenderPipelineDescriptor {
                        fragment: &fragment,
                        ..*desc
                    },
                ),
                api.render_pipeline_release,
                "material geometry pipeline",
            )?;
            let layouts = [layouts[0], layouts[1], shadow_layout.0, layout.0];
            let pl = Handle::new(
                (api.device_create_pipeline_layout)(
                    device,
                    &ffi::PipelineLayoutDescriptor {
                        bind_group_layout_count: 4,
                        bind_group_layouts: layouts.as_ptr(),
                        ..Default::default()
                    },
                ),
                api.pipeline_layout_release,
                "deferred lighting layout",
            )?;
            let fragment = ffi::FragmentState {
                entry_point: ffi::StringView::from_static(if ao {
                    "fs_deferred_ao"
                } else {
                    "fs_deferred"
                }),
                target_count: 1 + usize::from(ao),
                ..fragment
            };
            let vertex = ffi::VertexState {
                entry_point: ffi::StringView::from_static("vs_deferred"),
                buffer_count: 0,
                buffers: ptr::null(),
                ..desc.vertex
            };
            let lighting = Handle::new(
                (api.device_create_render_pipeline)(
                    device,
                    &ffi::RenderPipelineDescriptor {
                        layout: pl.0,
                        vertex,
                        fragment: &fragment,
                        depth_stencil: ptr::null(),
                        ..*desc
                    },
                ),
                api.render_pipeline_release,
                "deferred lighting pipeline",
            )?;
            Ok(Self {
                material,
                geometry,
                lighting,
                group,
                shadow: shadow_group,
            })
        }
    }
    pub fn encode(
        &self,
        ctx: &GpuContext,
        encoder: Raw,
        post: &post::Post,
        atlas: &crate::TextureRegistry,
        frame: &Handle,
    ) -> Result<(), BackendError> {
        let mut colors = vec![post.scene.0];
        if let Some(a) = &post.indirect {
            colors.push(a.view.0);
        }
        let colors: Vec<_> = colors
            .into_iter()
            .map(|view| ffi::ColorAttachment {
                view,
                depth_slice: ffi::WGPU_DEPTH_SLICE_UNDEFINED,
                load_op: ffi::WGPU_LOAD_OP_CLEAR,
                store_op: ffi::WGPU_STORE_OP_STORE,
                clear_value: ffi::ClearColor {
                    r: 0.,
                    g: 0.,
                    b: 0.,
                    a: 1.,
                },
                ..Default::default()
            })
            .collect();
        let api = ctx.api();
        // SAFETY: G-buffer render pass has ended, sampled depth is not attached here.
        unsafe {
            let pass = Handle::new(
                (api.command_encoder_begin_render_pass)(
                    encoder,
                    &ffi::RenderPassDescriptor {
                        label: ffi::StringView::from_static("deferred lighting"),
                        color_attachment_count: colors.len(),
                        color_attachments: colors.as_ptr(),
                        ..Default::default()
                    },
                ),
                api.render_pass_encoder_release,
                "deferred lighting pass",
            )?;
            (api.render_pass_encoder_set_pipeline)(pass.0, self.lighting.0);
            for (i, group) in [atlas.bind_group(), frame.0, self.shadow.0, self.group.0]
                .into_iter()
                .enumerate()
            {
                (api.render_pass_encoder_set_bind_group)(pass.0, i as u32, group, 0, ptr::null());
            }
            (api.render_pass_encoder_draw)(pass.0, 3, 1, 0, 0);
            (api.render_pass_encoder_end)(pass.0);
        }
        Ok(())
    }
}
