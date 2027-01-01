//! MeshPass-owned virtual textures. Each consecutive 256² tile stores a linear
//! span of RGBA texels, including the mip tail. No changes to 2D atlas semantics.
use super::{BackendError, GpuContext, SurfaceMap, Texture3DInput};
use crate::TextureRegistry;
use nes_render_api::RenderAssetKey;
use std::{collections::HashMap, rc::Rc};

/// One axis of a normalized texture coordinate.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Address3D {
    /// Period one.
    #[default]
    Repeat,
    /// Extend the edge texel.
    Clamp,
    /// Reverse every other copy.
    Mirror,
}
/// Filter selection independent of API-specific sampler constants.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Sampler3D {
    /// U and V addressing.
    pub address: [Address3D; 2],
    /// Bilinear when magnifying.
    pub mag_linear: bool,
    /// Bilinear within a minified level.
    pub min_linear: bool,
    /// None disables mipmaps, Some(false) picks nearest, Some(true) blends.
    pub mip_linear: Option<bool>,
}
impl Sampler3D {
    /// Repeat with linear magnification and trilinear minification.
    pub const TRILINEAR: Self = Self {
        address: [Address3D::Repeat; 2],
        mag_linear: true,
        min_linear: true,
        mip_linear: Some(true),
    };
    fn flags(self) -> u8 {
        self.address[0] as u8
            | (self.address[1] as u8) << 2
            | (self.mag_linear as u8) << 4
            | (self.min_linear as u8) << 5
            | (match self.mip_linear {
                None => 0,
                Some(false) => 1,
                Some(true) => 2,
            }) << 6
    }
}
/// Payload and allocation estimates, excluding driver overhead, render targets and depth.
#[derive(Default, Debug, Clone, Copy)]
pub struct TextureStats3D {
    /// Unique surface image chains (color and linear usages may differ).
    pub images: usize,
    /// Original RGBA bytes.
    pub base_bytes: usize,
    /// Generated levels only.
    pub mip_bytes: usize,
    /// RGBA8 atlas capacity including metadata, environment and unused pages.
    pub atlas_bytes: usize,
}
const PAGE: usize = 256 * 256 * 4;
const _: () = assert!(TextureRegistry::TILE_PX == 256);

fn decode(x: u8) -> f32 {
    let x = x as f32 / 255.;
    if x <= 0.04045 {
        x / 12.92
    } else {
        ((x + 0.055) / 1.055).powf(2.4)
    }
}
fn encode(x: f32) -> u8 {
    let c = if x <= 0.0031308 {
        x * 12.92
    } else {
        1.055 * x.powf(1. / 2.4) - 0.055
    };
    (255. * c).round() as u8
}
// Integer partitions include the final row/column of odd-sized images.
fn chain(tex: &Texture3DInput, srgb: bool, mips: bool) -> Result<Vec<u8>, BackendError> {
    let (mut w, mut h) = (tex.width as usize, tex.height as usize);
    if w.min(h) == 0 || w.max(h) > 2048 || tex.rgba.len() != w * h * 4 {
        return Err(BackendError::ConfigMismatch(
            "expected RGBA8 texture, 1..2048 per axis".into(),
        ));
    }
    let mut data = tex.rgba.clone();
    let lut: [f32; 256] = std::array::from_fn(|x| if srgb { decode(x as u8) } else { x as f32 });
    while mips && w.max(h) > 1 {
        let start = data.len() - w * h * 4;
        let (nw, nh) = ((w / 2).max(1), (h / 2).max(1));
        for y in 0..nh {
            for x in 0..nw {
                let mut sum = [0.; 3];
                let mut alpha = 0.;
                let mut count = 0.;
                for j in y * h / nh..(y + 1) * h / nh {
                    for i in x * w / nw..(x + 1) * w / nw {
                        let k = start + (j * w + i) * 4;
                        for c in 0..3 {
                            sum[c] += lut[data[k + c] as usize];
                        }
                        alpha += data[k + 3] as f32;
                        count += 1.;
                    }
                }
                for c in sum {
                    data.push(if srgb {
                        encode(c / count)
                    } else {
                        (c / count).round() as u8
                    });
                }
                data.push((alpha / count).round() as u8);
            }
        }
        (w, h) = (nw, nh);
    }
    Ok(data)
}

