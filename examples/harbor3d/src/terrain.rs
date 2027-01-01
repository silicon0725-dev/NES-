//! Chunked heightfields. Geometry and normals use global sample coordinates.
use super::{Face, Mesh, V};
use nes_render_wgpu::mesh3d::{Address3D, PbrMaps, Sampler3D, SurfaceMap, Texture3DInput};
use std::{io::Read, path::Path, rc::Rc};
const TILE: usize = 16;
struct Sample {
    p: V,
    n: V,
    uv: [f32; 2],
}
pub struct Field {
    side: usize,
    samples: Vec<Sample>,
    texture: Rc<Texture3DInput>,
    detail: Rc<PbrMaps>,
}
fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0., 1.);
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}
fn palette(h: f32, ny: f32) -> [u8; 4] {
    let grass = mix([187., 169., 112.], [83., 140., 62.], (h - 0.16) * 16.);
    let alpine = mix(grass, [127., 150., 73.], (h - 0.27) * 3.);
    let rock = mix(
        alpine,
        [110., 103., 101.],
        (0.92 - ny) * 5. + (h - 0.5).max(0.) * 4.,
    );
    let [r, g, b] = mix(
        rock,
        [240., 248., 255.],
        (h - 0.61 - (1. - ny) * 0.32) * 10.,
    )
    .map(|c| c.round() as u8);
    [r, g, b, 255]
}
impl Field {
    pub fn load(base: &Path, file: &str, span: f32, peak: f32) -> Result<Self, String> {
        if span < 0.01 || peak <= 0. {
            return Err("terrain span must be >= 0.01 and peak positive".into());
        }
        let path = base.join(file).canonicalize().map_err(|e| e.to_string())?;
        if !path.starts_with(base) || !path.is_file() {
            return Err("heightmap must be inside scene directory".into());
        }
        let mut bytes = Vec::new();
        std::fs::File::open(path)
            .and_then(|f| f.take(1048577).read_to_end(&mut bytes))
            .map_err(|e| e.to_string())?;
        if bytes.len() > 1048576
            || !bytes.starts_with(b"\x89PNG\r\n\x1a\n")
            || bytes.len() < 26
            || bytes[24] != 8
            || bytes[25] != 0
        {
            return Err("expected 8-bit grayscale PNG up to 1 MiB".into());
        }
        let side = u32::from_be_bytes(bytes[16..20].try_into().unwrap()) as usize;
        if bytes[16..20] != bytes[20..24] || !(17..=257).contains(&side) || side % TILE != 1 {
            return Err("terrain requires square 16n+1 samples, 17..257".into());
        }
        let img = nes_media::decode_image(&bytes).map_err(|e| format!("heightmap: {e:?}"))?;
        if img.width as usize != side || img.height as usize != side {
            return Err("heightmap dimension mismatch".into());
        }
        Ok(Self::build(side, span, peak, |x, z| {
            img.rgba[4 * (x + z * side)] as f32 / 255.
        }))
    }
    fn build(side: usize, span: f32, peak: f32, height: impl Fn(usize, usize) -> f32) -> Self {
        let last = side - 1;
        let pitch = span / last as f32;
        let mut samples = Vec::with_capacity(side * side);
        let mut rgba = Vec::with_capacity(side * side * 4);
        for z in 0..side {
            for x in 0..side {
                let slope = |i: usize, f: &dyn Fn(usize) -> f32| {
                    let a = i.saturating_sub(1);
                    let b = (i + 1).min(last);
                    (f(b) - f(a)) * peak / ((b - a) as f32 * pitch)
                };
                let n = V(
                    -slope(x, &|u| height(u, z)),
                    1.,
                    -slope(z, &|v| height(x, v)),
                )
                .unit();
                let h = height(x, z);
                rgba.extend(palette(h, n.1));
                samples.push(Sample {
                    p: V(
                        x as f32 * pitch - span * 0.5,
                        h * peak,
                        z as f32 * pitch - span * 0.5,
                    ),
                    n,
                    uv: [x, z].map(|i| (i as f32 + 0.5) / side as f32),
                });
            }
        }
        let texture = Rc::new(Texture3DInput {
            width: side as u32,
            height: side as u32,
            rgba,
        });
        let detail = Rc::new(PbrMaps {
            alpha: Default::default(),
            double_sided: false,
            samplers: [Sampler3D {
                address: [Address3D::Clamp; 2],
                ..Sampler3D::TRILINEAR
            }; 5],
            maps: Default::default(),
            normal_scale: 1.,
            strength: 1.,
            emission: [0.; 3],
        });
        Self {
            side,
            samples,
            texture,
            detail,
        }
    }
    /// Reject only fully dry 4x4 footprints: no LOD triangle crosses this grid.
    pub fn water(&self, level: f32) -> Mesh {
        let mut mesh = Mesh::default();
        for j in (0..self.side - 1).step_by(4) {
            for i in (0..self.side - 1).step_by(4) {
                if (j..=j + 4)
                    .all(|z| (i..=i + 4).all(|x| self.samples[z * self.side + x].p.1 >= level))
                {
                    continue;
                }
                for z in j..j + 4 {
                    for x in i..i + 4 {
                        let a = z * self.side + x;
                        let b = a + self.side;
                        for indices in [[a, b, a + 1], [a + 1, b, b + 1]] {
                            let p = indices.map(|i| self.samples[i].p);
                            let mut f =
                                Face::new(p.map(|v| V(v.0, level, v.2)), [22, 132, 156], None);
                            f.5 = Some(p.map(|v| level - v.1));
                            mesh.0.push(f);
                        }
                    }
                }
            }
        }
        mesh
    }
    pub fn tiles(&self) -> usize {
        (self.side - 1) / TILE
    }
    pub fn chunk(&self, tx: usize, tz: usize, step: usize) -> Mesh {
        let mut mesh = Mesh::default();
        let mut emit = |tri: [(usize, usize); 3]| {
            let s = tri.map(|(x, z)| &self.samples[tx * TILE + x + (tz * TILE + z) * self.side]);
            let mut face = Face::new(
                s.map(|v| v.p),
                [255; 3],
                Some(SurfaceMap {
                    texture: self.texture.clone(),
                    uv: s.map(|v| v.uv),
                    detail: Some(self.detail.clone()),
                }),
            );
            face.4 = Some(s.map(|v| v.n));
            face.3.pbr = Some([0., 0.88]);
            mesh.0.push(face);
        };
        for z in (0..TILE).step_by(step) {
            for x in (0..TILE).step_by(step) {
                let u = x + step;
                let v = z + step;
                let [a, b, c, d] = [(x, z), (x, v), (u, v), (u, z)];
                if step == 1 || (x > 0 && z > 0 && u < TILE && v < TILE) {
                    emit([a, b, d]);
                    emit([d, b, c]);
                    continue;
                }
                // Split only perimeter edges at unit spacing. Fan from an integer interior
                // sample, so any neighbor LOD shares the exact polygon, without skirts.
                let center = (x + step / 2, z + step / 2);
                for (p, q, border) in [
                    (a, b, x == 0),
                    (b, c, v == TILE),
                    (c, d, u == TILE),
                    (d, a, z == 0),
                ] {
                    let count = if border { step } else { 1 };
                    let at = |i| {
                        (
                            (p.0 * (count - i) + q.0 * i) / count,
                            (p.1 * (count - i) + q.1 * i) / count,
                        )
                    };
                    for i in 0..count {
                        emit([center, at(i), at(i + 1)]);
                    }
                }
            }
        }
        mesh
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lod_tiles_cover_full_area_and_preserve_shared_edges() {
        let field = Field::build(33, 32., 6., |x, z| ((17 * x + 13 * z) % 31) as f32 / 31.);
        for step in [1, 2, 4] {
            let mesh = field.chunk(0, 0, step);
            let mut area = 0.;
            let mut edges = [Vec::new(), Vec::new()];
            for f in &mesh.0 {
                let [a, b, c] = f.0;
                let projected = (b - a).cross(c - a).1;
                assert!(projected > 0.);
                area += projected * 0.5;
                for i in 0..3 {
                    let p = f.0[i];
                    let q = f.0[(i + 1) % 3];
                    if p.0 == 0. && q.0 == 0. {
                        edges[0].push((p.2.min(q.2) as i32, p.2.max(q.2) as i32));
                    }
                    if p.2 == 0. && q.2 == 0. {
                        edges[1].push((p.0.min(q.0) as i32, p.0.max(q.0) as i32));
                    }
                }
            }
            assert_eq!(area, 256.);
            for mut edge in edges {
                edge.sort();
                assert_eq!(edge, (-16..0).map(|i| (i, i + 1)).collect::<Vec<_>>());
            }
            let other = field.chunk(1, 0, step);
            for face in &other.0 {
                for (i, p) in face.0.iter().enumerate() {
                    if p.0 == 0. {
                        let sample = &field.samples[16 + (p.2 + 16.) as usize * 33];
                        assert_eq!(sample.p.1, p.1);
                        let V(x, y, z) = face.4.unwrap()[i] - sample.n;
                        assert_eq!([x, y, z], [0.; 3]);
                        assert_eq!(face.2.as_ref().unwrap().uv[i], sample.uv);
                    }
                }
            }
        }
    }
    #[test]
    fn water_keeps_four_adjacent_cells_at_shared_wet_corner() {
        let field = Field::build(17, 16., 2., |x, z| if (x, z) == (8, 8) { 0. } else { 1. });
        assert!(field.water(0.).0.is_empty());
        let lake = field.water(1.);
        assert_eq!(lake.0.len(), 4 * 4 * 4 * 2);
        let mut wet = 0;
        for v in lake.0.iter().flat_map(Face::vertices) {
            let [x, y, z] = v.position;
            assert_eq!(y, 1.);
            if x == 0. && z == 0. {
                assert_eq!(v.water_depth, Some(1.));
                wet += 1;
            } else {
                assert_eq!(v.water_depth, Some(-1.));
            }
        }
        assert_eq!(wet, 6);
    }
    #[test]
    fn plane_normals_include_outer_edges_and_physical_spacing() {
        let f = Field::build(17, 8., 8., |x, _| x as f32 / 16.);
        for s in f.samples {
            assert!((s.n.1 - std::f32::consts::FRAC_1_SQRT_2).abs() < 1e-6);
            assert_eq!(s.n.0, -s.n.1);
        }
    }
}
