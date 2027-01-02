//! Three camera-relative orthographic projections. The rows are shared by CPU
//! culling, WGSL compaction, depth rasterization and receiver lookup.
use super::BackendError;

type Row = [f32; 4];
pub(super) type Projection = [Row; 3];
pub(super) const SIZE: u32 = 1024;

fn dot(a: Row, b: Row) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn basis([x, y, z, _]: Row) -> Projection {
    let [a, b, c] = if y.abs() > 0.98 {
        [-y, x, 0.]
    } else {
        [z, 0., -x]
    };
    let length = (a * a + b * b + c * c).sqrt();
    let (a, b, c) = (a / length, b / length, c / length);
    [
        [a, b, c, 0.],
        [y * c - z * b, z * a - x * c, x * b - y * a, 0.],
        [x, y, z, 0.],
    ]
}

pub(super) fn fixed(sun: Row) -> Projection {
    let [r, u, s] = basis(sun);
    [r.map(|v| v / 6.), u.map(|v| v / 6.), s.map(|v| v / 10.)]
}

pub(super) struct Fit {
    pub planes: [Projection; 3],
    pub ends: Row,
    pub fade: Row,
    pub bias: Row,
}
impl Fit {
    pub fn new(view: [Row; 4], far: f32) -> Result<Self, BackendError> {
        let [right, up, f, sun] = view;
        let near = sun[3];
        let rr = dot(right, right);
        let uu = dot(up, up);
        if !view.iter().flatten().all(|x| x.is_finite())
            || !(near > 0. && far > near * 1.01 && far <= 1e6)
            || !(1e-8..=1e8).contains(&rr)
            || !(1e-8..=1e8).contains(&uu)
            || (dot(f, f) - 1.).abs() > 1e-4
            || (dot(sun, sun) - 1.).abs() > 1e-4
            || dot(right, up).abs() > 1e-4 * (rr * uu).sqrt()
            || dot(f, right).abs() > 1e-4 * rr.sqrt()
            || dot(f, up).abs() > 1e-4 * uu.sqrt()
        {
            return Err(BackendError::ConfigMismatch(
                "CSM needs orthogonal view rows, unit forward/sun and distance > 1.01 × near"
                    .into(),
            ));
        }
        let eye: Row =
            std::array::from_fn(|i| -right[i] * right[3] / rr - up[i] * up[3] / uu - f[i] * f[3]);
        let axes = basis(sun);
        let mut fit = Self {
            planes: [[[0.; 4]; 3]; 3],
            ends: [0.; 4],
            fade: [0.; 4],
            bias: [0.; 4],
        };
        let mut start = near;
        let mut previous = near;
        for i in 0..3 {
            let t = (i + 1) as f32 / 3.;
            let linear = near + (far - near) * t;
            let log = (near.ln() * (1. - t) + far.ln() * t).exp();
            let end = if i == 2 {
                far
            } else {
                linear * 0.38 + log * 0.62
            };
            fit.ends[i] = end;
            fit.fade[i] = end - (end - previous) * 0.12;
            // A sphere about the split midpoint is invariant under camera rotation.
            // Quantize its radius and leave space for snapping and the PCF kernel.
            let mid = (start + end) * 0.5;
            let r = ((end - mid).powi(2) + end * end * (rr.recip() + uu.recip())).sqrt();
            let radius = (r * 1.01 * 64.).ceil() / 64.;
            let texel = 2. * radius / SIZE as f32;
            let center: Row = std::array::from_fn(|k| eye[k] + f[k] * mid);
            // Extrude the receiver sphere towards the sun for off-camera occluders.
            let depth = radius + far * 0.5;
            for (j, axis) in axes.into_iter().enumerate() {
                let c = dot(axis, center);
                let (offset, span) = if j == 2 {
                    (c + far * 0.5, depth)
                } else {
                    ((c / texel).round() * texel, radius)
                };
                let mut row = axis.map(|x| x / span);
                row[3] = -offset / span;
                if !row.iter().all(|v| v.is_finite()) {
                    return Err(BackendError::ConfigMismatch(
                        "non-finite CSM projection".into(),
                    ));
                }
                fit.planes[i][j] = row;
            }
            fit.bias[i] = texel / (2. * depth);
            start = fit.fade[i];
            previous = end;
        }
        Ok(fit)
    }
    pub fn pack(&self, frame: &mut [Row; super::FRAME_ROWS]) {
        frame[12] = self.ends;
        frame[13] = self.fade;
        for (dst, src) in frame[14..23].chunks_exact_mut(3).zip(self.planes) {
            dst.copy_from_slice(&src);
        }
        frame[23] = self.bias;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const VIEW: [Row; 4] = [
        [1.5, 0., 0., -15.],
        [0., 2., 0., -4.],
        [0., 0., -1., 5.],
        [0., 1., 0., 0.08],
    ];
    #[test]
    fn overlap_contains_all_frustum_corners_and_extruded_casters() {
        for sun in [VIEW[3], [0.6, 0.8, 0., 0.08], [0., 0., 1., 0.08]] {
            let mut v = VIEW;
            v[3] = sun;
            let fit = Fit::new(v, 36.).unwrap();
            assert_eq!(fit.ends[2], 36.);
            let mut start = sun[3];
            for i in 0..3 {
                assert!(start < fit.fade[i] && fit.fade[i] < fit.ends[i]);
                for z in [start, fit.ends[i]] {
                    for x in [-1., 1.] {
                        for y in [-1., 1.] {
                            for d in [0., 36.] {
                                let p = [
                                    10. + x * z / 1.5 + d * sun[0],
                                    2. + y * z / 2. + d * sun[1],
                                    5. - z + d * sun[2],
                                    1.,
                                ];
                                for row in fit.planes[i] {
                                    assert!((dot(row, p) + row[3]).abs() < 1.);
                                }
                            }
                        }
                    }
                }
                start = fit.fade[i];
            }
        }
    }
    #[test]
    fn snapping_and_invalid_projections() {
        let mut v = VIEW;
        v[0][3] = 0.;
        let a = Fit::new(v, 36.).unwrap();
        v[0][3] = 0.0001;
        let b = Fit::new(v, 36.).unwrap();
        assert_eq!(a.planes, b.planes);
        v[0][3] = 1.;
        let c = Fit::new(v, 36.).unwrap();
        for i in 0..3 {
            let shift = (c.planes[i][0][3] - a.planes[i][0][3]) * SIZE as f32 / 2.;
            assert!(shift.abs() > 1. && (shift - shift.round()).abs() < 1e-4);
        }
        for d in [0., 0.08, f32::NAN, f32::INFINITY] {
            assert!(Fit::new(v, d).is_err());
        }
        v[3][1] = 0.;
        assert!(Fit::new(v, 36.).is_err());
    }
}
