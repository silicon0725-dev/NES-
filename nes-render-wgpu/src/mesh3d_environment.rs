//! Small, baked latitude-longitude maps. All radiance is linear.
use std::f32::consts::{PI, TAU};
use std::ops::{Add, Mul};

const W: u32 = 64;
const H: u32 = 32;
const LEVELS: u32 = 6;
const BANDS: u32 = LEVELS + 1; // six specular levels (first also serves as sky), one diffuse
const SAMPLES: u32 = 128;

#[derive(Clone, Copy)]
struct V(f32, f32, f32);
impl Add for V {
    type Output = Self;
    fn add(self, b: Self) -> Self {
        Self(self.0 + b.0, self.1 + b.1, self.2 + b.2)
    }
}
impl Mul<f32> for V {
    type Output = Self;
    fn mul(self, s: f32) -> Self {
        Self(self.0 * s, self.1 * s, self.2 * s)
    }
}
impl V {
    fn dot(self, b: Self) -> f32 {
        self.0 * b.0 + self.1 * b.1 + self.2 * b.2
    }
    fn cross(self, b: Self) -> Self {
        Self(
            self.1 * b.2 - self.2 * b.1,
            self.2 * b.0 - self.0 * b.2,
            self.0 * b.1 - self.1 * b.0,
        )
    }
    fn unit(self) -> Self {
        self * (1. / self.dot(self).sqrt())
    }
}
fn direction(x: u32, y: u32) -> V {
    let phi = TAU * ((x as f32 + 0.5) / W as f32 - 0.5);
    let theta = PI * (y as f32 + 0.5) / H as f32;
    let (sin, cos) = phi.sin_cos();
    V(cos * theta.sin(), theta.cos(), sin * theta.sin())
}

/// A prefiltered environment for the experimental mesh pass. Built on the CPU,
/// uploaded once as 64×224 RGBM atlas data; not a display HDR format.
pub struct EnvironmentMap {
    pub(super) rgba: Vec<u8>,
}
impl EnvironmentMap {
    pub(super) const WIDTH: u32 = W;
    pub(super) const HEIGHT: u32 = H * BANDS;
    /// Bake a linear radiance function of a unit, right-handed world direction.
    /// Each input channel is limited to 0–8; nonfinite channels become black.
    pub fn bake(radiance: impl Fn([f32; 3]) -> [f32; 3]) -> Self {
        let sample = |V(x, y, z)| {
            radiance([x, y, z]).map(|v| if v.is_finite() { v.clamp(0., 8.) } else { 0. })
        };
        let mut rgba = Vec::with_capacity((W * H * BANDS * 4) as usize);
        for band in 0..BANDS {
            for y in 0..H {
                for x in 0..W {
                    let n = direction(x, y);
                    let rgb = if band == 0 {
                        sample(n)
                    } else {
                        let diffuse = band == LEVELS;
                        let rough = band as f32 / (LEVELS - 1) as f32;
                        let a2 = rough.powi(4);
                        let up = if n.1.abs() > 0.99 {
                            V(0., 0., 1.)
                        } else {
                            V(0., 1., 0.)
                        };
                        let t = up.cross(n).unit();
                        let b = n.cross(t);
                        let mut sum = [0.; 3];
                        let mut weight = 0.;
                        for i in 0..SAMPLES {
                            let u = (i as f32 + 0.5) / SAMPLES as f32;
                            let v = i.reverse_bits() as f32 / 4294967296.;
                            let (s, c) = (TAU * v).sin_cos();
                            let z = if diffuse {
                                (1. - u).sqrt()
                            } else {
                                ((1. - u) / (1. + (a2 - 1.) * u)).sqrt()
                            };
                            let r = (1. - z * z).sqrt();
                            let v = t * (r * c) + b * (r * s) + n * z;
                            let l = if diffuse { v } else { v * (2. * z) + n * (-1.) };
                            let w = if diffuse { 1. } else { n.dot(l).max(0.) };
                            let color = sample(l);
                            for k in 0..3 {
                                sum[k] += color[k] * w;
                            }
                            weight += w;
                        }
                        sum.map(|v| v / weight.max(1e-6))
                    };
                    let m = ((rgb.into_iter().fold(0., f32::max) * 255. / 8.).ceil() as u8).max(1);
                    rgba.extend(rgb.map(|c| (c * 255. * 255. / (8. * f32::from(m))).round() as u8));
                    rgba.push(m);
                }
            }
        }
        Self { rgba }
    }
    /// Procedural studio with a cool sky, warm key panel and cool fill panel.
    pub fn studio() -> Self {
        Self::bake(|[x, y, z]| {
            let n = V(x, y, z);
            let key = V(-0.9, 0.54, 0.3).unit();
            let fill = V(0.9, 0.42, 0.32).unit();
            let panel = |f: f32| {
                let s = ((f - 0.92) / 0.035).clamp(0., 1.);
                s * s * (3. - 2. * s)
            };
            let k = panel(n.dot(key));
            let f = panel(n.dot(fill));
            let sky = y.max(0.);
            let horizon = (-y.abs() * 6.).exp();
            [
                0.023 + 0.14 * sky + 0.065 * horizon + 3.4 * k + 0.48 * f,
                0.033 + 0.23 * sky + 0.075 * horizon + 2.4 * k + 1.02 * f,
                0.055 + 0.42 * sky + 0.10 * horizon + 1.45 * k + 2.3 * f,
            ]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn constant_radiance_survives_all_bands() {
        let map = EnvironmentMap::bake(|_| [4., 0.5, 0.]);
        assert_eq!(map.rgba.len(), (W * H * BANDS * 4) as usize);
        for px in map.rgba.chunks_exact(4) {
            let rgb = |k: usize| 8. * f32::from(px[k]) * f32::from(px[3]) / (255. * 255.);
            assert!((rgb(0) - 4.).abs() < 0.02 && (rgb(1) - 0.5).abs() < 0.02 && rgb(2) == 0.);
        }
    }
}
