//! OpenSeeFace's little-endian UDP frame parser and smoothed live-pose input.

use std::net::UdpSocket;
use std::time::{Duration, Instant};

const PACKET_LEN: usize = 1785;
// Bound both valid and malformed datagrams so local tracker traffic cannot monopolize a frame.
const DATAGRAMS_PER_UPDATE: usize = 64;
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
    let cam_w = read_f32(bytes, 12)?.max(1.0);
    let cam_h = read_f32(bytes, 16)?.max(1.0);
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
    let mut confidence_sum = 0.0;
    for index in 36..=47 {
        confidence_sum += read_f32(bytes, CONFIDENCE_OFFSET + index * 4)?.clamp(0.0, 1.0);
    }
    let eye_confidence = confidence_sum / 12.0;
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
    pub head_x: f32,
    pub head_y: f32,
    pub blink_left: f32,
    pub blink_right: f32,
    pub mouth: f32,
    pub smile: f32,
}

/// Non-blocking receiver for a locally running OpenSeeFace tracker on UDP 7901.
pub struct FaceCapture {
    socket: UdpSocket,
    latest: Option<(FaceFrame, Instant)>,
    last_blinks: [f32; 2],
    smooth: [f32; 5],
    body_follow: [f32; 3],
    hair_follow: [f32; 2],
    pose_time: f32,
    calibration_roll: Vec<f32>,
    calibration_pitch: Vec<f32>,
    calibration_seen: usize,
    bias_roll: f32,
    bias_pitch: f32,
    calibrated: bool,
}

impl FaceCapture {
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
            pose_time: 0.0,
            calibration_roll: Vec::with_capacity(50),
            calibration_pitch: Vec::with_capacity(50),
            calibration_seen: 0,
            bias_roll: 0.0,
            bias_pitch: 0.0,
            calibrated: false,
        }
    }

    /// Poll a bounded batch and return a smoothed pose, or None after 700 ms without valid input.
    pub fn update(&mut self, now: Instant, delta: Duration) -> Option<FacePose> {
        // Expire before accept() can reuse old blinks and replace the timestamp.
        if self.latest.is_some_and(|(_, seen)| {
            now.saturating_duration_since(seen) > Duration::from_millis(700)
        }) {
            self.latest = None;
            self.smooth = [0.0; 5];
            self.body_follow = [0.0; 3];
            self.hair_follow = [0.0; 2];
            self.last_blinks = [0.0; 2];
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
        let roll = if self.calibrated {
            dead_zone(roll_delta, 1.2).clamp(-12.0, 12.0)
        } else {
            0.0
        };
        let pitch = if self.calibrated {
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
        for (smooth, raw) in self.smooth.iter_mut().zip(input) {
            *smooth += (raw - *smooth) * k;
        }
        let body_x_target = self.smooth[4];
        let body_k = 1.0 - (-dt / 0.190).exp();
        self.body_follow[0] += (body_x_target - self.body_follow[0]) * body_k;
        self.body_follow[1] += (self.smooth[2] - self.body_follow[1]) * body_k;
        self.body_follow[2] += (self.smooth[3] - self.body_follow[2]) * body_k;
        let hair_k = (0.09 * 60.0 * dt).clamp(0.0, 1.0);
        self.hair_follow[0] += (self.smooth[2] - self.hair_follow[0]) * hair_k;
        self.hair_follow[1] += (body_x_target - self.hair_follow[1]) * hair_k;
        self.pose_time += dt;
        let roll_degrees = self.smooth[2];
        let body_lean = (self.body_follow[1] * 0.18 + self.body_follow[0] * 1.6).to_radians();
        let hair_lag = ((self.hair_follow[0] - roll_degrees) * 0.7
            + (self.hair_follow[1] - body_x_target) * 2.4)
            .clamp(-4.5, 4.5)
            .to_radians();
        let arm_wave = (self.pose_time * 1.3).sin() * 0.5;
        Some(FacePose {
            head_roll: roll_degrees.to_radians(),
            body_lean,
            hair_lag,
            hop: (self.pose_time * 1.5).sin() * 0.3,
            arm_left: (2.0 - self.body_follow[2] * 3.0 - self.body_follow[0] * 2.0 + arm_wave)
                .to_radians(),
            arm_right: (-2.0 + self.body_follow[2] * 3.0 - self.body_follow[0] * 2.0 - arm_wave)
                .to_radians(),
            head_x: self.smooth[0],
            head_y: self.smooth[1],
            blink_left: frame.blink_left,
            blink_right: frame.blink_right,
            mouth: frame.mouth,
            smile: frame.smile,
        })
    }

    fn accept(&mut self, mut frame: FaceFrame, now: Instant) {
        if frame.eye_confidence < 0.55 {
            frame.blink_left = self.last_blinks[0];
            frame.blink_right = self.last_blinks[1];
        } else {
            self.last_blinks = [frame.blink_left, frame.blink_right];
        }
        self.latest = Some((frame, now));
        if self.calibrated {
            return;
        }
        self.calibration_seen += 1;
        if frame.blink_left.max(frame.blink_right) < 0.55 && frame.mouth < 0.30 {
            self.calibration_roll.push(frame.roll);
            self.calibration_pitch.push(frame.pitch);
        }
        if self.calibration_roll.len() >= 50 || self.calibration_seen >= 150 {
            if !self.calibration_roll.is_empty() {
                if let Some(bias) = circular_median(&self.calibration_roll) {
                    self.bias_roll = bias;
                }
                if let Some(bias) = circular_median(&self.calibration_pitch) {
                    self.bias_pitch = bias;
                }
            }
            self.calibrated = true;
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
        capture.calibrated = true;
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
        assert!(capture.calibrated);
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
    fn arms_use_two_stage_raw_pitch_after_neutral_calibration() {
        for pitch in [0.01, 0.8] {
            let socket = UdpSocket::bind(("127.0.0.1", 0)).unwrap();
            socket.set_nonblocking(true).unwrap();
            let mut capture = FaceCapture::from_socket(socket);
            capture.calibrated = true;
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
                    .update(start + elapsed, Duration::from_millis(10))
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
        assert!(capture.calibrated);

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
        assert!(capture.update(now, dt).unwrap().head_x > 0.0);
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
        assert_eq!(resumed.head_x, 0.0);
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
        assert!(pose.head_x > 0.0);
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
        assert!(capture.update(accepted, dt).unwrap().head_x > 0.0);

        sender.send(&[0]).unwrap();
        assert!(capture
            .update(accepted + Duration::from_millis(700), dt)
            .is_some());
        assert!(capture
            .update(accepted + Duration::from_millis(701), dt)
            .is_none());
        sender.send(&bytes).unwrap();
        assert!(capture
            .update(accepted + Duration::from_millis(702), dt)
            .is_some());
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
