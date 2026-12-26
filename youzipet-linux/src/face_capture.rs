//! OpenSeeFace's little-endian UDP frame parser and smoothed live-pose input.

use std::net::UdpSocket;
use std::time::{Duration, Instant};

const PACKET_LEN: usize = 1785;
// Bound both valid and malformed datagrams so local tracker traffic cannot monopolize a frame.
const DATAGRAMS_PER_UPDATE: usize = 64;
// Ignore a tiny provisional sample set; one transient neutral-looking pose is not a baseline.
const MIN_PROVISIONAL_CALIBRATION_SAMPLES: usize = 10;
const EULER_OFFSET: usize = 49;
const CONFIDENCE_OFFSET: usize = 73;
const POINTS_OFFSET: usize = 345;
const FEATURES_OFFSET: usize = 1729;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FaceFrame {
    pub x: f32,
    pub y: f32,
    // Rebased Euler angles in degrees, not yet calibrated or clamped to the rig range.
    pub roll: f32,
    pub pitch: f32,
    pub blink_left: f32,
    pub blink_right: f32,
    pub eye_confidence: f32,
    pub mouth: f32,
    pub smile: f32,
}

fn read_f32(bytes: &[u8], offset: usize) -> Option<f32> {
    let raw: [u8; 4] = bytes.get(offset..offset + 4)?.try_into().ok()?;
    let value = f32::from_le_bytes(raw);
    value.is_finite().then_some(value)
}

fn dead_zone(value: f32, zone: f32) -> f32 {
    value.signum() * (value.abs() - zone).max(0.0)
}

fn wrap_degrees(value: f32) -> f32 {
    let wrapped = value.rem_euclid(360.0);
    if wrapped >= 180.0 {
        wrapped - 360.0
    } else {
        wrapped
    }
}

fn circular_median(values: &[f32]) -> Option<f32> {
    values
        .iter()
        .copied()
        .filter(|value| value.is_finite())
        .map(|candidate| {
            let cost = values
                .iter()
                .copied()
                .filter(|value| value.is_finite())
                .map(|value| wrap_degrees(value - candidate).abs())
                .sum::<f32>();
            (candidate, cost)
        })
        .min_by(|left, right| left.1.total_cmp(&right.1))
        .map(|(candidate, _)| candidate)
}

