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

pub const MOTIONS: [&str; 22] = [
    "sway",
    "step",
    "wave",
    "twist",
    "swing",
    "hop",
    "elastic",
    "flip",
    "sidestep",
    "paw",
    "disco",
    "waltz",
    "penguin",
    "nod",
    "starjump",
    "rocket",
    "shuffle",
    "groove",
    "ribbonstep",
    "heeltap",
    "heartbounce",
    "bowbeat",
];

pub fn next_index(current: usize) -> usize {
    (current + 1) % MOTIONS.len()
}

/// Android 2.165.0 wardrobe script, homePose (line 221). Only the greeting
/// envelope repeats every 14s; sway and wrist oscillation use continuous time.
pub fn home_pose(elapsed: std::time::Duration) -> Pose {
    let time = elapsed.as_secs_f64();
    let a = time * 0.85;
    let sway = a.sin();
    let w = (time % 14.0 - 9.0) / 5.0;
    let greet = if w > 0.0 {
        (w * std::f64::consts::PI).sin().powi(2)
    } else {
        0.0
    };
    Pose {
        root: (sway * 1.3) as f32,
        x: (sway * 3.0) as f32,
        hop: (-(a * 2.0).sin().max(0.0) * 0.6) as f32,
        head: (-(a - 0.3).sin() * 1.5) as f32,
        hair: ((a - 0.6).sin() * 0.6) as f32,
        arms: [
            (3.0 + greet * (21.0 + (time * 7.0).sin() * 3.0)) as f32,
            (-3.0 + sway * 1.2) as f32,
        ],
        legs: [0.0; 2],
        knees: [0.0; 2],
        scale: [1.0, (1.0 + (time * 1.1).sin() * 0.004) as f32],
    }
}

pub fn sample_at(motion: &str, elapsed: std::time::Duration) -> Pose {
    // 360 seconds = 624 stage beats (13 x 48) or 528 breathing beats
    // (132 x 4). Reduce whole seconds before converting the fractional part.
    let seconds = (elapsed.as_secs() % 360) as f64 + f64::from(elapsed.subsec_nanos()) * 1e-9;
    sample_seconds(motion, seconds)
}

pub fn sample(motion: &str, time: f32) -> Pose {
    sample_seconds(motion, f64::from(time))
}