pub(super) struct Pool {
    pub atlas: TextureRegistry,
    pub stats: TextureStats3D,
    pub table: u32,
    records: HashMap<(*const Texture3DInput, *const super::PbrMaps), u32>,
    next: u32,
}
fn identity(m: &SurfaceMap) -> (*const Texture3DInput, *const super::PbrMaps) {
    (
        Rc::as_ptr(&m.texture),
        m.detail.as_ref().map_or(std::ptr::null(), Rc::as_ptr),
    )
}
fn binding(m: &SurfaceMap, slot: usize) -> Option<(&Rc<Texture3DInput>, Sampler3D, bool)> {
    if slot > 0 {
        let d = m.detail.as_ref()?;
        return Some((d.maps[slot - 1].as_ref()?, d.samplers[slot], false));
    }
    if let Some(d) = &m.detail {
        return Some((&m.texture, d.samplers[0], false));
    }
    let legacy = m.texture.width.max(m.texture.height) <= 256;
    Some((
        &m.texture,
        if legacy {
            Sampler3D::default()
        } else {
            Sampler3D::TRILINEAR
        },
        legacy,
    ))
}
impl Pool {
    pub fn index(&self, m: &SurfaceMap) -> u32 {
        self.records[&identity(m)]
    }
    pub fn upload(
        &mut self,
        ctx: &GpuContext,
        w: u32,
        h: u32,
        data: &[u8],
    ) -> Result<RenderAssetKey, BackendError> {
        let key = RenderAssetKey::from_parts(self.next + 1, 1);
        let tile = self.atlas.register(ctx, key, w, h, data)?;
        if tile != self.next {
            return Err(BackendError::ConfigMismatch(
                "non-contiguous texture pages".into(),
            ));
        }
        self.next += 1;
        Ok(key)
    }
    pub fn new(
        ctx: &GpuContext,
        maps: &[Option<SurfaceMap>],
        environment: bool,
    ) -> Result<Self, BackendError> {
        // Union mip requests before allocating: a nearest and a trilinear
        // sampler can share level zero even when encountered in that order.
        let mut materials = Vec::new();
        let mut seen = std::collections::HashSet::new();
        let mut requests = HashMap::new();
        // Separate GLBs often embed identical images at every LOD. Compare full
        // texels once per Rc, keeping sampling flags and color usage independent.
        let mut contents = HashMap::new();
        let mut aliases = HashMap::new();
        for m in maps.iter().flatten() {
            if !seen.insert(identity(m)) {
                continue;
            }
            if seen.len() > 4096 {
                return Err(BackendError::ConfigMismatch(
                    "too many surface materials".into(),
                ));
            }
            materials.push(m);
            for slot in 0..5 {
                if let Some((tex, sampler, _)) = binding(m, slot) {
                    let ptr = Rc::as_ptr(tex);
                    let canonical = *aliases.entry(ptr).or_insert_with(|| {
                        *contents
                            .entry((tex.width, tex.height, tex.rgba.as_slice()))
                            .or_insert(ptr)
                    });
                    let key = (canonical, slot == 0 || slot == 4);
                    let entry = requests.entry(key).or_insert((tex, false));
                    entry.1 |= sampler.mip_linear.is_some();
                }
            }
        }
        let mut pages = u32::from(!materials.is_empty()) + u32::from(environment);
        for (tex, mip) in requests.values() {
            let (mut w, mut h) = (tex.width, tex.height);
            if w.min(h) == 0 || w.max(h) > 2048 {
                return Err(BackendError::InvalidImageSize {
                    width: w,
                    height: h,
                });
            }
            let mut pixels = w * h;
            while *mip && w.max(h) > 1 {
                w = (w / 2).max(1);
                h = (h / 2).max(1);
                pixels += w * h;
            }
            pages += pixels.div_ceil(65536);
        }
        let mut pool = Self {
            atlas: TextureRegistry::with_capacity(ctx, pages)?,
            stats: TextureStats3D::default(),
            table: 0,
            records: HashMap::new(),
            next: 0,
        };
        let mut images = HashMap::new();
        let mut bytes = Vec::new();
        for (index, m) in materials.into_iter().enumerate() {
            pool.records.insert(identity(m), index as u32);
            // 16 RGBA words: 5 page/flags, 5 floats, 5 dimensions, 1 alpha parameter.
            let mut row = [0u8; 64];
            let d = m.detail.as_deref();
            for slot in 0..5 {
                let off = slot * 4;
                let Some((tex, sampler, legacy)) = binding(m, slot) else {
                    row[off..off + 2].fill(255);
                    continue;
                };
                let srgb = slot == 0 || slot == 4;
                let key = (aliases[&Rc::as_ptr(tex)], srgb);
                let mip = requests[&key].1;
                let first = if let Some(&page) = images.get(&key) {
                    page
                } else {
                    let first = pool.next as u16;
                    let data = chain(tex, srgb, mip)?;
                    pool.stats.images += 1;
                    pool.stats.base_bytes += tex.rgba.len();
                    pool.stats.mip_bytes += data.len() - tex.rgba.len();
                    for page in data.chunks(PAGE) {
                        let mut block = page.to_vec();
                        block.resize(block.len().div_ceil(1024) * 1024, 0);
                        pool.upload(ctx, 256, (block.len() / 1024) as u32, &block)?;
                    }
                    images.insert(key, first);
                    first
                };
                row[off..off + 2].copy_from_slice(&first.to_le_bytes());
                row[off + 2] = sampler.flags();
                row[off + 3] = legacy as u8;
                row[40 + off..42 + off].copy_from_slice(&(tex.width as u16).to_le_bytes());
                row[42 + off..44 + off].copy_from_slice(&(tex.height as u16).to_le_bytes());
            }
            if let Some(d) = d {
                use super::AlphaMode;
                // Base word byte 3: 0/1 legacy, bit 1 glTF, bit 2 double-sided,
                // bits 3-4 alpha mode. Store the mask threshold in texture space.
                let (mode, param) = match d.alpha {
                    AlphaMode::Opaque => (0, 0.),
                    AlphaMode::Blend(f) if (0. ..=1.).contains(&f) => (2, f),
                    AlphaMode::Mask { factor, cutoff }
                        if (0. ..=1.).contains(&factor) && cutoff.is_finite() && cutoff >= 0. =>
                    {
                        (
                            1,
                            if cutoff > factor {
                                2.
                            } else if cutoff == 0. {
                                0.
                            } else {
                                cutoff / factor
                            },
                        )
                    }
                    _ => {
                        return Err(BackendError::ConfigMismatch(
                            "invalid alpha parameters".into(),
                        ))
                    }
                };
                row[3] = 2 | ((d.double_sided as u8) << 2) | (mode << 3);
                row[60..64].copy_from_slice(&param.to_le_bytes());
                for (i, v) in [
                    d.normal_scale,
                    d.strength,
                    d.emission[0],
                    d.emission[1],
                    d.emission[2],
                ]
                .iter()
                .enumerate()
                {
                    row[20 + i * 4..24 + i * 4].copy_from_slice(&v.to_le_bytes());
                }
            }
            bytes.extend_from_slice(&row);
        }
        if !bytes.is_empty() {
            bytes.resize(bytes.len().div_ceil(1024) * 1024, 0);
            pool.table = pool.next;
            pool.upload(ctx, 256, (bytes.len() / 1024) as u32, &bytes)?;
        }
        Ok(pool)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn linear_light_and_odd_edges() {
        let t = Texture3DInput {
            width: 2,
            height: 1,
            rgba: vec![0, 0, 0, 255, 255, 255, 255, 255],
        };
        assert_eq!(chain(&t, true, true).unwrap()[8], 188);
        assert_eq!(chain(&t, false, true).unwrap()[8], 128);
        let mut mixed = t;
        mixed.rgba[3] = 0;
        assert_eq!(chain(&mixed, true, true).unwrap()[11], 128);
        let t = Texture3DInput {
            width: 1,
            height: 3,
            rgba: vec![0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255, 255],
        };
        assert_eq!(chain(&t, false, true).unwrap()[12], 85);
    }
    #[test]
    fn mip_tail_and_limits() {
        let mut t = Texture3DInput {
            width: 2048,
            height: 1,
            rgba: vec![255; 8192],
        };
        assert_eq!(chain(&t, false, true).unwrap().len(), 4095 * 4);
        t.width = 2049;
        t.rgba.extend([255; 4]);
        assert!(chain(&t, false, true).is_err());
    }
}
