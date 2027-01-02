//! Experimental offscreen triangle pipeline. No scene or asset dependencies.
use crate::{ffi, BackendError, FrameImage, GpuContext, RenderTarget};
use std::{ffi::c_void, ptr};
type Raw = *mut c_void;
// webgpu.h from wgpu-native v29.0.1.1. Each stencil face contains four C enums.
const DEPTH32_FLOAT: i32 = 0x30;
#[repr(C)]
struct DepthState {
    chain: Raw,
    format: i32,
    write: i32,
    compare: i32,
    front: [i32; 4],
    back: [i32; 4],
    read_mask: u32,
    write_mask: u32,
    bias: i32,
    slope: f32,
    clamp: f32,
}
#[repr(C)]
struct DepthAttachment {
    chain: Raw,
    view: Raw,
    load: i32,
    store: i32,
    clear: f32,
    read_only: u32,
    stencil_load: i32,
    stencil_store: i32,
    stencil_clear: u32,
    stencil_read_only: u32,
}
struct Handle(Raw, unsafe extern "system" fn(Raw));
impl Handle {
    fn new(
        raw: Raw,
        release: unsafe extern "system" fn(Raw),
        name: &'static str,
    ) -> Result<Self, BackendError> {
        if raw.is_null() {
            Err(BackendError::NullHandle(name))
        } else {
            Ok(Self(raw, release))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { (self.1)(self.0) }
    }
}
#[path = "mesh3d_environment.rs"]
mod environment;
#[path = "mesh3d_sky.rs"]
mod sky;
#[path = "mesh3d_texture.rs"]
mod texture;
pub use environment::EnvironmentMap;
pub use nes_render_api::frame3d::{Lighting, LocalLight, SurfaceResponse};
pub use texture::{Address3D, Sampler3D, TextureStats3D};
#[path = "mesh3d_cluster.rs"]
mod cluster;
#[path = "mesh3d_deferred.rs"]
mod deferred;
#[path = "mesh3d_graph.rs"]
mod graph;
pub use cluster::{ClusterStats3D, LightMode3D};
#[path = "mesh3d_post.rs"]
mod post;
pub use post::{Fog3D, PostProcess3D, Ssao3D};

/// Optional features for a fixed-size offscreen pass. Defaults preserve RGBA8 output.
#[derive(Default)]
pub struct MeshOptions3D<'a> {
    /// Local light selection and optional diagnostics.
    pub lighting: LightMode3D,
    /// Render a directional shadow map.
    pub shadows: bool,
    /// Prefiltered sky and indirect lighting.
    pub environment: Option<&'a EnvironmentMap>,
    /// Keep scene radiance linear through transparency, then map to sRGB.
    pub post: Option<PostProcess3D>,
}
#[path = "mesh3d_instances.rs"]
mod instances;
pub use instances::{DrawStats3D, InstanceBatch3D, Lod3D};
#[path = "mesh3d_csm.rs"]
mod csm;
#[path = "mesh3d_temporal.rs"]
mod temporal;
const FRAME_ROWS: usize = 30;
const FRAME_BYTES: u64 = FRAME_ROWS as u64 * 16;

