//! Right-handed world, +Y up. View space uses positive forward distance.
use std::ops::{Add, Mul, Sub};
#[derive(Clone, Copy, Debug)]
pub struct V(pub f32, pub f32, pub f32);
impl Add for V {
    type Output = V;
    fn add(self, b: V) -> V {
        V(self.0 + b.0, self.1 + b.1, self.2 + b.2)
    }
}
impl Sub for V {
    type Output = V;
    fn sub(self, b: V) -> V {
        V(self.0 - b.0, self.1 - b.1, self.2 - b.2)
    }
}
impl Mul<f32> for V {
    type Output = V;
    fn mul(self, k: f32) -> V {
        V(self.0 * k, self.1 * k, self.2 * k)
    }
}
impl V {
    fn dot(self, b: V) -> f32 {
        self.0 * b.0 + self.1 * b.1 + self.2 * b.2
    }
    pub fn cross(self, b: V) -> V {
        V(
            self.1 * b.2 - self.2 * b.1,
            self.2 * b.0 - self.0 * b.2,
            self.0 * b.1 - self.1 * b.0,
        )
    }
    pub fn unit(self) -> V {
        self * (1. / self.dot(self).sqrt().max(1e-8))
    }
}
use nes_render_wgpu::mesh3d::SurfaceResponse;
use nes_render_wgpu::mesh3d::{SurfaceMap, Texture3DInput};
pub struct Face(
    pub [V; 3],
    pub [u8; 3],
    pub Option<SurfaceMap>,
    pub SurfaceResponse,
    pub Option<[V; 3]>,
    pub Option<[f32; 3]>,
);
impl Face {
    pub fn new(points: [V; 3], color: [u8; 3], map: Option<SurfaceMap>) -> Self {
        Self(points, color, map, SurfaceResponse::default(), None, None)
    }
}
use nes_render_wgpu::mesh3d::Lighting;
#[derive(Clone)]
pub struct Lights(pub V, pub Lighting);
impl From<V> for Lights {
    fn from(v: V) -> Self {
        Self(v, Lighting::default())
    }
}
impl Lights {
    fn diffuse(&self, world: V, n: V, mut rgb: [f32; 3]) -> [f32; 3] {
        for l in &self.1.local {
            if l.range <= 0. {
                continue;
            }
            let [x, y, z] = l.position;
            let delta = V(x, y, z) - world;
            let d2 = delta.dot(delta);
            if d2 >= l.range * l.range || d2 < 1e-10 {
                continue;
            }
            let dir = delta.unit();
            let mut power = dir.dot(n).max(0.) * (1. - d2 / (l.range * l.range)).powi(2);
            let [x, y, z] = l.axis;
            let axis = V(x, y, z);
            if axis.dot(axis) > 0.5 {
                let t =
                    ((-axis.dot(dir) - l.cutoff_cos) / ((1. - l.cutoff_cos) * 0.4)).clamp(0., 1.);
                power *= t * t * (3. - 2. * t);
            }
            for (v, c) in rgb.iter_mut().zip(l.radiance) {
                *v += c * power;
            }
        }
        rgb
    }
}
#[derive(Clone, Copy)]
pub struct Camera {
    pub eye: V,
    pub target: V,
    pub fov_y: f32,
}
impl Camera {
    fn basis(&self) -> [V; 3] {
        let f = (self.target - self.eye).unit();
        let r = f.cross(V(0., 1., 0.)).unit();
        let u = r.cross(f);
        [r, u, f]
    }
    pub fn rows(&self, aspect: f32, light: V) -> [[f32; 4]; 4] {
        let [r, u, f] = self.basis();
        let k = 1. / (self.fov_y * 0.5).tan();
        let row = |v: V| [v.0, v.1, v.2, -v.dot(self.eye)];
        let sun = light.unit();
        [
            row(r * (k / aspect)),
            row(u * k),
            row(f),
            [sun.0, sun.1, sun.2, NEAR],
        ]
    }
}
impl Face {
    pub fn vertices(&self) -> [nes_render_wgpu::mesh3d::Vertex3D; 3] {
        let [a, b, c] = self.0;
        let normals = self.4.unwrap_or_else(|| [(b - a).cross(c - a).unit(); 3]);
        std::array::from_fn(|idx| {
            let V(i, j, k) = self.0[idx];
            let V(x, y, z) = normals[idx];
            nes_render_wgpu::mesh3d::Vertex3D {
                position: [i, j, k],
                normal: [x, y, z],
                surface: self.3,
                water_depth: self.5.map(|d| d[idx]),
                color: self.1.map(|v| v as f32 / 255.),
            }
        })
    }
}
pub struct Image {
    w: usize,
    h: usize,
    pub rgba: Vec<u8>,
    depth: Vec<f32>,
}
const NEAR: f32 = 0.1;
impl Image {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            rgba: vec![255; 4 * w * h],
            depth: vec![0.; w * h],
        }
    }
    pub fn render(&mut self, faces: &[Face], camera: Camera, light: impl Into<Lights>) {
        let lights = light.into();
        self.depth.fill(0.);
        for (y, row) in self.rgba.chunks_exact_mut(self.w * 4).enumerate() {
            let t = y as f32 / self.h as f32;
            for p in row.chunks_mut(4) {
                p.copy_from_slice(&[
                    (18. + 29. * t) as u8,
                    (33. + 60. * t) as u8,
                    (65. + 57. * t) as u8,
                    255,
                ]);
            }
        }
        let [r, u, f] = camera.basis();
        let scale = self.h as f32 * 0.5 / (camera.fov_y * 0.5).tan();
        let sun = lights.0.unit();
        let cx = self.w as f32 * 0.5;
        let cy = self.h as f32 * 0.5;
        let local = lights.1.local.iter().any(|l| l.range > 0.);
        for Face(points, color, map, response, _, _) in faces {
            let points = *points;
            let [a, b, c] = points;
            let n = (b - a).cross(c - a).unit();
            let direct = n.dot(sun).max(0.);
            let base = std::array::from_fn(|k| lights.1.ambient[k] + lights.1.sunlight[k] * direct);
            let rgb = |p: V, z: f32| {
                let illumination = if response.unlit {
                    [1.; 3]
                } else if local {
                    let world = camera.eye
                        + (f + r * ((p.0 - cx) / scale) + u * ((cy - p.1) / scale)) * (1. / z);
                    lights.diffuse(world, n, base)
                } else {
                    base
                };
                std::array::from_fn(|k| color[k] as f32 * (illumination[k] + response.emission))
            };
            let view = points.map(|p| {
                let d = p - camera.eye;
                V(d.dot(r), d.dot(u), d.dot(f))
            });
            // Clipping a triangle against one plane yields at most four vertices.
            let mut poly = [view[0]; 4];
            let uv = map
                .as_ref()
                .map_or([V(0., 0., 0.); 3], |m| m.uv.map(|[u, v]| V(u, v, 0.)));
            let mut clipped = [uv[0]; 4];
            let mut prev_uv = uv[2];
            let mut count = 0;
            let mut prev = view[2];
            for (p, coord) in view.into_iter().zip(uv) {
                if (prev.2 >= NEAR) != (p.2 >= NEAR) {
                    let t = (NEAR - prev.2) / (p.2 - prev.2);
                    let mut q = prev + (p - prev) * t;
                    clipped[count] = prev_uv + (coord - prev_uv) * t;
                    q.2 = NEAR;
                    poly[count] = q;
                    count += 1;
                }
                if p.2 >= NEAR {
                    clipped[count] = coord;
                    poly[count] = p;
                    count += 1;
                }
                prev = p;
                prev_uv = coord;
            }
            for p in &mut poly[..count] {
                let z = 1. / p.2;
                *p = V(
                    self.w as f32 * 0.5 + p.0 * z * scale,
                    self.h as f32 * 0.5 - p.1 * z * scale,
                    z,
                );
            }
            for i in 2..count {
                self.triangle(
                    [poly[0], poly[i - 1], poly[i]],
                    rgb,
                    [clipped[0], clipped[i - 1], clipped[i]],
                    map.as_ref().map(|m| m.texture.as_ref()),
                );
            }
        }
    }
    fn triangle(
        &mut self,
        [a, b, c]: [V; 3],
        shade: impl Fn(V, f32) -> [f32; 3],
        uv: [V; 3],
        texture: Option<&Texture3DInput>,
    ) {
        fn edge(a: V, b: V, p: V) -> f32 {
            (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
        }
        let area = edge(a, b, c);
        if area.abs() < 1e-6 {
            return;
        }
        let x0 = a.0.min(b.0).min(c.0) as usize;
        let x1 = self.w.min(a.0.max(b.0).max(c.0).ceil() as usize);
        let y0 = a.1.min(b.1).min(c.1) as usize;
        let y1 = self.h.min(a.1.max(b.1).max(c.1).ceil() as usize);
        for y in y0..y1 {
            for x in x0..x1 {
                let p = V(x as f32 + 0.5, y as f32 + 0.5, 0.);
                let wa = edge(b, c, p) / area;
                let wb = edge(c, a, p) / area;
                let wc = edge(a, b, p) / area;
                if wa.min(wb).min(wc) < -1e-6 {
                    continue;
                }
                // Reciprocal distance, unlike view-space Z, is linear on screen.
                let z = wa * a.2 + wb * b.2 + wc * c.2;
                let i = y * self.w + x;
                if z > self.depth[i] {
                    self.depth[i] = z;
                    let rgb = shade(p, z);
                    let color = if let Some(tex) = texture {
                        let st = (uv[0] * (wa * a.2) + uv[1] * (wb * b.2) + uv[2] * (wc * c.2))
                            * (1. / z);
                        let pixel = |s: f32, size: u32| {
                            (s.clamp(0., 1.) * (size - 1) as f32).round() as usize
                        };
                        let offset = 4
                            * (pixel(st.1, tex.height) * tex.width as usize
                                + pixel(st.0, tex.width));
                        std::array::from_fn(|k| (rgb[k] * tex.rgba[offset + k] as f32 / 255.) as u8)
                    } else {
                        rgb.map(|c| c as u8)
                    };
                    self.rgba[i * 4..i * 4 + 3].copy_from_slice(&color);
                }
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn draw(faces: &[Face]) -> Image {
        let mut img = Image::new(64, 64);
        img.render(
            faces,
            Camera {
                eye: V(0., 0., 0.),
                target: V(0., 0., -1.),
                fov_y: 1.,
            },
            V(0., 0., 1.),
        );
        img
    }
    #[test]
    fn depth_is_order_independent() {
        let face =
            |z: f32, color| Face::new([V(-1., -1., z), V(1., -1., z), V(0., 1., z)], color, None);
        let near = || face(-2., [255, 0, 0]);
        let far = || face(-3., [0, 255, 0]);
        let a = draw(&[near(), far()]);
        assert_eq!(a.rgba, draw(&[far(), near()]).rgba);
        assert_eq!(a.rgba[4 * (32 * 64 + 32)], 255);
    }
    #[test]
    fn clip_near_plane() {
        let face = |z| {
            Face::new(
                [V(-0.3, -0.3, z), V(0.3, -0.3, z), V(0., 0.2, 0.5)],
                [255; 3],
                None,
            )
        };
        assert_eq!(draw(&[face(1.)]).rgba, draw(&[]).rgba);
        let a = draw(&[face(-1.)]);
        assert!(a.depth.iter().any(|&z| z > 0.));
        assert!(a.depth.iter().all(|&z| z <= 10.001));
    }
}
