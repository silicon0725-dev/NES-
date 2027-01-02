//! Per-view camera history. Projection rows are unjittered throughout culling and lighting.
type Camera = [[f32; 4]; 4];
// Rotated eight-point subpixel pattern, centered over one complete cycle.
const OFFSETS: [[i8; 2]; 8] = [
    [-7, 1],
    [1, -5],
    [5, 7],
    [-3, -1],
    [-5, -7],
    [3, 3],
    [7, -3],
    [-1, 5],
];
pub(super) struct History {
    size: [u32; 2],
    previous: Option<Camera>,
    samples: u32,
    pub changed: bool,
    phase: f32,
}
fn eye(rows: Camera) -> [f32; 3] {
    let mut p = [0.; 3];
    for r in &rows[..3] {
        let norm = r[0] * r[0] + r[1] * r[1] + r[2] * r[2];
        for i in 0..3 {
            p[i] -= r[i] * r[3] / norm.max(1e-12);
        }
    }
    p
}
fn cut(a: Camera, b: Camera) -> bool {
    let dot = (0..3).map(|i| a[2][i] * b[2][i]).sum::<f32>();
    let delta = eye(a)
        .into_iter()
        .zip(eye(b))
        .map(|(x, y)| (x - y) * (x - y))
        .sum::<f32>();
    let focal = |r: [f32; 4]| r[0] * r[0] + r[1] * r[1] + r[2] * r[2];
    dot < 0.866 || delta > 16. || !(0.64..=1.5625).contains(&(focal(a[1]) / focal(b[1]).max(1e-12)))
}
impl History {
    pub fn new(size: [u32; 2]) -> Self {
        Self {
            size,
            previous: None,
            samples: 0,
            changed: false,
            phase: 0.,
        }
    }
    pub fn reset(&mut self) {
        self.previous = None;
        self.samples = 0;
    }
    pub fn prepare(&mut self, f: &mut [[f32; 4]; super::FRAME_ROWS]) {
        f[29] = [1., self.phase, 0., 0.];
        self.phase = f[23][3];
        let rows = [f[0], f[1], f[2], f[3]];
        // Consume validity until a successful submission and readback. A failed frame
        // must not pair newly written history with a stale camera on retry.
        if let Some(prev) = self.previous.take().filter(|&p| !cut(rows, p)) {
            f[26..29].copy_from_slice(&prev[..3]);
            f[25][3] = f32::from(!self.changed && rows[..3] == prev[..3]);
        } else {
            self.samples = 0;
        }
        let [x, y] = OFFSETS[(self.samples % 8) as usize];
        f[25] = [
            x as f32 / (8. * self.size[0] as f32),
            y as f32 / (8. * self.size[1] as f32),
            self.samples.min(7) as f32,
            f[25][3],
        ];
    }
    pub fn commit(&mut self, rows: Camera) {
        self.samples = self.samples.wrapping_add(1);
        self.previous = Some(rows);
        self.changed = false;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cycle_cut_and_failure_reset() {
        let mut h = History::new([256, 128]);
        let mut f = [[0.; 4]; super::super::FRAME_ROWS];
        let rows = [
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [0., 1., 0., 0.1],
        ];
        f[..4].copy_from_slice(&rows);
        let mut sum = [0.; 2];
        for n in 0..8 {
            h.prepare(&mut f);
            assert_eq!(f[25][2], n as f32);
            sum[0] += f[25][0];
            sum[1] += f[25][1];
            h.commit(rows);
        }
        assert_eq!(sum, [0.; 2]);
        f[0][3] = 0.01;
        h.prepare(&mut f);
        assert_eq!(f[25][2], 7.);
        h.prepare(&mut f);
        assert_eq!(f[25][2], 0.);
        h.commit(rows);
        f[0][3] = 10.;
        h.prepare(&mut f);
        assert_eq!(f[25][2], 0.);
    }
}
