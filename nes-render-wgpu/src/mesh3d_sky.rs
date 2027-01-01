//! Stateless, stylized solar clock. Y up; sunrise +Z, sunset -Z.
use super::BackendError;

pub(super) struct Daylight {
    pub sun: [f32; 3],
    pub ambient: [f32; 3],
    pub direct: [f32; 3],
}
fn fade(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
impl Daylight {
    pub fn at(hour: f32) -> Result<Self, BackendError> {
        if !hour.is_finite() {
            return Err(BackendError::ConfigMismatch("non-finite sky hour".into()));
        }
        let angle = (hour.rem_euclid(24.) - 6.) * (std::f32::consts::PI / 12.);
        let (s, c) = angle.sin_cos();
        let sun = [-0.6 * s, 0.8 * s, c];
        let h = sun[1];
        let day = fade(-0.14, 0.35, h);
        let dusk = fade(-0.19, 0., h) * (1. - fade(0., 0.38, h));
        let ambient = [
            0.018 + 0.32 * day + 0.23 * dusk,
            0.033 + 0.44 * day + 0.085 * dusk,
            0.084 + 0.62 * day + 0.045 * dusk,
        ];
        let power = fade(0., 0.075, h) * (1.8 + 1.8 * fade(0., 0.6, h));
        let white = fade(0., 0.42, h);
        Ok(Self {
            sun,
            ambient,
            direct: [
                power,
                power * (0.32 + 0.63 * white),
                power * (0.085 + 0.79 * white),
            ],
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn orbit_is_periodic_and_below_horizon_never_lights_geometry() {
        for i in 0..96 {
            let t = i as f32 / 4.;
            let sky = Daylight::at(t).unwrap();
            assert_eq!(sky.sun, Daylight::at(t - 24.).unwrap().sun);
            assert!((sky.sun.iter().map(|v| v * v).sum::<f32>() - 1.).abs() < 1e-5);
            if sky.sun[1] <= 0. {
                assert_eq!(sky.direct, [0.; 3]);
            }
        }
        assert!(Daylight::at(6.).unwrap().sun[2] > 0.99);
        assert!(Daylight::at(18.).unwrap().sun[2] < -0.99);
        assert!(Daylight::at(12.).unwrap().direct[0] > 3.);
        assert!(Daylight::at(f32::NAN).is_err());
    }
}