/// Additional offscreen effects; defaults keep the original shadow path.
#[derive(Default)]
pub struct MeshEffects3D {
    /// Four coverage samples per main-scene pixel. Shadows stay single-sampled.
    pub msaa4: bool,
    /// Optional screen-space ambient occlusion.
    pub ssao: Ssao3D,
    /// Enables three directional cascades out to this positive camera distance.
    /// Overrides MeshOptions3D::shadows, including when it is false.
    pub cascade_distance: Option<f32>,
}
/// Static positions (xyz), unit normals and linear numeric RGB values in [0,1].
#[derive(Clone, Copy)]
pub struct Vertex3D {
    /// World-space position.
    pub position: [f32; 3],
    /// World-space normal.
    pub normal: [f32; 3],
    /// Base color before lighting.
    pub color: [f32; 3],
    /// Material response for this vertex.
    pub surface: SurfaceResponse,
    /// Signed rest depth above a heightfield. Some selects untextured horizontal water.
    pub water_depth: Option<f32>,
}
/// Tightly packed RGBA8; alpha is linear, independent of RGB encoding.
pub struct Texture3DInput {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Top row first.
    pub rgba: Vec<u8>,
}
/// Three normalized top-left UVs and their shared texture, fixed across pose updates.
#[derive(Clone)]
pub struct SurfaceMap {
    /// Immutable texels shared by all instances.
    pub texture: std::rc::Rc<Texture3DInput>,
    /// Coordinates in triangle vertex order.
    pub uv: [[f32; 2]; 3],
    /// Optional additional channels sharing UV0. Kept out of the dynamic vertex stream.
    pub detail: Option<std::rc::Rc<PbrMaps>>,
}
/// Coverage of the base-color texture. Opaque ignores both alpha sources.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum AlphaMode {
    /// Write depth normally.
    #[default]
    Opaque,
    /// Keep fragments where texture alpha times factor reaches cutoff.
    Mask {
        /// Base color alpha.
        factor: f32,
        /// Inclusive threshold.
        cutoff: f32,
    },
    /// Straight source-over with base color alpha as multiplier.
    Blend(f32),
}
/// Linear data maps and sRGB emissive map. Factors follow glTF 2.0.
pub struct PbrMaps {
    /// Base-color coverage, fixed for the lifetime of the mesh pass.
    pub alpha: AlphaMode,
    /// Shade both sides, inverting the shading normal on back faces.
    pub double_sided: bool,
    /// Base color, metallic-roughness, AO, normal and emissive, respectively.
    pub samplers: [Sampler3D; 5],
    /// Roughness G, metalness B, occlusion R, tangent normals RGB, emission RGB.
    /// The first two channels share one map, so there are four slots.
    pub maps: [Option<std::rc::Rc<Texture3DInput>>; 4],
    /// XY multiplier for the tangent-space normal.
    pub normal_scale: f32,
    /// Occlusion blend on indirect lighting.
    pub strength: f32,
    /// Linear emissive RGB multiplier.
    pub emission: [f32; 3],
}
struct ShadowMap {
    views: Vec<Handle>,
    distance: Option<f32>,
    group: Handle,
    layout: Handle,
}
impl ShadowMap {
    fn new(ctx: &GpuContext, distance: Option<f32>) -> Result<Self, BackendError> {
        let api = ctx.api();
        let device = ctx.device();
        let desc = ffi::TextureDescriptor {
            usage: ffi::WGPU_TEXTURE_USAGE_RENDER_ATTACHMENT
                | ffi::WGPU_TEXTURE_USAGE_TEXTURE_BINDING,
            dimension: ffi::WGPU_TEXTURE_DIMENSION_2D,
            size: ffi::Extent3D::rect(csm::SIZE, csm::SIZE),
            format: DEPTH32_FLOAT,
            mip_level_count: 1,
            sample_count: 1,
            ..Default::default()
        };
        // SAFETY: all descriptors and their entries remain live during each synchronous call.
        unsafe {
            let count = if distance.is_some() { 3 } else { 1 };
            let mut views = Vec::with_capacity(count);
            for _ in 0..count {
                let tex = Handle::new(
                    (api.device_create_texture)(device, &desc),
                    api.texture_release,
                    "shadow texture",
                )?;
                let view = Handle::new(
                    (api.texture_create_view)(tex.0, ptr::null()),
                    api.texture_view_release,
                    "shadow view",
                )?;
                views.push(view);
            }
            let entries: Vec<_> = (0..count)
                .map(|i| ffi::BindGroupLayoutEntry {
                    binding: i as u32,
                    visibility: ffi::WGPU_SHADER_STAGE_FRAGMENT,
                    texture: ffi::TextureBindingLayout {
                        sample_type: 4, // WGPUTextureSampleType_Depth (v29)
                        view_dimension: ffi::WGPU_TEXTURE_VIEW_DIMENSION_2D,
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .collect();
            let desc = ffi::BindGroupLayoutDescriptor {
                entry_count: count,
                entries: entries.as_ptr(),
                ..Default::default()
            };
            let layout = Handle::new(
                (api.device_create_bind_group_layout)(device, &desc),
                api.bind_group_layout_release,
                "shadow layout",
            )?;
            let entries: Vec<_> = views
                .iter()
                .enumerate()
                .map(|(i, view)| ffi::BindGroupEntry {
                    binding: i as u32,
                    texture_view: view.0,
                    ..Default::default()
                })
                .collect();
            let desc = ffi::BindGroupDescriptor {
                layout: layout.0,
                entry_count: count,
                entries: entries.as_ptr(),
                ..Default::default()
            };
            let group = Handle::new(
                (api.device_create_bind_group)(device, &desc),
                api.bind_group_release,
                "shadow binding",
            )?;
            Ok(Self {
                views,
                distance,
                layout,
                group,
            })
        }
    }
}
struct WaterBed {
    color: Handle,
    depth: Handle,
    pipeline: Handle,
    // Bound only while shading the main opaque pass, never while writing the bed.
    receiver_group: Handle,
}
/// Offscreen renderer for one fixed-size triangle list, reused across camera updates.
pub struct MeshPass<'a> {
    ctx: &'a GpuContext,
    target: RenderTarget,
    msaa: Option<Handle>,
    graph: graph::Graph,
    grid: Option<cluster::Grid>,
    post: Option<post::Post>,
    deferred: Option<deferred::Deferred>,
    bed: Option<WaterBed>,
    pipeline: Handle,
    blend: Option<Handle>,
    queues: DrawQueues,
    view: Handle,
    vertices: Handle,
    prior_vertices: Option<Handle>,
    dirty_vertices: Option<std::ops::Range<u64>>,
    frame: Handle,
    frame_group: Handle,
    instances: instances::Instances,
    count: u32,
    atlas: crate::TextureRegistry,
    texture_stats: TextureStats3D,
    uv: Handle,
    shadow: Option<(ShadowMap, Vec<Handle>)>,
    temporal: Option<temporal::History>,
    water_phase: f32,
    environment: [f32; 4],
}
#[derive(Default)]
struct DrawQueues {
    // Source ranges include the internal three-vertex sky prefix.
    solid: Vec<std::ops::Range<u32>>,
    // Sorted by source offset for partial updates. Sort only the scratch list by depth.
    transparent: Vec<(u32, [f32; 3])>,
    order: Vec<(u32, f32)>,
}
impl DrawQueues {
    fn new(vertices: &[Vertex3D], maps: &[Option<SurfaceMap>]) -> Self {
        let mut q = Self::default();
        let mut start = 3;
        for (i, m) in maps.iter().enumerate() {
            if matches!(
                m.as_ref().and_then(|m| m.detail.as_ref()).map(|d| d.alpha),
                Some(AlphaMode::Blend(_))
            ) {
                let offset = 3 + i as u32 * 3;
                if offset > start {
                    q.solid.push(start..offset);
                }
                q.transparent.push((offset, [0.; 3]));
                start = offset + 3;
            }
        }
        let end = vertices.len() as u32 + 3;
        if start < end {
            q.solid.push(start..end);
        }
        q.update(0, vertices);
        q
    }
    fn update(&mut self, first: usize, vertices: &[Vertex3D]) {
        let base = 3 + first as u32 * 3;
        let slot = self.transparent.partition_point(|(off, _)| *off < base);
        for (off, center) in &mut self.transparent[slot..] {
            let k = (*off - base) as usize;
            if k >= vertices.len() {
                break;
            }
            *center = std::array::from_fn(|j| {
                vertices[k..k + 3]
                    .iter()
                    .map(|v| v.position[j])
                    .sum::<f32>()
                    / 3.
            });
        }
    }
    fn sort(&mut self, forward: [f32; 4]) {
        self.order.clear();
        self.order.extend(
            self.transparent
                .iter()
                .map(|&(off, [x, y, z])| (off, x * forward[0] + y * forward[1] + z * forward[2])),
        );
        self.order
            .sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    }
}
impl<'a> MeshPass<'a> {
    /// Logical surface payload and reserved RGBA atlas space for this pass.
    pub fn texture_stats(&self) -> TextureStats3D {
        self.texture_stats
    }
    /// Upload a whole triangle list once and allocate matching color and depth targets.
    pub fn new(
        ctx: &'a GpuContext,
        width: u32,
        height: u32,
        vertices: &[Vertex3D],
    ) -> Result<Self, BackendError> {
        Self::with_maps(ctx, width, height, vertices, &[])
    }
    /// Supply one optional mapping per triangle, or an empty slice for flat shading.
    pub fn with_maps(
        ctx: &'a GpuContext,
        width: u32,
        height: u32,
        vertices: &[Vertex3D],
        maps: &[Option<SurfaceMap>],
    ) -> Result<Self, BackendError> {
        Self::configured(ctx, width, height, vertices, maps, false)
    }
    /// Opt into a 1024² directional shadow map for scenes within six units of the origin.
    pub fn configured(
        ctx: &'a GpuContext,
        width: u32,
        height: u32,
        vertices: &[Vertex3D],
        maps: &[Option<SurfaceMap>],
        shadows: bool,
    ) -> Result<Self, BackendError> {
        Self::with_environment(ctx, width, height, vertices, maps, shadows, None)
    }
    /// Optionally upload a baked environment for sky and PBR lighting.
    pub fn with_environment(
        ctx: &'a GpuContext,
        width: u32,
        height: u32,
        vertices: &[Vertex3D],
        maps: &[Option<SurfaceMap>],
        shadows: bool,
        environment: Option<&EnvironmentMap>,
    ) -> Result<Self, BackendError> {
        Self::with_instances(
            ctx,
            [width, height],
            vertices,
            maps,
            shadows,
            environment,
            &[],
        )
    }
    /// Static object-space triangles in batch order. Empty batches use world-space vertices.
    pub fn with_instances(
        ctx: &'a GpuContext,
        [width, height]: [u32; 2],
        vertices: &[Vertex3D],
        maps: &[Option<SurfaceMap>],
        shadows: bool,
        environment: Option<&EnvironmentMap>,
        batches: &[InstanceBatch3D],
    ) -> Result<Self, BackendError> {
        Self::with_options(
            ctx,
            [width, height],
            vertices,
            maps,
            batches,
            MeshOptions3D {
                shadows,
                environment,
                post: None,
                lighting: LightMode3D::Forward,
            },
        )
    }
    /// Build once per resolution and feature set; reuse across camera/pose changes.
    pub fn with_options(
        ctx: &'a GpuContext,
        [width, height]: [u32; 2],
        vertices: &[Vertex3D],
        maps: &[Option<SurfaceMap>],
        batches: &[InstanceBatch3D],
        options: MeshOptions3D<'_>,
    ) -> Result<Self, BackendError> {
        Self::with_ssao(
            ctx,
            [width, height],
            vertices,
            maps,
            batches,
            options,
            Ssao3D::default(),
        )
    }
    /// Like with_options, with optional screen-space occlusion before transparency.
    pub fn with_ssao(
        ctx: &'a GpuContext,
        [width, height]: [u32; 2],
        vertices: &[Vertex3D],
        maps: &[Option<SurfaceMap>],
        batches: &[InstanceBatch3D],
        options: MeshOptions3D<'_>,
        ssao: Ssao3D,
    ) -> Result<Self, BackendError> {
        Self::with_effects(
            ctx,
            [width, height],
            vertices,
            maps,
            batches,
            options,
            MeshEffects3D {
                ssao,
                ..Default::default()
            },
        )
    }
    /// Build a reusable pass with optional cascaded shadows and screen-space effects.
    pub fn with_effects(
        ctx: &'a GpuContext,
        [width, height]: [u32; 2],
        vertices: &[Vertex3D],
        maps: &[Option<SurfaceMap>],
        batches: &[InstanceBatch3D],
        options: MeshOptions3D<'_>,
        effects: MeshEffects3D,
    ) -> Result<Self, BackendError> {
        let MeshEffects3D {
            msaa4,
            ssao,
            cascade_distance,
        } = effects;
        let cascaded = cascade_distance.is_some();
        if cascade_distance.is_some_and(|d| !(d > 0. && d <= 1e6)) {
            return Err(BackendError::ConfigMismatch(
                "invalid cascade distance".into(),
            ));
        }
        ssao.validate()?;
        let ao = ssao.strength > 0.;
        let MeshOptions3D {
            lighting,
            shadows,
            environment,
            post,
        } = options;
        let deferred = post.is_some_and(|s| s.deferred);
        let hybrid = post.is_some_and(|s| s.hybrid);
        if deferred && (msaa4 || (!hybrid && vertices.iter().any(|v| v.water_depth.is_some()))) {
            return Err(BackendError::ConfigMismatch(
                "deferred requires single sampling; use --hybrid for water or Forward for MSAA4"
                    .into(),
            ));
        }
        let taa = post.is_some_and(|s| s.taa);
        let ssr = post.is_some_and(|s| s.ssr);
        let shadows = shadows || cascaded;
        let layers = if cascaded { 3 } else { usize::from(shadows) };
        if let Some(settings) = post {
            settings.validate()?;
        }
        if (!maps.is_empty() && maps.len() != vertices.len() / 3)
            || vertices.is_empty()
            || vertices.len() % 3 != 0
            || vertices.len() > (u32::MAX as usize - 3) / 48
        {
            return Err(BackendError::ConfigMismatch("invalid triangle list".into()));
        }
        Self::check_water(vertices)?;
        let queues = DrawQueues::new(vertices, maps);
        if !batches.is_empty() && !queues.transparent.is_empty() {
            return Err(BackendError::ConfigMismatch(
                "BLEND requires sorted world geometry".into(),
            ));
        }
        let mut graph = graph::Graph::build(
            false,
            shadows,
            !queues.transparent.is_empty(),
            post,
            ao,
            lighting,
        )?;
        let instances =
            instances::Instances::new(ctx, vertices, batches, [width, height], layers, taa)?;
        graph.shadow_maps = layers;
        if msaa4 {
            graph.enable_msaa();
        }
        let samples = if msaa4 { 4 } else { 1 };
        let target = RenderTarget::with_padded_size(ctx, width, height)?;
        let api = ctx.api();
        let device = ctx.device();
        let mut pool = texture::Pool::new(ctx, maps, environment.is_some())?;
        let environment = if let Some(map) = environment {
            let key = pool.upload(
                ctx,
                EnvironmentMap::WIDTH,
                EnvironmentMap::HEIGHT,
                &map.rgba,
            )?;
            pool.atlas
                .sample_info(key)
                .ok_or_else(|| BackendError::ConfigMismatch("missing environment map".into()))?
                .1
        } else {
            [0.; 4]
        };
        let mut uvs = vec![[0f32; 4]; vertices.len() + 3];
        for (i, map) in maps.iter().enumerate() {
            if let Some(map) = map {
                let index = pool.index(map);
                for (k, [u, v]) in map.uv.iter().copied().enumerate() {
                    if !u.is_finite() || !v.is_finite() || u.abs().max(v.abs()) > 65536. {
                        return Err(BackendError::ConfigMismatch("invalid surface UV".into()));
                    }
                    uvs[3 + i * 3 + k] = [u, v, (index + 2) as f32, pool.table as f32];
                }
            }
        }
        let atlas = pool.atlas;
        let mut texture_stats = pool.stats;
        texture_stats.atlas_bytes = atlas.capacity() as usize * 256 * 256 * 4;
        let shadow = shadows
            .then(|| ShadowMap::new(ctx, cascade_distance))
            .transpose()?;
        // Frame and lighting data are shared across all instances and both passes.
        let frame = unsafe {
            let desc = ffi::BufferDescriptor {
                size: FRAME_BYTES,
                usage: ffi::WGPU_BUFFER_USAGE_UNIFORM | ffi::WGPU_BUFFER_USAGE_COPY_DST,
                ..Default::default()
            };
            Handle::new(
                (api.device_create_buffer)(device, &desc),
                api.buffer_release,
                "frame uniform",
            )?
        };
        let grid = cluster::Grid::new(ctx, &frame, [width, height], lighting)?;
        let (frame_layout, frame_group) = cluster::bindings(ctx, &frame, grid.as_ref(), false)?;
        let mut layouts = vec![atlas.bind_group_layout(), frame_layout.0];
        if let Some(map) = &shadow {
            layouts.push(map.layout.0);
        }
        let pl_desc = ffi::PipelineLayoutDescriptor {
            bind_group_layout_count: layouts.len(),
            bind_group_layouts: layouts.as_ptr(),
            ..Default::default()
        };
        let pl = Handle::new(
            unsafe { (api.device_create_pipeline_layout)(device, &pl_desc) },
            api.pipeline_layout_release,
            "mesh layout",
        )?;
        let format = if post.is_some() {
            post::RGBA16_FLOAT
        } else {
            ffi::WGPU_TEXTURE_FORMAT_RGBA8_UNORM
        };
        let msaa = msaa4
            .then(|| post::color_target(ctx, [width, height], format, samples))
            .transpose()?;
        let tex = ffi::TextureDescriptor {
            usage: ffi::WGPU_TEXTURE_USAGE_RENDER_ATTACHMENT
                | if ao || ssr || taa || deferred {
                    ffi::WGPU_TEXTURE_USAGE_TEXTURE_BINDING
                } else {
                    0
                },
            dimension: ffi::WGPU_TEXTURE_DIMENSION_2D,
            size: ffi::Extent3D::rect(width, height),
            format: DEPTH32_FLOAT,
            mip_level_count: 1,
            sample_count: samples,
            ..Default::default()
        };
        // All descriptors borrow local storage only for their synchronous creation calls.
        let texture = Handle::new(
            unsafe { (api.device_create_texture)(device, &tex) },
            api.texture_release,
            "depth texture",
        )?;
        let view = Handle::new(
            unsafe { (api.texture_create_view)(texture.0, ptr::null()) },
            api.texture_view_release,
            "depth view",
        )?;
        // Compile two actual shader variants: Forward retains its original uniform-only layout.
        macro_rules! mesh_shader {
            ($linear:literal, small) => {concat!("const LINEAR_OUTPUT = ",$linear,";\n",include_str!("mesh3d.wgsl"),include_str!("mesh3d_sky.wgsl"),include_str!("mesh3d_fog.wgsl"),include_str!("mesh3d_water.wgsl"),include_str!("mesh3d_csm.wgsl"),include_str!("mesh3d_motion.wgsl"),include_str!("mesh3d_deferred.wgsl"),
                "\nfn accumulate(in:Out,b:Brdf,initial:vec3f)->vec3f {return initial + local_light(in,frame[6],in.rgb0,in.axis0,b) + local_light(in,in.pos1,in.rgb1,in.axis1,b);}")};
            ($linear:literal, many) => {concat!("const LINEAR_OUTPUT = ",$linear,";\n",include_str!("mesh3d.wgsl"),include_str!("mesh3d_sky.wgsl"),include_str!("mesh3d_fog.wgsl"),include_str!("mesh3d_water.wgsl"),include_str!("mesh3d_csm.wgsl"),include_str!("mesh3d_motion.wgsl"),include_str!("mesh3d_deferred.wgsl"),include_str!("mesh3d_grid.wgsl"),include_str!("mesh3d_lights.wgsl"))};
        }
        macro_rules! dry {
            ($linear:literal,$lights:ident) => {concat!(mesh_shader!($linear,$lights),
                "\nfn foam_mask(i:Out,v:vec3f)->f32{return 0.;} fn transmit(i:Out,n:vec3f,v:vec3f)->Transmission {return Transmission(vec3f(0.),vec3f(0.));}")};
        }
        let make_shader = |code: &'static str| -> Result<Handle, BackendError> {
            let source = ffi::ShaderSourceWgsl {
                chain: ffi::ChainedStruct {
                    next: ptr::null_mut(),
                    s_type: ffi::WGPU_STYPE_SHADER_SOURCE_WGSL,
                },
                code: ffi::StringView::from_static(code),
            };
            let module_desc = ffi::ShaderModuleDescriptor {
                next_in_chain: &source as *const ffi::ShaderSourceWgsl as *mut c_void,
                label: ffi::StringView::from_static("nes-mesh3d-shader"),
            };
            // SAFETY: `source` 在本次调用期间存活；wgpu 在创建时同步消费 WGSL 视图。

            Handle::new(
                unsafe { (api.device_create_shader_module)(device, &module_desc) },
                api.shader_module_release,
                "mesh shader",
            )
        };
        let shader = make_shader(match (post.is_some(), grid.is_some()) {
            (true, true) => dry!("true", many),
            (false, true) => dry!("false", many),
            (true, false) => dry!("true", small),
            (false, false) => dry!("false", small),
        })?;
        let module = shader.0;
        let attrs = [0, 1, 2, 3, 4, 5].map(|i| ffi::VertexAttribute {
            next_in_chain: ptr::null_mut(),
            format: ffi::WGPU_VERTEX_FORMAT_FLOAT32X4,
            offset: u64::from(if i < 3 { i } else { i - 3 }) * 16,
            shader_location: i,
        });
        let layout = |step_mode, attrs: &[ffi::VertexAttribute]| ffi::VertexBufferLayout {
            next_in_chain: ptr::null_mut(),
            step_mode,
            array_stride: attrs.len() as u64 * 16,
            attribute_count: attrs.len(),
            attributes: attrs.as_ptr(),
        };
        let tex_attr = [ffi::VertexAttribute {
            next_in_chain: ptr::null_mut(),
            format: ffi::WGPU_VERTEX_FORMAT_FLOAT32X4,
            offset: 0,
            shader_location: 7,
        }];
        let old_attrs = [8, 9, 10, 11, 12].map(|i| ffi::VertexAttribute {
            shader_location: i,
            offset: u64::from(if i < 10 { i - 8 } else { i - 10 }) * 16,
            ..attrs[0]
        });
        let buffers = [
            layout(ffi::WGPU_VERTEX_STEP_MODE_VERTEX, &attrs[..3]),
            layout(ffi::WGPU_VERTEX_STEP_MODE_INSTANCE, &attrs[3..]),
            layout(ffi::WGPU_VERTEX_STEP_MODE_VERTEX, &tex_attr),
            ffi::VertexBufferLayout {
                array_stride: 48,
                ..layout(ffi::WGPU_VERTEX_STEP_MODE_VERTEX, &old_attrs[..2])
            },
            layout(ffi::WGPU_VERTEX_STEP_MODE_INSTANCE, &old_attrs[2..]),
        ];
        // OptionalBool_True, CompareFunction_Less; stencil Always / Keep.
        let depth = DepthState {
            chain: ptr::null_mut(),
            format: DEPTH32_FLOAT,
            write: 1,
            compare: 2,
            front: [8, 1, 1, 1],
            back: [8, 1, 1, 1],
            read_mask: u32::MAX,
            write_mask: u32::MAX,
            bias: 0,
            slope: 0.,
            clamp: 0.,
        };
        let main_entry = ffi::StringView::from_static(if taa { "vs_motion" } else { "vs_main" });
        let vertex = ffi::VertexState {
            next_in_chain: ptr::null_mut(),
            module,
            entry_point: main_entry,
            constant_count: 0,
            constants: ptr::null(),
            buffer_count: if taa { buffers.len() } else { 3 },
            buffers: buffers.as_ptr(),
        };
        let targets = [ffi::ColorTargetState {
            next_in_chain: ptr::null_mut(),
            // Must match the render attachment format.
            format,
            blend: ptr::null(),
            write_mask: ffi::WGPU_COLOR_WRITE_MASK_ALL,
        }; 4];
        let single = ffi::StringView::from_static(if cascaded {
            "fs_csm"
        } else if shadows {
            "fs_shadow"
        } else {
            "fs_main"
        });
        let fragment_state = ffi::FragmentState {
            next_in_chain: ptr::null_mut(),
            module,
            entry_point: if taa {
                let names = if ssr {
                    ["motion_water", "motion_water_shadow", "motion_water_csm"]
                } else if ao {
                    ["motion_ao", "motion_ao_shadow", "motion_ao_csm"]
                } else {
                    ["motion_color", "motion_color_shadow", "motion_color_csm"]
                };
                ffi::StringView::from_static(names[if cascaded { 2 } else { usize::from(shadows) }])
            } else if ssr {
                ffi::StringView::from_static(if cascaded {
                    "fs_reflect_csm"
                } else if shadows {
                    "fs_reflect_shadow"
                } else {
                    "fs_reflect"
                })
            } else if ao {
                ffi::StringView::from_static(if cascaded {
                    "fs_indirect_csm"
                } else if shadows {
                    "fs_indirect_shadow"
                } else {
                    "fs_indirect"
                })
            } else {
                single
            },
            constant_count: 0,
            constants: ptr::null(),
            target_count: usize::from(taa)
                + if ssr {
                    3
                } else if ao {
                    2
                } else {
                    1
                },
            targets: targets.as_ptr(),
        };
        let mut desc = ffi::RenderPipelineDescriptor {
            next_in_chain: ptr::null_mut(),
            label: ffi::StringView::from_static("nes-mesh3d"),
            layout: pl.0,
            vertex,
            primitive: ffi::PrimitiveState {
                next_in_chain: ptr::null_mut(),
                topology: ffi::WGPU_PRIMITIVE_TOPOLOGY_TRIANGLE_LIST,
                strip_index_format: ffi::WGPU_INDEX_FORMAT_UNDEFINED,
                front_face: ffi::WGPU_FRONT_FACE_CCW,
                cull_mode: ffi::WGPU_CULL_MODE_NONE,
                unclipped_depth: 0,
            },
            depth_stencil: (&depth as *const DepthState).cast(),
            multisample: ffi::MultisampleState {
                next_in_chain: ptr::null_mut(),
                count: samples,
                mask: u32::MAX,
                alpha_to_coverage_enabled: 0,
            },
            fragment: &fragment_state,
        };
        // SAFETY: nested descriptors and shader handles outlive each synchronous call.
        let create = |d: &ffi::RenderPipelineDescriptor| {
            Handle::new(
                unsafe { (api.device_create_render_pipeline)(device, d) },
                api.render_pipeline_release,
                "mesh pipeline",
            )
        };
        let deferred = if deferred {
            Some(deferred::Deferred::new(
                ctx,
                [width, height],
                &view,
                &layouts,
                &desc,
                [taa, ao || ssr],
                shadow.as_ref(),
            )?)
        } else {
            None
        };
        let main_entry = if hybrid {
            ffi::StringView::from_static(if taa { "vs_water_motion" } else { "vs_water" })
        } else {
            main_entry
        };
        desc.vertex.entry_point = main_entry;
        let (pipeline, bed) = if post.is_some_and(|s| s.needs_bed()) {
            let color = post::color_target(ctx, [width, height], format, 1)?;
            let bed_depth = post::color_target(ctx, [width, height], DEPTH32_FLOAT, 1)?;
            let background = ffi::FragmentState {
                entry_point: single,
                target_count: 1,
                ..fragment_state
            };
            desc.fragment = &background;
            desc.vertex.buffer_count = 3;
            desc.vertex.entry_point = ffi::StringView::from_static("vs_bed");
            desc.multisample.count = 1;
            let bed_pipeline = create(&desc)?;
            let (receiver_layout, receiver_group) = cluster::frame_bindings(
                ctx,
                &frame,
                grid.as_ref(),
                false,
                Some((&color, &bed_depth)),
            )?;
            let mut opaque_layouts = layouts.clone();
            opaque_layouts[1] = receiver_layout.0;
            let layout_desc = ffi::PipelineLayoutDescriptor {
                bind_group_layouts: opaque_layouts.as_ptr(),
                ..pl_desc
            };
            let layout = Handle::new(
                unsafe { (api.device_create_pipeline_layout)(device, &layout_desc) },
                api.pipeline_layout_release,
                "refraction layout",
            )?;
            let receiver = make_shader(if grid.is_some() {
                concat!(
                    mesh_shader!("true", many),
                    include_str!("mesh3d_refraction.wgsl"),
                    include_str!("mesh3d_foam.wgsl")
                )
            } else {
                concat!(
                    mesh_shader!("true", small),
                    include_str!("mesh3d_refraction.wgsl"),
                    include_str!("mesh3d_foam.wgsl")
                )
            })?;
            let wet = ffi::FragmentState {
                module: receiver.0,
                ..fragment_state
            };
            desc.vertex.buffer_count = if taa { buffers.len() } else { 3 };
            desc.vertex.entry_point = main_entry;
            desc.multisample.count = samples;
            desc.fragment = &wet;
            desc.layout = layout.0;
            let main = create(&desc)?;
            desc.layout = pl.0;
            desc.fragment = &fragment_state;
            (
                main,
                Some(WaterBed {
                    color,
                    depth: bed_depth,
                    pipeline: bed_pipeline,
                    receiver_group,
                }),
            )
        } else {
            (create(&desc)?, None)
        };
        desc.vertex.buffer_count = 3;
        desc.vertex.entry_point = ffi::StringView::from_static("vs_main");
        let blend = if queues.transparent.is_empty() {
            None
        } else {
            let over = |src_factor| ffi::BlendComponent {
                operation: ffi::WGPU_BLEND_OPERATION_ADD,
                src_factor,
                dst_factor: ffi::WGPU_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA,
            };
            let state = ffi::BlendState {
                color: over(ffi::WGPU_BLEND_FACTOR_SRC_ALPHA),
                alpha: over(ffi::WGPU_BLEND_FACTOR_ONE),
            };
            let target = ffi::ColorTargetState {
                blend: &state,
                ..targets[0]
            };
            let fragment = ffi::FragmentState {
                targets: &target,
                target_count: 1,
                entry_point: single,
                ..fragment_state
            };
            let read_only = DepthState { write: 0, ..depth };
            desc.fragment = &fragment;
            desc.depth_stencil = (&read_only as *const DepthState).cast();
            let handle = Handle::new(
                unsafe { (api.device_create_render_pipeline)(device, &desc) },
                api.render_pipeline_release,
                "alpha blend pipeline",
            )?;
            desc.depth_stencil = (&depth as *const DepthState).cast();
            Some(handle)
        };
        let shadow = if let Some(map) = shadow {
            // Alpha testing needs the atlas, never the depth map being written.
            let caster_layout = ffi::PipelineLayoutDescriptor {
                bind_group_layout_count: 2,
                bind_group_layouts: layouts.as_ptr(),
                ..Default::default()
            };
            let layout = Handle::new(
                unsafe { (api.device_create_pipeline_layout)(device, &caster_layout) },
                api.pipeline_layout_release,
                "caster layout",
            )?;
            let fragment = ffi::FragmentState {
                entry_point: ffi::StringView::from_static("fs_caster"),
                target_count: 0,
                targets: ptr::null(),
                ..fragment_state
            };
            desc.multisample.count = 1;
            desc.label = ffi::StringView::from_static("nes-sun-depth");
            desc.layout = layout.0;
            desc.fragment = &fragment;
            let entries: &[&'static str] = if cascaded {
                &["vs_near", "vs_middle", "vs_far"]
            } else {
                &["vs_shadow"]
            };
            let mut caster = Vec::new();
            for &entry in entries {
                desc.vertex.entry_point = ffi::StringView::from_static(entry);
                caster.push(Handle::new(
                    unsafe { (api.device_create_render_pipeline)(device, &desc) },
                    api.render_pipeline_release,
                    "shadow pipeline",
                )?);
            }
            Some((map, caster))
        } else {
            None
        };
        let buffer = |size| {
            let desc = ffi::BufferDescriptor {
                usage: ffi::WGPU_BUFFER_USAGE_VERTEX
                    | ffi::WGPU_BUFFER_USAGE_COPY_DST
                    | if taa {
                        4 /* CopySrc */
                    } else {
                        0
                    },
                size,
                ..Default::default()
            };
            Handle::new(
                unsafe { (api.device_create_buffer)(device, &desc) },
                api.buffer_release,
                "mesh buffer",
            )
        };
        let count = vertices.len() as u32 + 3;
        let mut data = Vec::with_capacity(count as usize * 12);
        data.resize(36, 0f32);
        Self::pack(&mut data, vertices);
        let vertices = buffer(data.len() as u64 * 4)?;

        let prior_vertices = if taa && !instances.active() {
            Some(buffer(data.len() as u64 * 4)?)
        } else {
            None
        };
        let uv = buffer(uvs.len() as u64 * 16)?;
        // SAFETY: one vec4 per vertex, including the three sky vertices.
        unsafe {
            (api.queue_write_buffer)(ctx.queue(), uv.0, 0, uvs.as_ptr().cast(), uvs.len() * 16);
        }
        unsafe {
            (api.queue_write_buffer)(
                ctx.queue(),
                vertices.0,
                0,
                data.as_ptr().cast(),
                data.len() * 4,
            );
        }
        let post = post
            .map(|settings| {
                post::Post::new(ctx, [width, height], settings, ssao, &view, &frame, &graph)
            })
            .transpose()?;
        ctx.flush_events();
        Self::check(ctx)?;
        Ok(Self {
            ctx,
            target,
            msaa,
            grid,
            graph,
            post,
            deferred,
            bed,
            pipeline,
            blend,
            queues,
            view,
            vertices,
            prior_vertices,
            dirty_vertices: Some(0..u64::from(count) * 48),
            frame,
            frame_group,
            instances,
            count,
            atlas,
            texture_stats,
            uv,
            shadow,
            temporal: taa.then(|| temporal::History::new([width, height])),
            water_phase: 0.,
            environment,
        })
    }
    fn check_water(vertices: &[Vertex3D]) -> Result<(), BackendError> {
        for tri in vertices.chunks_exact(3) {
            let water = tri[0].water_depth.is_some();
            if tri.iter().any(|v| {
                v.water_depth.is_some() != water || v.water_depth.is_some_and(|d| !d.is_finite())
            }) {
                return Err(BackendError::ConfigMismatch(
                    "water needs three finite vertex depths".into(),
                ));
            }
        }
        Ok(())
    }
    fn pack(data: &mut Vec<f32>, vertices: &[Vertex3D]) {
        for v in vertices {
            data.extend(v.position);
            data.push(1.);
            data.extend(v.normal);
            data.push(v.water_depth.unwrap_or(v.surface.emission));
            data.extend(v.color);
            // Negative color.w encodes two UNORM8s
            // as exact integers, leaving 0 (Lambert) and 1 (unlit) unchanged.
            data.push(if v.water_depth.is_some() {
                -65537. // first integer outside the packed GGX range
            } else if v.surface.unlit {
                1.
            } else if let Some([metal, rough]) = v.surface.pbr {
                let quantize = |x: f32| (x.clamp(0., 1.) * 255.).round();
                -(1. + quantize(metal) * 256. + quantize(rough))
            } else {
                0.
            });
        }
    }
    /// Replace whole triangles in the existing buffer. The first scene triangle
    /// is index zero; callers cannot address the internal sky triangle.
    pub fn update_triangles(
        &mut self,
        first: usize,
        vertices: &[Vertex3D],
    ) -> Result<(), BackendError> {
        if self.instances.active() {
            return Err(BackendError::ConfigMismatch(
                "static instance bounds require rebuild".into(),
            ));
        }
        let capacity = (self.count as usize - 3) / 3;
        if first > capacity || vertices.len() % 3 != 0 || vertices.len() / 3 > capacity - first {
            return Err(BackendError::ConfigMismatch(
                "mesh update outside triangle list".into(),
            ));
        }
        if vertices.is_empty() {
            return Ok(());
        }
        Self::check_water(vertices)?;
        if self
            .post
            .as_ref()
            .is_some_and(|p| p.settings.deferred && !p.settings.hybrid)
            && vertices.iter().any(|v| v.water_depth.is_some())
        {
            return Err(BackendError::ConfigMismatch(
                "deferred cannot update dry geometry to water".into(),
            ));
        }
        if let Some(h) = &mut self.temporal {
            h.changed = true;
            let start = ((first + 1) * 144) as u64;
            let end = start + vertices.len() as u64 * 48;
            let span = self.dirty_vertices.get_or_insert(start..end);
            span.start = span.start.min(start);
            span.end = span.end.max(end);
        }
        self.queues.update(first, vertices);
        let mut data = Vec::with_capacity(vertices.len() * 12);
        Self::pack(&mut data, vertices);
        // SAFETY: the checked range fits the buffer including the sky prefix;
        // queue_write_buffer copies the packed floats before returning.
        unsafe {
            (self.ctx.api().queue_write_buffer)(
                self.ctx.queue(),
                self.vertices.0,
                ((first + 1) * 3 * 48) as u64,
                data.as_ptr().cast(),
                data.len() * 4,
            );
        }
        Ok(())
    }
    fn check(ctx: &GpuContext) -> Result<(), BackendError> {
        if ctx.errors_len() > 0 {
            return Err(BackendError::ConfigMismatch(
                ctx.errors_snapshot().join("; "),
            ));
        }
        Ok(())
    }
    /// Draw using horizontal and vertical projection rows, forward distance row,
    /// then normalized light direction (xyz) and positive near distance (w).
    pub fn draw(&mut self, rows: [[f32; 4]; 4]) -> Result<FrameImage, BackendError> {
        self.draw_lit(rows, &Lighting::default())
    }
    /// Invalidate temporal samples on a camera cut, seek or scene change.
    pub fn reset_history(&mut self) {
        if let Some(h) = &mut self.temporal {
            h.reset();
        }
    }
    /// Seek the twelve-second wave loop without integrating a separate clock.
    pub fn set_water_time(&mut self, seconds: f32) -> Result<(), BackendError> {
        if !seconds.is_finite() {
            return Err(BackendError::ConfigMismatch("invalid water time".into()));
        }
        let phase = seconds.rem_euclid(12.) * (std::f32::consts::TAU / 12.);
        if let Some(h) = &mut self.temporal {
            h.changed |= self.water_phase != phase;
        }
        self.water_phase = phase;
        Ok(())
    }
    /// Upload lighting once per frame, not per mesh.
    pub fn draw_lit(
        &mut self,
        rows: [[f32; 4]; 4],
        lights: &Lighting,
    ) -> Result<FrameImage, BackendError> {
        self.draw_scene(rows, lights, None)
    }
    /// Render a procedural sky at a finite hour (wraps every 24 hours). Overrides
    /// the environment, sun direction and fill for this draw only; keeps local lights.
    pub fn draw_sky(
        &mut self,
        mut rows: [[f32; 4]; 4],
        lights: &Lighting,
        hour: f32,
    ) -> Result<FrameImage, BackendError> {
        let sky = sky::Daylight::at(hour)?;
        rows[3][..3].copy_from_slice(&sky.sun);
        self.draw_scene(rows, lights, Some(sky))
    }
    fn draw_scene(
        &mut self,
        rows: [[f32; 4]; 4],
        lights: &Lighting,
        sky: Option<sky::Daylight>,
    ) -> Result<FrameImage, BackendError> {
        if let Some(g) = &mut self.grid {
            g.update(self.ctx, &lights.local, rows[3][3])?;
        } else if lights.local.len() > 2 {
            return Err(BackendError::ConfigMismatch(
                "Forward supports two local lights; select Clustered or Reference".into(),
            ));
        }
        let row = |[x, y, z]: [f32; 3], w| [x, y, z, w];
        let mut frame = [[0.; 4]; FRAME_ROWS];
        let distance = self.shadow.as_ref().and_then(|(map, _)| map.distance);
        let mut planes = [[[0.; 4]; 3]; 3];
        let layers = if let Some(d) = distance {
            let fit = csm::Fit::new(rows, d)?;
            fit.pack(&mut frame);
            planes = fit.planes;
            self.instances
                .set_splits([fit.ends[0], fit.ends[1], fit.ends[2]]);
            3
        } else if self.shadow.is_some() {
            planes[0] = csm::fixed(rows[3]);
            1
        } else {
            0
        };
        // Cascade fades occupy only xyz. Bit 0: refraction; bit 1: foam.
        if let Some(post) = &self.post {
            frame[24] = post.settings.fog.packed();
            frame[13][3] =
                (u8::from(post.settings.refraction) + 2 * u8::from(post.settings.foam)) as f32;
        }
        frame[23][3] = self.water_phase; // xyz hold cascade biases
        frame[..4].copy_from_slice(&rows);
        if let Some(h) = &mut self.temporal {
            h.prepare(&mut frame);
        }
        if let Some(post) = &self.post {
            if post.settings.deferred {
                frame[29][2] = layers as f32;
                frame[29][3] = post.settings.gbuffer as f32;
            }
        }
        frame[4] = row(lights.ambient, 0.);
        frame[5] = row(lights.sunlight, 0.);
        for (slot, l) in frame[6..12].chunks_exact_mut(3).zip(&lights.local) {
            slot[0] = row(l.position, l.range);
            slot[1] = row(l.radiance, l.cutoff_cos);
            slot[2] = row(l.axis, 0.);
        }
        // env.z is a positive atlas extent for HDR, zero for the default gradient.
        let env = if let Some(day) = sky {
            frame[4] = row(day.ambient, 0.);
            frame[5] = row(day.direct, 0.);
            [0., 0., -1., 0.]
        } else {
            self.environment
        };
        for (row, value) in [4, 5, 8, 11].into_iter().zip(env) {
            frame[row][3] = value;
        }
        let ctx = self.ctx;
        let api = ctx.api();
        let enc = Handle::new(
            unsafe { (api.device_create_command_encoder)(ctx.device(), ptr::null()) },
            api.command_encoder_release,
            "mesh encoder",
        )?;
        // Frame uniforms are external to the graph; queue writes precede this submission.
        unsafe {
            (api.queue_write_buffer)(
                ctx.queue(),
                self.frame.0,
                0,
                frame.as_ptr().cast(),
                std::mem::size_of_val(&frame),
            );
        }
        use graph::Pass::*;
        for index in 0..self.graph.steps.len() {
            let step = self.graph.steps[index];
            match step.pass {
                Prepare | Cull => {
                    self.instances
                        .prepare(ctx, rows, &planes[..layers], &self.queues, enc.0)?
                }
                ClusterLights => self
                    .grid
                    .as_ref()
                    .expect("compiled light grid")
                    .encode(ctx, enc.0)?,
                Shadow => {
                    for i in 0..layers {
                        self.encode_render(enc.0, step, rows[2], Some(i))?;
                    }
                }
                DeferredLighting => self.deferred.as_ref().expect("compiled deferred").encode(
                    ctx,
                    enc.0,
                    self.post.as_ref().expect("linear post"),
                    &self.atlas,
                    &self.frame_group,
                )?,
                WaterBed | Opaque | GBuffer | ForwardWater | Transparent => {
                    self.encode_render(enc.0, step, rows[2], None)?
                }
                Ssao | Bilateral | ApplyAo | WaterSsr | BloomExtract | BlurX | BlurY | ToneMap
                | TaaResolve | StoreHistory | Fxaa => self
                    .post
                    .as_ref()
                    .expect("compiled post")
                    .encode(ctx, enc.0, step, self.target.view, self.msaa.as_ref())?,
                // SAFETY: the encoder is open and each previous pass has ended.
                Readback => unsafe { self.target.encode_readback(ctx, enc.0) },
            }
        }
        // Snapshot the modified span after all draws have read the prior pose.
        if let (Some(old), Some(r)) = (&self.prior_vertices, &self.dirty_vertices) {
            unsafe {
                (api.command_encoder_copy_buffer_to_buffer)(
                    enc.0,
                    self.vertices.0,
                    r.start,
                    old.0,
                    r.start,
                    r.end - r.start,
                );
            }
        }
        let cmd = Handle::new(
            unsafe { (api.command_encoder_finish)(enc.0, ptr::null()) },
            api.command_buffer_release,
            "mesh commands",
        )?;
        unsafe { (api.queue_submit)(ctx.queue(), 1, &cmd.0) };
        let image = self
            .target
            .map_readback(ctx, crate::gpu::ReadbackKind::Render3D)?;
        self.instances.measure(ctx)?;
        if let Some(g) = &mut self.grid {
            g.measure(ctx)?;
        }
        Self::check(ctx)?;
        if let Some(h) = &mut self.temporal {
            self.dirty_vertices = None;
            h.commit(rows);
        }
        Ok(image)
    }

    /// Actual GPU mask counts for the last measured frame, otherwise None.
    pub fn cluster_stats(&self) -> Option<ClusterStats3D> {
        self.grid.as_ref()?.stats
    }

    /// Describe the cached execution order and frame-local lifetime intervals.
    pub fn render_graph(&self) -> impl std::fmt::Display + '_ {
        &self.graph
    }

