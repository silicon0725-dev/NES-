//! Local sampler for the original YouZiPet dance catalog.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pose {
    pub root: f32,
    pub x: f32,
    pub hop: f32,
    pub head: f32,
    pub hair: f32,
    pub arms: [f32; 2],
    pub legs: [f32; 2],
    pub knees: [f32; 2],
    pub scale: [f32; 2],
}

pub const MOTIONS: [&str; 19] = [
    "sway", "step", "wave", "twist", "swing", "hop", "elastic", "flip", "sidestep", "paw", "disco",
    "waltz", "penguin", "nod", "starjump", "windmill", "rocket", "shuffle", "groove",
];

pub fn next_index(current: usize) -> usize {
    (current + 1) % MOTIONS.len()
}

pub fn sample(motion: &str, time: f32) -> Pose {
    if motion == "still" {
        return Pose {
            root: 0.0,
            x: 0.0,
            hop: 0.0,
            head: 0.0,
            hair: 0.0,
            arms: [0.0, 0.0],
            legs: [0.0, 0.0],
            knees: [0.0, 0.0],
            scale: [1.0, 1.0],
        };
    }
    let phase = time * (88.0 / 60.0) * std::f32::consts::TAU;
    if motion == "breath" {
        let breathe = (phase / 4.0).sin();
        return Pose {
            root: 0.0,
            x: 0.0,
            hop: 0.0,
            head: breathe * 1.5,
            hair: (phase / 4.0 - 0.5).sin() * 0.5,
            arms: [0.0, 0.0],
            legs: [0.0, 0.0],
            knees: [0.0, 0.0],
            scale: [1.0, 1.0 + breathe * 0.012],
        };
    }
    let (s, c) = (phase.sin(), phase.cos());
    let a = 0.65f32;
    let step = motion == "step";
    let mut p = Pose {
        root: (phase * 0.5).sin() * 1.3 * a,
        x: (phase * 0.5).sin() * if step { 6.0 } else { 4.0 } * a,
        hop: -s.abs() * if step { 2.8 } else { 1.5 } * a,
        head: -(phase * 0.5 - 0.3).sin() * 2.2 * a,
        hair: (phase * 0.5 - 0.6).sin() * 0.9 * a,
        arms: [
            (phase * 0.5 + 0.3).sin() * 8.0 * a,
            -(phase * 0.5 - 0.3).sin() * 8.0 * a,
        ],
        legs: [
            s * if step { 3.0 } else { 1.5 } * a,
            -s * if step { 3.0 } else { 1.5 } * a,
        ],
        knees: [(-s).max(0.0) * 1.5 * a, -s.max(0.0) * 1.5 * a],
        scale: [1.0, 1.0],
    };
    match motion {
        "sway" | "step" => {}
        "wave" => {
            let beat = (time * 88.0 / 60.0) % 16.0;
            let smooth = |v: f32| {
                let v = v.clamp(0.0, 1.0);
                v * v * (3.0 - 2.0 * v)
            };
            let k = smooth((beat - 8.0) / 1.5) * smooth((16.0 - beat) / 1.5);
            p.arms[0] += (22.0 + phase.sin() * 5.0 * a - p.arms[0]) * k;
        }
        "twist" => {
            p.root = (phase * 0.5).sin() * 6.0 * a;
            p.head = -p.root * 0.7;
            p.arms = [12.0 + s * 10.0 * a, -12.0 - s * 10.0 * a];
            p.x = (phase * 0.5).sin() * 7.0 * a;
        }
        "swing" => {
            p.arms = [20.0 + s * 18.0 * a, -20.0 + s * 18.0 * a];
            p.root = -s * 3.0 * a;
        }
        "hop" => {
            p.hop = -s.abs() * 10.0 * a;
            let q = (phase * 2.0).sin();
            p.scale = [1.0 - q * 0.018 * a, 1.0 + q * 0.025 * a];
            let arm = 12.0 + s.abs() * 14.0 * a;
            p.arms = [arm, -arm];
            p.legs = [s * 5.0 * a, -s * 5.0 * a];
        }
        "elastic" => {
            let q = (phase * 0.5).sin();
            p.scale = [1.0 + q * 0.075 * a, 1.0 - q * 0.07 * a];
            p.head = (phase * 0.5 - 0.7).sin() * 4.0 * a;
            p.arms = [15.0 + s * 16.0 * a, -15.0 - s * 16.0 * a];
            p.hair = (phase * 0.5 - 1.0).sin() * 2.0 * a;
        }
        "flip" => {
            p.scale[0] = (phase * 0.125).cos();
            if p.scale[0].abs() < 0.035 {
                p.scale[0] = if p.scale[0] < 0.0 { -0.035 } else { 0.035 };
            }
            p.root = (phase * 0.25).sin() * 3.0 * a;
            p.head = (phase * 0.5).sin() * 2.0 * a;
            p.arms = [18.0, -18.0];
        }
        "sidestep" => {
            let q = (phase * 0.5).sin();
            p.x = q * 15.0 * a;
            p.root = -q * 3.0 * a;
            p.legs = [q * 7.0 * a, q * 7.0 * a];
            p.arms = [12.0 + s * 6.0 * a, -12.0 + s * 6.0 * a];
            p.hop = -s.abs() * 3.0 * a;
        }
        "paw" => {
            let q = (phase * 0.5).sin();
            p.arms = [49.0 + q * 8.0 * a, -49.0 + q * 8.0 * a];
            p.head = q * 4.0 * a;
            p.root = -q * 2.0 * a;
        }
        "disco" => {
            let q = (phase * 0.5).sin();
            p.arms = [42.0 + q * 30.0 * a, -42.0 + q * 30.0 * a];
            p.root = -q * 5.0 * a;
            p.head = q * 3.0 * a;
            p.legs = [s * 4.0 * a, -s * 4.0 * a];
        }
        "waltz" => {
            let q = phase / 3.0;
            p.x = q.sin() * 12.0 * a;
            p.root = q.sin() * 4.0 * a;
            p.head = -(q - 0.4).sin() * 3.0 * a;
            p.arms = [
                25.0 + (q + 0.6).sin() * 9.0 * a,
                -25.0 + (q - 0.6).sin() * 9.0 * a,
            ];
            p.legs = [s * 5.0 * a, -s * 5.0 * a];
            p.hop = -(0.5 + 0.5 * (q * 3.0).sin()).powi(2) * 4.0 * a;
        }
        "penguin" => {
            let q = (phase * 0.5).sin();
            p.root = q * 5.0 * a;
            p.head = -q * 2.0 * a;
            p.x = q * 8.0 * a;
            let arm = 24.0 + s.abs() * 7.0 * a;
            p.arms = [arm, -arm];
            p.legs = [q * 6.0 * a, q * 6.0 * a];
            p.hop = -s.abs() * 2.0 * a;
        }
        "nod" => {
            p.head = s * 5.0 * a;
            p.root = (phase * 0.5).sin() * 2.0 * a;
            p.arms = [14.0 + s * 9.0 * a, -14.0 - s * 9.0 * a];
            p.hop = -s.abs() * 4.0 * a;
            p.legs = [s * 5.0 * a, -s * 5.0 * a];
        }
        "starjump" => {
            let k = 0.5 + 0.5 * s;
            let arm = 14.0 + 78.0 * k * a;
            p.arms = [arm, -arm];
            p.legs = [-(2.0 + 13.0 * k) * a, (2.0 + 13.0 * k) * a];
            p.hop = -c.abs() * 15.0 * a;
            p.root = (phase * 0.5).sin() * 3.0 * a;
            p.head = -p.root * 0.6;
        }
        "windmill" => {
            p.arms = [
                65.0 + (phase * 0.5).sin() * 70.0 * a,
                -65.0 + (phase * 0.5).cos() * 70.0 * a,
            ];
            p.root = (phase * 0.5).sin() * 7.0 * a;
            p.head = -p.root * 0.5;
            p.x = (phase * 0.5).sin() * 16.0 * a;
            p.hop = -s.abs() * 6.0 * a;
            p.legs = [s * 8.0 * a, -s * 8.0 * a];
        }
        "rocket" => {
            let k = s.abs();
            let arm = 70.0 + 34.0 * k * a;
            p.arms = [arm, -arm];
            p.hop = -k * 20.0 * a;
            p.root = (phase * 0.5).sin() * 5.0 * a;
            p.head = -(phase * 0.5).sin() * 4.0 * a;
            p.legs = [-k * 9.0 * a, k * 9.0 * a];
        }
        "shuffle" => {
            p.arms = [30.0 + s * 35.0 * a, -30.0 + s * 35.0 * a];
            p.legs = [s * 18.0 * a, -s * 18.0 * a];
            p.knees = [(-s).max(0.0) * 10.0 * a, -s.max(0.0) * 10.0 * a];
            p.root = -s * 7.0 * a;
            p.x = (phase * 0.5).sin() * 20.0 * a;
            p.hop = -s.abs() * 7.0 * a;
        }
        "groove" => {
            let q = (phase * 0.5).sin();
            p.root = q * 9.0 * a;
            p.head = -q * 5.0 * a;
            p.x = q * 22.0 * a;
            p.arms = [
                35.0 + (phase * 0.5 + 0.7).sin() * 50.0 * a,
                -35.0 + (phase * 0.5 - 0.7).sin() * 50.0 * a,
            ];
            p.legs = [s * 9.0 * a, -s * 9.0 * a];
            p.hop = -s.abs() * 8.0 * a;
        }
        _ => {}
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dance_selection_advances_then_wraps() {
        assert_eq!(next_index(0), 1);
        assert_eq!(MOTIONS[next_index(0)], "step");
        assert_eq!(next_index(MOTIONS.len() - 1), 0);
    }

    #[test]
    fn every_catalog_pose_is_finite_and_still_is_identity() {
        for motion in MOTIONS {
            let pose = sample(motion, 3.75);
            let values = [
                pose.root,
                pose.x,
                pose.hop,
                pose.head,
                pose.hair,
                pose.arms[0],
                pose.arms[1],
                pose.legs[0],
                pose.legs[1],
                pose.knees[0],
                pose.knees[1],
                pose.scale[0],
                pose.scale[1],
            ];
            assert!(values.into_iter().all(f32::is_finite), "{motion}");
        }
        let flip_crossing = sample("flip", 120.0 / 88.0);
        assert!(flip_crossing.scale[0].abs() >= 0.035);
    }

    #[test]
    fn breath_is_subtle_and_has_no_walk_cycle() {
        let breath = sample("breath", 0.5);
        assert_eq!(breath.root, 0.0);
        assert_eq!(breath.x, 0.0);
        assert_eq!(breath.hop, 0.0);
        assert_eq!(breath.arms, [0.0, 0.0]);
        assert_eq!(breath.legs, [0.0, 0.0]);
        assert_eq!(breath.knees, [0.0, 0.0]);
        assert_ne!(breath.head, 0.0);
        assert_ne!(breath.hair, 0.0);
        let peak = sample("breath", 60.0 / 88.0);
        assert!((peak.head - 1.5).abs() < 0.0001);
        assert!((peak.scale[1] - 1.012).abs() < 0.0001);
        assert!((peak.hair - (std::f32::consts::FRAC_PI_2 - 0.5).sin() * 0.5).abs() < 0.0001);
    }

    #[test]
    fn catalog_contains_distinct_routines_and_still_is_neutral() {
        assert_eq!(MOTIONS.len(), 19);
        assert!(MOTIONS.contains(&"wave") && MOTIONS.contains(&"flip"));
        let still = sample("still", 1.25);
        assert_eq!(still.root, 0.0);
        assert_eq!(still.arms, [0.0, 0.0]);
        let wave = sample("wave", 1.0);
        let hop = sample("hop", 1.0);
        assert_ne!(wave.arms, hop.arms);
        assert_ne!(hop.scale, [1.0, 1.0]);
    }
}