fn sample_seconds(motion: &str, time: f64) -> Pose {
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
    // Android wardrobe 2.165.0, lines 233–240: stage overrides start from
    // neutral, not the earlier 88 BPM sway. Legacy windmill maps to heartbounce.
    // Reduce before narrowing to f32: 48 beats is a common period for
    // wave (16), flip (8), waltz (6) and the four stage overrides (4).
    let stage_beats = || (time * 104.0 / 60.0) % 48.0;
    let a = 0.65f32;
    if matches!(
        motion,
        "ribbonstep" | "heeltap" | "heartbounce" | "windmill" | "bowbeat"
    ) {
        let mut p = sample("still", 0.0);
        let phase = stage_beats() as f32 * std::f32::consts::TAU;
        let (s, c) = phase.sin_cos();
        let half = phase * 0.5;
        let q = half.sin();
        match motion {
            "ribbonstep" => {
                p.x = q * 11.0 * a;
                p.root = -q * 3.0;
                p.head = q * 2.0;
                p.arms = [
                    25.0 + (half + 0.6).sin() * 20.0 * a,
                    -25.0 + (half - 0.6).sin() * 20.0 * a,
                ];
                p.legs = [s * 5.0 * a, -s * 5.0 * a];
                p.hop = -s.abs() * 3.0;
            }
            "heeltap" => {
                p.x = q * 6.0 * a;
                p.root = -q * 3.0;
                p.head = q * 2.0;
                p.legs = [s.max(0.0) * 12.0 * a, s.min(0.0) * 12.0 * a];
                p.arms = [14.0 + s * 8.0, -14.0 + s * 8.0];
                p.hop = -s.abs() * 2.0;
            }
            "heartbounce" | "windmill" => {
                let k = 0.5 + 0.5 * s;
                let arm = 28.0 + 18.0 * k * a;
                p.arms = [arm, -arm];
                p.hop = -c.max(0.0) * 8.0 * a;
                p.root = q * 3.0;
                p.head = -p.root;
                p.legs = [-k * 4.0, k * 4.0];
                let stretch = (phase * 2.0).sin();
                p.scale = [1.0 - stretch * 0.012, 1.0 + stretch * 0.018];
            }
            "bowbeat" => {
                let k = (phase * 0.25).sin().max(0.0).powi(3);
                p.head = 2.0 + 7.0 * k;
                p.root = -q * 2.0;
                p.hop = k * 2.0;
                let arm = 12.0 + 15.0 * k;
                p.arms = [arm, -arm];
                p.scale[1] = 1.0 - 0.018 * k;
                p.legs = [s * 3.0, -s * 3.0];
            }
            _ => unreachable!(),
        }
        p.hair = -p.head * 0.25;
        return p;
    }
    if motion == "breath" {
        let phase = ((time * 88.0 / 60.0) % 4.0) as f32 * std::f32::consts::TAU;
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
    // Android wardrobe 164, 179, 207, 222: the stage wrapper scales the
    // original 88 BPM clock by 104/88. Its simulated progress is not affinity.
    let precise_beats = stage_beats();
    let beats = precise_beats as f32;
    let phase = beats * std::f32::consts::TAU;
    let a = a * (1.0 + 0.15 * 0.3);
    let (s, c) = phase.sin_cos();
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
            let beat = beats % 16.0;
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
            // The minimum width makes the sign discontinuous at edge-on poses.
            // Preserve it through the cosine before converting to render precision.
            p.scale[0] = (precise_beats * std::f64::consts::FRAC_PI_4).cos() as f32;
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
    fn flip_keeps_direction_on_both_sides_of_late_crossings() {
        use std::time::Duration;
        for beat in [2, 6, 614, 618, 622] {
            let crossing = Duration::from_secs_f64(beat as f64 * 60.0 / 104.0);
            let epsilon = Duration::from_micros(1);
            let before = if beat % 8 == 2 { 0.035 } else { -0.035 };
            assert_eq!(
                sample_at("flip", crossing - epsilon).scale[0],
                before,
                "before beat {beat}"
            );
            assert_eq!(
                sample_at("flip", crossing + epsilon).scale[0],
                -before,
                "after beat {beat}"
            );
        }
    }

    #[test]
    fn duration_sampler_preserves_frame_spacing_after_a_week() {
        use std::time::Duration;
        let week = Duration::from_secs(7 * 86400);
        let offset = Duration::from_millis(123);
        for name in MOTIONS.into_iter().chain(["breath"]) {
            let first = sample_at(name, week + offset);
            let next = sample_at(name, week + offset + Duration::from_millis(16));
            assert_ne!(first, next, "{name} froze across consecutive frames");
            assert_eq!(
                first,
                sample_at(name, offset),
                "{name} lost fractional seconds"
            );
        }
    }

    #[test]
    fn stage_phases_repeat_after_hours_without_drifting() {
        // 3600 seconds is 6240 beats,
        // divisible by the 16-beat wave, 8-beat flip and 6-beat waltz.
        for motion in MOTIONS {
            let early = sample(motion, 0.125);
            let late = sample(motion, 28_800.125);
            for (a, b) in early
                .arms
                .into_iter()
                .chain(early.legs)
                .chain([early.x, early.hop, early.head, early.root, early.hair])
                .chain(early.scale)
                .chain(early.knees)
                .zip(
                    late.arms
                        .into_iter()
                        .chain(late.legs)
                        .chain([late.x, late.hop, late.head, late.root, late.hair])
                        .chain(late.scale)
                        .chain(late.knees),
                )
            {
                assert!((a - b).abs() < 0.0001, "{motion}: {a} vs {b}");
            }
        }
    }

    #[test]
    fn home_greeting_resets_only_its_envelope() {
        let at = |ms| home_pose(std::time::Duration::from_millis(ms));
        for start in [0, 14000, 350000] {
            assert_eq!(at(start + 9000).arms[0], 3.0);
            let peak = at(start + 11500);
            let seconds = start as f64 / 1000.0 + 11.5;
            assert!((peak.arms[0] - (24.0 + (seconds * 7.0).sin() * 3.0) as f32).abs() < 0.0001);
            assert_eq!(peak.legs, [0.0; 2]);
            assert_eq!(at(start + 14000).arms[0], 3.0);
        }
        assert_ne!(at(0).x, at(14000).x);
        assert!((at(359999).x - at(360000).x).abs() < 0.003);
    }

    #[test]
    fn original_stage_dances_use_tempo_and_default_progress() {
        let beat = 60.0 / 104.0;
        let a = 0.65 * (1.0 + 0.15 * 0.3);
        let step = sample("step", beat * 0.25);
        assert!((step.legs[0] - 3.0 * a).abs() < 0.0001);
        assert!((step.hop + 2.8 * a).abs() < 0.0001);
        assert!((sample("sway", beat * 0.5).x - 4.0 * a).abs() < 0.0001);
        assert!((sample("wave", beat * 10.25).arms[0] - (22.0 + 5.0 * a)).abs() < 0.0001);
        assert!(sample("wave", beat * 16.0).arms[0].abs() < 8.0);
    }

    #[test]
    fn stage_overrides_follow_104_bpm_and_neutral_defaults() {
        let beat = 60.0 / 104.0;
        let ribbon = sample("ribbonstep", beat * 0.5);
        assert!((ribbon.x - 7.15).abs() < 0.0001);
        assert_eq!(ribbon.knees, [0.0; 2]);
        assert_eq!(ribbon.hair, -0.5);
        let tap = sample("heeltap", beat * 0.25);
        assert!((tap.legs[0] - 7.8).abs() < 0.0001);
        assert_eq!(tap.legs[1], 0.0);
        assert!((sample("heeltap", beat * 0.75).legs[1] + 7.8).abs() < 0.0001);
        let heart = sample("heartbounce", beat * 0.125);
        assert_eq!(heart, sample("windmill", beat * 0.125));
        assert_eq!(heart.scale, [0.988, 1.018]);
        assert_eq!(sample("heartbounce", 0.0).hop, -5.2);
        let bow = sample("bowbeat", beat);
        assert_eq!(bow.arms, [27.0, -27.0]);
        assert_eq!(bow.head, 9.0);
        assert_eq!(bow.scale, [1.0, 0.982]);
        assert_eq!(sample("bowbeat", beat * 3.0).head, 2.0);
    }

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
        let flip_crossing = sample("flip", 120.0 / 104.0);
        assert_eq!(flip_crossing.scale[0].abs(), 0.035);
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
        assert_eq!(MOTIONS.len(), 22);
        assert_eq!(
            &MOTIONS[18..],
            &["ribbonstep", "heeltap", "heartbounce", "bowbeat"]
        );
        assert!(!MOTIONS.contains(&"windmill"));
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
