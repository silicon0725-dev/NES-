use super::*;
#[path = "mesh3d_cull.rs"]
mod cull;
use nes_render_api::frame3d::JointMatrix;

/// A lower-detail mesh immediately following the preceding level in the vertex list.
#[derive(Clone, Copy, Debug)]
pub struct Lod3D {
    /// Select below this projected AABB span in pixels (strictly descending).
    pub below_px: f32,
    /// Unique triangles in this level, less than the preceding level.
    pub triangles: usize,
}
/// One contiguous family of rigid opaque/masked meshes.
pub struct InstanceBatch3D {
    /// Number of unique triangles, excluding preceding batches.
    pub triangles: usize,
    /// Zero to two coarser levels, in descending detail order.
    pub lods: Vec<Lod3D>,
    /// Positive-determinant affine transforms, basis columns then translation.
    pub worlds: Vec<JointMatrix>,
}
/// Geometry counters; excludes the sky, texture atlas, uniforms and readback.
#[derive(Default, Debug, Clone, Copy)]
pub struct DrawStats3D {
    /// Initial vertex and UV bytes (once per pass).
    pub geometry_bytes: u64,
    /// Instance bytes sent this frame.
    pub instance_bytes: usize,
    /// Total batch instances before camera culling.
    pub instances: usize,
    /// Whether per-pass counts are available. Unmeasured indirect draws return zero counts.
    pub counts_available: bool,
    /// Encoded indirect commands including empty LODs and shadow draws.
    pub indirect_commands: usize,
    /// Camera-visible instances.
    pub visible: usize,
    /// Visible instance counts, finest to coarsest.
    pub lod_counts: [usize; 3],
    /// Main geometry submissions (excluding sky).
    pub draws: usize,
    /// Camera triangles submitted before rasterization.
    pub triangles: usize,
    /// Far ends of the three CSM slices, zero for fixed/off.
    pub cascade_splits: [f32; 3],
    /// Caster counts per shadow map. Fixed mode uses slot zero.
    pub casters_per_map: [usize; 3],
    /// Total caster submissions, counting overlapping instances once per map.
    pub shadow_instances: usize,
    /// Submitted shadow triangles (full detail).
    pub shadow_triangles: usize,
    /// Depth-only submissions.
    pub shadow_draws: usize,
}
const ID: JointMatrix = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.], [0.; 3]];
fn choose_lod(px: f32, levels: &[Level], previous: u8, band: f32) -> usize {
    levels
        .iter()
        .skip(1)
        .enumerate()
        .take_while(|(i, l)| {
            let factor = if previous == 0 {
                1.
            } else if previous as usize > *i + 1 {
                1. + band
            } else {
                1. - band
            };
            px < l.below_px * factor
        })
        .count()
}
struct Bounds {
    center: [f32; 3],
    extent: [f32; 3],
}
impl Bounds {
    fn new(v: &[Vertex3D]) -> Self {
        let mut lo = v[0].position;
        let mut hi = lo;
        for p in v {
            for j in 0..3 {
                lo[j] = lo[j].min(p.position[j]);
                hi[j] = hi[j].max(p.position[j]);
            }
        }
        // Local Gerstner displacement is bounded by the sum of amplitudes (0.055).
        if v.iter().any(|p| p.water_depth.is_some()) {
            lo = lo.map(|x| x - 0.06);
            hi = hi.map(|x| x + 0.06);
        }
        Self {
            center: std::array::from_fn(|j| (hi[j] + lo[j]) * 0.5),
            extent: std::array::from_fn(|j| (hi[j] - lo[j]) * 0.5),
        }
    }
    fn world(&self, m: JointMatrix) -> Result<Self, BackendError> {
        let [a, b, c, t] = m;
        let det = a[0] * (b[1] * c[2] - b[2] * c[1])
            + a[1] * (b[2] * c[0] - b[0] * c[2])
            + a[2] * (b[0] * c[1] - b[1] * c[0]);
        let center =
            std::array::from_fn(|j| t[j] + (0..3).map(|i| m[i][j] * self.center[i]).sum::<f32>());
        let extent =
            std::array::from_fn(|j| (0..3).map(|i| m[i][j].abs() * self.extent[i]).sum::<f32>());
        if !det.is_finite() || det <= 0. || !(0..3).all(|j| center[j].abs() + extent[j] < 1e8) {
            return Err(BackendError::ConfigMismatch(
                "invalid instance transform".into(),
            ));
        }
        Ok(Self { center, extent })
    }
    fn casts(&self, axes: [[f32; 4]; 3]) -> bool {
        axes.iter().all(|p| {
            let mut d = p[3];
            let mut radius = 1.;
            let mut scale = p[3].abs();
            for (i, k) in p[..3].iter().enumerate() {
                let a = k * self.center[i];
                d += a;
                scale += a.abs();
                radius += k.abs() * self.extent[i];
            }
            d.abs() <= radius + 1e-5 * (1. + scale + radius)
        })
    }
    // The extrema of a perspective-projected convex box are at its vertices
    // when the box is entirely beyond the near plane. Never simplify near clips.
    fn pixels(&self, rows: [[f32; 4]; 4], size: [u32; 2]) -> f32 {
        let mut lo = [f32::INFINITY; 2];
        let mut hi = [f32::NEG_INFINITY; 2];
        for mask in 0..8 {
            let point: [f32; 3] = std::array::from_fn(|i| {
                self.center[i]
                    + if mask & (1 << i) == 0 {
                        -self.extent[i]
                    } else {
                        self.extent[i]
                    }
            });
            let dot = |r: [f32; 4]| r[0] * point[0] + r[1] * point[1] + r[2] * point[2] + r[3];
            let depth = dot(rows[2]);
            if depth <= rows[3][3] {
                return f32::INFINITY;
            }
            for i in 0..2 {
                let x = dot(rows[i]) / depth;
                lo[i] = lo[i].min(x);
                hi[i] = hi[i].max(x);
            }
        }
        ((hi[0] - lo[0]) * size[0] as f32).max((hi[1] - lo[1]) * size[1] as f32) * 0.5
    }
    // Infinite far projection. Reject only if the positive support point lies outside.
    fn visible(&self, [x, y, z, sun]: [[f32; 4]; 4]) -> bool {
        let inside = |p: [f32; 4]| {
            let mut d = p[3];
            let mut scale = d.abs();
            for (i, k) in p[..3].iter().enumerate() {
                let a = k * self.center[i];
                let r = k.abs() * self.extent[i];
                d += a + r;
                scale += a.abs() + r;
            }
            d >= -1e-5 * (1. + scale)
        };
        let mut near = z;
        near[3] -= sun[3];
        inside(near)
            && [x, y].into_iter().all(|p| {
                [1., -1.]
                    .into_iter()
                    .all(|s| inside(std::array::from_fn(|j| z[j] + s * p[j])))
            })
    }
}
fn rows_of(m: JointMatrix) -> [[f32; 4]; 3] {
    std::array::from_fn(|i| m.map(|c| c[i]))
}
type MatrixRows = [[f32; 4]; 3];
struct Level {
    start: u32,
    len: u32,
    below_px: f32,
    visible: Vec<usize>,
}
struct Batch {
    levels: Vec<Level>,
    local: Bounds,
    base: u32,
    items: Vec<(MatrixRows, Bounds)>,
    history: Vec<u8>,
    shadow_base: [u32; 3],
    casters: [Vec<MatrixRows>; 3],
}
enum Visibility {
    Cpu(Handle),
    Compute(Box<cull::Cull>),
}
pub(super) struct Instances {
    size: [u32; 2],
    band: f32,
    layers: usize,
    visibility: Visibility,
    batches: Vec<Batch>,
    scratch: Vec<[[f32; 4]; 3]>,
    last: Vec<[[f32; 4]; 3]>,
    // Source order persists even when LOD and camera visibility reorder the draw.
    previous: Option<Vec<MatrixRows>>,
    old_rows: Vec<MatrixRows>,
    stats: DrawStats3D,
}
impl Instances {
    pub(super) fn new(
        ctx: &GpuContext,
        v: &[Vertex3D],
        input: &[InstanceBatch3D],
        size: [u32; 2],
        layers: usize,
        temporal: bool,
    ) -> Result<Self, BackendError> {
        let mut cursor = 0;
        let mut count = 0;
        let mut batches = Vec::new();
        for b in input {
            if b.triangles == 0
                || b.triangles > (v.len() - cursor) / 3
                || b.worlds.is_empty()
                || b.worlds.len() > 1_000_000 - count
            {
                return Err(BackendError::ConfigMismatch(
                    "invalid instance batch".into(),
                ));
            }
            if b.lods.len() > 2 {
                return Err(BackendError::ConfigMismatch(
                    "at most three mesh levels".into(),
                ));
            }
            let begin = cursor;
            let mut levels = Vec::new();
            let mut prior = Lod3D {
                triangles: usize::MAX,
                below_px: f32::INFINITY,
            };
            for part in std::iter::once(Lod3D {
                triangles: b.triangles,
                below_px: f32::MAX,
            })
            .chain(b.lods.iter().copied())
            {
                if part.triangles == 0
                    || part.triangles >= prior.triangles
                    || part.triangles > (v.len() - cursor) / 3
                    || !(part.below_px > 0. && part.below_px < prior.below_px)
                {
                    return Err(BackendError::ConfigMismatch("invalid LOD chain".into()));
                }
                levels.push(Level {
                    start: cursor as u32 + 3,
                    len: (part.triangles * 3) as u32,
                    below_px: part.below_px,
                    visible: Vec::new(),
                });
                cursor += part.triangles * 3;
                prior = part;
            }
            // Union all levels, so selecting a different silhouette cannot invalidate culling.
            let local = Bounds::new(&v[begin..cursor]);
            let items = b
                .worlds
                .iter()
                .map(|&m| Ok((rows_of(m), local.world(m)?)))
                .collect::<Result<_, BackendError>>()?;
            batches.push(Batch {
                levels,
                local,
                base: count as u32 + 1,
                items,
                history: vec![0; b.worlds.len()],
                shadow_base: [0; 3],
                casters: Default::default(),
            });
            count += b.worlds.len();
        }
        if !input.is_empty() && cursor != v.len() {
            return Err(BackendError::ConfigMismatch(
                "incomplete instance list".into(),
            ));
        }
        let desc = ffi::BufferDescriptor {
            usage: ffi::WGPU_BUFFER_USAGE_VERTEX | ffi::WGPU_BUFFER_USAGE_COPY_DST,
            size: (1 + (1 + layers) * count + usize::from(temporal) * (count + 1)) as u64 * 48,
            ..Default::default()
        };
        let buffer = Handle::new(
            unsafe { (ctx.api().device_create_buffer)(ctx.device(), &desc) },
            ctx.api().buffer_release,
            "instance transforms",
        )?;
        Ok(Self {
            visibility: Visibility::Cpu(buffer),
            band: 0.,
            layers,
            size,
            batches,
            scratch: Vec::new(),
            last: Vec::new(),
            previous: temporal.then(|| vec![rows_of(ID); count + 1]),
            old_rows: Vec::new(),
            stats: DrawStats3D {
                instances: count,
                geometry_bytes: v.len() as u64 * 64,
                ..Default::default()
            },
        })
    }
    pub(super) fn active(&self) -> bool {
        !self.batches.is_empty()
    }
    pub(super) fn set_splits(&mut self, splits: [f32; 3]) {
        self.stats.cascade_splits = splits;
    }
    pub(super) fn prepare(
        &mut self,
        ctx: &GpuContext,
        rows: [[f32; 4]; 4],
        planes: &[csm::Projection],
        q: &DrawQueues,
        encoder: Raw,
    ) -> Result<(), BackendError> {
        let stats = &mut self.stats;
        stats.visible = 0;
        stats.draws = 0;
        stats.triangles = 0;
        stats.lod_counts = [0; 3];
        stats.shadow_draws = 0;
        stats.casters_per_map = [0; 3];
        stats.shadow_instances = 0;
        stats.shadow_triangles = 0;
        let buffer = match &mut self.visibility {
            Visibility::Compute(gpu) => return gpu.encode(ctx, encoder, stats),
            Visibility::Cpu(buffer) => buffer,
        };
        if self.previous.is_some() {
            self.old_rows.resize(stats.instances + 1, rows_of(ID));
        }
        self.scratch.clear();
        self.scratch.push(rows_of(ID));
        stats.counts_available = true;
        debug_assert_eq!(self.layers, planes.len());
        for b in &mut self.batches {
            for l in &mut b.levels {
                l.visible.clear()
            }
            self.scratch
                .resize(b.base as usize + b.items.len(), rows_of(ID));
            let mut back = self.scratch.len();
            for casters in &mut b.casters {
                casters.clear();
            }
            for (slot, ((m, bounds), history)) in b.items.iter().zip(&mut b.history).enumerate() {
                for (list, &axes) in b.casters.iter_mut().zip(planes) {
                    if bounds.casts(axes) {
                        list.push(*m);
                    }
                }
                if bounds.visible(rows) {
                    let level = if b.levels.len() == 1 {
                        0
                    } else {
                        let px = bounds.pixels(rows, self.size);
                        choose_lod(px, &b.levels, *history, self.band)
                    };
                    *history = (level + 1) as u8;
                    b.levels[level].visible.push(slot);
                } else {
                    back -= 1;
                    self.scratch[back] = *m;
                }
            }
            let mut front = b.base as usize;
            for (i, l) in b.levels.iter().enumerate() {
                let n = l.visible.len();
                for (offset, &slot) in l.visible.iter().enumerate() {
                    self.scratch[front + offset] = b.items[slot].0;
                    if let Some(prev) = &self.previous {
                        self.old_rows[front + offset] = prev[b.base as usize + slot];
                    }
                }
                front += n;
                stats.lod_counts[i] += n;
                stats.visible += n;
                stats.draws += usize::from(n > 0);
                stats.triangles += n * (l.len / 3) as usize;
            }
            debug_assert_eq!(front, back);
            if let Some(prev) = &mut self.previous {
                for (i, item) in b.items.iter().enumerate() {
                    prev[b.base as usize + i] = item.0;
                }
            }
        }
        if self.previous.is_some() {
            let bytes = std::mem::size_of_val(self.old_rows.as_slice());
            // SAFETY: the previous-camera records follow the maximum caster allocation.
            unsafe {
                (ctx.api().queue_write_buffer)(
                    ctx.queue(),
                    buffer.0,
                    (1 + (1 + self.layers) * stats.instances) as u64 * 48,
                    self.old_rows.as_ptr().cast(),
                    bytes,
                );
            }
        }
        for b in &mut self.batches {
            // Reuse the camera permutation (including the hidden suffix) if every
            // instance casts. Otherwise append just the light-visible transforms.
            for (i, casters) in b.casters[..self.layers].iter().enumerate() {
                let n = casters.len();
                b.shadow_base[i] = if n == b.items.len() {
                    b.base
                } else {
                    let start = self.scratch.len() as u32;
                    self.scratch.extend_from_slice(casters);
                    start
                };
                stats.shadow_instances += n;
                stats.shadow_triangles += n * (b.levels[0].len / 3) as usize;
                stats.shadow_draws += usize::from(n > 0);
                stats.casters_per_map[i] += n;
            }
        }
        if self.batches.is_empty() {
            stats.draws = if q.transparent.is_empty() {
                1
            } else {
                q.transparent.len() + q.solid.len()
            };
            stats.triangles = (stats.geometry_bytes / 192) as usize;
        }
        if self.layers > 0 && self.batches.is_empty() {
            stats.shadow_draws = self.layers * q.solid.len();
            stats.shadow_triangles = self.layers
                * q.solid
                    .iter()
                    .map(|r| (r.end - r.start) as usize / 3)
                    .sum::<usize>();
        }
        stats.instance_bytes = 0;
        // Coalesce changed rows into one bounded write. Unchanged prefix/suffix
        // stay resident, even if a moving instance switches detail or visibility.
        let start = self
            .scratch
            .iter()
            .zip(&self.last)
            .take_while(|(a, b)| a == b)
            .count();
        if start < self.scratch.len() {
            let mut end = self.scratch.len();
            while end > start && self.last.get(end - 1) == Some(&self.scratch[end - 1]) {
                end -= 1;
            }
            stats.instance_bytes = (end - start) * 48;
            // SAFETY: one tightly packed three-row f32x4 matrix per buffer slot.
            unsafe {
                (ctx.api().queue_write_buffer)(
                    ctx.queue(),
                    buffer.0,
                    (start * 48) as u64,
                    self.scratch[start..end].as_ptr().cast(),
                    stats.instance_bytes,
                )
            };
        }
        stats.instance_bytes += std::mem::size_of_val(self.old_rows.as_slice());
        std::mem::swap(&mut self.scratch, &mut self.last);
        Ok(())
    }
    pub(super) fn measure(&mut self, ctx: &GpuContext) -> Result<(), BackendError> {
        if let Visibility::Compute(gpu) = &self.visibility {
            gpu.measure(ctx, &mut self.stats)?;
        }
        Ok(())
    }
    pub(super) fn bind(&self, ctx: &GpuContext, p: Raw, group: &Handle) {
        unsafe {
            (ctx.api().render_pass_encoder_set_bind_group)(p, 1, group.0, 0, ptr::null());
            let buffer = match &self.visibility {
                Visibility::Compute(gpu) => return gpu.bind(ctx, p),
                Visibility::Cpu(buffer) => buffer,
            };
            if self.previous.is_some() {
                (ctx.api().render_pass_encoder_set_vertex_buffer)(
                    p,
                    4,
                    buffer.0,
                    (1 + (1 + self.layers) * self.stats.instances) as u64 * 48,
                    (self.stats.instances + 1) as u64 * 48,
                );
            }
            (ctx.api().render_pass_encoder_set_vertex_buffer)(
                p,
                1,
                buffer.0,
                0,
                self.last.len() as u64 * 48,
            );
        }
    }
    pub(super) fn draw(&self, ctx: &GpuContext, p: Raw, layer: Option<usize>) {
        if let Visibility::Compute(gpu) = &self.visibility {
            return gpu.draw(ctx, p, layer);
        }
        for b in &self.batches {
            let mut base = layer.map_or(b.base, |i| b.shadow_base[i]);
            for l in &b.levels {
                let n = if let Some(i) = layer {
                    b.casters[i].len() as u32
                } else {
                    l.visible.len() as u32
                };
                if n > 0 {
                    unsafe { (ctx.api().render_pass_encoder_draw)(p, l.len, n, l.start, base) }
                }
                if layer.is_some() {
                    break;
                }
                base += n;
            }
        }
    }
}
#[test]
fn light_volume_and_hysteresis() {
    let axes = csm::fixed([0., 1., 0., 0.1]);
    let b = |center| {
        Bounds {
            center,
            extent: [0.5; 3],
        }
        .casts(axes)
    };
    assert!(b([6.5, -10.5, 6.5]));
    assert!(!b([6.6, 0., 0.]));
    assert!(!b([0., 10.6, 0.]));
    assert!(!b([0., 0., -6.6]));
    let levels = [f32::MAX, 100., 50.].map(|below_px| Level {
        start: 0,
        len: 3,
        below_px,
        visible: Vec::new(),
    });
    assert_eq!(choose_lod(95., &levels, 0, 0.1), 1);
    assert_eq!(choose_lod(95., &levels, 1, 0.1), 0);
    assert_eq!(choose_lod(105., &levels, 2, 0.1), 1);
    assert_eq!(choose_lod(120., &levels, 3, 0.1), 0);
    assert_eq!(choose_lod(40., &levels, 1, 0.1), 2);
    assert_eq!(choose_lod(95., &levels, 1, 0.), 1);
}
#[test]
fn conservative_near_sides_and_shear() {
    let rows = [
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 1., 0., 0.1],
    ];
    let visible = |center| {
        Bounds {
            center,
            extent: [0.5; 3],
        }
        .visible(rows)
    };
    assert!(visible([0., 0., -0.4]));
    assert!(!visible([0., 0., -0.5]));
    assert!(visible([2., 0., 1.]));
    assert!(!visible([2.01, 0., 1.]));
    assert!(!visible([0., -2.01, 1.]));
    assert!(visible([0., 0., 1e7]));
    let b = Bounds {
        center: [1., 0., 0.],
        extent: [1., 2., 3.],
    };
    let mut m = ID;
    m[1][0] = -2.;
    m[3][0] = 3.;
    let w = b.world(m).unwrap();
    assert_eq!(w.center, [4., 0., 0.]);
    assert_eq!(w.extent, [5., 2., 3.]);
    m[0][0] = 0.;
    assert!(b.world(m).is_err());
}
impl MeshPass<'_> {
    /// Use GPU visibility, stable compaction and indirect draws on a rigid pass.
    /// Enable before the first frame. Measurement copies indirect arguments back
    /// after rendering for diagnostics; no readback is required for drawing.
    pub fn enable_gpu_culling(&mut self, measure: bool) -> Result<(), BackendError> {
        let s = &mut self.instances;
        if !s.active() || matches!(s.visibility, Visibility::Compute(_)) || !s.last.is_empty() {
            return Err(BackendError::ConfigMismatch(
                "enable compute once before drawing rigid batches".into(),
            ));
        }
        let mut graph = graph::Graph::build(
            true,
            self.shadow.is_some(),
            self.blend.is_some(),
            self.post.as_ref().map(|p| p.settings),
            self.post.as_ref().is_some_and(|p| p.has_ao()),
            self.grid.as_ref().map(|g| g.mode()).unwrap_or_default(),
        )?;
        s.visibility = Visibility::Compute(Box::new(cull::Cull::new(
            self.ctx,
            s,
            &self.frame,
            measure,
        )?));
        graph.shadow_maps = s.layers;
        if self.msaa.is_some() {
            graph.enable_msaa();
        }
        self.graph = graph;
        Ok(())
    }
    /// Set relative LOD hysteresis in [0, 0.4]. Zero preserves seek-independent selection.
    /// Call before enabling compute. Changing the band starts fresh history.
    pub fn set_lod_hysteresis(&mut self, band: f32) -> Result<(), BackendError> {
        if matches!(self.instances.visibility, Visibility::Compute(_)) {
            return Err(BackendError::ConfigMismatch(
                "set hysteresis before enabling compute".into(),
            ));
        }
        if !(0.0..=0.4).contains(&band) {
            return Err(BackendError::ConfigMismatch(
                "LOD hysteresis must be in 0..=0.4".into(),
            ));
        }
        self.instances.band = band;
        for b in &mut self.instances.batches {
            b.history.fill(0);
        }
        Ok(())
    }
    /// Atomically replace rigid transforms by zero-based source index in batch
    /// order. Indices are independent of visibility and LOD sorting.
    pub fn update_instances(
        &mut self,
        updates: &[(usize, JointMatrix)],
    ) -> Result<(), BackendError> {
        let state = &mut self.instances;
        let mut pending = Vec::with_capacity(updates.len());
        for &(slot, m) in updates {
            if slot >= state.stats.instances {
                return Err(BackendError::ConfigMismatch(
                    "instance index outside batches".into(),
                ));
            }
            let i = state
                .batches
                .partition_point(|b| b.base as usize <= slot + 1)
                - 1;
            let batch = &state.batches[i];
            pending.push((
                i,
                slot + 1 - batch.base as usize,
                rows_of(m),
                batch.local.world(m)?,
            ));
        }
        if let Some(h) = &mut self.temporal {
            h.changed |= !pending.is_empty();
        }
        for (i, slot, m, bounds) in pending {
            if let Visibility::Compute(gpu) = &mut state.visibility {
                gpu.update(state.batches[i].base as usize - 1 + slot, m);
            }
            state.batches[i].items[slot] = (m, bounds);
        }
        Ok(())
    }
    /// Counters for the most recent submission.
    pub fn draw_stats(&self) -> DrawStats3D {
        self.instances.stats
    }
}