    fn encode_render(
        &mut self,
        encoder: Raw,
        step: graph::Step,
        forward: [f32; 4],
        layer: Option<usize>,
    ) -> Result<(), BackendError> {
        use graph::Pass::*;
        let ctx = self.ctx;
        let api = ctx.api();
        let shadow = step.pass == Shadow;
        let (label, view, pipeline) = match step.pass {
            Shadow => {
                let (map, caster) = self.shadow.as_ref().expect("compiled shadow pipeline");
                let i = layer.expect("shadow layer");
                ("nes-sun-depth", map.views[i].0, caster[i].0)
            }
            WaterBed => {
                let bed = self.bed.as_ref().expect("compiled bed");
                ("nes-water-bed", bed.depth.0, bed.pipeline.0)
            }
            ForwardWater => ("nes-forward-water", self.view.0, self.pipeline.0),
            Opaque => ("nes-opaque", self.view.0, self.pipeline.0),
            GBuffer => (
                "nes-gbuffer",
                self.view.0,
                self.deferred
                    .as_ref()
                    .expect("compiled deferred")
                    .geometry
                    .0,
            ),
            Transparent => {
                self.queues.sort(forward);
                (
                    "nes-transparent",
                    self.view.0,
                    self.blend.as_ref().expect("compiled blend pipeline").0,
                )
            }
            _ => unreachable!("not a render node"),
        };
        let load = |keep| {
            if keep {
                ffi::WGPU_LOAD_OP_LOAD
            } else {
                ffi::WGPU_LOAD_OP_CLEAR
            }
        };
        let depth = DepthAttachment {
            chain: ptr::null_mut(),
            view,
            load: load(step.load_depth),
            store: if step.store_depth {
                ffi::WGPU_STORE_OP_STORE
            } else {
                ffi::WGPU_STORE_OP_DISCARD
            },
            clear: 1.,
            read_only: 0,
            stencil_load: 0,
            stencil_store: 0,
            stencil_clear: 0,
            stencil_read_only: 1,
        };
        let output = self.post.as_ref().map_or(self.target.view, |p| {
            if step.pass == Transparent {
                p.final_hdr()
            } else {
                p.scene.0
            }
        });
        let color = ffi::ColorAttachment {
            next_in_chain: ptr::null_mut(),
            view: if step.pass == WaterBed {
                self.bed.as_ref().expect("compiled bed").color.0
            } else {
                self.msaa.as_ref().map_or(output, |v| v.0)
            },
            depth_slice: ffi::WGPU_DEPTH_SLICE_UNDEFINED,
            resolve_target: if step.resolve_color {
                output
            } else {
                ptr::null_mut()
            },
            load_op: load(step.load_color),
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
        let mut colors = [color; 4];
        let mut count = usize::from(!shadow);
        if matches!(step.pass, Opaque | ForwardWater) {
            if let Some(post) = &self.post {
                for aux in post
                    .indirect
                    .iter()
                    .chain(post.water.iter())
                    .chain(post.motion.iter())
                {
                    let dst = &mut colors[count];
                    dst.clear_value.a = 0.;
                    if step.pass == ForwardWater
                        && post.water.as_ref().is_some_and(|w| std::ptr::eq(w, aux))
                    {
                        dst.load_op = ffi::WGPU_LOAD_OP_CLEAR;
                    }
                    dst.view = aux.view.0;
                    dst.resolve_target = ptr::null_mut();
                    dst.store_op = ffi::WGPU_STORE_OP_STORE;
                    if let Some(view) = &aux.msaa {
                        dst.view = view.0;
                        dst.resolve_target = aux.view.0;
                        dst.store_op = ffi::WGPU_STORE_OP_DISCARD;
                    }
                    count += 1;
                }
            }
        }
        if step.pass == GBuffer {
            let g = self.deferred.as_ref().expect("compiled G-buffer");
            count = 3;
            for (dst, src) in colors.iter_mut().zip(&g.material) {
                dst.view = src.0;
                dst.clear_value.a = -3.;
            }
            if let Some(m) = self.post.as_ref().and_then(|p| p.motion.as_ref()) {
                colors[3] = color;
                colors[3].view = m.view.0;
                colors[3].clear_value.a = 0.;
                count = 4;
            }
        }
        let desc = ffi::RenderPassDescriptor {
            next_in_chain: ptr::null_mut(),
            label: ffi::StringView::from_static(label),
            color_attachment_count: count,
            color_attachments: if shadow { ptr::null() } else { colors.as_ptr() },
            depth_stencil_attachment: (&depth as *const DepthAttachment).cast(),
            occlusion_query_set: ptr::null_mut(),
            timestamp_writes: ptr::null(),
        };
        // SAFETY: all descriptors are live, and this encoder has no other open pass.
        let pass = Handle::new(
            unsafe { (api.command_encoder_begin_render_pass)(encoder, &desc) },
            api.render_pass_encoder_release,
            label,
        )?;
        let p = pass.0;
        // SAFETY: the pipelines share vertex layouts and groups 0..1. Only lit
        // passes bind group 2; a shadow attachment cannot sample itself.
        unsafe {
            (api.render_pass_encoder_set_pipeline)(p, pipeline);
            (api.render_pass_encoder_set_vertex_buffer)(
                p,
                0,
                self.vertices.0,
                0,
                u64::from(self.count) * 48,
            );
            if self.temporal.is_some() && matches!(step.pass, Opaque | GBuffer | ForwardWater) {
                let old = self.prior_vertices.as_ref().unwrap_or(&self.vertices);
                (api.render_pass_encoder_set_vertex_buffer)(
                    p,
                    3,
                    old.0,
                    0,
                    u64::from(self.count) * 48,
                );
            }
            let group = match (&self.bed, step.pass) {
                (Some(bed), Opaque | ForwardWater) => &bed.receiver_group,
                _ => &self.frame_group,
            };
            self.instances.bind(ctx, p, group);
            (api.render_pass_encoder_set_bind_group)(p, 0, self.atlas.bind_group(), 0, ptr::null());
            (api.render_pass_encoder_set_vertex_buffer)(
                p,
                2,
                self.uv.0,
                0,
                u64::from(self.count) * 16,
            );
            if !shadow {
                if let Some((map, _)) = &self.shadow {
                    (api.render_pass_encoder_set_bind_group)(p, 2, map.group.0, 0, ptr::null());
                }
            }
            if step.pass == Transparent {
                for &(offset, _) in &self.queues.order {
                    (api.render_pass_encoder_draw)(p, 3, 1, offset, 0);
                }
            } else if !shadow && !self.instances.active() && self.blend.is_none() {
                // World-space opaque geometry includes the sky prefix.
                (api.render_pass_encoder_draw)(p, self.count, 1, 0, 0);
            } else {
                if !shadow {
                    (api.render_pass_encoder_draw)(p, 3, 1, 0, 0);
                }
                if self.instances.active() {
                    self.instances.draw(ctx, p, layer);
                } else {
                    for r in &self.queues.solid {
                        (api.render_pass_encoder_draw)(p, r.end - r.start, 1, r.start, 0);
                    }
                }
            }
            (api.render_pass_encoder_end)(p);
        }
        Ok(())
    }
}