/// Decode one OpenSeeFace binary UDP packet into normalized pet inputs.
pub fn parse_packet(bytes: &[u8]) -> Option<FaceFrame> {
    if bytes.len() < PACKET_LEN {
        return None;
    }
    let cam_w = read_f32(bytes, 12)?;
    let cam_h = read_f32(bytes, 16)?;
    // A missing image has no normalized nose position. Do not turn it into
    // a one-pixel frame that refreshes tracking and enters calibration.
    if cam_w < 1.0 || cam_h < 1.0 {
        return None;
    }
    let eye_open_r = read_f32(bytes, 20)?.clamp(0.0, 1.0);
    let eye_open_l = read_f32(bytes, 24)?.clamp(0.0, 1.0);
    let raw_x = read_f32(bytes, EULER_OFFSET)?;
    read_f32(bytes, EULER_OFFSET + 4)?; // Validate unused yaw too.
    let raw_z = read_f32(bytes, EULER_OFFSET + 8)?;
    let nose_x = read_f32(bytes, POINTS_OFFSET + 30 * 8)?;
    let nose_y = read_f32(bytes, POINTS_OFFSET + 30 * 8 + 4)?;
    let eye_feature_l = read_f32(bytes, FEATURES_OFFSET)?;
    let eye_feature_r = read_f32(bytes, FEATURES_OFFSET + 4)?;
    let smile_l = read_f32(bytes, FEATURES_OFFSET + 8)?;
    let smile_r = read_f32(bytes, FEATURES_OFFSET + 40)?;
    let mouth = read_f32(bytes, FEATURES_OFFSET + 48)?;
    // Round the mean once: f32 accumulation can flip the 0.55 reliability
    // check when the same landmark scores arrive in the opposite eye order.
    let mut confidence_sum = 0.0_f64;
    for index in 36..=47 {
        let score = read_f32(bytes, CONFIDENCE_OFFSET + index * 4)?.clamp(0.0, 1.0);
        confidence_sum += f64::from(score);
    }
    let eye_confidence = (confidence_sum / 12.0) as f32;
    let blink_left = (1.0 - eye_open_l).max(-eye_feature_l).clamp(0.0, 1.0);
    let blink_right = (1.0 - eye_open_r).max(-eye_feature_r).clamp(0.0, 1.0);
    let smile_strong = smile_l.max(smile_r);
    let smile_weak = smile_l.min(smile_r);
    Some(FaceFrame {
        x: ((nose_x / cam_w - 0.5) * 2.0).clamp(-1.0, 1.0),
        y: ((nose_y / cam_h - 0.5) * 2.0).clamp(-1.0, 1.0),
        roll: wrap_degrees(raw_z.rem_euclid(360.0) - 90.0),
        pitch: wrap_degrees(raw_x.rem_euclid(360.0) + 180.0),
        blink_left,
        blink_right,
        eye_confidence,
        mouth: mouth.clamp(0.0, 1.0),
        smile: (smile_strong * 0.7 + smile_weak * 0.3)
            .clamp(-1.0, 1.0)
            .max(0.0),
    })
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FacePose {
    pub head_roll: f32,
    pub body_lean: f32,
    pub hair_lag: f32,
    pub arm_left: f32,
    pub arm_right: f32,
    pub hop: f32,
    // Android smooth.x/y follow the nose, not the calibrated head angles.
    pub gaze_x: f32,
    pub gaze_y: f32,
    pub head_x: f32,
    pub head_pitch: f32,
    pub blink_left: f32,
    pub blink_right: f32,
    pub mouth: f32,
    pub smile: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Calibration {
    Collecting(u8),
    Provisional,
    Ready,
}

/// Non-blocking receiver for a locally running OpenSeeFace tracker on UDP 7901.
pub struct FaceCapture {
    socket: UdpSocket,
    latest: Option<(FaceFrame, Instant)>,
    last_blinks: [f32; 2],
    smooth: [f32; 5],
    body_follow: [f32; 3],
    hair_follow: [f32; 2],
    calibration_roll: Vec<f32>,
    calibration_pitch: Vec<f32>,
    calibration: Calibration,
    bias_roll: f32,
    bias_pitch: f32,
}

impl FaceCapture {
    #[allow(dead_code)]
    pub fn bind() -> std::io::Result<Self> {
        let socket = UdpSocket::bind(("127.0.0.1", 7901))?;
        socket.set_nonblocking(true)?;
        Ok(Self::from_socket(socket))
    }

    fn from_socket(socket: UdpSocket) -> Self {
        Self {
            socket,
            latest: None,
            last_blinks: [0.0; 2],
            smooth: [0.0; 5],
            body_follow: [0.0; 3],
            hair_follow: [0.0; 2],
            calibration_roll: Vec::with_capacity(50),
            calibration_pitch: Vec::with_capacity(50),
            calibration: Calibration::Collecting(0),
            bias_roll: 0.0,
            bias_pitch: 0.0,
        }
    }

    #[cfg(test)]
    fn update(&mut self, now: Instant, delta: Duration) -> Option<FacePose> {
        self.update_at(now, delta, 0.0)
    }

    /// Poll using real time for liveness and smoothing. Android pose(time) uses
    /// the animation clock instead for the periodic hop and opposing arm wave.
    pub fn update_at(&mut self, now: Instant, delta: Duration, pose_time: f64) -> Option<FacePose> {
        // Expire before accept() can reuse old blinks and replace the timestamp.
        if self.latest.is_some_and(|(_, seen)| {
            now.saturating_duration_since(seen) > Duration::from_millis(700)
        }) {
            self.latest = None;
            self.smooth = [0.0; 5];
            self.body_follow = [0.0; 3];
            self.hair_follow = [0.0; 2];
            self.last_blinks = [0.0; 2];
            // A neutral sample window must be continuous. Keep an established
            // baseline across packet loss, but never mix two partial windows.
            if self.calibration != Calibration::Ready {
                if matches!(self.calibration, Calibration::Collecting(_)) {
                    self.calibration = Calibration::Collecting(0);
                }
                self.bias_roll = 0.0;
                self.bias_pitch = 0.0;
                self.calibration_roll.clear();
                self.calibration_pitch.clear();
            }
        }
        let mut packet = [0u8; 4096];
        for _ in 0..DATAGRAMS_PER_UPDATE {
            match self.socket.recv(&mut packet) {
                Ok(size) => {
                    if let Some(frame) = parse_packet(&packet[..size]) {
                        self.accept(frame, now);
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => break,
                Err(_) => break,
            }
        }
        let (frame, _) = self.latest?;
        let dt = delta.as_secs_f32().clamp(0.0, 0.1);
        let k = 1.0 - (-dt / 0.110).exp();
        let roll_delta = wrap_degrees(frame.roll - self.bias_roll);
        let pitch_delta = wrap_degrees(frame.pitch - self.bias_pitch);
        let tracking = !matches!(self.calibration, Calibration::Collecting(_));
        let roll = if tracking {
            dead_zone(roll_delta, 1.2).clamp(-12.0, 12.0)
        } else {
            0.0
        };
        let pitch = if tracking {
            (pitch_delta / 60.0).clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let input = [
            frame.x.clamp(-1.0, 1.0),
            frame.y.clamp(-1.0, 1.0),
            roll,
            pitch,
            dead_zone(frame.x, 0.03).clamp(-1.0, 1.0),
        ];
        // Android draw() advances hair from the previous head pose, once per
        // frame. Only the head and body filters use elapsed time.
        self.hair_follow[0] += (self.smooth[2] - self.hair_follow[0]) * 0.09;
        self.hair_follow[1] += (self.smooth[4] - self.hair_follow[1]) * 0.09;
        for (smooth, raw) in self.smooth.iter_mut().zip(input) {
            *smooth += (raw - *smooth) * k;
        }
        let body_x_target = self.smooth[4];
        let body_k = 1.0 - (-dt / 0.190).exp();
        self.body_follow[0] += (body_x_target - self.body_follow[0]) * body_k;
        self.body_follow[1] += (self.smooth[2] - self.body_follow[1]) * body_k;
        self.body_follow[2] += (self.smooth[3] - self.body_follow[2]) * body_k;
        let roll_degrees = self.smooth[2];
        let body_lean = (self.body_follow[1] * 0.18 + self.body_follow[0] * 1.6).to_radians();
        let hair_lag = ((self.hair_follow[0] - roll_degrees) * 0.7
            + (self.hair_follow[1] - body_x_target) * 2.4)
            .clamp(-4.5, 4.5)
            .to_radians();
        let arm_wave = (pose_time * 1.3).sin() as f32 * 0.5;
        Some(FacePose {
            head_roll: roll_degrees.to_radians(),
            body_lean,
            hair_lag,
            hop: (pose_time * 1.5).sin() as f32 * 0.3,
            arm_left: (2.0 - self.body_follow[2] * 3.0 - self.body_follow[0] * 2.0 + arm_wave)
                .to_radians(),
            arm_right: (-2.0 + self.body_follow[2] * 3.0 - self.body_follow[0] * 2.0 - arm_wave)
                .to_radians(),
            gaze_x: self.smooth[0],
            gaze_y: self.smooth[1],
            head_x: self.smooth[4],
            head_pitch: self.smooth[3],
            blink_left: frame.blink_left,
            blink_right: frame.blink_right,
            mouth: frame.mouth,
            smile: frame.smile,
        })
    }

    fn accept(&mut self, mut frame: FaceFrame, now: Instant) {
        let reliable_eyes = frame.eye_confidence >= 0.55;
        if !reliable_eyes {
            frame.blink_left = self.last_blinks[0];
            frame.blink_right = self.last_blinks[1];
        } else {
            self.last_blinks = [frame.blink_left, frame.blink_right];
        }
        self.latest = Some((frame, now));
        let was_provisional = matches!(self.calibration, Calibration::Provisional);
        let deadline = match self.calibration {
            Calibration::Ready => return,
            Calibration::Provisional => false,
            Calibration::Collecting(seen) => {
                self.calibration = Calibration::Collecting(seen + 1);
                seen + 1 >= 150
            }
        };
        // Held blink values stabilize display but say nothing about this frame's
        // neutrality. Keep the 150-frame fallback for trackers without confidence.
        if reliable_eyes && frame.blink_left.max(frame.blink_right) < 0.55 && frame.mouth < 0.30 {
            self.calibration_roll.push(frame.roll);
            self.calibration_pitch.push(frame.pitch);
        } else if was_provisional {
            // The live frame is already stored; the sample window did not change.
            return;
        }
        // A provisional estimate may keep tracking responsive, but require multiple
        // neutral samples before adopting it. Recompute only at that threshold and
        // at the full-window lock, so medians are calculated at most twice.
        let sample_count = self.calibration_roll.len();
        let ready = sample_count >= 50;
        if ready {
            self.calibration = Calibration::Ready;
        } else if deadline || was_provisional {
            self.calibration = Calibration::Provisional;
        } else {
            return;
        }
        let provisional_ready = deadline && sample_count >= MIN_PROVISIONAL_CALIBRATION_SAMPLES;
        if ready || provisional_ready || sample_count == MIN_PROVISIONAL_CALIBRATION_SAMPLES {
            if let Some(bias) = circular_median(&self.calibration_roll) {
                self.bias_roll = bias;
            }
            if let Some(bias) = circular_median(&self.calibration_pitch) {
                self.bias_pitch = bias;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put_f32(bytes: &mut [u8], offset: usize, value: f32) {
        bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn packet() -> Vec<u8> {
        let mut bytes = vec![0; PACKET_LEN];
        put_f32(&mut bytes, 12, 640.0);
        put_f32(&mut bytes, 16, 360.0);
        put_f32(&mut bytes, 20, 1.0);
        put_f32(&mut bytes, 24, 1.0);
        put_f32(&mut bytes, EULER_OFFSET, 180.0);
        put_f32(&mut bytes, EULER_OFFSET + 8, 90.0);
        put_f32(&mut bytes, POINTS_OFFSET + 30 * 8, 320.0);
        put_f32(&mut bytes, POINTS_OFFSET + 30 * 8 + 4, 180.0);
        for index in 36..=47 {
            put_f32(&mut bytes, CONFIDENCE_OFFSET + index * 4, 1.0);
        }
        put_f32(&mut bytes, FEATURES_OFFSET + 8, 0.5);
        put_f32(&mut bytes, FEATURES_OFFSET + 40, 0.3);
        put_f32(&mut bytes, FEATURES_OFFSET + 48, 0.2);
        bytes
    }

    #[test]
    fn camera_dimensions_must_span_at_least_one_pixel_per_axis() {
        for offset in [12, 16] {
            let mut bytes = packet();
            for size in [-640.0, 0.0, 0.5] {
                put_f32(&mut bytes, offset, size);
                assert!(parse_packet(&bytes).is_none());
            }
            put_f32(&mut bytes, offset, 1.0);
            assert!(parse_packet(&bytes).is_some());
        }
    }

    #[test]
    fn extreme_finite_euler_angles_wrap_without_nan() {
        let mut bytes = packet();
        put_f32(&mut bytes, EULER_OFFSET, f32::MAX);
        put_f32(&mut bytes, EULER_OFFSET + 8, f32::MAX);
        let frame = parse_packet(&bytes).expect("finite extreme angles remain parseable");
        assert!(frame.pitch.is_finite());
        assert!(frame.roll.is_finite());
        assert!((-180.0..180.0).contains(&frame.pitch));
        assert!((-180.0..180.0).contains(&frame.roll));

        put_f32(&mut bytes, EULER_OFFSET, f32::MIN);
        put_f32(&mut bytes, EULER_OFFSET + 8, f32::MIN);
        let frame = parse_packet(&bytes).expect("finite negative extreme angles remain parseable");
        assert!(frame.pitch.is_finite());
        assert!(frame.roll.is_finite());
        assert!((-180.0..180.0).contains(&frame.pitch));
        assert!((-180.0..180.0).contains(&frame.roll));
    }

    #[test]
    fn parser_preserves_rebased_angles_around_wrap_boundary() {
        let mut bytes = packet();
        put_f32(&mut bytes, EULER_OFFSET, -1.0);
        put_f32(&mut bytes, EULER_OFFSET + 8, 269.0);
        let positive = parse_packet(&bytes).unwrap();
        assert_eq!(positive.pitch, 179.0);
        assert_eq!(positive.roll, 179.0);

        put_f32(&mut bytes, EULER_OFFSET, 1.0);
        put_f32(&mut bytes, EULER_OFFSET + 8, 271.0);
        let negative = parse_packet(&bytes).unwrap();
        assert_eq!(negative.pitch, -179.0);
        assert_eq!(negative.roll, -179.0);
    }

    #[test]
    fn rebases_large_finite_euler_angles_before_losing_offset_precision() {
        let mut bytes = packet();
        let two_to_32 = 4_294_967_296.0_f32;
        put_f32(&mut bytes, EULER_OFFSET, two_to_32);
        put_f32(&mut bytes, EULER_OFFSET + 8, two_to_32);
        let frame = parse_packet(&bytes).unwrap();
        assert_eq!(frame.pitch, 76.0);
        assert_eq!(frame.roll, 166.0);
    }

    #[test]
    fn euler_tracking_uses_shortest_delta_across_wrap_boundary() {
        let socket = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        socket.set_nonblocking(true).unwrap();
        let mut capture = FaceCapture::from_socket(socket);
        capture.calibration = Calibration::Ready;
        capture.bias_roll = 179.0;
        capture.bias_pitch = 179.0;
        let now = Instant::now();
        let mut frame = parse_packet(&packet()).unwrap();
        frame.roll = -179.0;
        frame.pitch = -179.0;
        capture.accept(frame, now);
        capture.update(now, Duration::from_millis(16)).unwrap();
        let smoothing = 1.0 - (-0.016_f32 / 0.110).exp();
        assert!((capture.smooth[2] - 0.8 * smoothing).abs() < 1e-5);
        assert!((capture.smooth[3] - (2.0 / 60.0) * smoothing).abs() < 1e-6);
    }

    #[test]
    fn calibration_uses_circular_median_near_angle_wrap_boundary() {
        let socket = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        socket.set_nonblocking(true).unwrap();
        let mut capture = FaceCapture::from_socket(socket);
        let now = Instant::now();
        let mut frame = parse_packet(&packet()).unwrap();
        for _ in 0..25 {
            frame.roll = -179.0;
            frame.pitch = -179.0;
            capture.accept(frame, now);
        }
        for _ in 0..24 {
            frame.roll = 179.0;
            frame.pitch = 179.0;
            capture.accept(frame, now);
        }
        frame.roll = 0.0;
        frame.pitch = 0.0;
        capture.accept(frame, now);
        assert_eq!(capture.calibration, Calibration::Ready);
        assert!(capture.bias_roll.abs() > 170.0);
        assert!(capture.bias_pitch.abs() > 170.0);
    }

    #[test]
    fn parses_packet_coordinates_expressions_and_neutral_rotation() {
        let frame = parse_packet(&packet()).unwrap();
        assert_eq!(frame.x, 0.0);
        assert_eq!(frame.y, 0.0);
        assert_eq!(frame.roll, 0.0);
        assert_eq!(frame.pitch, 0.0);
        assert_eq!(frame.smile, 0.44);
        assert_eq!(frame.mouth, 0.2);
        assert_eq!(frame.blink_left, 0.0);
    }

    #[test]
    fn live_wave_and_hop_use_animation_time_but_gaze_and_timeout_use_real_time() {
        let socket = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        socket.set_nonblocking(true).unwrap();
        let mut capture = FaceCapture::from_socket(socket);
        let mut frame = parse_packet(&packet()).unwrap();
        frame.y = 0.8;
        let start = Instant::now();
        capture.accept(frame, start);
        let dt = Duration::from_millis(100);
        let first = capture.update_at(start, dt, 1.0).unwrap();
        let paused = capture.update_at(start + dt, dt, 1.0).unwrap();
        assert_eq!(paused.hop, first.hop);
        assert_eq!(paused.arm_left, first.arm_left);
        assert_eq!(paused.arm_right, first.arm_right);
        assert!(paused.gaze_y > first.gaze_y);
        let slow = capture.update_at(start + dt * 2, dt, 1.05).unwrap();
        assert!((slow.hop - (1.05_f64 * 1.5).sin() as f32 * 0.3).abs() < 1e-6);
        let arm = 2.0 + (1.05_f64 * 1.3).sin() as f32 * 0.5;
        assert!((slow.arm_left.to_degrees() - arm).abs() < 1e-5);
        assert_eq!(slow.arm_right, -slow.arm_left);
        assert!(capture.update_at(start + dt * 8, dt, 1.05).is_none());
    }

    #[test]
    fn hair_samples_previous_smoothed_head_once_per_frame() {
        let socket = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        socket.set_nonblocking(true).unwrap();
        let mut capture = FaceCapture::from_socket(socket);
        capture.calibration = Calibration::Ready;
        let mut frame = parse_packet(&packet()).unwrap();
        frame.x = 0.53;
        frame.roll = 5.2;
        let mut now = Instant::now();
        capture.accept(frame, now);
        let mut follow = [0.0_f32; 2];
        for ms in [16, 50, 8, 100] {
            let dt = Duration::from_millis(ms);
            now += dt;
            follow[0] += (capture.smooth[2] - follow[0]) * 0.09;
            follow[1] += (capture.smooth[4] - follow[1]) * 0.09;
            let pose = capture.update(now, dt).unwrap();
            assert_eq!(capture.hair_follow, follow);
            let lag = (follow[0] - capture.smooth[2]) * 0.7 + (follow[1] - capture.smooth[4]) * 2.4;
            assert!((pose.hair_lag.to_degrees() - lag).abs() < 1e-5);
        }
    }

    #[test]
    fn gaze_position_and_calibrated_mouth_follow_are_independent() {
        let socket = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        socket.set_nonblocking(true).unwrap();
        let mut capture = FaceCapture::from_socket(socket);
        capture.calibration = Calibration::Ready;
        capture.bias_pitch = 8.0;
        let start = Instant::now();
        let mut frame = parse_packet(&packet()).unwrap();
        frame.x = 0.02;
        frame.y = -0.75;
        frame.pitch = 8.0;
        capture.accept(frame, start);
        let dt = Duration::from_millis(50);
        let pose = capture.update(start, dt).unwrap();
        assert!(pose.gaze_x > 0.0 && pose.gaze_y < 0.0);
        assert_eq!((pose.head_x, pose.head_pitch), (0.0, 0.0));

        frame.x = 0.5;
        frame.pitch = 38.0;
        capture.accept(frame, start + dt);
        let pose = capture.update(start + dt, dt).unwrap();
        let k = 1.0 - (-0.05_f32 / 0.110).exp();
        assert!(pose.head_x > 0.0 && pose.gaze_y < 0.0);
        assert!((pose.head_pitch - 0.5 * k).abs() < 1e-6);
    }

    #[test]
    fn arms_use_two_stage_raw_pitch_after_neutral_calibration() {
        for pitch in [0.01, 0.8] {
            let socket = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
            socket.set_nonblocking(true).unwrap();
            let mut capture = FaceCapture::from_socket(socket);
            capture.calibration = Calibration::Ready;
            capture.bias_pitch = 7.2;
            let start = Instant::now();
            let mut frame = parse_packet(&packet()).unwrap();
            frame.pitch = pitch * 60.0 + capture.bias_pitch;
            capture.accept(frame, start);
            let mut first = 0.0;
            let mut second = 0.0;
            for step in 1..=30 {
                first += (pitch - first) * (1.0 - (-0.01_f32 / 0.110).exp());
                second += (first - second) * (1.0 - (-0.01_f32 / 0.190).exp());
                let elapsed = Duration::from_millis(step * 10);
                let pose = capture
                    .update_at(
                        start + elapsed,
                        Duration::from_millis(10),
                        elapsed.as_secs_f64(),
                    )
                    .unwrap();
                let wave = (elapsed.as_secs_f32() * 1.3).sin() * 0.5;
                assert!((pose.arm_left.to_degrees() - (2.0 - 3.0 * second + wave)).abs() < 0.00001);
                assert!(
                    (pose.arm_right.to_degrees() - (-2.0 + 3.0 * second - wave)).abs() < 0.00001
                );
            }
        }
    }

    #[test]
    fn capture_calibrates_neutral_pose_before_following_roll() {
        let receiver = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        receiver.set_nonblocking(true).unwrap();
        let mut capture = FaceCapture::from_socket(receiver);
        let now = Instant::now();
        let mut bytes = packet();
        put_f32(&mut bytes, EULER_OFFSET + 8, 110.0);
        let neutral_frame = parse_packet(&bytes).unwrap();
        for _ in 0..50 {
            capture.accept(neutral_frame, now);
        }
        let neutral = capture.update(now, Duration::from_millis(16)).unwrap();
        assert!(neutral.head_roll.abs() < 1e-6);
        assert_eq!(capture.calibration, Calibration::Ready);

        put_f32(&mut bytes, EULER_OFFSET + 8, 120.0);
        capture.accept(
            parse_packet(&bytes).unwrap(),
            now + Duration::from_millis(16),
        );
        let tracking = capture
            .update(now + Duration::from_millis(16), Duration::from_millis(16))
            .unwrap();
        assert!(tracking.head_roll > 0.0);
        assert!(tracking.body_lean > 0.0);
    }

    #[test]
    fn absent_eye_confidence_keeps_the_unbiased_tracking_fallback() {
        let socket = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        socket.set_nonblocking(true).unwrap();
        let mut capture = FaceCapture::from_socket(socket);
        let now = Instant::now();
        let mut frame = parse_packet(&packet()).unwrap();
        frame.eye_confidence = 0.0;
        frame.roll = 8.0;
        frame.pitch = -10.0;
        for _ in 0..150 {
            capture.accept(frame, now);
        }
        assert_eq!(capture.calibration, Calibration::Provisional);
        assert_eq!((capture.bias_roll, capture.bias_pitch), (0.0, 0.0));
        let pose = capture.update(now, Duration::from_millis(16)).unwrap();
        assert!(pose.head_roll > 0.0);
    }

    #[test]
    fn one_neutral_sample_at_deadline_cannot_set_provisional_bias() {
        let socket = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        socket.set_nonblocking(true).unwrap();
        let mut capture = FaceCapture::from_socket(socket);
        let now = Instant::now();
        let mut frame = parse_packet(&packet()).unwrap();
        frame.mouth = 0.8;
        for _ in 0..149 {
            capture.accept(frame, now);
        }
        frame.mouth = 0.0;
        frame.roll = 28.0;
        capture.accept(frame, now);
        assert_eq!(capture.calibration, Calibration::Provisional);
        assert_eq!((capture.bias_roll, capture.bias_pitch), (0.0, 0.0));
        for _ in 0..8 {
            capture.accept(frame, now);
        }
        assert_eq!((capture.bias_roll, capture.bias_pitch), (0.0, 0.0));
        capture.accept(frame, now);
        assert!((capture.bias_roll - 28.0).abs() < 1e-5);
        frame.roll = -6.0;
        for _ in 0..49 {
            capture.accept(frame, now);
        }
        assert!((capture.bias_roll + 6.0).abs() < 1e-5);
    }

    #[test]
    fn tracking_fallback_yields_to_a_late_reliable_baseline() {
        let socket = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        socket.set_nonblocking(true).unwrap();
        let mut capture = FaceCapture::from_socket(socket);
        let now = Instant::now();
        let mut frame = parse_packet(&packet()).unwrap();
        frame.eye_confidence = 0.0;
        for _ in 0..180 {
            capture.accept(frame, now);
        }
        frame.eye_confidence = 1.0;
        frame.roll = 16.0;
        frame.pitch = -7.0;
        for _ in 0..49 {
            capture.accept(frame, now);
        }
        assert!((capture.bias_roll - 16.0).abs() < 1e-5);
        assert!((capture.bias_pitch + 7.0).abs() < 1e-5);
        capture.accept(frame, now);
        assert!((capture.bias_roll - 16.0).abs() < 1e-5);
        assert!((capture.bias_pitch + 7.0).abs() < 1e-5);
        let pose = capture.update(now, Duration::from_millis(16)).unwrap();
        assert!(pose.head_roll.abs() < 1e-6);
    }

    #[test]
    fn swapping_eye_confidences_preserves_the_calibration_threshold() {
        let mut bytes = packet();
        for (first, second) in [(0.11, 0.99), (0.99, 0.11)] {
            for index in 36..=47 {
                let confidence = if index < 42 { first } else { second };
                put_f32(&mut bytes, CONFIDENCE_OFFSET + index * 4, confidence);
            }
            assert_eq!(parse_packet(&bytes).unwrap().eye_confidence, 0.55);
        }
    }

    #[test]
    fn held_blinks_are_not_neutral_calibration_evidence() {
        let socket = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        socket.set_nonblocking(true).unwrap();
        let mut capture = FaceCapture::from_socket(socket);
        let now = Instant::now();
        let mut frame = parse_packet(&packet()).unwrap();
        frame.eye_confidence = 0.54;
        frame.blink_left = 1.0;
        frame.roll = 25.0;
        frame.pitch = -30.0;
        for _ in 0..50 {
            capture.accept(frame, now);
        }
        let pose = capture.update(now, Duration::from_millis(16)).unwrap();
        assert_eq!(pose.blink_left, 0.0);
        assert_ne!(capture.calibration, Calibration::Ready);
        assert!(capture.calibration_roll.is_empty());
        frame.eye_confidence = 0.55;
        frame.blink_left = 0.0;
        frame.roll = -4.0;
        frame.pitch = 8.0;
        for _ in 0..50 {
            capture.accept(frame, now);
        }
        assert_eq!(capture.calibration, Calibration::Ready);
        assert!((capture.bias_roll + 4.0).abs() < 1e-5);
        assert!((capture.bias_pitch - 8.0).abs() < 1e-5);
    }

    #[test]
    fn timeout_discards_partial_calibration_without_losing_a_finished_baseline() {
        let receiver = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        receiver.set_nonblocking(true).unwrap();
        let mut capture = FaceCapture::from_socket(receiver);
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let dt = Duration::from_millis(16);
        let mut frame = parse_packet(&packet()).unwrap();
        frame.roll = 20.0;
        frame.pitch = -15.0;
        for _ in 0..49 {
            capture.accept(frame, start);
        }
        assert!(capture.update(at(700), dt).is_some());
        assert_eq!(capture.calibration, Calibration::Collecting(49));
        assert!(capture.update(at(701), dt).is_none());
        frame.roll = -10.0;
        frame.pitch = 12.0;
        capture.accept(frame, at(702));
        assert_ne!(capture.calibration, Calibration::Ready);
        assert_eq!(capture.calibration, Calibration::Collecting(1));
        for _ in 1..50 {
            capture.accept(frame, at(702));
        }
        assert_eq!(capture.calibration, Calibration::Ready);
        assert!(capture.update(at(1403), dt).is_none());
        assert_eq!(capture.calibration, Calibration::Ready);
        assert!((capture.bias_roll + 10.0).abs() < 1e-5);
        assert!((capture.bias_pitch - 12.0).abs() < 1e-5);
    }

    #[test]
    fn rejected_frame_at_provisional_threshold_does_not_reapply_medians() {
        let receiver = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        let mut capture = FaceCapture::from_socket(receiver);
        capture.calibration = Calibration::Provisional;
        let now = Instant::now();
        let mut frame = parse_packet(&packet()).unwrap();
        frame.mouth = 0.0;
        frame.roll = 25.0;
        for _ in 0..MIN_PROVISIONAL_CALIBRATION_SAMPLES {
            capture.accept(frame, now);
        }
        assert!((capture.bias_roll - 25.0).abs() < 1e-5);
        // Sentinels make redundant writes of identical medians observable.
        capture.bias_roll = -2.0;
        capture.bias_pitch = -3.0;
        frame.mouth = 0.8;
        capture.accept(frame, now);
        assert_eq!((capture.bias_roll, capture.bias_pitch), (-2.0, -3.0));
        assert_eq!(capture.latest.unwrap().0.mouth, 0.8);
    }

    #[test]
    fn timeout_clears_provisional_bias_and_starts_a_fresh_sample_window() {
        let receiver = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        receiver.set_nonblocking(true).unwrap();
        let mut capture = FaceCapture::from_socket(receiver);
        let start = Instant::now();
        let mut frame = parse_packet(&packet()).unwrap();
        frame.mouth = 0.8;
        for _ in 0..150 {
            capture.accept(frame, start);
        }
        assert_eq!(capture.calibration, Calibration::Provisional);

        frame.mouth = 0.0;
        frame.roll = 25.0;
        for _ in 0..MIN_PROVISIONAL_CALIBRATION_SAMPLES {
            capture.accept(frame, start);
        }
        assert!((capture.bias_roll - 25.0).abs() < 1e-5);
        assert_eq!(
            capture.calibration_roll.len(),
            MIN_PROVISIONAL_CALIBRATION_SAMPLES
        );
        assert!(capture
            .update(
                start + Duration::from_millis(701),
                Duration::from_millis(16)
            )
            .is_none());
        assert_eq!(capture.calibration, Calibration::Provisional);
        assert_eq!((capture.bias_roll, capture.bias_pitch), (0.0, 0.0));
        assert!(capture.calibration_roll.is_empty());
        assert!(capture.calibration_pitch.is_empty());

        let resumed = start + Duration::from_millis(702);
        frame.roll = -10.0;
        capture.accept(frame, resumed);
        assert_eq!(capture.calibration_roll.len(), 1);
        assert_eq!(capture.bias_roll, 0.0);
        let pose = capture.update(resumed, Duration::from_millis(16)).unwrap();
        assert!(pose.head_roll < 0.0);
    }

    #[test]
    fn capture_releases_stale_pose_after_700ms_and_resumes_on_new_frame() {
        let receiver = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        receiver.set_nonblocking(true).unwrap();
        let mut capture = FaceCapture::from_socket(receiver);
        let now = Instant::now();
        let frame = parse_packet(&packet()).unwrap();
        capture.accept(frame, now);
        assert!(capture
            .update(now + Duration::from_millis(700), Duration::from_millis(16))
            .is_some());
        assert!(capture
            .update(now + Duration::from_millis(701), Duration::from_millis(16))
            .is_none());
        assert_eq!(capture.smooth, [0.0; 5]);
        assert_eq!(capture.body_follow, [0.0; 3]);
        assert_eq!(capture.hair_follow, [0.0; 2]);
        let resumed = now + Duration::from_secs(1);
        capture.accept(frame, resumed);
        let pose = capture.update(resumed, Duration::from_millis(16)).unwrap();
        assert!(pose.hop.abs() <= 0.3);
        assert!(pose.hair_lag.to_degrees().abs() <= 4.5);
    }

    #[test]
    fn udp_recovery_expires_blink_and_pose_before_accepting_the_next_packet() {
        let receiver = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        receiver.set_nonblocking(true).unwrap();
        let sender = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        sender.connect(receiver.local_addr().unwrap()).unwrap();
        let mut capture = FaceCapture::from_socket(receiver);
        let now = Instant::now();
        let dt = Duration::from_millis(16);
        let mut closed = packet();
        put_f32(&mut closed, 20, 0.0);
        put_f32(&mut closed, 24, 0.0);
        put_f32(&mut closed, POINTS_OFFSET + 30 * 8, 480.0);
        sender.send(&closed).unwrap();
        assert!(capture.update(now, dt).unwrap().gaze_x > 0.0);
        let boundary = now + Duration::from_millis(700);
        let held = capture.update(boundary, dt).unwrap();
        assert_eq!((held.blink_left, held.blink_right), (1.0, 1.0));

        // The first poll after expiry already has a low-confidence frame queued.
        let mut neutral = packet();
        for index in 36..=47 {
            put_f32(&mut neutral, CONFIDENCE_OFFSET + index * 4, 0.0);
        }
        sender.send(&neutral).unwrap();
        let resumed = capture.update(boundary + dt, dt).unwrap();
        assert_eq!((resumed.blink_left, resumed.blink_right), (0.0, 0.0));
        assert_eq!(resumed.gaze_x, 0.0);
        assert_eq!(resumed.body_lean, 0.0);
        assert_eq!(resumed.hair_lag, 0.0);
    }

    #[test]
    fn udp_receiver_maps_a_local_tracker_packet() {
        let receiver = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        receiver.set_nonblocking(true).unwrap();
        let sender = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        let destination = receiver.local_addr().unwrap();
        let mut capture = FaceCapture::from_socket(receiver);
        let mut bytes = packet();
        put_f32(&mut bytes, POINTS_OFFSET + 30 * 8, 480.0);
        sender.send_to(&bytes, destination).unwrap();
        let pose = capture
            .update(Instant::now(), Duration::from_millis(16))
            .unwrap();
        assert!(pose.gaze_x > 0.0);
    }

    #[test]
    fn udp_poll_bounds_invalid_backlog_and_only_valid_packets_refresh_liveness() {
        let receiver = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        receiver.set_nonblocking(true).unwrap();
        let sender = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        sender.connect(receiver.local_addr().unwrap()).unwrap();
        let mut capture = FaceCapture::from_socket(receiver);
        let now = Instant::now();
        let dt = Duration::from_millis(16);
        let mut bytes = packet();
        put_f32(&mut bytes, POINTS_OFFSET + 30 * 8, 480.0);
        for _ in 0..DATAGRAMS_PER_UPDATE {
            sender.send(&[0]).unwrap();
        }
        sender.send(&bytes).unwrap();
        assert!(capture.update(now, dt).is_none());
        let accepted = now + dt;
        assert!(capture.update(accepted, dt).unwrap().gaze_x > 0.0);

        sender.send(&[0]).unwrap();
        let mut no_camera = bytes.clone();
        put_f32(&mut no_camera, 12, 0.0);
        sender.send(&no_camera).unwrap();
        assert!(capture
            .update(accepted + Duration::from_millis(700), dt)
            .is_some());
        assert_eq!(capture.calibration_roll.len(), 1);
        assert!(capture
            .update(accepted + Duration::from_millis(701), dt)
            .is_none());
        sender.send(&bytes).unwrap();
        assert!(capture
            .update(accepted + Duration::from_millis(702), dt)
            .is_some());
    }

    #[test]
    fn continuous_invalid_udp_cannot_extend_pose_or_partial_calibration() {
        let receiver = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        receiver.set_nonblocking(true).unwrap();
        let sender = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        sender.connect(receiver.local_addr().unwrap()).unwrap();
        let mut capture = FaceCapture::from_socket(receiver);
        let bytes = packet();
        let mut no_camera = bytes.clone();
        put_f32(&mut no_camera, 16, 0.0);
        let mut bad_nose = bytes.clone();
        put_f32(&mut bad_nose, POINTS_OFFSET + 30 * 8, f32::NAN);
        let mut bad_yaw = bytes.clone();
        put_f32(&mut bad_yaw, EULER_OFFSET + 4, f32::INFINITY);
        let invalid = [&bytes[..100], &no_camera[..], &bad_nose[..], &bad_yaw[..]];
        let now = Instant::now();
        let dt = Duration::from_millis(10);
        sender.send(&bytes).unwrap();
        assert!(capture.update(now, dt).is_some());
        for step in 1..=100 {
            sender.send(invalid[(step - 1) % invalid.len()]).unwrap();
            let elapsed = Duration::from_millis(step as u64 * 10);
            let pose = capture.update(now + elapsed, dt);
            if step <= 70 {
                assert!(pose.is_some(), "pose expired early at {step}");
                assert_eq!(capture.calibration_roll.len(), 1);
                assert_eq!(capture.calibration, Calibration::Collecting(1));
            } else {
                assert!(pose.is_none(), "invalid input extended pose at {step}");
                assert!(capture.calibration_roll.is_empty());
                assert!(capture.calibration_pitch.is_empty());
                assert_eq!(capture.calibration, Calibration::Collecting(0));
            }
        }
        sender.send(&bytes).unwrap();
        assert!(capture
            .update(now + Duration::from_millis(1010), dt)
            .is_some());
        assert_eq!(capture.calibration_roll.len(), 1);
        assert_eq!(capture.calibration_pitch.len(), 1);
        assert_eq!(capture.calibration, Calibration::Collecting(1));
    }

    #[test]
    fn calibration_subtracts_neutral_angles_before_rig_limits() {
        let socket = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
        socket.set_nonblocking(true).unwrap();
        let mut capture = FaceCapture::from_socket(socket);
        let now = Instant::now();
        let mut bytes = packet();
        put_f32(&mut bytes, EULER_OFFSET, 255.0);
        put_f32(&mut bytes, EULER_OFFSET + 8, 140.0);
        let neutral = parse_packet(&bytes).unwrap();
        assert_eq!((neutral.roll, neutral.pitch), (50.0, 75.0));
        for _ in 0..50 {
            capture.accept(neutral, now);
        }
        assert_eq!((capture.bias_roll, capture.bias_pitch), (50.0, 75.0));
        put_f32(&mut bytes, EULER_OFFSET, 261.0);
        put_f32(&mut bytes, EULER_OFFSET + 8, 160.0);
        capture.accept(parse_packet(&bytes).unwrap(), now);
        let dt = Duration::from_millis(100);
        let pose = capture.update(now + dt, dt).unwrap();
        let k = 1.0 - (-0.1_f32 / 0.110).exp();
        assert!((pose.head_roll.to_degrees() - 12.0 * k).abs() < 1e-5);
        assert!((capture.smooth[3] - 0.1 * k).abs() < 1e-6);
    }

    #[test]
    fn dead_zone_removes_small_jitter_and_preserves_larger_input() {
        assert_eq!(dead_zone(0.8, 1.2), 0.0);
        assert!((dead_zone(-2.0, 1.2) + 0.8).abs() < 1e-6);
    }

    #[test]
    fn malformed_and_non_finite_packets_are_rejected() {
        assert!(parse_packet(&[0; 100]).is_none());
        let mut bytes = packet();
        put_f32(&mut bytes, EULER_OFFSET, f32::NAN);
        assert!(parse_packet(&bytes).is_none());
    }
}
