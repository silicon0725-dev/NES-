//! Transparent desktop pet shared by the Linux application and NES preview.

#[cfg(target_os = "linux")]
const PET_BUTTONS: [&str; 6] = ["W", "F", "D", "I", "C", "X"];
#[cfg(target_os = "linux")]
const PET_BUTTONS_CJK: [&str; 6] = ["衣", "喂", "舞", "站", "捕", "X"];
#[cfg(target_os = "linux")]
const TIPS_CJK: [&str; PET_BUTTONS.len()] = [
    "捏脸换装",
    "投喂",
    "跳舞",
    "站好",
    "2D 面捕",
    "退出（保存）",
];
#[cfg(target_os = "linux")]
const TIPS_ASCII: [&str; PET_BUTTONS.len()] = [
    "Wardrobe",
    "Feed",
    "Dance",
    "Stand",
    "Face tracking",
    "Save and quit",
];
#[cfg(target_os = "linux")]
const TIP_FONT_SIZE: f32 = 13.0;
#[cfg(target_os = "linux")]
const TIP_HEIGHT: f32 = 28.0;
#[cfg(target_os = "linux")]
const PET_BUTTON_WIDTH: f32 = 38.0;
#[cfg(target_os = "linux")]
const PET_BUTTON_HEIGHT: f32 = 38.0;
#[cfg(target_os = "linux")]
const PET_BUTTON_GAP: f32 = 4.0;
#[cfg(target_os = "linux")]
const PET_BUTTON_MARGIN: f32 = 8.0;
#[cfg(target_os = "linux")]
const PET_APP_WIDTH: u32 = 380;
#[cfg(target_os = "linux")]
const PET_APP_HEIGHT: u32 = 280;
#[cfg(target_os = "linux")]
fn pet_button_position(index: usize, app: bool, width: f32, height: f32) -> (f32, f32) {
    if app {
        let stack = PET_BUTTONS.len() as f32 * PET_BUTTON_HEIGHT
            + (PET_BUTTONS.len() as f32 - 1.0) * PET_BUTTON_GAP;
        (
            width - PET_BUTTON_MARGIN - PET_BUTTON_WIDTH,
            (height - stack) * 0.5 + index as f32 * (PET_BUTTON_HEIGHT + PET_BUTTON_GAP),
        )
    } else {
        let total = PET_BUTTONS.len() as f32 * PET_BUTTON_WIDTH
            + (PET_BUTTONS.len() as f32 - 1.0) * PET_BUTTON_GAP;
        (
            (width - total) * 0.5 + index as f32 * (PET_BUTTON_WIDTH + PET_BUTTON_GAP),
            236.0,
        )
    }
}
#[cfg(target_os = "linux")]
fn app_character_y(height: u32) -> f32 {
    // Prepared art ends at or above y=218 (62 + 156); leave 14 px for motion.
    height as f32 - 232.0
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn app_character_keeps_the_same_bottom_margin_on_resize() {
    for height in [280, 380, 660] {
        let y = app_character_y(height);
        assert_eq!(height as f32 - (y + 218.0), 14.0);
        assert!(y + 62.0 > (height as f32 - 156.0) * 0.5);
    }
}

#[cfg(target_os = "linux")]
fn saved_appearance_path() -> std::path::PathBuf {
    let home_config = || {
        std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("."))
            .join(".config")
    };
    std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .filter(|path| path.is_absolute())
        .unwrap_or_else(home_config)
        .join("nes-youzipet")
        .join("appearance.json")
}

#[cfg(target_os = "linux")]
struct PreparedOutfit {
    bundle: OutfitBundle,
    // Exact bytes parsed by the producer; None denotes the missing-save default.
    source: Option<Vec<u8>>,
}

#[cfg(target_os = "linux")]
fn read_outfit_source(path: &std::path::Path) -> std::io::Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(target_os = "linux")]
impl PreparedOutfit {
    fn is_current(&self, appearance: &std::path::Path) -> std::io::Result<bool> {
        Ok(read_outfit_source(appearance)? == self.source)
    }
}

#[cfg(target_os = "linux")]
fn read_prepared_wardrobe(
    bundle: &std::path::Path,
    appearance: &std::path::Path,
    width: u32,
    height: u32,
) -> Option<PreparedOutfit> {
    let saved = std::fs::read(bundle.join("saved.json")).ok()?;
    if saved.is_empty() || std::fs::read(appearance).ok()? != saved {
        return None;
    }
    let prepared = PreparedOutfit {
        bundle: load_outfit_bundle(bundle, width, height).ok()?,
        source: Some(saved),
    };
    prepared.is_current(appearance).ok()?.then_some(prepared)
}

#[cfg(target_os = "linux")]
fn prepare_outfit(
    checkout: Option<std::path::PathBuf>,
    launcher: Option<std::path::PathBuf>,
    width: u32,
    height: u32,
) -> Result<PreparedOutfit, String> {
    use std::time::{SystemTime, UNIX_EPOCH};
    let prepared_dir = std::env::temp_dir().join(format!(
        "youzipet-outfit-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos(),
    ));
    let appearance_path = saved_appearance_path();
    let prepared = (|| -> Result<PreparedOutfit, Box<dyn std::error::Error>> {
        let launcher_path = launcher.as_ref().ok_or("missing launcher path")?;
        let checkout_path = checkout.as_ref().ok_or("missing asset checkout path")?;
        let launcher_dir = launcher_path.parent().ok_or("invalid launcher path")?;
        let installed_tool = launcher_dir.join("preview_youzipet.py");
        let tools = if installed_tool.is_file() {
            installed_tool
        } else {
            launcher_dir
                .parent()
                .ok_or("invalid launcher path")?
                .join("nes-render-wgpu/tools/preview_youzipet.py")
        };
        let mut command = std::process::Command::new("python3");
        command
            .arg(tools)
            .arg(checkout_path)
            .arg("--prepare-only")
            .arg("--output-dir")
            .arg(&prepared_dir);
        let has_appearance = match std::fs::metadata(&appearance_path) {
            Ok(_) => true,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
            Err(error) => return Err(error.into()),
        };
        if has_appearance {
            command.arg("--appearance").arg(&appearance_path);
        }
        let output = command.output()?;
        if !output.status.success() {
            return Err(format!(
                "outfit preparation failed ({}): {}",
                output.status,
                String::from_utf8_lossy(&output.stderr).trim()
            )
            .into());
        }
        let source = if has_appearance {
            Some(std::fs::read(prepared_dir.join("saved.json"))?)
        } else {
            None
        };
        Ok(PreparedOutfit {
            bundle: load_outfit_bundle(&prepared_dir, width, height)?,
            source,
        })
    })();
    // The known temp path was generated for this one preparation.
    let cleanup = std::fs::remove_dir_all(&prepared_dir);
    if let Err(error) = cleanup {
        if error.kind() != std::io::ErrorKind::NotFound {
            eprintln!("cannot clean prepared outfit directory: {error}");
        }
    }
    prepared.map_err(|error| error.to_string())
}

#[cfg(target_os = "linux")]
struct WarmWardrobe(std::process::Child, Option<std::path::PathBuf>);

#[cfg(target_os = "linux")]
fn wardrobe_completed(marker: &[u8], handoff: Option<&std::path::Path>) -> bool {
    let Some(name) = handoff.and_then(std::path::Path::file_name) else {
        return false;
    };
    // Only match our child-specific name, never open a path from a notification.
    marker
        .strip_prefix(b"reload ")
        .and_then(|value| value.strip_suffix(b"\n"))
        == Some(name.as_encoded_bytes())
}

#[cfg(target_os = "linux")]
struct WardrobeHandoff(std::path::PathBuf);

#[cfg(target_os = "linux")]
impl Drop for WardrobeHandoff {
    fn drop(&mut self) {
        // This exact child-specific path is inside the launcher's private temp directory.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(target_os = "linux")]
impl Drop for WarmWardrobe {
    fn drop(&mut self) {
        // A hidden GTK process belongs to this pet, including on early errors.
        let _ = self.0.kill();
        let _ = self.0.wait();
        if let Some(path) = self.1.take() {
            drop(WardrobeHandoff(path));
        }
    }
}

#[cfg(target_os = "linux")]
fn launch_wardrobe(
    checkout: &std::path::Path,
    launcher: &std::path::Path,
    warm: bool,
    handoff_parent: Option<&std::path::Path>,
    trial_appearance: Option<&std::path::Path>,
) -> std::io::Result<WarmWardrobe> {
    let handoff = handoff_parent.map(|parent| {
        use std::time::{SystemTime, UNIX_EPOCH};
        parent.join(format!(
            "wardrobe-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ))
    });
    let mut command = std::process::Command::new("python3");
    if let Some(path) = &handoff {
        command.env("YOUZIPET_WARDROBE_HANDOFF", path);
    } else {
        command.env_remove("YOUZIPET_WARDROBE_HANDOFF");
    }
    command.env_remove("YOUZIPET_TRIAL_APPEARANCE");
    if let Some(path) = trial_appearance {
        command.env("YOUZIPET_TRIAL_APPEARANCE", path);
    }
    command
        .arg(launcher)
        .arg(checkout)
        .arg(if warm {
            "--wardrobe-warm"
        } else {
            "--wardrobe"
        })
        .stdin(if warm {
            std::process::Stdio::piped()
        } else {
            std::process::Stdio::null()
        })
        .spawn()
        .map(|child| WarmWardrobe(child, handoff))
}

#[cfg(target_os = "linux")]
fn pet_button_at(x: f32, y: f32, width: f32, height: f32) -> Option<usize> {
    PET_BUTTONS.iter().enumerate().find_map(|(index, _)| {
        let (left, top) = pet_button_position(index, true, width, height);
        ((left..left + PET_BUTTON_WIDTH).contains(&x)
            && (top..top + PET_BUTTON_HEIGHT).contains(&y))
        .then_some(index)
    })
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct ButtonTip(Option<(usize, std::time::Instant)>);

#[cfg(target_os = "linux")]
impl ButtonTip {
    fn hover(&mut self, button: Option<usize>, now: std::time::Instant) {
        if self.0.map(|(index, _)| index) != button {
            self.0 = button.map(|index| (index, now));
        }
    }

    fn visible(&self, now: std::time::Instant) -> Option<usize> {
        let (index, entered) = self.0?;
        (now.saturating_duration_since(entered) >= std::time::Duration::from_millis(500))
            .then_some(index)
    }
}

#[cfg(target_os = "linux")]
fn tip_position(button: usize, tip_width: f32, width: f32, height: f32) -> (f32, f32) {
    let (left, top) = pet_button_position(button, true, width, height);
    (
        (left - tip_width - 6.0).clamp(0.0, (width - tip_width).max(0.0)),
        (top + (PET_BUTTON_HEIGHT - TIP_HEIGHT) * 0.5).clamp(0.0, (height - TIP_HEIGHT).max(0.0)),
    )
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct DialogueBubble(Option<(&'static str, std::time::Instant)>);

#[cfg(target_os = "linux")]
impl DialogueBubble {
    fn say(&mut self, line: &'static str, now: std::time::Instant) {
        if !line.is_empty() {
            self.0 = Some((line, now + std::time::Duration::from_millis(2600)));
        }
    }

    fn visible(&self, now: std::time::Instant, enabled: bool, app: bool) -> Option<&'static str> {
        if !enabled {
            return None;
        }
        match self.0 {
            Some((line, until)) if !app || now < until => Some(line),
            _ if !app => Some("你好呀！"),
            _ => None,
        }
    }
}

#[cfg(target_os = "linux")]
const DIALOGUE_SIZE: [f32; 2] = [184.0, 44.0];

#[cfg(target_os = "linux")]
fn dialogue_position(head: nes_render_api::Vec2, width: f32) -> (f32, f32) {
    let [w, h] = DIALOGUE_SIZE;
    (
        (head.x - w * 0.5).clamp(6.0, (width - w - 6.0).max(6.0)),
        (head.y - h - 14.0).max(6.0),
    )
}

/// Persistent base animation, independent of temporary interaction/face overlays.
#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct MotionSelection {
    started: Option<std::time::Instant>,
    index: usize,
    still: bool,
}

#[cfg(target_os = "linux")]
impl MotionSelection {
    fn on_button(&mut self, button: usize, now: std::time::Instant) {
        match button {
            2 => {
                self.index = crate::motion::next_index(self.index);
                self.started = Some(now);
                self.still = false;
            }
            3 => {
                self.started = None;
                self.still = true;
            }
            _ => {}
        }
    }

    fn phase(&self, now: std::time::Instant) -> Option<f32> {
        self.started
            .map(|start| now.saturating_duration_since(start).as_secs_f32())
    }
}

#[cfg(target_os = "linux")]
fn pose_is_idle(frozen: bool, capture_active: bool, dragging: bool, lift_weight: f32) -> bool {
    frozen && !capture_active && !dragging && lift_weight == 0.0
}

#[cfg(target_os = "linux")]
fn frame_due(
    now: std::time::Instant,
    next_frame: std::time::Instant,
    repaint: bool,
    animated: bool,
) -> bool {
    repaint || (animated && now >= next_frame)
}

#[cfg(target_os = "linux")]
fn parse_rig_scale(data: &str) -> Option<f32> {
    let scale: f32 = data.trim().parse().ok()?;
    (scale.is_finite() && scale > 0.0).then_some(scale)
}

#[cfg(target_os = "linux")]
fn legacy_rig_scale(head_hair: Option<(nes_render_api::Vec2, nes_render_api::Vec2)>) -> f32 {
    // The fixed PSD head/hair pivot Y coordinates are 985 and 680.
    head_hair
        .map(|(head, hair)| (head.y - hair.y) / 305.0)
        .filter(|scale| scale.is_finite() && *scale > 0.0)
        .unwrap_or(1.0)
}

#[cfg(target_os = "linux")]
fn scale_motion_translation(mut pose: crate::motion::Pose, scale: f32) -> crate::motion::Pose {
    pose.x *= scale;
    pose.hop *= scale;
    pose
}

/// Live input replaces the whole base pose; interaction overlays are applied later.
#[cfg(target_os = "linux")]
fn select_base_pose(
    live: Option<crate::face_capture::FacePose>,
    motion: Option<crate::motion::Pose>,
) -> Option<crate::motion::Pose> {
    live.map(|pose| crate::motion::Pose {
        root: pose.body_lean.to_degrees(),
        x: 0.0,
        hop: pose.hop,
        head: pose.head_roll.to_degrees(),
        hair: pose.hair_lag.to_degrees(),
        arms: [pose.arm_left.to_degrees(), pose.arm_right.to_degrees()],
        legs: [0.0; 2],
        knees: [0.0; 2],
        scale: [1.0; 2],
    })
    .or(motion)
}

#[cfg(target_os = "linux")]
fn face_expression_state(
    pose: Option<crate::face_capture::FacePose>,
    smiling: bool,
    mouth_open: bool,
) -> (bool, bool) {
    let Some(pose) = pose else {
        return (false, false);
    };
    let smile = if pose.smile.abs() < 0.30 {
        0.0
    } else {
        pose.smile
    };
    let mouth = if pose.mouth < 0.18 { 0.0 } else { pose.mouth };
    (
        if smiling { smile > 0.12 } else { smile > 0.22 },
        if mouth_open {
            mouth > 0.25
        } else {
            mouth > 0.50
        },
    )
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Eyes {
    #[default]
    Base,
    Smile,
    Wow,
    Closed,
    IdleBlink,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Mouth {
    #[default]
    Base,
    Open,
    Wow,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct ExpressionLook(Eyes, Mouth);

#[cfg(target_os = "linux")]
impl ExpressionLook {
    fn set_layer_visibility(
        self,
        server: &mut impl nes_render_api::RenderServer,
        item: nes_render_api::ItemHandle,
        role: u8,
        has_idle_sheet: bool,
    ) -> u8 {
        let alpha = self.alpha(role, has_idle_sheet);
        server.set_visible(item, alpha != 0);
        alpha
    }

    fn alpha(self, role: u8, has_idle_sheet: bool) -> u8 {
        let eye = match self.0 {
            Eyes::Base => 1,
            Eyes::Smile => 3,
            Eyes::Wow => 5,
            Eyes::Closed => 7,
            Eyes::IdleBlink if has_idle_sheet => 13,
            Eyes::IdleBlink => 1,
        };
        let mouth = match self.1 {
            Mouth::Base => 2,
            Mouth::Open => 4,
            Mouth::Wow => 6,
        };
        if matches!(role, 1..=7 | 13) && role != eye && role != mouth {
            0
        } else {
            255
        }
    }
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct Expressions {
    eyes: Option<(Eyes, std::time::Instant)>,
    mouth: Option<(Mouth, std::time::Instant)>,
    wanted: (bool, bool),
    refresh: std::time::Duration,
}

#[cfg(target_os = "linux")]
impl Expressions {
    fn update_face(
        &mut self,
        pose: crate::face_capture::FacePose,
        now: std::time::Instant,
        dt: std::time::Duration,
    ) {
        use std::time::Duration;
        self.refresh = self.refresh.saturating_sub(dt);
        let next = face_expression_state(Some(pose), self.wanted.0, self.wanted.1);
        if next == self.wanted && !self.refresh.is_zero() {
            return;
        }
        self.wanted = next;
        self.refresh = Duration::from_millis(250);
        let expiry = now + Duration::from_millis(350);
        // A blink blocks eye writes only: the previous eye override keeps its own expiry.
        if pose.blink_left.max(pose.blink_right) < 0.64 {
            self.eyes = next.0.then_some((Eyes::Smile, expiry));
        }
        self.mouth = next.1.then_some((Mouth::Open, expiry));
    }

    fn react(&mut self, look: ExpressionLook, expiry: std::time::Instant) {
        self.eyes = Some((look.0, expiry));
        self.mouth = Some((look.1, expiry));
    }

    fn capture_sheet(&mut self, closed: bool, now: std::time::Instant) {
        self.eyes = closed.then(|| (Eyes::Closed, now + std::time::Duration::from_secs(999)));
    }

    fn look(&self, now: std::time::Instant) -> ExpressionLook {
        ExpressionLook(
            self.eyes
                .filter(|&(_, until)| now <= until)
                .map_or(Eyes::Base, |(eyes, _)| eyes),
            self.mouth
                .filter(|&(_, until)| now <= until)
                .map_or(Mouth::Base, |(mouth, _)| mouth),
        )
    }
}

#[cfg(target_os = "linux")]
#[derive(Default)]
struct ClosedEyeState {
    score: f32,
    eyelid: f32,
    eye_was_closed: bool,
    sheet: bool,
    close_time: std::time::Duration,
    low_time: std::time::Duration,
    mid_time: std::time::Duration,
    opened_at: Option<std::time::Instant>,
    glint_last: [f32; 2],
    glint_velocity: f32,
    glint_stretch: f32,
}

#[cfg(target_os = "linux")]
impl ClosedEyeState {
    fn update(
        &mut self,
        left: f32,
        right: f32,
        delta: std::time::Duration,
        now: std::time::Instant,
    ) -> (f32, bool) {
        if self.sheet {
            if self.low_time > std::time::Duration::from_millis(350) {
                self.sheet = false;
            }
        } else if self.eyelid > 0.66 {
            self.sheet = true;
        }
        let mut raw = left.min(right).clamp(0.0, 1.0);
        if raw < 0.35 {
            raw = 0.0;
        }
        let dt = delta.as_secs_f32();
        let smoothing = 1.0 - (-dt / 0.08).exp();
        self.score += (raw - self.score) * smoothing;
        if self.score >= 0.64 {
            self.close_time += delta;
        } else {
            self.close_time = std::time::Duration::ZERO;
        }
        if self.score <= 0.50 {
            self.low_time += delta;
        } else {
            self.low_time = std::time::Duration::ZERO;
        }
        if (0.45..0.64).contains(&self.score) {
            self.mid_time += delta;
        } else {
            self.mid_time = std::time::Duration::ZERO;
        }
        let target = if self.eye_was_closed {
            if self.low_time > std::time::Duration::from_millis(150) {
                0.0
            } else {
                1.0
            }
        } else if self.close_time > std::time::Duration::from_millis(60) {
            1.0
        } else if self.mid_time > std::time::Duration::from_millis(250) {
            0.5
        } else {
            0.0
        };
        let rate = if target > self.eyelid {
            1.0 / 0.075
        } else {
            1.0 / 0.110
        };
        self.eyelid += (target - self.eyelid).clamp(-rate * dt, rate * dt);
        if self.eye_was_closed && self.eyelid <= 0.001 {
            self.eye_was_closed = false;
            self.opened_at = Some(now);
        } else if self.eyelid > 0.65 {
            self.eye_was_closed = true;
        }
        (self.eyelid, self.sheet)
    }

    fn release_live(&mut self) {
        self.eyelid = 0.0;
        self.eye_was_closed = false;
    }

    fn update_glint(&mut self, head_x: f32, head_y: f32, delta: std::time::Duration) {
        let kick = (head_x - self.glint_last[0] + head_y - self.glint_last[1]).clamp(-0.15, 0.15);
        self.glint_last = [head_x, head_y];
        let dt = delta.as_secs_f32();
        self.glint_velocity +=
            kick * 16.0 + (-self.glint_stretch * 180.0 - self.glint_velocity * 16.0) * dt;
        self.glint_stretch = (self.glint_stretch + self.glint_velocity * dt).clamp(-0.22, 0.22);
    }

    fn glint_amount(&self, now: std::time::Instant, pose_time: f64, openness: f32) -> f32 {
        let bounce = self.opened_at.map_or(0.0, |opened| {
            let age = now.saturating_duration_since(opened).as_secs_f32();
            if (0.0..1.2).contains(&age) {
                (age * 18.0).sin() * (-age * 4.5).exp()
            } else {
                0.0
            }
        });
        (self.glint_stretch + (pose_time * 3.0).sin() as f32 * 0.035 + bounce * 0.98)
            .clamp(-0.50, 0.60)
            * openness
    }
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, PartialEq)]
enum HeadPetRelease {
    Click,
    Satisfied,
    More,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug)]
struct HeadPet {
    last_window_x: f32,
    scrub: f32,
    satisfied: bool,
    tilt: f32,
}

#[cfg(target_os = "linux")]
impl HeadPet {
    fn begin(window_x: f32) -> Self {
        Self {
            last_window_x: window_x,
            scrub: 0.0,
            satisfied: false,
            tilt: 0.0,
        }
    }

    fn motion(&mut self, window_x: f32, head_center_window_x: f32, mirror: bool) -> bool {
        self.scrub += (window_x - self.last_window_x).abs();
        self.last_window_x = window_x;
        // The rig is reflected after rotation, so convert only the tilt back to rig handedness.
        let direction = if mirror { -1.0 } else { 1.0 };
        self.tilt = ((window_x - head_center_window_x) * 0.12 * direction).clamp(-9.0, 9.0);
        if !self.satisfied && self.scrub > 110.0 {
            self.satisfied = true;
            true
        } else {
            false
        }
    }

    fn release(self) -> HeadPetRelease {
        if self.scrub < 24.0 {
            HeadPetRelease::Click
        } else if self.satisfied {
            HeadPetRelease::Satisfied
        } else {
            HeadPetRelease::More
        }
    }
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug)]
struct WindowDrag {
    root: (i32, i32),
    origin: (i32, i32),
}

#[cfg(target_os = "linux")]
#[derive(Default)]
enum PointerGesture {
    #[default]
    Idle,
    Drag(WindowDrag),
    Pet(HeadPet),
}

#[cfg(target_os = "linux")]
impl PointerGesture {
    fn active(&self) -> bool {
        !matches!(self, Self::Idle)
    }

    fn dragging(&self) -> bool {
        matches!(self, Self::Drag(_))
    }

    fn tilt(&self) -> f32 {
        match self {
            Self::Pet(pet) => pet.tilt.to_radians(),
            _ => 0.0,
        }
    }

    /// Cancel without interpreting the interruption as a click or a drop.
    fn cancel(&mut self, brain: &mut crate::brain::Brain) -> bool {
        if self.dragging() {
            brain.set_idle();
        }
        let changed = self.active();
        *self = Self::Idle;
        changed
    }
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug, Default)]
struct LiftJoint {
    angle: f32,
    velocity: f32,
}

#[cfg(target_os = "linux")]
#[derive(Clone, Debug)]
struct LiftBank {
    time: Option<f32>,
    held: bool,
    weight: f32,
    x: f32,
    y: f32,
    size: f32,
    vx: f32,
    vy: f32,
    ax: f32,
    ay: f32,
    joints: [LiftJoint; 7],
}

#[cfg(target_os = "linux")]
impl Default for LiftBank {
    fn default() -> Self {
        Self {
            time: None,
            held: false,
            weight: 0.0,
            x: 0.0,
            y: 0.0,
            size: 320.0,
            vx: 0.0,
            vy: 0.0,
            ax: 0.0,
            ay: 0.0,
            joints: [LiftJoint::default(); 7],
        }
    }
}

#[cfg(target_os = "linux")]
impl LiftBank {
    // root, arms L/R, legs L/R, knees L/R: length, drive, damping, angle limit.
    const CONFIG: [(f32, f32, f32, f32); 7] = [
        (1.3, 0.46, 4.4, 0.18),
        (0.42, 1.2, 3.1, 1.03),
        (0.48, 1.2, 2.95, 1.03),
        (0.68, 1.05, 2.55, 0.72),
        (0.75, 1.05, 2.45, 0.72),
        (0.32, 0.6, 3.1, 0.62),
        (0.37, 0.6, 3.0, 0.62),
    ];

    fn step(&mut self, time: f32, x: f32, y: f32, size: f32, held: bool) {
        if !time.is_finite() {
            return;
        }
        if self
            .time
            .is_none_or(|last| time < last || time - last > 0.25)
        {
            self.time = Some(time);
            self.x = x;
            self.y = y;
            self.size = size.max(60.0);
        }
        let last = self.time.unwrap_or(time);
        if time == last && self.held == held {
            return;
        }
        let dt = (time - last).clamp(1.0 / 240.0, 0.05);
        let size = if size > 0.0 {
            size.max(60.0)
        } else {
            self.size
        };
        let vx = ((x - self.x) / size / dt).clamp(-12.0, 12.0);
        let vy = ((y - self.y) / size / dt).clamp(-12.0, 12.0);
        let filter = 1.0 - (-dt / 0.07).exp();
        let next_vx = self.vx + (vx - self.vx) * filter;
        let next_vy = self.vy + (vy - self.vy) * filter;
        self.ax += (((next_vx - self.vx) / dt).clamp(-45.0, 45.0) - self.ax) * filter;
        self.ay += (((next_vy - self.vy) / dt).clamp(-45.0, 45.0) - self.ay) * filter;
        self.time = Some(time);
        self.x = x;
        self.y = y;
        self.size = size;
        self.vx = next_vx;
        self.vy = next_vy;
        if held && !self.held {
            self.joints[1].velocity -= 1.5;
            self.joints[2].velocity += 1.35;
            self.joints[3].velocity += 0.55;
            self.joints[4].velocity -= 0.48;
            self.joints[5].velocity += 0.75;
            self.joints[6].velocity -= 0.65;
        }
        self.held = held;
        let tau = if held { 0.09 } else { 0.45 };
        let target_weight = if held { 1.0 } else { 0.0 };
        self.weight += (target_weight - self.weight) * (1.0 - (-dt / tau).exp());
        let steps = ((dt * 120.0).ceil() as usize).max(1);
        let h = dt / steps as f32;
        let gravity = (12.0 + self.ay * 0.5).clamp(4.0, 24.0);
        let drive = self.ax * if held { 1.0 } else { 0.2 };
        for (index, (length, strength, damping, limit)) in Self::CONFIG.iter().copied().enumerate()
        {
            for _ in 0..steps {
                let coupling = match index {
                    5 => -self.joints[3].velocity * 0.7,
                    6 => -self.joints[4].velocity * 0.7,
                    _ => 0.0,
                };
                let joint = &mut self.joints[index];
                let acceleration = drive * strength / length * joint.angle.cos()
                    - gravity / length * joint.angle.sin()
                    - damping * joint.velocity
                    + coupling;
                joint.velocity = (joint.velocity + acceleration * h).clamp(-8.0, 8.0);
                let next = joint.angle + joint.velocity * h;
                joint.angle = next.clamp(-limit, limit);
                if next != joint.angle {
                    joint.velocity *= 0.3;
                }
            }
        }
        if !held && self.weight < 0.001 {
            self.weight = 0.0;
            self.joints = [LiftJoint::default(); 7];
        }
    }

    fn angles_deg(&self) -> [f32; 7] {
        let scale = self.weight * 180.0 / std::f32::consts::PI;
        self.joints.map(|joint| joint.angle * scale)
    }
}

#[cfg(target_os = "linux")]
fn squash_pose(seconds: f32, strength: f32) -> Option<(f32, f32)> {
    let t = seconds.max(0.0) / 0.5;
    if t >= 1.0 {
        return None;
    }
    let amount = strength * (1.0 - t) * ((t * 18.0).sin() * 0.35 + 1.0);
    Some((1.0 + amount * 0.10, 1.0 - amount * 0.14))
}

#[cfg(target_os = "linux")]
#[derive(Clone, Copy, Debug)]
struct InteractionBounds {
    body: [f32; 4],
    head: [f32; 4],
}

#[cfg(target_os = "linux")]
impl InteractionBounds {
    fn parse(data: &str) -> Option<Self> {
        let mut fields = data.split_ascii_whitespace();
        let mut rect = || {
            let mut r = [0.0; 4];
            for value in &mut r {
                *value = fields
                    .next()?
                    .parse::<f32>()
                    .ok()
                    .filter(|v| v.is_finite())?;
            }
            (r[0] < r[2] && r[1] < r[3]).then_some(r)
        };
        let body = rect()?;
        let head = rect()?;
        fields.next().is_none().then_some(Self { body, head })
    }

    fn hit(self, point: nes_render_api::Vec2) -> (bool, bool) {
        let contains = |[left, top, right, bottom]: [f32; 4]| {
            (left..right).contains(&point.x) && (top..bottom).contains(&point.y)
        };
        let body = contains(self.body);
        (body, body && contains(self.head))
    }

    fn head_center_x(self) -> f32 {
        self.head[0] * 0.5 + self.head[2] * 0.5
    }
}

// Center X, head top, and horizontal spread in the unposed character canvas.
#[cfg(target_os = "linux")]
const DEFAULT_HEART_ANCHOR: [f32; 3] = [144.0, 76.0, 130.0];

#[cfg(target_os = "linux")]
fn parse_heart_anchor(data: &str) -> Option<[f32; 3]> {
    let mut fields = data.split_ascii_whitespace();
    let mut coord = || fields.next()?.parse::<f32>().ok().filter(|v| v.is_finite());
    let anchor = [coord()?, coord()?, coord()?];
    (anchor[2] >= 0.0 && fields.next().is_none()).then_some(anchor)
}

#[cfg(target_os = "linux")]
fn heart_origin(
    canvas: nes_render_api::Affine2,
    [center, top, spread]: [f32; 3],
    roll: u64,
) -> nes_render_api::Vec2 {
    let mut origin = canvas.apply(nes_render_api::Vec2::new(center, top));
    let unit = (roll % 65_536) as f32 / 65_535.0;
    origin.x += (2.0 * unit - 1.0) * spread;
    origin
}

#[cfg(target_os = "linux")]
const HEART_CAPACITY: usize = 4;

#[cfg(target_os = "linux")]
struct Hearts(Vec<(std::time::Instant, nes_render_api::Vec2)>);

#[cfg(target_os = "linux")]
impl Hearts {
    fn spawn(&mut self, now: std::time::Instant, origin: nes_render_api::Vec2) {
        if self.0.len() == HEART_CAPACITY {
            self.0.remove(0);
        }
        self.0.push((now, origin));
    }
}

#[cfg(target_os = "linux")]
fn heart_motion(age: f32) -> (f32, u8) {
    let progress = age.clamp(0.0, 1.0);
    let rise = 70.0 * (progress * std::f32::consts::FRAC_PI_2).sin();
    let alpha = ((1.0 - progress) * 255.0).round() as u8;
    (rise, alpha)
}

#[cfg(target_os = "linux")]
fn heart_pixels() -> Vec<u8> {
    let mut pixels = Vec::with_capacity(16 * 16 * 4);
    for y in 0..16 {
        for x in 0..16 {
            let px = (x as f32 + 0.5 - 7.5) / 6.5;
            let py = (7.0 - y as f32 - 0.5) / 6.5;
            let edge = (px * px + py * py - 1.0).powi(3) - px * px * py.powi(3);
            let alpha = if edge <= 0.0 { 255 } else { 0 };
            pixels.extend_from_slice(&[243, 128, 153, alpha]);
        }
    }
    pixels
}

#[cfg(target_os = "linux")]
struct LayerPixels {
    x: f32,
    y: f32,
    w: u32,
    h: u32,
    eye: bool,
    bone: usize,
    role: u8,
    rgba: Vec<u8>,
    texture: u32,
    uv: [f32; 4],
}

#[cfg(target_os = "linux")]
struct TexturePage {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

#[cfg(target_os = "linux")]
fn pack_layer_textures(
    layers: &mut [LayerPixels],
) -> Result<Vec<TexturePage>, Box<dyn std::error::Error>> {
    const PAD: u32 = 2;
    let side = if layers
        .iter()
        .any(|layer| layer.w + PAD * 2 > 256 || layer.h + PAD * 2 > 256)
    {
        512
    } else {
        256
    };
    let mut order: Vec<usize> = (0..layers.len()).collect();
    order.sort_by_key(|&index| {
        (
            std::cmp::Reverse(layers[index].h),
            std::cmp::Reverse(layers[index].w),
            index,
        )
    });
    let mut pages: Vec<(u32, u32, Vec<(u32, u32, u32, u32)>, Vec<u8>)> = Vec::new();
    for index in order {
        let layer = &layers[index];
        if layer.w + PAD * 2 > side || layer.h + PAD * 2 > side {
            return Err(format!("layer {index} exceeds padded 256px texture page").into());
        }
        let mut placed = None;
        for page_id in 0..pages.len() {
            let page_h = pages[page_id].1;
            let shelf_fit = pages[page_id]
                .2
                .iter()
                .find(|shelf| layer.h + PAD * 2 <= shelf.1 && shelf.2 + layer.w + PAD * 2 <= side)
                .map(|shelf| (shelf.0, shelf.2));
            if let Some((y, used_w)) = shelf_fit {
                placed = Some((page_id as u32, used_w, y));
            } else if page_h + layer.h + PAD * 2 <= side {
                pages[page_id].2.push((page_h, layer.h + PAD * 2, 0, 0));
                pages[page_id].1 += layer.h + PAD * 2;
                placed = Some((page_id as u32, 0, page_h));
            }
            if placed.is_some() {
                break;
            }
        }
        let (page_id, padded_x, padded_y) = match placed {
            Some(value) => {
                let page = &mut pages[value.0 as usize];
                if let Some(shelf) = page.2.iter_mut().find(|shelf| shelf.0 == value.2) {
                    shelf.2 += layer.w + PAD * 2;
                }
                value
            }
            None => {
                let mut rgba = vec![0; (side * side * 4) as usize];
                let mut page: (u32, u32, Vec<(u32, u32, u32, u32)>, Vec<u8>) =
                    (side, 0, Vec::new(), Vec::new());
                page.2.push((0, layer.h + PAD * 2, layer.w + PAD * 2, 0));
                page.1 = layer.h + PAD * 2;
                for y in 0..layer.h {
                    let src = (y * layer.w * 4) as usize;
                    let dst = (((y + PAD) * side + PAD) * 4) as usize;
                    rgba[dst..dst + layer.w as usize * 4]
                        .copy_from_slice(&layer.rgba[src..src + layer.w as usize * 4]);
                }
                pages.push((page.0, page.1, page.2, rgba));
                placed = Some(((pages.len() - 1) as u32, 0, 0));
                placed.unwrap()
            }
        };
        if padded_x != 0 || padded_y != 0 {
            let page = &mut pages[page_id as usize];
            for y in 0..layer.h {
                let src = (y * layer.w * 4) as usize;
                let dst = (((padded_y + PAD + y) * side + padded_x + PAD) * 4) as usize;
                page.3[dst..dst + layer.w as usize * 4]
                    .copy_from_slice(&layer.rgba[src..src + layer.w as usize * 4]);
            }
        }
        let x = padded_x + PAD;
        let y = padded_y + PAD;
        layers[index].texture = page_id;
        layers[index].uv = [
            x as f32 / side as f32,
            y as f32 / side as f32,
            layers[index].w as f32 / side as f32,
            layers[index].h as f32 / side as f32,
        ];
    }
    if pages.len() > 64 {
        return Err(format!("outfit requires {} pages (limit 64)", pages.len()).into());
    }
    Ok(pages
        .into_iter()
        .map(|(_, _, _, rgba)| TexturePage {
            width: side,
            height: side,
            rgba,
        })
        .collect())
}

#[cfg(target_os = "linux")]
struct OutfitBundle {
    layers: Vec<LayerPixels>,
    pages: Vec<TexturePage>,
    rig_scale: f32,
    pivot: Option<nes_render_api::Vec2>,
    heart_anchor: [f32; 3],
    interaction_bounds: Option<InteractionBounds>,
    head_hair: Option<(nes_render_api::Vec2, nes_render_api::Vec2)>,
    shoulders: Option<[nes_render_api::Vec2; 2]>,
    legs: Option<[nes_render_api::Vec2; 4]>,
}

#[cfg(target_os = "linux")]
fn load_outfit_bundle(
    directory: &std::path::Path,
    max_width: u32,
    max_height: u32,
) -> Result<OutfitBundle, Box<dyn std::error::Error>> {
    use nes_render_api::Vec2;

    let mut pivot = None;
    let mut heart_anchor = DEFAULT_HEART_ANCHOR;
    let mut interaction_bounds = None;
    let mut head_hair = None;
    let mut shoulders = None;
    let mut legs = None;
    match std::fs::read_to_string(directory.join("root-pivot.txt")) {
        Ok(data) => {
            let coords: Vec<_> = data.split_ascii_whitespace().collect();
            let point = |x: &str, y: &str| -> Result<Vec2, Box<dyn std::error::Error>> {
                let p = Vec2::new(x.parse()?, y.parse()?);
                if !p.is_finite() {
                    return Err("invalid pivot".into());
                }
                Ok(p)
            };
            match coords.as_slice() {
                [x, y] => pivot = Some(point(x, y)?),
                [x, y, hx, hy, fx, fy] => {
                    pivot = Some(point(x, y)?);
                    head_hair = Some((point(hx, hy)?, point(fx, fy)?));
                }
                [x, y, hx, hy, fx, fy, lx, ly, rx, ry] => {
                    pivot = Some(point(x, y)?);
                    head_hair = Some((point(hx, hy)?, point(fx, fy)?));
                    shoulders = Some([point(lx, ly)?, point(rx, ry)?]);
                }
                [x, y, hx, hy, fx, fy, lx, ly, rx, ry, lhipx, lhipy, lkx, lky, rhipx, rhipy, rkx, rky] =>
                {
                    pivot = Some(point(x, y)?);
                    head_hair = Some((point(hx, hy)?, point(fx, fy)?));
                    shoulders = Some([point(lx, ly)?, point(rx, ry)?]);
                    legs = Some([
                        point(lhipx, lhipy)?,
                        point(lkx, lky)?,
                        point(rhipx, rhipy)?,
                        point(rkx, rky)?,
                    ]);
                }
                _ => return Err("invalid rig pivots".into()),
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let rig_scale = match std::fs::read_to_string(directory.join("rig-scale.txt")) {
        Ok(data) => parse_rig_scale(&data).ok_or("invalid rig scale")?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => legacy_rig_scale(head_hair),
        Err(e) => return Err(e.into()),
    };
    match std::fs::read_to_string(directory.join("heart-anchor.txt")) {
        Ok(data) => heart_anchor = parse_heart_anchor(&data).ok_or("invalid heart anchor")?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    match std::fs::read_to_string(directory.join("interaction-bounds.txt")) {
        Ok(data) => {
            interaction_bounds =
                Some(InteractionBounds::parse(&data).ok_or("invalid interaction bounds")?);
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }

    let manifest = std::fs::read_to_string(directory.join("layers.txt"))?;
    let mut rows = Vec::new();
    for (index, line) in manifest.lines().enumerate() {
        let fields: Vec<_> = line.split_ascii_whitespace().collect();
        let (z, x, y, w, h, eye, bone, role) = match fields.as_slice() {
            [z, x, y, w, h] => (z, x, y, w, h, "0", "0", "0"),
            [z, x, y, w, h, eye] => (z, x, y, w, h, *eye, "0", "0"),
            [z, x, y, w, h, eye, bone] => (z, x, y, w, h, *eye, *bone, "0"),
            [z, x, y, w, h, eye, bone, role] => (z, x, y, w, h, *eye, *bone, *role),
            _ => return Err(format!("invalid layer record {index}").into()),
        };
        let bone = bone.parse::<usize>()?;
        let role = role.parse::<u8>()?;
        if bone > 9
            || role > 13
            || (bone >= 5 && legs.is_none())
            || (bone >= 3 && shoulders.is_none())
            || !matches!(eye, "0" | "1")
            || (matches!(role, 1 | 3 | 5 | 12 | 13) && eye != "1")
            || (matches!(role, 2 | 4 | 6) && eye != "0")
            || (role == 7 && eye != "1")
        {
            return Err(format!("invalid layer animation tag at {index}").into());
        }
        rows.push((
            z.parse::<i32>()?,
            x.parse::<f32>()?,
            y.parse::<f32>()?,
            w.parse::<u32>()?,
            h.parse::<u32>()?,
            index,
            eye == "1",
            bone,
            role,
        ));
    }
    if rows.is_empty() || rows.len() > 512 {
        return Err("expected 1–512 local layers".into());
    }
    rows.sort_by_key(|row| row.0);
    let mut layers = Vec::with_capacity(rows.len());
    for (rank, (_, x, y, w, h, index, eye, bone, role)) in rows.into_iter().enumerate() {
        if !x.is_finite() || !y.is_finite() || w == 0 || h == 0 || w > max_width || h > max_height {
            return Err(format!("invalid dimensions in layer {index}").into());
        }
        let rgba = std::fs::read(directory.join(format!("{index}.rgba")))?;
        let expected = usize::try_from(w)?
            .checked_mul(usize::try_from(h)?)
            .and_then(|pixels| pixels.checked_mul(4))
            .ok_or("layer byte size overflow")?;
        if rgba.len() != expected {
            return Err(format!("invalid RGBA size in layer {index}").into());
        }
        layers.push(LayerPixels {
            x,
            y,
            w,
            h,
            eye,
            bone,
            role,
            rgba,
            texture: 0,
            uv: [0.0, 0.0, 1.0, 1.0],
        });
        debug_assert!(rank < 512);
    }
    let pages = pack_layer_textures(&mut layers)?;
    for layer in &mut layers {
        layer.rgba = Vec::new();
    }
    Ok(OutfitBundle {
        layers,
        pages,
        rig_scale,
        pivot,
        heart_anchor,
        interaction_bounds,
        head_hair,
        shoulders,
        legs,
    })
}

#[cfg(target_os = "linux")]
fn stage_scale(
    pivot: Option<nes_render_api::Vec2>,
    rig_scale: f32,
    scale: [f32; 2],
) -> nes_render_api::Affine2 {
    use nes_render_api::{Affine2, Vec2};
    // Waist rotation uses PSD (762, 1305), while stage scale anchors at (762, 1684).
    let floor = pivot.map_or(Vec2::new(144.0, 197.0), |waist| {
        Vec2::new(waist.x, waist.y + (1684.0 - 1305.0) * rig_scale)
    });
    Affine2::translation(floor.x, floor.y)
        .mul(&Affine2::scale(scale[0], scale[1]))
        .mul(&Affine2::translation(-floor.x, -floor.y))
}

#[cfg(target_os = "linux")]
fn sprite_rect(x: f32, y: f32, w: f32, h: f32) -> nes_render_api::Affine2 {
    use nes_render_api::Affine2;
    // Registered textures draw on a 16×16 local quad, regardless of their upload size.
    Affine2::translation(x, y).mul(&Affine2::scale(w / 16.0, h / 16.0))
}

#[cfg(target_os = "linux")]
#[derive(Debug, Clone)]
struct AutoBlink {
    next_deadline: f64,
    blink_started: Option<f64>,
    rng: u32,
}

#[cfg(target_os = "linux")]
impl AutoBlink {
    fn new(seed: u32) -> Self {
        Self {
            next_deadline: 3.5,
            blink_started: None,
            rng: seed.max(1),
        }
    }

    fn random_unit(&mut self) -> f64 {
        self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        f64::from(self.rng) / f64::from(u32::MAX)
    }

    fn age(&mut self, now: f64, allowed: bool) -> Option<f64> {
        if !allowed || self.blink_started.is_some_and(|start| now >= start + 0.14) {
            self.blink_started = None;
        }
        if now >= self.next_deadline {
            self.next_deadline = now + 2.4 + self.random_unit() * 3.6;
            if allowed {
                self.blink_started = Some(now);
            }
        }
        self.blink_started.map(|start| now - start)
    }

    fn fallback_scale(age: f64) -> f32 {
        let closure = if age < 0.06 {
            age / 0.06
        } else {
            (0.14 - age) / 0.08
        };
        (1.0 - 0.88 * closure.clamp(0.0, 1.0)) as f32
    }
}

#[cfg(target_os = "linux")]
#[cfg(test)]
fn squash_eye(y: f32, height: f32, scale: f32) -> (f32, f32) {
    (y + (1.0 - scale) * height * 0.5, height * scale)
}

#[cfg(target_os = "linux")]
fn eye_openness(lid: f32) -> f32 {
    let lid = lid.clamp(0.0, 1.0);
    let smooth = lid * lid * (3.0 - 2.0 * lid);
    1.0 - smooth
}

#[cfg(target_os = "linux")]
fn eye_vertical_scale(lid: f32) -> f32 {
    0.03 + 0.97 * eye_openness(lid)
}

#[cfg(target_os = "linux")]
fn eye_layer_pose(
    root: &nes_render_api::Affine2,
    head: &nes_render_api::Affine2,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    follow_x: f32,
    scale_x: f32,
    scale_y: f32,
) -> nes_render_api::Affine2 {
    use nes_render_api::Affine2;
    let center = (x + w * 0.5, y + h * 0.5);
    let local = Affine2::translation(center.0, center.1)
        .mul(&Affine2::scale(scale_x, scale_y))
        .mul(&Affine2::translation(-center.0, -center.1))
        .mul(&sprite_rect(x, y, w, h));
    root.mul(&Affine2::translation(follow_x, 0.0))
        .mul(head)
        .mul(&local)
}

#[cfg(target_os = "linux")]
fn root_pose(pivot: nes_render_api::Vec2, angle: f32) -> nes_render_api::Affine2 {
    use nes_render_api::Affine2;
    Affine2::translation(pivot.x, pivot.y)
        .mul(&Affine2::rotation(angle))
        .mul(&Affine2::translation(-pivot.x, -pivot.y))
}

#[cfg(target_os = "linux")]
fn posed_arm_degrees(base: f32, rest: f32, lift_weight: f32, weighted_lift: f32) -> f32 {
    base + ((rest - base) * lift_weight + weighted_lift)
}

#[cfg(target_os = "linux")]
fn arm_is_up([left, right]: [f32; 2]) -> bool {
    left.max(-right) > 55.0
}

#[cfg(target_os = "linux")]
fn layer_poses(
    root: nes_render_api::Affine2,
    head: nes_render_api::Affine2,
    hair: nes_render_api::Affine2,
    arms: [nes_render_api::Affine2; 2],
) -> [nes_render_api::Affine2; 5] {
    // Godot applies Head then Hair in canvas coordinates, then the parent Root.
    [
        root,
        root.mul(&head),
        root.mul(&hair).mul(&head),
        root.mul(&arms[0]),
        root.mul(&arms[1]),
    ]
}

#[cfg(target_os = "linux")]
fn leg_poses(
    root: nes_render_api::Affine2,
    hip: nes_render_api::Vec2,
    knee: nes_render_api::Vec2,
    hip_angle: f32,
    knee_angle: f32,
) -> [nes_render_api::Affine2; 2] {
    // Match Godot: apply hip first, then the fixed canvas knee, then the parent root.
    let hip = root_pose(hip, hip_angle);
    [
        root.mul(&hip),
        root.mul(&root_pose(knee, knee_angle)).mul(&hip),
    ]
}

#[cfg(target_os = "linux")]
fn tail_pose(
    root: nes_render_api::Affine2,
    pivot: nes_render_api::Vec2,
    angle: f32,
) -> nes_render_api::Affine2 {
    root.mul(&root_pose(pivot, angle))
}

#[cfg(target_os = "linux")]
fn character_transform(x: f32, y: f32, width: f32, mirror: bool) -> nes_render_api::Affine2 {
    use nes_render_api::Affine2;
    if mirror {
        Affine2::translation(x + width, y).mul(&Affine2::scale(-1.0, 1.0))
    } else {
        Affine2::translation(x, y)
    }
}

#[cfg(target_os = "linux")]
struct AnimationClock {
    anchor: std::time::Instant,
    elapsed: std::time::Duration,
    paused: bool,
    slow: bool,
}

#[cfg(target_os = "linux")]
impl AnimationClock {
    fn time(&self, now: std::time::Instant) -> std::time::Duration {
        if self.paused {
            return self.elapsed;
        }
        let delta = now.duration_since(self.anchor);
        self.elapsed + if self.slow { delta / 2 } else { delta }
    }

    fn change(&mut self, now: std::time::Instant, paused: bool, slow: bool) {
        self.elapsed = self.time(now);
        self.anchor = now;
        self.paused = paused;
        self.slow = slow;
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    #[test]
    fn outfit_texture_pages_preserve_rgba_and_uv_across_pages() {
        let mut layers = (0..70u8)
            .map(|index| {
                let color = [
                    index,
                    255 - index,
                    index.wrapping_mul(3),
                    if index % 2 == 0 { 0 } else { 255 },
                ];
                super::LayerPixels {
                    x: 0.0,
                    y: 0.0,
                    w: 32,
                    h: 32,
                    eye: false,
                    bone: 0,
                    role: 0,
                    rgba: color.repeat(32 * 32),
                    texture: u32::MAX,
                    uv: [0.0; 4],
                }
            })
            .collect::<Vec<_>>();
        let pages = super::pack_layer_textures(&mut layers).unwrap();
        assert!(pages.len() > 1 && pages.len() < layers.len());
        for layer in &layers {
            let x = (layer.uv[0] * 256.0).round() as usize;
            let y = (layer.uv[1] * 256.0).round() as usize;
            let start = (y * 256 + x) * 4;
            assert_eq!(
                &pages[layer.texture as usize].rgba[start..start + 4],
                &layer.rgba[..4]
            );
            let last = ((y + 31) * 256 + x + 31) * 4;
            assert_eq!(
                &pages[layer.texture as usize].rgba[last..last + 4],
                &layer.rgba[layer.rgba.len() - 4..]
            );
        }
    }

    #[test]
    fn outfit_texture_pages_expand_for_wide_layers() {
        let mut layers = vec![super::LayerPixels {
            x: 0.0,
            y: 0.0,
            w: 280,
            h: 12,
            eye: false,
            bone: 0,
            role: 0,
            rgba: [11, 22, 33, 44].repeat(280 * 12),
            texture: u32::MAX,
            uv: [0.0; 4],
        }];
        let pages = super::pack_layer_textures(&mut layers).unwrap();
        assert_eq!((pages[0].width, pages[0].height), (512, 512));
        assert_eq!(layers[0].uv[0], 2.0 / 512.0);
        assert_eq!(layers[0].uv[2], 280.0 / 512.0);
        let start = (2 * 512 + 2) * 4;
        assert_eq!(&pages[0].rgba[start..start + 4], &[11, 22, 33, 44]);
    }

    #[test]
    fn only_the_current_wardrobe_can_signal_early_completion() {
        let path = Some(std::path::Path::new("/tmp/test/wardrobe-7-42"));
        let done = b"reload wardrobe-7-42\n";
        assert!(super::wardrobe_completed(done, path));
        assert!(!super::wardrobe_completed(done, None));
        for other in [
            b"reload\n".as_slice(),
            b"reload wardrobe-7-4\n",
            b"reload wardrobe-7-420\n",
            b"reload /tmp/test/wardrobe-7-42\n",
            b"reload wardrobe-7-42\nextra",
        ] {
            assert!(!super::wardrobe_completed(other, path));
        }
    }

    #[test]
    fn stage_scale_keeps_mapped_floor_still_without_pinning_the_waist() {
        use nes_render_api::Vec2;
        for rig_scale in [0.12, 0.32] {
            let waist = Vec2::new(122.0, 150.0);
            let floor = Vec2::new(waist.x, waist.y + 379.0 * rig_scale);
            let scale = super::stage_scale(Some(waist), rig_scale, [0.96, 1.012]);
            let fixed = scale.apply(floor);
            assert!((fixed.x - floor.x).abs() < 0.001);
            assert!((fixed.y - floor.y).abs() < 0.001);
            assert!(scale.apply(waist).y < waist.y);
        }
    }

    #[test]
    fn outfit_reload_keeps_non_expression_layers_opaque() {
        for role in [0, 8, 9, 10, 11, 12] {
            assert_eq!(
                super::ExpressionLook(super::Eyes::Closed, super::Mouth::Wow).alpha(role, true),
                255
            );
        }
    }

    #[test]
    fn outfit_bundle_loader_validates_eye_highlight_and_rgba_before_upload() {
        use super::load_outfit_bundle;
        use std::time::{SystemTime, UNIX_EPOCH};

        let directory = std::env::temp_dir().join(format!(
            "youzipet-bundle-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        std::fs::create_dir(&directory).unwrap();
        std::fs::write(directory.join("layers.txt"), "1 4 5 2 1 1 1 12\n").unwrap();
        std::fs::write(directory.join("0.rgba"), [255u8; 8]).unwrap();
        std::fs::write(directory.join("rig-scale.txt"), "1.0\n").unwrap();

        let bundle = load_outfit_bundle(&directory, 288, 280).unwrap();
        assert_eq!(bundle.layers.len(), 1);
        assert_eq!(bundle.layers[0].role, 12);
        assert!(bundle.layers[0].eye);
        assert_eq!(bundle.rig_scale, 1.0);
        assert_eq!(bundle.heart_anchor, super::DEFAULT_HEART_ANCHOR);

        let appearance = directory.join("appearance.json");
        let handed_off = directory.join("saved.json");
        let load_handoff = || super::read_prepared_wardrobe(&directory, &appearance, 288, 280);
        std::fs::write(&appearance, b"current appearance").unwrap();
        assert!(load_handoff().is_none());
        std::fs::write(&handed_off, b"previous appearance").unwrap();
        assert!(load_handoff().is_none());
        std::fs::write(&handed_off, b"current appearance").unwrap();
        let prepared = load_handoff().unwrap();
        assert!(prepared.is_current(&appearance).unwrap());
        // The prepared result remains stale even without a new reload marker.
        std::fs::write(&appearance, b"new appearance").unwrap();
        assert!(!prepared.is_current(&appearance).unwrap());
        assert!(load_handoff().is_none());
        std::fs::write(&appearance, b"current appearance").unwrap();

        std::fs::write(directory.join("0.rgba"), [255u8; 7]).unwrap();
        assert!(load_outfit_bundle(&directory, 288, 280).is_err());
        assert!(load_handoff().is_none());
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn prepared_default_is_stale_if_a_save_appears_before_commit() {
        let path = std::env::temp_dir().join(format!(
            "youzipet-default-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
        ));
        std::fs::create_dir(&path).unwrap();
        std::fs::write(path.join("layers.txt"), "1 4 5 2 1 1 1 12\n").unwrap();
        std::fs::write(path.join("0.rgba"), [255u8; 8]).unwrap();
        let prepared = super::PreparedOutfit {
            bundle: super::load_outfit_bundle(&path, 288, 280).unwrap(),
            source: None,
        };
        let appearance = path.join("appearance.json");
        assert!(prepared.is_current(&appearance).unwrap());
        std::fs::write(&appearance, b"{}").unwrap();
        assert!(!prepared.is_current(&appearance).unwrap());
        std::fs::create_dir(path.join("not-a-save")).unwrap();
        assert!(prepared.is_current(&path.join("not-a-save")).is_err());
        std::fs::remove_dir_all(path).unwrap();
    }

    #[test]
    fn dialogue_expires_and_empty_lines_do_not_extend_it() {
        use super::DialogueBubble;
        use std::time::{Duration, Instant};
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let mut bubble = DialogueBubble::default();
        assert_eq!(bubble.visible(start, true, true), None);
        assert_eq!(bubble.visible(start, true, false), Some("你好呀！"));
        bubble.say("first", start);
        assert_eq!(bubble.visible(at(2599), true, true), Some("first"));
        bubble.say("", at(2000));
        assert_eq!(bubble.visible(at(2600), true, true), None);
        bubble.say("first", at(2000));
        assert_eq!(bubble.visible(at(2600), false, true), None);
        assert_eq!(bubble.visible(at(4599), true, true), Some("first"));
        assert_eq!(bubble.visible(at(4600), true, true), None);
    }

    #[test]
    fn dialogue_position_clamps_to_window_edges() {
        use super::dialogue_position;
        use nes_render_api::Vec2;
        assert_eq!(
            dialogue_position(Vec2::new(190.0, 130.0), 380.0),
            (98.0, 72.0)
        );
        assert_eq!(
            dialogue_position(Vec2::new(380.0, 20.0), 380.0),
            (190.0, 6.0)
        );
        assert_eq!(dialogue_position(Vec2::new(0.0, 20.0), 380.0), (6.0, 6.0));
    }

    #[test]
    fn interrupted_gestures_clear_pose_without_awarding_affinity() {
        use super::{HeadPet, PointerGesture, WindowDrag};
        use crate::brain::{Brain, Mood};

        let mut brain = Brain {
            mood: Mood::Idle,
            affinity: 7,
        };
        let mut pet = HeadPet::begin(20.0);
        assert!(!pet.motion(25.0, 80.0, false));
        let mut gesture = PointerGesture::Pet(pet);
        assert_ne!(gesture.tilt(), 0.0);
        assert!(gesture.cancel(&mut brain));
        assert_eq!(gesture.tilt(), 0.0);
        assert!(!gesture.active());
        assert_eq!(brain.affinity, 7);

        brain.mood = Mood::Dragging;
        gesture = PointerGesture::Drag(WindowDrag {
            root: (10, 20),
            origin: (0, 0),
        });
        assert!(gesture.cancel(&mut brain));
        assert_eq!(brain.mood, Mood::Idle);
        assert_eq!(brain.affinity, 7);
        assert!(!gesture.cancel(&mut brain));
    }

    #[test]
    fn head_pet_separates_click_rub_and_satisfied_scrub() {
        let mut click = super::HeadPet::begin(0.0);
        assert!(!click.motion(10.0, 0.0, false));
        assert_eq!(click.release(), super::HeadPetRelease::Click);

        let mut short_rub = super::HeadPet::begin(0.0);
        assert!(!short_rub.motion(30.0, 0.0, false));
        assert_eq!(short_rub.release(), super::HeadPetRelease::More);

        let mut rub = super::HeadPet::begin(0.0);
        assert!(!rub.motion(60.0, 0.0, false));
        assert!(rub.motion(112.0, 0.0, false));
        assert!(!rub.motion(120.0, 0.0, false));
        assert_eq!(rub.release(), super::HeadPetRelease::Satisfied);
        assert_eq!(rub.tilt, 9.0);

        let mut reverse = super::HeadPet::begin(100.0);
        reverse.motion(20.0, 100.0, false);
        assert_eq!(reverse.tilt, -9.0);
    }

    #[test]
    fn head_pet_scrub_uses_window_pixels_even_when_head_center_moves_or_mirrors() {
        use super::{HeadPet, HeadPetRelease};
        let mut pet = HeadPet::begin(150.0);
        for (center_x, mirror) in [(80.0, false), (220.0, true), (80.0, true), (220.0, false)] {
            assert!(!pet.motion(150.0, center_x, mirror));
        }
        assert_eq!(pet.scrub, 0.0);
        assert_eq!(pet.release(), HeadPetRelease::Click);
        for mirror in [false, true] {
            let mut pet = HeadPet::begin(150.0);
            assert!(!pet.motion(205.0, 180.0, mirror));
            assert_eq!(pet.tilt, if mirror { -3.0 } else { 3.0 });
            assert!(!pet.motion(150.0, 180.0, mirror)); // Exactly 110 px is not enough.
            assert!(pet.motion(151.0, 180.0, mirror));
            assert!(!pet.motion(152.0, 180.0, mirror)); // At most one reward per gesture.
            assert_eq!(pet.release(), HeadPetRelease::Satisfied);
        }
    }

    #[test]
    fn lift_bank_grab_kick_matches_original_joint_directions() {
        let mut bank = super::LiftBank::default();
        bank.step(0.0, 100.0, 100.0, 320.0, true);
        let velocity = bank.joints.map(|joint| joint.velocity);
        assert!(velocity[0].abs() < 1e-6); // root has no grab impulse
        assert!(velocity[1] < 0.0);
        assert!(velocity[2] > 0.0);
        assert!(velocity[3] > 0.0);
        assert!(velocity[4] < 0.0);
        assert!(velocity[5] > 0.0);
        assert!(velocity[6] < 0.0);
    }

    #[test]
    fn lift_bank_kicks_limbs_and_damps_them_after_release() {
        let mut bank = super::LiftBank::default();
        bank.step(0.0, 100.0, 100.0, 320.0, true);
        for frame in 1..=18 {
            bank.step(
                frame as f32 / 60.0,
                100.0 + frame as f32 * 12.0,
                100.0,
                320.0,
                true,
            );
        }
        assert!(bank.weight > 0.9);
        assert!(bank.joints.iter().any(|joint| joint.angle.abs() > 0.01));
        let held_weight = bank.weight;
        for frame in 19..=210 {
            bank.step(frame as f32 / 60.0, 316.0, 100.0, 320.0, false);
        }
        assert!(bank.weight < held_weight);
        assert!(bank.weight < 0.02);
        assert!(bank.joints.iter().all(|joint| joint.angle.abs() < 0.1));
    }

    #[test]
    fn action_bar_hit_map_excludes_gaps_and_outside_area() {
        let width = super::PET_APP_WIDTH as f32;
        let height = super::PET_APP_HEIGHT as f32;
        for index in 0..super::PET_BUTTONS.len() {
            let (left, top) = super::pet_button_position(index, true, width, height);
            assert_eq!(
                super::pet_button_at(
                    left + super::PET_BUTTON_WIDTH * 0.5,
                    top + super::PET_BUTTON_HEIGHT * 0.5,
                    width,
                    height,
                ),
                Some(index)
            );
            if index + 1 < super::PET_BUTTONS.len() {
                assert_eq!(
                    super::pet_button_at(
                        left + super::PET_BUTTON_WIDTH * 0.5,
                        top + super::PET_BUTTON_HEIGHT + super::PET_BUTTON_GAP * 0.5,
                        width,
                        height,
                    ),
                    None
                );
            }
        }
        let (first_left, first_top) = super::pet_button_position(0, true, width, height);
        let (last_left, last_top) =
            super::pet_button_position(super::PET_BUTTONS.len() - 1, true, width, height);
        assert_eq!(first_left, (width - 288.0) * 0.5 + 288.0);
        let stack_height = super::PET_BUTTONS.len() as f32 * super::PET_BUTTON_HEIGHT
            + (super::PET_BUTTONS.len() as f32 - 1.0) * super::PET_BUTTON_GAP;
        assert_eq!(first_top, (height - stack_height) * 0.5);
        assert!(last_left + super::PET_BUTTON_WIDTH <= width);
        assert!(last_top + super::PET_BUTTON_HEIGHT <= height);
        assert_eq!(super::pet_button_at(0.0, 140.0, width, height), None);
        assert_eq!(
            super::pet_button_at(width - 1.0, 140.0, width, height),
            None
        );
        assert_eq!(super::pet_button_at(width - 20.0, 0.0, width, height), None);
    }

    #[test]
    fn pointer_button_mask_matches_x11_button1_state_bit() {
        assert_eq!(nes_render_wgpu::x11::BUTTON1_STATE_MASK, 1 << 8);
    }

    #[test]
    fn mirrored_character_inverse_maps_pointer_back_to_local_pose() {
        use nes_render_api::Vec2;
        let transform = super::character_transform(15.0, 8.0, 288.0, true);
        let local = Vec2::new(48.0, 72.0);
        assert_eq!(transform.apply(local), Vec2::new(255.0, 80.0));
        assert_eq!(
            transform.inverse().unwrap().apply(transform.apply(local)),
            local
        );
    }

    #[test]
    fn animation_clock_preserves_phase_across_speed_and_pause() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut clock = super::AnimationClock {
            anchor: start,
            elapsed: Duration::ZERO,
            paused: false,
            slow: false,
        };
        clock.change(at(2), false, true);
        assert_eq!(clock.time(at(4)), Duration::from_secs(3));
        clock.change(at(4), true, true);
        clock.change(at(8), true, false);
        assert_eq!(clock.time(at(10)), Duration::from_secs(3));
        clock.change(at(10), false, false);
        assert_eq!(clock.time(at(11)), Duration::from_secs(4));
    }

    use super::{
        arm_is_up, face_expression_state, heart_motion, heart_pixels, layer_poses, leg_poses,
        root_pose, sprite_rect, squash_eye, squash_pose, tail_pose, AutoBlink,
    };
    use crate::face_capture::FacePose;
    use nes_render_api::Affine2;
    use std::time::Duration;

    #[test]
    fn non_motion_buttons_preserve_selected_pose_and_dance_phase() {
        let now = std::time::Instant::now();
        let later = now + Duration::from_secs(2);
        let mut selected = super::MotionSelection::default();
        for button in [0, 1, 4, 5] {
            selected.on_button(button, now);
            assert_eq!(selected, super::MotionSelection::default());
        }
        selected.on_button(2, now);
        assert_eq!(selected.phase(later), Some(2.0));
        assert_eq!(selected.index, crate::motion::next_index(0));
        let dancing = selected;
        for button in [1, 4, 4, 0] {
            selected.on_button(button, later);
            assert_eq!(selected, dancing);
            assert_eq!(selected.phase(later), Some(2.0));
        }
        selected.on_button(3, later);
        let standing = selected;
        assert!(standing.still);
        assert_eq!(standing.phase(later), None);
        for button in [1, 4, 4, 0] {
            selected.on_button(button, later);
            assert_eq!(selected, standing);
        }
        selected.on_button(2, later);
        assert!(!selected.still);
        assert_eq!(selected.index, crate::motion::next_index(dancing.index));
        assert_eq!(selected.phase(later), Some(0.0));
    }

    #[test]
    fn face_overlay_releases_to_prior_dance_or_stand_without_restarting() {
        let now = std::time::Instant::now();
        for button in [2, 3] {
            let mut selected = super::MotionSelection::default();
            selected.on_button(button, now);
            let before_capture = selected;
            selected.on_button(4, now);
            let later = now + Duration::from_secs(3);
            let base = if selected.still {
                crate::motion::sample("still", 0.0)
            } else {
                crate::motion::sample(
                    crate::motion::MOTIONS[selected.index],
                    selected.phase(later).unwrap(),
                )
            };
            let captured = super::select_base_pose(Some(FacePose::default()), Some(base));
            assert_eq!(captured, Some(crate::motion::sample("still", 0.0)));
            assert_eq!(super::select_base_pose(None, Some(base)), Some(base));
            selected.on_button(4, later);
            assert_eq!(selected, before_capture);
        }
    }

    #[test]
    fn rig_scale_converts_only_translation_and_supports_legacy_pivots() {
        use nes_render_api::Vec2;
        for invalid in ["", "0", "-1", "NaN", "inf", "1 2"] {
            assert_eq!(super::parse_rig_scale(invalid), None);
        }
        assert_eq!(super::parse_rig_scale("0.125\n"), Some(0.125));
        assert_eq!(super::legacy_rig_scale(None), 1.0);
        assert_eq!(super::legacy_rig_scale(Some((Vec2::ZERO, Vec2::ZERO))), 1.0);
        for scale in [0.1, 0.2] {
            let points = (
                Vec2::new(20.0, 985.0 * scale),
                Vec2::new(20.0, 680.0 * scale),
            );
            assert!((super::legacy_rig_scale(Some(points)) - scale).abs() < 1e-6);
            for motion in ["rocket", "shuffle", "groove", "breath"] {
                let original = crate::motion::sample(motion, 0.7);
                let actual = super::scale_motion_translation(original, scale);
                assert_eq!(actual.x, original.x * scale);
                assert_eq!(actual.hop, original.hop * scale);
                let mut unshifted = actual;
                unshifted.x = original.x;
                unshifted.hop = original.hop;
                assert_eq!(unshifted, original);
            }
            let live = super::select_base_pose(
                Some(FacePose {
                    hop: 0.3,
                    ..FacePose::default()
                }),
                None,
            )
            .unwrap();
            assert_eq!(
                super::scale_motion_translation(live, scale).hop,
                0.3 * scale
            );
        }
    }

    #[test]
    fn live_pose_replaces_every_base_channel_and_releases_back_to_motion() {
        let live = FacePose {
            body_lean: 0.12,
            head_roll: -0.21,
            hair_lag: 0.04,
            arm_left: 0.25,
            arm_right: -0.31,
            hop: 0.17,
            ..FacePose::default()
        };
        let expected = super::select_base_pose(Some(live), None).unwrap();
        assert_eq!(expected.root, live.body_lean.to_degrees());
        assert_eq!(expected.head, live.head_roll.to_degrees());
        assert_eq!(expected.hair, live.hair_lag.to_degrees());
        assert_eq!(
            expected.arms,
            [live.arm_left.to_degrees(), live.arm_right.to_degrees()]
        );
        assert_eq!(expected.hop, live.hop);
        assert_eq!(expected.x, 0.0);
        assert_eq!(expected.scale, [1.0; 2]);
        assert_eq!(expected.legs, [0.0; 2]);
        assert_eq!(expected.knees, [0.0; 2]);
        for name in crate::motion::MOTIONS
            .into_iter()
            .chain(["breath", "still"])
        {
            for time in [0.0, 0.7, 3.4, 9.1] {
                let motion = crate::motion::sample(name, time);
                assert_eq!(
                    super::select_base_pose(Some(live), Some(motion)),
                    Some(expected)
                );
                assert_eq!(super::select_base_pose(None, Some(motion)), Some(motion));
                assert_eq!(
                    super::select_base_pose(Some(FacePose::default()), Some(motion)),
                    Some(crate::motion::sample("still", 0.0)),
                );
            }
        }
        assert_eq!(super::select_base_pose(None, None), None);
    }

    #[test]
    fn live_face_expressions_use_hysteresis_and_swap_original_layers() {
        let neutral = FacePose {
            smile: 0.31,
            mouth: 0.51,
            ..FacePose::default()
        };
        assert_eq!(
            face_expression_state(Some(neutral), false, false),
            (true, true)
        );
        let falling = FacePose {
            smile: 0.31,
            mouth: 0.26,
            ..FacePose::default()
        };
        assert_eq!(
            face_expression_state(Some(falling), true, true),
            (true, true)
        );
        let released = FacePose {
            smile: 0.11,
            mouth: 0.24,
            ..FacePose::default()
        };
        assert_eq!(
            face_expression_state(Some(released), true, true),
            (false, false)
        );
        assert_eq!(face_expression_state(None, true, true), (false, false));
        use super::{ExpressionLook, Eyes, Mouth};
        for (look, eye, mouth) in [
            (ExpressionLook::default(), 1, 2),
            (ExpressionLook(Eyes::Smile, Mouth::Open), 3, 4),
            (ExpressionLook(Eyes::Wow, Mouth::Wow), 5, 6),
            (ExpressionLook(Eyes::Closed, Mouth::Wow), 7, 6),
            (ExpressionLook(Eyes::IdleBlink, Mouth::Open), 13, 4),
        ] {
            for role in (1..=7).chain([13]) {
                let expected = if role == eye || role == mouth { 255 } else { 0 };
                assert_eq!(look.alpha(role, true), expected);
            }
            assert_eq!(look.alpha(12, true), 255);
        }
    }

    #[test]
    fn expression_visibility_matches_each_slot_and_preserves_other_layers() {
        use super::{ExpressionLook, Eyes, Mouth};
        use nes_render_api::{RenderAssetKey, RenderServer};
        use nes_render_wgpu::WgpuRenderServer;

        let mut server = WgpuRenderServer::new();
        let layers: Vec<_> = (0..=14)
            .chain([255, 1, 3, 5, 7, 13])
            .map(|role| (role, server.create_item(RenderAssetKey::NIL)))
            .collect();
        for has_sheet in [true, false, true] {
            for (eyes, eye_role) in [
                (Eyes::Base, 1),
                (Eyes::Smile, 3),
                (Eyes::Wow, 5),
                (Eyes::Closed, 7),
                (Eyes::IdleBlink, if has_sheet { 13 } else { 1 }),
            ] {
                for (mouth, mouth_role) in [(Mouth::Base, 2), (Mouth::Open, 4), (Mouth::Wow, 6)] {
                    let look = ExpressionLook(eyes, mouth);
                    for &(role, item) in &layers {
                        let expected =
                            !matches!(role, 1..=7 | 13) || role == eye_role || role == mouth_role;
                        let alpha = look.set_layer_visibility(&mut server, item, role, has_sheet);
                        assert_eq!(alpha, if expected { 255 } else { 0 });
                        assert_eq!(server.item(item).unwrap().visible, expected);
                    }
                }
            }
        }
        // Hidden items stay alive for later expression changes and pose updates.
        assert_eq!(server.len(), layers.len());
    }

    #[test]
    fn face_expression_renews_at_250ms_and_expires_after_stream_stops() {
        use super::{ExpressionLook, Expressions, Eyes, Mouth};
        let mut expressions = Expressions::default();
        let start = std::time::Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let smile = FacePose {
            smile: 0.5,
            mouth: 0.7,
            ..FacePose::default()
        };
        let happy = ExpressionLook(Eyes::Smile, Mouth::Open);
        expressions.update_face(smile, at(0), Duration::ZERO);
        assert_eq!(expressions.look(at(0)), happy);
        expressions.react(ExpressionLook(Eyes::Wow, Mouth::Wow), at(900));
        expressions.update_face(smile, at(249), Duration::from_millis(249));
        assert_eq!(
            expressions.look(at(249)),
            ExpressionLook(Eyes::Wow, Mouth::Wow)
        );
        expressions.update_face(smile, at(250), Duration::from_millis(1));
        assert_eq!(expressions.look(at(600)), happy);
        assert_eq!(expressions.look(at(601)), ExpressionLook::default());
    }

    #[test]
    fn one_closed_eye_blocks_only_writes_to_eye_slot_and_reopening_does_not_revive_it() {
        use super::{ExpressionLook, Expressions, Eyes, Mouth};
        let mut expressions = Expressions::default();
        let start = std::time::Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let smile = FacePose {
            smile: 0.5,
            ..FacePose::default()
        };
        expressions.update_face(smile, at(0), Duration::ZERO);
        let wink = FacePose {
            blink_right: 0.64,
            mouth: 0.7,
            ..smile
        };
        expressions.update_face(wink, at(10), Duration::from_millis(10));
        assert_eq!(
            expressions.look(at(10)),
            ExpressionLook(Eyes::Smile, Mouth::Open)
        );
        assert_eq!(
            expressions.look(at(351)),
            ExpressionLook(Eyes::Base, Mouth::Open)
        );
        expressions.capture_sheet(true, at(352));
        assert_eq!(
            expressions.look(at(352)),
            ExpressionLook(Eyes::Closed, Mouth::Open)
        );
        expressions.capture_sheet(false, at(353));
        assert_eq!(
            expressions.look(at(353)),
            ExpressionLook(Eyes::Base, Mouth::Open)
        );
        expressions.update_face(smile, at(354), Duration::from_millis(1));
        assert_eq!(
            expressions.look(at(354)),
            ExpressionLook(Eyes::Smile, Mouth::Base)
        );
    }

    #[test]
    fn closed_eye_overlay_requires_binocular_close_and_sticky_reopen() {
        let mut eyes = super::ClosedEyeState::default();
        let start = std::time::Instant::now();
        assert!(!eyes.update(0.95, 0.0, Duration::from_millis(250), start).1);
        let mut squint = super::ClosedEyeState::default();
        let (half_lid, half_sheet) = squint.update(
            0.55,
            0.52,
            Duration::from_millis(300),
            start + Duration::from_millis(300),
        );
        assert!((half_lid - 0.5).abs() < 0.02);
        assert!(!half_sheet);
        assert!(
            !eyes
                .update(
                    0.9,
                    0.85,
                    Duration::from_millis(80),
                    start + Duration::from_millis(80)
                )
                .1
        );
        assert!(
            !eyes
                .update(
                    0.9,
                    0.85,
                    Duration::from_millis(120),
                    start + Duration::from_millis(200)
                )
                .1
        );
        assert!(
            eyes.update(
                0.0,
                0.0,
                Duration::from_millis(300),
                start + Duration::from_millis(500)
            )
            .1
        );
        assert!(
            eyes.update(
                0.0,
                0.0,
                Duration::from_millis(60),
                start + Duration::from_millis(560)
            )
            .1
        );
        assert!(
            !eyes
                .update(
                    0.0,
                    0.0,
                    Duration::from_millis(16),
                    start + Duration::from_millis(576)
                )
                .1
        );
        assert!(eyes.opened_at.is_some());
    }

    #[test]
    fn eye_animation_matches_smoothstep_minimum_follow_and_glint_spring() {
        use nes_render_api::{Affine2, Vec2};

        assert_eq!(super::eye_openness(0.0), 1.0);
        assert_eq!(super::eye_openness(0.5), 0.5);
        assert_eq!(super::eye_openness(1.0), 0.0);
        assert_eq!(super::eye_vertical_scale(1.0), 0.03);
        assert_eq!(super::eye_vertical_scale(0.0), 1.0);

        let root = Affine2::translation(10.0, 20.0);
        let head = Affine2::translation(3.0, 4.0);
        let posed = super::eye_layer_pose(&root, &head, 50.0, 60.0, 20.0, 10.0, 5.0, 1.2, 0.5);
        let center = posed.apply(Vec2::new(8.0, 8.0));
        assert!((center.x - 78.0).abs() < 1e-5);
        assert!((center.y - 89.0).abs() < 1e-5);
        let left = posed.apply(Vec2::new(0.0, 8.0));
        assert!((left.x - 66.0).abs() < 1e-5);
        assert!((left.y - 89.0).abs() < 1e-5);

        let mut eyes = super::ClosedEyeState::default();
        eyes.update_glint(0.05, 0.0, Duration::from_millis(16));
        assert!((eyes.glint_stretch - 0.0128).abs() < 1e-5);
        assert!(
            (eyes.glint_amount(std::time::Instant::now(), 0.0, 1.0,) - eyes.glint_stretch).abs()
                < 1e-5
        );
    }

    #[test]
    fn interaction_squash_matches_original_curve_and_duration() {
        let (wide, short) = squash_pose(0.0, 0.7).unwrap();
        assert!((wide - 1.07).abs() < 1e-6);
        assert!((short - 0.902).abs() < 1e-6);
        let (wide, short) = squash_pose(0.25, 0.7).unwrap();
        assert!((wide - 1.04005).abs() < 1e-5);
        assert!((short - 0.94393).abs() < 1e-5);
        assert!(squash_pose(0.499, 0.7).is_some());
        assert_eq!(squash_pose(0.5, 0.7), None);
        assert_eq!(squash_pose(0.9, 0.7), None);
    }

    #[test]
    fn button_tip_waits_on_one_button_and_resets_on_switch_or_leave() {
        use super::{tip_position, ButtonTip, PET_APP_HEIGHT, PET_APP_WIDTH, TIP_HEIGHT};
        use std::time::{Duration, Instant};

        let now = Instant::now();
        let later = |ms| now + Duration::from_millis(ms);
        let mut tip = ButtonTip::default();
        tip.hover(Some(0), now);
        tip.hover(Some(0), later(400));
        assert_eq!(tip.visible(later(499)), None);
        assert_eq!(tip.visible(later(500)), Some(0));
        tip.hover(Some(1), later(501));
        assert_eq!(tip.visible(later(1000)), None);
        assert_eq!(tip.visible(later(1001)), Some(1));
        tip.hover(None, later(1002));
        assert_eq!(tip.visible(later(2000)), None);
        tip.hover(Some(1), later(2001));
        assert_eq!(tip.visible(later(2002)), None);

        let (w, h) = (PET_APP_WIDTH as f32, PET_APP_HEIGHT as f32);
        for i in 0..super::PET_BUTTONS.len() {
            let (x, y) = tip_position(i, 224.0, w, h);
            let (left, top) = super::pet_button_position(i, true, w, h);
            assert!(x >= 0.0 && x + 224.0 < left);
            assert!(y >= top && y + TIP_HEIGHT <= h);
        }
    }

    #[test]
    fn interaction_bounds_gate_head_hits_and_mirror_with_rest_canvas() {
        use super::{character_transform, InteractionBounds};

        let bounds = InteractionBounds::parse("10 20 110 180 30 0 90 80").unwrap();
        assert_eq!(bounds.head_center_x(), 60.0);
        assert_eq!(bounds.hit(Vec2::new(60.0, 10.0)), (false, false));
        assert_eq!(bounds.hit(Vec2::new(60.0, 20.0)), (true, true));
        assert_eq!(bounds.hit(Vec2::new(105.0, 30.0)), (true, false));
        assert_eq!(bounds.hit(Vec2::new(60.0, 80.0)), (true, false));
        assert_eq!(bounds.hit(Vec2::new(110.0, 30.0)), (false, false));
        assert_eq!(bounds.hit(Vec2::new(60.0, 180.0)), (false, false));
        let rest = character_transform(8.0, 15.0, 288.0, true);
        let point = rest.inverse().unwrap().apply(Vec2::new(236.0, 45.0));
        assert_eq!(bounds.hit(point), (true, true));

        for invalid in [
            "10 20 10 180 30 0 90 80",
            "10 20 110 180 30 0 90 NaN",
            "10 20 110 180 30 0 90",
            "10 20 110 180 30 0 90 80 1",
        ] {
            assert!(InteractionBounds::parse(invalid).is_none(), "{invalid}");
        }
    }

    #[test]
    fn heart_anchor_maps_to_window_coordinates_once_at_spawn() {
        use super::{character_transform, heart_origin, parse_heart_anchor, Hearts};

        let anchor = parse_heart_anchor("125 91 20\n").unwrap();
        assert_eq!(parse_heart_anchor("125 NaN 20"), None);
        assert_eq!(parse_heart_anchor("125 91 -20"), None);
        assert_eq!(parse_heart_anchor("125 91 20 1"), None);
        assert_eq!(parse_heart_anchor("125 91"), None);

        let canvas = character_transform(30.0, 10.0, 288.0, false);
        let mirrored = character_transform(30.0, 10.0, 288.0, true);
        let origin = heart_origin(canvas, anchor, 0);
        let mirrored_origin = heart_origin(mirrored, anchor, 65_535);
        assert_eq!(origin, Vec2::new(135.0, 101.0));
        assert_eq!(mirrored_origin, Vec2::new(213.0, 101.0));
        let mut hearts = Hearts(Vec::new());
        let now = std::time::Instant::now();
        hearts.spawn(now, origin);
        hearts.spawn(now, mirrored_origin);
        assert_eq!(hearts.0[0], (now, origin));
        assert_eq!(hearts.0[1], (now, mirrored_origin));
    }

    #[test]
    fn interaction_heart_rises_fades_and_is_transparent_outside() {
        let (rise, alpha) = heart_motion(0.5);
        assert!((rise - 70.0 * std::f32::consts::FRAC_PI_4.sin()).abs() < 0.001);
        assert_eq!(alpha, 128);
        assert_eq!(heart_motion(-1.0), (0.0, 255));
        assert_eq!(heart_motion(1.0), (70.0, 0));
        let pixels = heart_pixels();
        assert_eq!(pixels.len(), 16 * 16 * 4);
        assert_eq!(pixels[3], 0);
        assert_eq!(pixels[(8 * 16 + 8) * 4 + 3], 255);
    }

    #[test]
    fn hair_uses_canvas_bone_order_without_moving_body() {
        let root = root_pose(Vec2::new(140.0, 180.0), 0.05);
        let head = root_pose(Vec2::new(140.0, 140.0), 0.07);
        let hair = root_pose(Vec2::new(140.0, 110.0), -0.03);
        let p = Vec2::new(90.0, 100.0);
        let [body, face, locks, ..] = layer_poses(root, head, hair, [Affine2::IDENTITY; 2]);
        for (actual, expected) in [
            (body.apply(p), root.apply(p)),
            (face.apply(p), root.apply(head.apply(p))),
            (locks.apply(p), root.apply(hair.apply(head.apply(p)))),
        ] {
            assert!((actual.x - expected.x).abs() < 0.0001);
            assert!((actual.y - expected.y).abs() < 0.0001);
        }
        assert_eq!(
            layer_poses(
                Affine2::IDENTITY,
                Affine2::IDENTITY,
                Affine2::IDENTITY,
                [Affine2::IDENTITY; 2]
            ),
            [Affine2::IDENTITY; 5]
        );
    }

    #[test]
    fn tail_pose_rotates_around_root_after_body_pose() {
        let pivot = Vec2::new(144.0, 197.0);
        let root = root_pose(pivot, 0.05);
        let point = Vec2::new(170.0, 150.0);
        let actual = tail_pose(root, pivot, 0.14).apply(point);
        let expected = root.apply(root_pose(pivot, 0.14).apply(point));
        assert!((actual.x - expected.x).abs() < 0.0001);
        assert!((actual.y - expected.y).abs() < 0.0001);
        assert_eq!(tail_pose(Affine2::IDENTITY, pivot, 0.0).apply(point), point);
    }

    #[test]
    fn lifted_arm_triggers_dynamic_clothing_threshold() {
        use super::posed_arm_degrees;

        assert!(!arm_is_up([55.0, -55.0]));
        assert!(arm_is_up([55.1, 0.0]));
        assert!(arm_is_up([0.0, -55.1]));
        assert!(!arm_is_up([-80.0, 80.0])); // Inward rotation isn't a lift.

        assert!(arm_is_up([posed_arm_degrees(0.0, 6.0, 0.5, 53.0), 0.0]));
        assert!(arm_is_up([0.0, posed_arm_degrees(0.0, -6.0, 0.5, -53.0)]));
        assert!(!arm_is_up([posed_arm_degrees(60.0, 6.0, 0.0, -10.0), 0.0]));
        assert!(!arm_is_up([posed_arm_degrees(80.0, 6.0, 0.5, 10.0), 0.0]));
    }

    #[test]
    fn arm_poses_keep_distinct_shoulders_under_root_motion() {
        let left = Vec2::new(125.0, 150.0);
        let right = Vec2::new(140.0, 150.0);
        let root = root_pose(Vec2::new(133.0, 175.0), 0.05);
        let poses = layer_poses(
            root,
            Affine2::IDENTITY,
            Affine2::IDENTITY,
            [root_pose(left, 0.12), root_pose(right, -0.12)],
        );
        for (index, shoulder) in [(3, left), (4, right)] {
            let actual = poses[index].apply(shoulder);
            let expected = root.apply(shoulder);
            assert!((actual.x - expected.x).abs() < 0.0001);
            assert!((actual.y - expected.y).abs() < 0.0001);
        }
        assert_eq!(poses[0], root);
        let hand = Vec2::new(132.0, 166.0);
        assert!(poses[3].apply(hand).x < root.apply(hand).x);
        assert!(poses[4].apply(hand).x > root.apply(hand).x);
    }

    #[test]
    fn lower_leg_applies_hip_before_canvas_knee() {
        let hip = Vec2::new(135.0, 180.0);
        let knee = Vec2::new(133.0, 202.0);
        let foot = Vec2::new(130.0, 220.0);
        let root = root_pose(Vec2::new(140.0, 182.0), 0.055);
        let hip_m = root_pose(hip, -0.09);
        let knee_m = root_pose(knee, 0.12);
        let [upper, lower] = leg_poses(root, hip, knee, -0.09, 0.12);
        for (actual, expected) in [
            (upper.apply(foot), root.apply(hip_m.apply(foot))),
            (
                lower.apply(foot),
                root.apply(knee_m.apply(hip_m.apply(foot))),
            ),
        ] {
            assert!((actual.x - expected.x).abs() < 0.0001);
            assert!((actual.y - expected.y).abs() < 0.0001);
        }
        assert_ne!(lower.apply(foot), upper.apply(foot));
        assert_eq!(
            leg_poses(Affine2::IDENTITY, hip, knee, 0.0, 0.0),
            [Affine2::IDENTITY; 2]
        );
    }

    #[test]
    fn shared_root_pivot_preserves_alignment() {
        let p = Vec2::new(140.0, 180.0);
        let m = root_pose(p, 0.07);
        assert!((m.apply(p).x - p.x).abs() < 0.0001);
        assert!((m.apply(p).y - p.y).abs() < 0.0001);
        let point = Vec2::new(62.0, 99.0);
        let back = m.inverse().unwrap().apply(m.apply(point));
        assert!((back.x - point.x).abs() < 0.0001);
        assert!((back.y - point.y).abs() < 0.0001);
        assert_eq!(root_pose(p, 0.0).apply(point), point);
    }

    #[test]
    fn randomized_blink_waits_and_reopens_within_original_bounds() {
        let mut blink = AutoBlink::new(7);
        assert_eq!(blink.age(3.499, true), None);
        assert_eq!(blink.age(3.5, true), Some(0.0));
        assert!(blink.age(3.639, true).is_some());
        assert_eq!(blink.age(3.64, true), None);
        let deadline = blink.next_deadline;
        assert!((5.9..=9.5).contains(&deadline));
        assert_eq!(blink.age(deadline, false), None);
        assert_eq!(blink.age(deadline + 0.01, true), None);
        let closed = AutoBlink::fallback_scale(0.06);
        assert!(closed < 0.13);
        let (y, h) = squash_eye(50.0, 20.0, closed);
        assert!((y + h * 0.5 - 60.0).abs() < 1e-5);
    }

    #[test]
    fn frozen_pose_draws_only_blink_changes_with_a_sheet() {
        assert!(super::pose_is_idle(true, false, false, 0.0));
        for (frozen, capture, dragging, weight) in [
            (false, false, false, 0.0),
            (true, true, false, 0.0),
            (true, false, true, 0.0),
            (true, false, false, 0.001),
        ] {
            assert!(!super::pose_is_idle(frozen, capture, dragging, weight));
        }
        for has_sheet in [true, false] {
            let mut blink = AutoBlink::new(7);
            let mut previous = false;
            let mut draws = Vec::new();
            let start = std::time::Instant::now();
            let mut next_frame = start;
            // Polling may run faster than drawing, including the fallback blink.
            for ms in 0..=4000 {
                let now = start + std::time::Duration::from_millis(ms);
                let active = blink.age(ms as f64 / 1000.0, true).is_some();
                if super::frame_due(now, next_frame, previous != active, active && !has_sheet) {
                    draws.push(ms);
                    next_frame = now + std::time::Duration::from_millis(16);
                }
                previous = active;
            }
            if has_sheet {
                assert_eq!(draws, [3500, 3640]);
            } else {
                assert_eq!(
                    draws,
                    [3500, 3516, 3532, 3548, 3564, 3580, 3596, 3612, 3628, 3640]
                );
            }
        }
    }

    #[test]
    fn continuous_feedback_uses_frame_interval_but_repaint_is_immediate() {
        use std::time::{Duration, Instant};
        let start = Instant::now();
        for interval in [16, 67] {
            let next = start + Duration::from_millis(interval);
            for ms in 0..interval {
                let now = start + Duration::from_millis(ms);
                assert!(!super::frame_due(now, next, false, true));
                assert!(super::frame_due(now, next, true, true));
                assert!(super::frame_due(now, next, true, false));
            }
            assert!(super::frame_due(next, next, false, true));
            assert!(!super::frame_due(next, next, false, false));
        }
    }

    #[test]
    fn lift_settles_to_identity_before_event_driven_idle() {
        let mut bank = super::LiftBank::default();
        bank.step(0.0, 100.0, 100.0, 320.0, true);
        bank.step(0.016, 100.0, 100.0, 320.0, true);
        assert!(bank.weight > 0.0);
        let mut settled = false;
        for tick in 2..1000 {
            let previous = bank.weight;
            bank.step(tick as f32 * 0.016, 100.0, 100.0, 320.0, false);
            if previous > 0.0 && bank.weight == 0.0 {
                assert_eq!(bank.angles_deg(), [0.0; 7]);
                assert!(super::pose_is_idle(true, false, false, bank.weight));
                settled = true;
                break;
            }
            assert!(!super::pose_is_idle(true, false, false, bank.weight));
        }
        assert!(settled);
    }

    #[test]
    fn idle_blink_sheet_replaces_eyes_but_preserves_mouth_and_glint() {
        let look = super::ExpressionLook(super::Eyes::IdleBlink, super::Mouth::Open);
        for role in [1, 3, 5, 7] {
            assert_eq!(look.alpha(role, true), 0);
        }
        for role in [4, 12, 13] {
            assert_eq!(look.alpha(role, true), 255);
        }
        assert_eq!(look.alpha(13, false), 0);
        assert_eq!(look.alpha(1, false), 255);
    }
    use nes_render_api::Vec2;

    #[test]
    fn sprite_geometry_uses_each_display_rectangle() {
        for (x, y, w, h) in [(52.0, 5.0, 184.0, 44.0), (101.25, 76.5, 37.0, 91.0)] {
            let matrix = sprite_rect(x, y, w, h);
            assert_eq!(matrix.apply(Vec2::new(0.0, 0.0)), Vec2::new(x, y));
            assert_eq!(matrix.apply(Vec2::new(16.0, 0.0)), Vec2::new(x + w, y));
            assert_eq!(matrix.apply(Vec2::new(16.0, 16.0)), Vec2::new(x + w, y + h));
        }
    }
}

#[cfg(target_os = "linux")]
pub fn run(app: bool) -> Result<(), Box<dyn std::error::Error>> {
    use nes_render_api::{
        Affine2, Camera2DState, FrameInfo, LabelState, RenderAssetKey, RenderServer, Vec2,
    };
    use nes_render_wgpu::{
        bmp,
        x11::{ArgbWindow, PointerEvent, WindowCursor, BUTTON1_STATE_MASK},
        BackendError, CommandConsumer, FontParams, GpuContext, RenderTarget, SpriteAtlas,
        SurfaceTarget, WgpuRenderServer,
    };
    use std::{
        rc::Rc,
        time::{Duration, Instant, SystemTime, UNIX_EPOCH},
    };

    // Positive distances are outside. A one-pixel transition preserves soft edges.
    fn ellipse(x: f32, y: f32, cx: f32, cy: f32, rx: f32, ry: f32) -> f32 {
        ((((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2)).sqrt() - 1.0) * rx.min(ry)
    }
    fn pill(x: f32, y: f32, w: f32, h: f32) -> f32 {
        let dx = (x - w / 2.0).abs() - (w - h) / 2.0;
        dx.max(0.0).hypot(y - h / 2.0) - h / 2.0 + 1.0
    }
    fn paint(w: u32, h: u32, sample: impl Fn(f32, f32) -> (f32, [u8; 3], u8)) -> Vec<u8> {
        (0..h)
            .flat_map(|y| {
                (0..w).flat_map({
                    let sample = &sample;
                    move |x| {
                        let (d, [r, g, b], a) = sample(x as f32 + 0.5, y as f32 + 0.5);
                        [
                            r,
                            g,
                            b,
                            (f32::from(a) * (0.5 - d).clamp(0.0, 1.0)).round() as u8,
                        ]
                    }
                })
            })
            .collect()
    }

    let perf = app && std::env::var_os("YOUZIPET_PERF").is_some();
    let startup_started = perf.then(Instant::now);
    let mut phase_started = startup_started;
    let mut startup_phase = |phase: &str| {
        if let Some(started) = phase_started.as_mut() {
            let elapsed = started.elapsed();
            *started = Instant::now();
            eprintln!(
                "YouZiPet perf: startup {phase} {:.2} ms",
                elapsed.as_secs_f64() * 1000.0
            );
        }
    };
    const W: u32 = 288;
    const H: u32 = PET_APP_HEIGHT;
    let window_width = if app { PET_APP_WIDTH } else { W };
    let ctx = GpuContext::open()?;
    startup_phase("GPU context");
    // Only the auxiliary offscreen target requires 256-byte rows.
    let target = RenderTarget::with_size(&ctx, 64, 1)?;
    let atlas = SpriteAtlas::new(&ctx)?;
    // One bitmap font, six builtin shapes, hearts, action buttons and tooltip.
    // These slots are always registered, even when local character art is used.
    let builtin_textures = 1 + 6 + HEART_CAPACITY + PET_BUTTONS.len() + usize::from(app);
    let mut consumer =
        CommandConsumer::new_with_texture_capacity(ctx, target, atlas, builtin_textures as u32)?;
    startup_phase("renderer resources");
    let (width, height, rgba) = bmp::load_rgba(include_bytes!(
        "../../nes-render-wgpu/examples/assets/font_atlas.bmp"
    ))?;
    consumer.set_default_font(
        FontParams {
            width,
            height,
            cell_w: 16,
            cell_h: 16,
            cols: 16,
            first_char: 32,
            count: 95,
            advance: 16.0,
            line_height: 16.0,
        },
        &rgba,
    )?;
    let mut font_paths: Vec<std::path::PathBuf> = std::env::var_os("YOUZIPET_FONT")
        .map(std::path::PathBuf::from)
        .into_iter()
        .collect();
    font_paths.extend(
        [
            "/usr/share/fonts/truetype/arphic/ukai.ttc",
            "/usr/share/fonts/truetype/arphic/uming.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
        ]
        .into_iter()
        .map(std::path::PathBuf::from),
    );
    let dialogue_font = font_paths.iter().find_map(|path| {
        let bytes = std::fs::read(path).ok()?;
        let font = match nes_render_wgpu::ttf::TtfFont::parse_owned(bytes) {
            Ok(font) => font,
            Err(error) => {
                eprintln!("Cannot parse dialogue font {}: {error}", path.display());
                return None;
            }
        };
        if ![
            'W', 'F', 'D', 'I', 'C', 'X', '中', '衣', '喂', '舞', '站', '捕',
        ]
        .into_iter()
        .chain(
            TIPS_ASCII
                .iter()
                .flat_map(|tip| tip.chars())
                .filter(|&ch| ch != ' '),
        )
        .all(|ch| font.glyph_index(ch).is_some())
        {
            eprintln!("Dialogue font {} lacks Latin/CJK coverage", path.display());
            return None;
        }
        consumer.set_parsed_ttf_default(font.clone());
        eprintln!("Loaded dialogue font: {}", path.display());
        Some(font)
    });
    if dialogue_font.is_none() {
        eprintln!("No supported CJK font found; using the ASCII bitmap fallback.");
    }
    startup_phase("font loading");
    let mut server = WgpuRenderServer::new();
    let mut sprite = |id, w, h, z, pixels: Vec<u8>| -> Result<_, BackendError> {
        let key = RenderAssetKey::from_parts(id, 1);
        consumer.register_texture(key, w, h, &pixels)?;
        let item = server.create_item(key);
        server.set_z(item, z, 0);
        Ok(item)
    };
    let bubble = sprite(
        16,
        184,
        44,
        0,
        paint(184, 44, |x, y| (pill(x, y, 184.0, 44.0), [37, 53, 76], 238)),
    )?;
    let tail = sprite(
        17,
        20,
        12,
        0,
        paint(20, 12, |x, y| {
            (
                ((x - 10.0).abs() - (10.0 - y * 0.8)).max(y - 11.0),
                [37, 53, 76],
                238,
            )
        }),
    )?;
    let shadow = sprite(
        18,
        142,
        24,
        0,
        paint(142, 24, |x, y| {
            (ellipse(x, y, 71.0, 12.0, 68.0, 10.0), [25, 18, 30], 80)
        }),
    )?;
    let leaf = sprite(
        19,
        68,
        48,
        1,
        paint(68, 48, |x, y| {
            let a = ellipse(x + y * 0.55, y, 32.0, 23.0, 13.0, 20.0);
            let b = ellipse(x - y * 0.60, y, 31.0, 23.0, 15.0, 18.0);
            (
                a.min(b),
                if a < b { [72, 141, 81] } else { [125, 182, 89] },
                255,
            )
        }),
    )?;
    let body = sprite(
        20,
        152,
        130,
        2,
        paint(152, 130, |x, y| {
            let d = ellipse(x, y, 76.0, 65.0, 73.0, 62.0);
            let color = if d > -2.5 {
                [197, 100, 40]
            } else {
                [255, (192.0 - y * 0.44) as u8, 74]
            };
            (d, color, 255)
        }),
    )?;
    let face = sprite(
        21,
        120,
        68,
        3,
        paint(120, 68, |x, y| {
            let eye = ellipse(x, y, 35.0, 27.0, 5.0, 8.0).min(ellipse(x, y, 85.0, 27.0, 5.0, 8.0));
            let mouth = ellipse(x, y, 60.0, 41.0, 9.0, 5.0).max(37.0 - y);
            let cheeks =
                ellipse(x, y, 23.0, 43.0, 11.0, 6.0).min(ellipse(x, y, 97.0, 43.0, 11.0, 6.0));
            let dark = eye.min(mouth);
            if dark < cheeks {
                (dark, [66, 37, 35], 255)
            } else {
                (cheeks, [229, 99, 85], 210)
            }
        }),
    )?;
    let mut heart_items = Vec::new();
    for index in 0..HEART_CAPACITY as u32 {
        heart_items.push(sprite(1032 + index, 16, 16, 2000, heart_pixels())?);
    }
    let mut button_items = Vec::new();
    let button_text = if app && dialogue_font.is_some() {
        PET_BUTTONS_CJK
    } else {
        PET_BUTTONS
    };
    let mut button_labels = Vec::new();
    for index in 0..PET_BUTTONS.len() {
        button_items.push(sprite(
            1024 + index as u32,
            PET_BUTTON_WIDTH as u32,
            PET_BUTTON_HEIGHT as u32,
            100,
            paint(PET_BUTTON_WIDTH as u32, PET_BUTTON_HEIGHT as u32, |x, y| {
                let d = pill(x, y, PET_BUTTON_WIDTH, PET_BUTTON_HEIGHT);
                (d, [37, 53, 76], 220)
            }),
        )?);
    }
    let button_count = button_items.len();
    let tip_background = if app {
        Some(sprite(
            1040,
            64,
            28,
            4096,
            paint(64, 28, |x, y| (pill(x, y, 64.0, 28.0), [32, 41, 56], 245)),
        )?)
    } else {
        None
    };

    drop(sprite);
    startup_phase("builtin sprites");
    let mut local_layers = Vec::new();
    let mut rig_scale = 1.0;
    let mut pivot = None;
    let mut heart_anchor = DEFAULT_HEART_ANCHOR;
    let mut interaction_bounds = None;
    let mut head_hair = None;
    let mut shoulders = None;
    let mut legs = None;
    let mut args = std::env::args_os().skip(1);
    let directory = args.next();
    if app && directory.is_none() {
        return Err("Launch using launch.py with a local YouZiPet asset directory.".into());
    }
    let static_pose = match args.next() {
        None => false,
        Some(arg) if arg == "--static" && args.next().is_none() => true,
        _ => return Err("usage: x11_desktop_pet [layer-directory [--static]]".into()),
    };
    let directory = directory.map(std::path::PathBuf::from);
    let mut trial_appearance = directory
        .as_ref()
        .map(|path| path.join("trial-appearance.json"))
        .filter(|path| path.is_file());
    if let Some(directory) = &directory {
        let bundle = load_outfit_bundle(directory, W, H)?;
        rig_scale = bundle.rig_scale;
        pivot = bundle.pivot;
        heart_anchor = bundle.heart_anchor;
        interaction_bounds = bundle.interaction_bounds;
        head_hair = bundle.head_hair;
        shoulders = bundle.shoulders;
        legs = bundle.legs;
        for (page_index, page) in bundle.pages.iter().enumerate() {
            consumer.register_texture(
                RenderAssetKey::from_parts(32 + page_index as u32, 1),
                page.width,
                page.height,
                &page.rgba,
            )?;
        }
        for (rank, layer) in bundle.layers.into_iter().enumerate() {
            let key = RenderAssetKey::from_parts(32 + layer.texture, 1);
            let item = server.create_item(key);
            server.set_z(item, 1 + rank as i32, 0);
            server.set_uv(item, layer.uv);
            local_layers.push((
                item,
                layer.x,
                layer.y,
                layer.w as f32,
                layer.h as f32,
                layer.eye,
                layer.bone,
                layer.role,
            ));
        }
    }
    startup_phase("outfit load+upload");
    for &(item, _, _, _, _, _, _, role) in &local_layers {
        ExpressionLook::default().set_layer_visibility(&mut server, item, role, false);
    }
    let mut using_local = !local_layers.is_empty();
    if using_local {
        for item in [shadow, leaf, body, face] {
            server.set_visible(item, false);
        }
    }
    let text = server.create_item(RenderAssetKey::NIL);
    server.set_z(text, if app { 4092 } else { 1024 }, 0);
    if app {
        server.set_z(bubble, 4090, 0);
        server.set_z(tail, 4091, 0);
    }
    for label in button_text.iter() {
        let item = server.create_item(RenderAssetKey::NIL);
        server.set_z(item, 101, 0);
        let mut state = LabelState::new(*label, 16.0);
        state.color = [255, 255, 255, 255];
        server.set_text(item, &state);
        button_labels.push(item);
    }
    let tip_label = tip_background.map(|background| {
        let label = server.create_item(RenderAssetKey::NIL);
        server.set_z(label, 4097, 0);
        server.set_visible(background, false);
        server.set_visible(label, false);
        label
    });
    let tips = std::array::from_fn::<_, { PET_BUTTONS.len() }, _>(|index| {
        let cjk = TIPS_CJK[index];
        let message = if dialogue_font.as_ref().is_some_and(|font| {
            cjk.chars()
                .all(|ch| ch == ' ' || font.glyph_index(ch).is_some())
        }) {
            cjk
        } else {
            TIPS_ASCII[index]
        };
        let advance = dialogue_font
            .as_ref()
            .map_or(message.len() as f32 * 16.0, |font| {
                message
                    .chars()
                    .map(|ch| {
                        font.glyph_index(ch)
                            .and_then(|id| font.advance(id, TIP_FONT_SIZE).ok())
                            .unwrap_or(TIP_FONT_SIZE)
                    })
                    .sum()
            });
        (
            message,
            advance.ceil() + 16.0,
            message.chars().filter(|&ch| ch != ' ').count() as u64,
        )
    });
    let mut dialogue = DialogueBubble::default();
    let mut shown_dialogue = None;
    let progress_path = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|home| std::path::PathBuf::from(home).join(".config"))
        })
        .unwrap_or_else(|| std::path::PathBuf::from("."))
        .join("nes-youzipet")
        .join("progress.json");
    let mut brain = crate::brain::Brain::load(&progress_path);
    let mut progress = crate::brain::ProgressAutosave::new(&brain);
    let mut last_idle_chat = Instant::now();

    let title = if app {
        c"YouZiPet Linux"
    } else if static_pose {
        c"NES YouZiPet Still Reference"
    } else if legs.is_some() {
        c"NES YouZiPet Leg Motion Preview"
    } else if shoulders.is_some() {
        c"NES YouZiPet Arm Motion Preview"
    } else if head_hair.is_some() {
        c"NES YouZiPet Hair Motion Preview"
    } else if pivot.is_some() {
        c"NES YouZiPet Motion Preview"
    } else if using_local {
        c"NES YouZiPet Static Preview"
    } else {
        c"NES Desktop Pet Prototype"
    };
    let window = Rc::new(ArgbWindow::open(title, window_width, H)?);
    window.set_min_size(window_width as u16, H as u16)?;
    window.listen_for_exposure();
    let tray_enabled = app && std::env::var_os("YOUZIPET_TRAY_PIPE").is_some();
    let tray_flag = |name| tray_enabled && std::env::var_os(name).is_some_and(|v| v == "1");
    if tray_flag("YOUZIPET_START_BORDERLESS") {
        window.set_decorated(false)?;
    }
    let mut always_on_top = tray_flag("YOUZIPET_START_TOPMOST").then_some(true);
    let mut show_bubble = !tray_flag("YOUZIPET_HIDE_BUBBLE");
    for item in [bubble, tail, text] {
        server.set_visible(item, false);
    }
    if app {
        window.place_initial_bottom_right(40)?;
    }
    window.show();
    if always_on_top == Some(true) {
        window.set_always_on_top(true)?;
    }
    let mut surface = SurfaceTarget::new_x11(consumer.ctx(), Rc::clone(&window))?;
    startup_phase("window+surface");
    let mut clock = AnimationClock {
        anchor: Instant::now(),
        elapsed: Duration::ZERO,
        paused: false,
        slow: tray_flag("YOUZIPET_SLOW_ANIMATION"),
    };
    let mut no_blink = tray_flag("YOUZIPET_NO_BLINK");
    let mut no_sway = tray_flag("YOUZIPET_NO_SWAY");
    let mut mirror = tray_flag("YOUZIPET_MIRROR");
    let mut power_saver = tray_flag("YOUZIPET_POWER_SAVER");
    let mut next_frame = Instant::now();
    let mut repaint = true;
    let mut button_tip = ButtonTip::default();
    let mut shown_tip = None;
    let mut tip_pointer = None;
    let mut commands = Vec::new();
    let mut index: u64 = 0;
    let mut presented = false;
    let mut gesture = PointerGesture::default();
    let mut lift_position = (0.0f32, 0.0f32);
    let mut lift_bank = LiftBank::default();
    let mut selected_motion = MotionSelection::default();
    let mut mood_until = None::<Instant>;
    let mut face_capture = None::<crate::face_capture::FaceCapture>;
    let mut face_tracker = crate::tracker_process::TrackerProcess::default();
    let mut tracker_poll_at = None::<Instant>;
    let mut last_face_update = Instant::now();
    let mut expressions = Expressions::default();
    let mut closed_eye_state = ClosedEyeState::default();
    let mut auto_blink = AutoBlink::new(0x9e37_79b9);
    let mut idle_blink_active = false;
    let mut has_idle_blink_sheet = local_layers.iter().any(|layer| layer.7 == 13);
    let mut expression_alphas: Vec<u8> = local_layers
        .iter()
        .map(|layer| ExpressionLook::default().alpha(layer.7, false))
        .collect();
    let mut squash_started = None::<(Instant, f32)>;
    let mut hearts = Hearts(Vec::new());
    let mut wardrobe_child = None::<WarmWardrobe>;
    let mut closing_wardrobes = Vec::<WarmWardrobe>::new();
    let reload_marker = std::env::var_os("YOUZIPET_RELOAD_MARKER").map(std::path::PathBuf::from);
    let mut warm_wardrobe = None::<WarmWardrobe>;
    let mut prewarm_at = None::<Instant>;
    let prewarm_enabled = app && std::env::var_os("YOUZIPET_NO_WARDROBE_PREWARM").is_none();
    let wardrobe_stamp = |event: &str| {
        if perf {
            let ns = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            eprintln!("YouZiPet perf: wardrobe {event} ns={ns}");
        }
    };
    let mut outfit_pending_present = false;
    let mut prepared_handoff = None::<WardrobeHandoff>;
    let mut reload_requested = false;
    let mut reload_job = None::<std::thread::JoinHandle<Result<PreparedOutfit, String>>>;
    let appearance_path = saved_appearance_path();
    let mut active_layer_generation = 1u32;
    let checkout = std::env::var_os("YOUZIPET_CHECKOUT").map(std::path::PathBuf::from);
    let launcher = std::env::var_os("YOUZIPET_LAUNCHER").map(std::path::PathBuf::from);
    let debug_drag = std::env::var_os("YOUZIPET_DEBUG_DRAG").is_some();
    let control = if tray_enabled {
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            use std::io::BufRead;
            for command in std::io::stdin().lock().lines().map_while(Result::ok) {
                if tx.send(command).is_err() {
                    break;
                }
            }
        });
        Some(rx)
    } else {
        None
    };
    let mut hidden = false;
    'frames: while !window.poll_close_requested() {
        let now = Instant::now();
        if let Err(error) = progress.poll(&brain, &progress_path, now) {
            eprintln!("cannot save pet progress (will retry): {error}");
        }
        if tracker_poll_at.is_some_and(|at| now >= at) {
            tracker_poll_at = match face_tracker.poll_exit() {
                Ok(None) => Some(now + Duration::from_millis(250)),
                Ok(Some(status)) => {
                    eprintln!("OpenSeeFace helper exited ({status}); still listening on UDP 7901");
                    dialogue.say("面捕助手已退出，仍在监听 UDP 7901", now);
                    repaint = true;
                    None
                }
                Err(error) => {
                    eprintln!("cannot check OpenSeeFace helper: {error}");
                    None
                }
            };
        }
        closing_wardrobes.retain_mut(|child| matches!(child.0.try_wait(), Ok(None)));
        if let Some(marker) = reload_marker.as_ref().filter(|path| path.exists()) {
            // Claim first so a second atomic save cannot be deleted with this one.
            let claimed = marker.with_file_name(format!(".reload-{}", std::process::id()));
            if std::fs::rename(marker, &claimed).is_ok() {
                wardrobe_stamp("received");
                reload_requested = true;
                let completed = wardrobe_child.as_ref().is_some_and(|child| {
                    std::fs::read(&claimed)
                        .is_ok_and(|msg| wardrobe_completed(&msg, child.1.as_deref()))
                });
                if let Err(error) = std::fs::remove_file(&claimed) {
                    eprintln!("cannot consume outfit refresh marker: {error}");
                }
                if completed {
                    // GTK has destroyed the window and published the final bundle.
                    // Python shutdown can overlap rendering; retain ownership until exit.
                    let mut child = wardrobe_child.take().unwrap();
                    prepared_handoff = child.1.take().map(WardrobeHandoff);
                    closing_wardrobes.push(child);
                    if !hidden {
                        window.show();
                    }
                    repaint = true;
                    if prewarm_enabled {
                        prewarm_at = Some(Instant::now() + Duration::from_millis(750));
                    }
                }
            }
        }
        if let Some(control) = &control {
            loop {
                match control.try_recv() {
                    Ok(command) => match command.as_str() {
                        "hide" if !hidden => {
                            repaint |= gesture.cancel(&mut brain);
                            tip_pointer = None;
                            window.set_cursor(WindowCursor::Default);
                            window.hide();
                            hidden = true;
                        }
                        "show" if hidden => {
                            hidden = false;
                            repaint = true;
                            if wardrobe_child.is_none() {
                                window.show();
                            }
                            if let Some(enabled) = always_on_top {
                                window.set_always_on_top(enabled)?;
                            }
                        }
                        "topmost" | "normal-stack" => {
                            let enabled = command == "topmost";
                            always_on_top = Some(enabled);
                            if !hidden {
                                window.set_always_on_top(enabled)?;
                            }
                        }
                        "click-through" | "interactive" => {
                            if let Err(error) = window.set_click_through(command == "click-through")
                            {
                                eprintln!("Cannot change pointer input: {error}");
                            } else if command == "click-through" {
                                repaint |= gesture.cancel(&mut brain);
                                tip_pointer = None;
                                window.set_cursor(WindowCursor::Default);
                            }
                        }
                        "borderless" => window.set_decorated(false)?,
                        "decorated" => window.set_decorated(true)?,
                        "show-bubble" | "hide-bubble" => {
                            show_bubble = command == "show-bubble";
                        }
                        "no-blink" | "blink" => {
                            no_blink = command == "no-blink";
                            repaint = true;
                        }
                        "no-sway" | "sway" => {
                            no_sway = command == "no-sway";
                            repaint = true;
                        }
                        "mirror" | "normal-facing" => {
                            mirror = command == "mirror";
                            repaint = true;
                        }
                        "pause-animation" | "resume-animation" => {
                            clock.change(Instant::now(), command == "pause-animation", clock.slow);
                            repaint = true;
                        }
                        "slow-animation" | "normal-speed" => {
                            clock.change(Instant::now(), clock.paused, command == "slow-animation");
                        }
                        "power-saver" | "normal-power" => {
                            power_saver = command == "power-saver";
                            next_frame = Instant::now();
                        }
                        "quit" => break 'frames,
                        _ => {}
                    },
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => break 'frames,
                }
            }
        }
        if wardrobe_child.is_none()
            && reload_job.is_none()
            && !reload_requested
            && prewarm_at.is_some_and(|at| Instant::now() >= at)
        {
            prewarm_at = None;
            if let (Some(checkout), Some(launcher)) = (&checkout, &launcher) {
                warm_wardrobe = launch_wardrobe(
                    checkout,
                    launcher,
                    true,
                    directory.as_deref(),
                    trial_appearance.as_deref(),
                )
                .ok();
            }
        }
        // Reap failed prewarms instead of leaving a zombie until the next click.
        if warm_wardrobe
            .as_mut()
            .is_some_and(|worker| !matches!(worker.0.try_wait(), Ok(None)))
        {
            warm_wardrobe = None;
        }
        if let Some(child) = wardrobe_child.as_mut() {
            match child.0.try_wait() {
                Ok(None) => {}
                Ok(Some(status)) => {
                    if status.success() {
                        prepared_handoff = child.1.take().map(WardrobeHandoff);
                    }
                    wardrobe_child = None;
                    if !hidden {
                        window.show();
                    }
                    repaint = true;
                    if status.success() {
                        if prewarm_enabled {
                            prewarm_at = Some(Instant::now() + Duration::from_millis(750));
                        }
                    } else {
                        eprintln!("wardrobe closed with status {status}");
                    }
                }
                Err(error) => {
                    eprintln!("cannot check wardrobe process: {error}");
                    wardrobe_child = None;
                    if !hidden {
                        window.show();
                    }
                    repaint = true;
                }
            }
        }
        if reload_requested && wardrobe_child.is_none() && reload_job.is_none() {
            reload_requested = false;
            wardrobe_stamp("loading");
            let (checkout, launcher) = (checkout.clone(), launcher.clone());
            let handoff = prepared_handoff.take();
            reload_job = Some(std::thread::spawn(move || {
                let start = Instant::now();
                if let Some(handoff) = handoff {
                    if let Some(outfit) =
                        read_prepared_wardrobe(&handoff.0, &saved_appearance_path(), W, H)
                    {
                        if perf {
                            eprintln!(
                                "YouZiPet perf: prepared wardrobe bundle {:.2} ms",
                                start.elapsed().as_secs_f64() * 1000.0
                            );
                        }
                        return Ok(outfit);
                    }
                }
                let prepared = prepare_outfit(checkout, launcher, W, H);
                if perf {
                    eprintln!(
                        "YouZiPet perf: outfit prepare {:.2} ms",
                        start.elapsed().as_secs_f64() * 1000.0
                    );
                }
                prepared
            }));
        }
        if wardrobe_child.is_none() && reload_job.as_ref().is_some_and(|job| job.is_finished()) {
            let prepared = reload_job
                .take()
                .unwrap()
                .join()
                .unwrap_or_else(|_| Err("outfit preparation worker panicked".to_owned()));
            // If another save arrived mid-prepare, do not briefly display stale results.
            if !reload_requested && wardrobe_child.is_none() {
                match prepared {
                    Ok(prepared) => 'stage: {
                        // A save can replace appearance.json before its marker becomes visible.
                        match prepared.is_current(&appearance_path) {
                            Ok(true) => {}
                            Ok(false) => {
                                reload_requested = true;
                                break 'stage;
                            }
                            Err(error) => {
                                eprintln!(
                                    "cannot verify new outfit; keeping current appearance: {error}"
                                );
                                break 'stage;
                            }
                        }
                        let bundle = &prepared.bundle;
                        let next_generation = if active_layer_generation == 1 { 2 } else { 1 };
                        let mut staged = Vec::with_capacity(bundle.layers.len());
                        let upload_start = Instant::now();
                        let look = expressions.look(upload_start);
                        let has_sheet = bundle.layers.iter().any(|layer| layer.role == 13);
                        let stage_result = (|| -> Result<(), BackendError> {
                            for (page_index, page) in bundle.pages.iter().enumerate() {
                                consumer.register_texture(
                                    RenderAssetKey::from_parts(
                                        32 + page_index as u32,
                                        next_generation,
                                    ),
                                    page.width,
                                    page.height,
                                    &page.rgba,
                                )?;
                            }
                            for (rank, layer) in bundle.layers.iter().enumerate() {
                                let key =
                                    RenderAssetKey::from_parts(32 + layer.texture, next_generation);
                                let item = server.create_item(key);
                                server.set_z(item, 1 + rank as i32, 0);
                                server.set_uv(item, layer.uv);
                                look.set_layer_visibility(&mut server, item, layer.role, has_sheet);
                                staged.push((
                                    item,
                                    layer.x,
                                    layer.y,
                                    layer.w as f32,
                                    layer.h as f32,
                                    layer.eye,
                                    layer.bone,
                                    layer.role,
                                ));
                            }
                            Ok(())
                        })();
                        if perf {
                            eprintln!(
                                "YouZiPet perf: outfit upload {:.2} ms ({} layers)",
                                upload_start.elapsed().as_secs_f64() * 1000.0,
                                staged.len()
                            );
                        }
                        if let Err(error) = stage_result {
                            for &(item, ..) in &staged {
                                server.destroy_item(item);
                            }
                            eprintln!(
                                "cannot upload new outfit; keeping current appearance: {error}"
                            );
                        } else {
                            match prepared.is_current(&appearance_path) {
                                Ok(true) => {}
                                state => {
                                    for &(item, ..) in &staged {
                                        server.destroy_item(item);
                                    }
                                    match state {
                                        Ok(false) => reload_requested = true,
                                        Err(error) => eprintln!("cannot verify staged outfit; keeping current appearance: {error}"),
                                        Ok(true) => unreachable!(),
                                    }
                                    break 'stage;
                                }
                            }
                            let old_layers = std::mem::replace(&mut local_layers, staged);
                            for &(item, ..) in &old_layers {
                                server.destroy_item(item);
                            }
                            rig_scale = bundle.rig_scale;
                            pivot = bundle.pivot;
                            heart_anchor = bundle.heart_anchor;
                            interaction_bounds = bundle.interaction_bounds;
                            head_hair = bundle.head_hair;
                            shoulders = bundle.shoulders;
                            legs = bundle.legs;
                            expression_alphas = bundle
                                .layers
                                .iter()
                                .map(|layer| look.alpha(layer.role, has_sheet))
                                .collect();
                            has_idle_blink_sheet = has_sheet;
                            active_layer_generation = next_generation;
                            using_local = true;
                            if trial_appearance.take().is_some() && warm_wardrobe.take().is_some() {
                                prewarm_at = Some(now + Duration::from_millis(750));
                            }
                            outfit_pending_present = perf;
                            eprintln!("wardrobe outfit refreshed in the running pet process");
                        }
                    }
                    Err(error) => {
                        eprintln!("cannot prepare new outfit; keeping current appearance: {error}");
                    }
                }
                repaint = true;
            }
        }
        repaint |= window.poll_exposed();
        // Sample capture even with the window unmapped; rendering can sleep,
        // but queued datagrams would otherwise appear fresh on the next show.
        let now = Instant::now();
        let face_delta = now.saturating_duration_since(last_face_update);
        last_face_update = now;
        let live_pose = face_capture
            .as_mut()
            .and_then(|capture| capture.update(now, face_delta));
        let live = live_pose.unwrap_or_default();
        let eyelid_amount = if let Some(pose) = live_pose {
            expressions.update_face(pose, now, face_delta);
            let old_sheet = closed_eye_state.sheet;
            closed_eye_state.update(pose.blink_left, pose.blink_right, face_delta, now);
            if closed_eye_state.sheet != old_sheet {
                expressions.capture_sheet(closed_eye_state.sheet, now);
            }
            closed_eye_state.update_glint(live.head_x, live.head_y, face_delta);
            closed_eye_state.eyelid
        } else {
            // A dropped stream stops renewing overrides, unlike explicitly disabling capture.
            closed_eye_state.release_live();
            0.0
        };
        if hidden || wardrobe_child.is_some() {
            while window.poll_pointer_event().is_some() {}
            tip_pointer = None;
            button_tip.hover(None, now);
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        let (w, h) = window.client_size()?;
        if surface.size() != (w, h) {
            surface.reconfigure(w, h)?;
            repaint = true;
        }
        let ox = (w as f32 - W as f32) * 0.5;
        let oy = if app {
            app_character_y(h)
        } else {
            (h as f32 - H as f32) * 0.5
        };
        let previous_blink_active = idle_blink_active;
        let previous_blink_start = auto_blink.blink_started;
        let blink_age = auto_blink.age(
            clock.time(now).as_secs_f64(),
            live_pose.is_none() && !static_pose && !no_blink,
        );
        if blink_age.is_some() && auto_blink.blink_started != previous_blink_start {
            expressions.eyes = Some((Eyes::IdleBlink, now + Duration::from_millis(140)));
        } else if blink_age.is_none() && expressions.look(now).0 == Eyes::IdleBlink {
            expressions.eyes = None;
        }
        idle_blink_active = blink_age.is_some() && expressions.look(now).0 == Eyes::IdleBlink;
        repaint |= previous_blink_active != idle_blink_active;
        if now.duration_since(last_idle_chat) >= Duration::from_secs(22) {
            let entropy = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos() as u64;
            let roll = entropy ^ index.wrapping_mul(0x9e3779b97f4a7c15);
            if let Some(line) = brain.maybe_idle_chat(roll) {
                dialogue.say(line, now);
                repaint = true;
            }
            last_idle_chat = now;
        }
        if mood_until.is_some_and(|until| now >= until) {
            brain.set_idle();
            mood_until = None;
        }
        let dance_phase = selected_motion.phase(now);
        let dance_index = selected_motion.index;
        let still_pose = selected_motion.still;
        let dancing = dance_phase.is_some();
        let t = clock.time(now).as_secs_f64();
        let previous_lift_weight = lift_bank.weight;
        if gesture.dragging() || lift_bank.weight > 0.0 {
            lift_bank.step(
                t as f32,
                lift_position.0,
                lift_position.1,
                320.0,
                gesture.dragging(),
            );
        }
        let lift = lift_bank.angles_deg();
        let lift_weight = lift_bank.weight;
        // Present the final unweighted pose before entering event-driven idle.
        repaint |= previous_lift_weight > 0.0 && lift_weight == 0.0;
        let idle_pose = pose_is_idle(
            still_pose || static_pose || ((clock.paused || no_sway) && !dancing),
            face_capture.is_some(),
            gesture.dragging(),
            lift_weight,
        );
        let squash = squash_started.and_then(|(start, strength)| {
            squash_pose(now.duration_since(start).as_secs_f32(), strength)
        });
        if squash.is_none() && squash_started.take().is_some() {
            // Even in a frozen pose, present the unscaled frame after the effect ends.
            repaint = true;
        }
        let interaction_active = gesture.active() || squash.is_some() || !hearts.0.is_empty();
        let animated =
            !idle_pose || interaction_active || (idle_blink_active && !has_idle_blink_sheet);
        let draw_due = frame_due(now, next_frame, repaint, animated);
        let motion_t = if dancing {
            dance_phase.unwrap_or_default()
        } else if static_pose || no_sway || still_pose {
            0.0
        } else {
            t as f32
        };
        let dance = if dancing {
            Some(crate::motion::sample(
                crate::motion::MOTIONS[dance_index],
                motion_t,
            ))
        } else if !still_pose && !static_pose && !no_sway {
            Some(crate::motion::sample("breath", motion_t))
        } else {
            None
        };
        let dance = select_base_pose(live_pose, dance)
            .map(|pose| scale_motion_translation(pose, rig_scale));
        let bob = dance.map_or_else(
            || {
                if still_pose {
                    0.0
                } else {
                    (motion_t * 3.0).sin() * 3.0
                }
            },
            |pose| pose.hop,
        );
        let identity = Affine2::IDENTITY;
        let root = pivot.map_or(identity, |p| {
            root_pose(
                p,
                dance.map_or_else(
                    || {
                        if still_pose {
                            0.0
                        } else {
                            (motion_t * 1.8).sin() * 0.055
                        }
                    },
                    |pose| pose.root.to_radians(),
                ) + lift[0].to_radians(),
            )
        });
        let (head, hair) = head_hair.map_or((identity, identity), |(hp, fp)| {
            let pet_tilt = gesture.tilt();
            let lift_head = -lift[0] * 0.7;
            let head_sway = dance.map_or_else(
                || {
                    if still_pose {
                        0.0
                    } else {
                        (motion_t * 2.0).sin() * 0.042
                    }
                },
                |pose| pose.head.to_radians(),
            ) + pet_tilt
                + lift_head.to_radians();
            let hair_sway = dance.map_or_else(
                || {
                    if still_pose {
                        0.0
                    } else {
                        (motion_t * 2.0).sin() * -0.03
                    }
                },
                |pose| pose.hair.to_radians(),
            ) - lift[0].to_radians() * 0.25;
            (root_pose(hp, head_sway), root_pose(fp, hair_sway))
        });
        let tail_motion = pivot.map_or(identity, |p| {
            let tail_angle =
                dance.map_or(0.0, |pose| pose.hair.to_radians()) - lift[0].to_radians() * 0.25;
            tail_pose(root, p, tail_angle * 2.0)
        });
        let arm_motion = dance.map_or_else(
            || {
                if still_pose {
                    [0.0, 0.0]
                } else {
                    let swing = (motion_t * 3.1).sin() * 0.12;
                    [swing, -swing]
                }
            },
            |pose| pose.arms.map(f32::to_radians),
        );
        // Use the same signed final pose for rendering and clothing depth.
        let posed_arms = [
            posed_arm_degrees(arm_motion[0].to_degrees(), 6.0, lift_weight, lift[1]),
            posed_arm_degrees(arm_motion[1].to_degrees(), -6.0, lift_weight, lift[2]),
        ];
        let arms = shoulders.map_or([identity; 2], |[left, right]| {
            [
                root_pose(left, posed_arms[0].to_radians()),
                root_pose(right, posed_arms[1].to_radians()),
            ]
        });
        let upper = layer_poses(root, head, hair, arms);
        let leg_motion = dance.map_or_else(
            || {
                if still_pose {
                    [0.0, 0.0]
                } else {
                    let stride = (motion_t * if dancing { 0.5 } else { 3.1 }).sin();
                    [-0.09 * stride, 0.09 * stride]
                }
            },
            |pose| pose.legs.map(f32::to_radians),
        );
        let knee_motion = dance.map_or_else(
            || {
                if still_pose {
                    [0.0, 0.0]
                } else {
                    let stride = (motion_t * if dancing { 0.5 } else { 3.1 }).sin();
                    [0.12 * stride.max(0.0), 0.12 * (-stride).max(0.0)]
                }
            },
            |pose| pose.knees.map(f32::to_radians),
        );
        let leg = legs.map_or([root; 4], |[lh, lk, rh, rk]| {
            let left_hip = leg_motion[0];
            let right_hip = leg_motion[1];
            let left_knee = knee_motion[0];
            let right_knee = knee_motion[1];
            let left_hip =
                left_hip + ((2.0 - left_hip.to_degrees()) * lift_weight + lift[3]).to_radians();
            let right_hip =
                right_hip + ((-2.0 - right_hip.to_degrees()) * lift_weight + lift[4]).to_radians();
            let left_knee = left_knee + (3.0 * lift_weight + lift[5] - lift[3] * 0.45).to_radians();
            let right_knee =
                right_knee + (-3.0 * lift_weight + lift[6] - lift[4] * 0.45).to_radians();
            let [left, left_lower] = leg_poses(root, lh, lk, left_hip, left_knee);
            let [right, right_lower] = leg_poses(root, rh, rk, right_hip, right_knee);
            [left, left_lower, right, right_lower]
        });
        let arm_up = arm_is_up(posed_arms);
        let [body_pose, face_pose, locks, arm_l, arm_r] = upper;
        let [leg_l, lower_l, leg_r, lower_r] = leg;
        let poses = [
            body_pose,
            face_pose,
            locks,
            arm_l,
            arm_r,
            leg_l,
            lower_l,
            leg_r,
            lower_r,
            tail_motion,
        ];
        let (dance_x, dance_scale) = dance.map_or((0.0, [1.0, 1.0]), |pose| (pose.x, pose.scale));
        let heart_canvas = character_transform(ox, oy, W as f32, mirror);
        let rest_inverse = heart_canvas.inverse().expect("rest canvas is invertible");
        let squash = squash.unwrap_or((1.0, 1.0));
        let character =
            character_transform(ox + dance_x, oy + bob, W as f32, mirror).mul(&stage_scale(
                pivot,
                rig_scale,
                [dance_scale[0] * squash.0, dance_scale[1] * squash.1],
            ));
        let inverse_character = character
            .inverse()
            .expect("character transform is invertible");
        let inverse = poses.map(|m| m.inverse().expect("rig transforms are rotations"));
        let eye_scale = if live_pose.is_some() {
            eye_vertical_scale(eyelid_amount)
        } else if has_idle_blink_sheet {
            1.0
        } else {
            blink_age
                .filter(|_| idle_blink_active)
                .map_or(1.0, AutoBlink::fallback_scale)
        };
        let eye_open = if live_pose.is_some() {
            eye_openness(eyelid_amount)
        } else {
            1.0
        };
        let eye_glint = if live_pose.is_some() {
            closed_eye_state.glint_amount(now, t, eye_open)
        } else {
            0.0
        };
        let eye_layer_pose_for =
            |x: f32, y: f32, w: f32, h: f32, eye: bool, bone: usize, role: u8| {
                if eye && bone == 1 && matches!(role, 0 | 1 | 12) {
                    let glint = if role == 12 { eye_glint } else { 0.0 };
                    let follow_x = if live_pose.is_some() {
                        (live.head_x * 13.0 * eye_open - 3.0 * glint) * rig_scale
                    } else {
                        0.0
                    };
                    let scale_x = if role == 12 { 1.0 + 0.18 * glint } else { 1.0 };
                    let scale_y = eye_scale * if role == 12 { 1.0 - 1.08 * glint } else { 1.0 };
                    eye_layer_pose(&root, &head, x, y, w, h, follow_x, scale_x, scale_y)
                } else {
                    poses[bone].mul(&sprite_rect(x, y, w, h))
                }
            };
        let hit_at = |press_point: Vec2| {
            if let Some(bounds) = interaction_bounds {
                let point = rest_inverse.apply(press_point);
                bounds.hit(point)
            } else {
                let point = inverse_character.apply(press_point);
                let head_hit = if using_local {
                    local_layers.iter().any(|&(_, lx, ly, w, h, _, bone, _)| {
                        if bone != 1 {
                            return false;
                        }
                        let Vec2 { x, y } = inverse[bone].apply(point);
                        (lx..lx + w).contains(&x) && (ly..ly + h).contains(&y)
                    })
                } else {
                    ellipse(point.x, point.y, 144.0, 126.0, 57.0, 50.0) <= 0.0
                };
                let hit = if using_local {
                    local_layers
                        .iter()
                        .any(|&(_, lx, ly, layer_w, layer_h, eye, bone, role)| {
                            let pose =
                                eye_layer_pose_for(lx, ly, layer_w, layer_h, eye, bone, role);
                            let local = character
                                .mul(&pose)
                                .inverse()
                                .expect("eye layer transforms are invertible")
                                .apply(press_point);
                            (0.0..16.0).contains(&local.x) && (0.0..16.0).contains(&local.y)
                        })
                } else {
                    ellipse(point.x, point.y, 144.0, 144.0, 73.0, 62.0) <= 0.0
                };
                (hit, head_hit)
            }
        };
        let hover_cursor = |x: i32, y: i32| {
            let point = Vec2::new(x as f32, y as f32);
            let in_window =
                (0.0..w as f32).contains(&point.x) && (0.0..h as f32).contains(&point.y);
            let (hit, head_hit) = hit_at(point);
            if in_window
                && (hit
                    || head_hit
                    || pet_button_at(point.x, point.y, w as f32, h as f32).is_some())
            {
                WindowCursor::Hand
            } else {
                WindowCursor::Default
            }
        };
        let mut pose_invalidated = false;
        while let Some(event) = window.poll_pointer_event() {
            match event {
                PointerEvent::Leave => {
                    window.set_cursor(WindowCursor::Default);
                    tip_pointer = None;
                    button_tip.hover(None, now);
                }
                PointerEvent::Enter { x, y } => {
                    tip_pointer = Some((x, y));
                    button_tip.hover(
                        app.then(|| pet_button_at(x as f32, y as f32, w as f32, h as f32))
                            .flatten(),
                        now,
                    );
                    let cursor = match gesture {
                        PointerGesture::Drag(_) => WindowCursor::Move,
                        PointerGesture::Pet(_) => WindowCursor::Hand,
                        PointerGesture::Idle => hover_cursor(x, y),
                    };
                    window.set_cursor(cursor);
                }
                PointerEvent::Press(press) => {
                    tip_pointer = None;
                    button_tip.hover(None, now);
                    // A new left press cannot belong to the previous held gesture.
                    if gesture.cancel(&mut brain) {
                        pose_invalidated = true;
                    }
                    window.set_cursor(hover_cursor(press.x, press.y));
                    let roll = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .unwrap_or_default()
                        .as_nanos() as u64
                        ^ index;
                    if let Some(button) =
                        pet_button_at(press.x as f32, press.y as f32, w as f32, h as f32)
                    {
                        selected_motion.on_button(button, now);
                        match button {
                            0 => {
                                dialogue.say(crate::brain::Brain::on_dress(roll), now);
                                if let (Some(checkout), Some(launcher)) = (&checkout, &launcher) {
                                    use std::io::Write;
                                    prewarm_at = None;
                                    let prepared = warm_wardrobe.take().filter(|worker| {
                                        worker.0.stdin.as_ref().is_some_and(|mut pipe| {
                                            pipe.write_all(b"show\n").is_ok()
                                        })
                                    });
                                    match prepared.map_or_else(
                                        || {
                                            launch_wardrobe(
                                                checkout,
                                                launcher,
                                                false,
                                                directory.as_deref(),
                                                trial_appearance.as_deref(),
                                            )
                                        },
                                        Ok,
                                    ) {
                                        Ok(child) => {
                                            wardrobe_child = Some(child);
                                            last_idle_chat = now;
                                            window.set_cursor(WindowCursor::Default);
                                            window.hide();
                                            break;
                                        }
                                        Err(error) => {
                                            dialogue.say("换装窗口启动失败", now);
                                            eprintln!("cannot launch wardrobe: {error}");
                                        }
                                    }
                                } else {
                                    dialogue.say("换装路径未配置", now);
                                    eprintln!(
                                        "wardrobe requires YOUZIPET_CHECKOUT and YOUZIPET_LAUNCHER"
                                    );
                                }
                            }
                            1 => {
                                let until = now + Duration::from_millis(1600);
                                mood_until = Some(until);
                                expressions.react(ExpressionLook(Eyes::Smile, Mouth::Open), until);
                                clock.change(now, false, clock.slow);
                                dialogue.say(brain.on_feed(roll), now);
                                squash_started = Some((now, 0.7));
                                hearts.spawn(now, heart_origin(heart_canvas, heart_anchor, roll));
                            }
                            2 => {
                                mood_until = None;
                                clock.change(now, false, clock.slow);
                                dialogue.say(brain.on_dance(), now);
                            }
                            3 => {
                                mood_until = None;
                                brain.set_idle();
                                clock.change(now, true, clock.slow);
                            }
                            4 => {
                                mood_until = None;
                                if face_capture.take().is_some() {
                                    tracker_poll_at = None;
                                    face_tracker.stop();
                                    expressions = Expressions::default();
                                    closed_eye_state = ClosedEyeState::default();
                                    dialogue.say("面捕已关闭", now);
                                } else {
                                    match crate::face_capture::FaceCapture::bind() {
                                        Ok(capture) => {
                                            face_capture = Some(capture);
                                            let mut message = "等待面捕 UDP 7901";
                                            if let Some(program) =
                                                std::env::var_os("YOUZIPET_OPENSEEFACE")
                                            {
                                                match face_tracker.start(&program) {
                                                    Ok(()) => {
                                                        tracker_poll_at =
                                                            Some(now + Duration::from_millis(250));
                                                    }
                                                    Err(error) => {
                                                        message =
                                                            "面捕助手启动失败，仍在监听 UDP 7901";
                                                        eprintln!("cannot start YOUZIPET_OPENSEEFACE: {error}");
                                                    }
                                                }
                                            }
                                            clock.change(now, false, clock.slow);
                                            dialogue.say(message, now);
                                        }
                                        Err(error) => {
                                            dialogue.say("面捕端口 7901 不可用", now);
                                            eprintln!("cannot bind OpenSeeFace UDP 7901: {error}");
                                        }
                                    }
                                }
                            }
                            5 => break 'frames,
                            _ => unreachable!(),
                        }
                        last_idle_chat = now;
                        repaint = true;
                        continue;
                    }
                    let press_point = Vec2::new(press.x as f32, press.y as f32);
                    let (hit, head_hit) = hit_at(press_point);
                    if head_hit {
                        mood_until = None;
                        clock.change(now, false, clock.slow);
                        gesture = PointerGesture::Pet(HeadPet::begin(press_point.x));
                        window.set_cursor(WindowCursor::Hand);
                        last_idle_chat = now;
                        repaint = true;
                        continue;
                    }
                    if hit {
                        mood_until = None;
                        brain.mood = crate::brain::Mood::Dragging;
                        clock.change(now, false, clock.slow);
                        lift_position = (press.root_x as f32, press.root_y as f32);
                        let origin = window.move_origin(press)?;
                        gesture = PointerGesture::Drag(WindowDrag {
                            root: (press.root_x, press.root_y),
                            origin,
                        });
                        window.set_cursor(WindowCursor::Move);
                        last_idle_chat = now;
                        repaint = true;
                    }
                    if debug_drag {
                        eprintln!("drag press at ({}, {}): hit={hit}", press.x, press.y);
                    }
                }
                PointerEvent::Motion {
                    x,
                    y,
                    root_x,
                    root_y,
                    state,
                    ..
                } => {
                    if state & BUTTON1_STATE_MASK == 0 && gesture.cancel(&mut brain) {
                        pose_invalidated = true;
                    }
                    if let PointerGesture::Drag(drag) = &gesture {
                        lift_position = (root_x as f32, root_y as f32);
                        window.move_to(
                            drag.origin.0 + root_x - drag.root.0,
                            drag.origin.1 + root_y - drag.root.1,
                        );
                        repaint = true;
                    } else if let PointerGesture::Pet(pet) = &mut gesture {
                        let center_x =
                            interaction_bounds.map_or(144.0, InteractionBounds::head_center_x);
                        let window_center_x = heart_canvas.apply(Vec2::new(center_x, 0.0)).x;
                        if pet.motion(x as f32, window_center_x, mirror) {
                            let roll = SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_nanos() as u64
                                ^ index;
                            let until = now + Duration::from_millis(2500);
                            mood_until = Some(until);
                            expressions.react(ExpressionLook(Eyes::Smile, Mouth::Open), until);
                            dialogue.say(brain.on_pat(roll), now);
                            hearts.spawn(now, heart_origin(heart_canvas, heart_anchor, roll));
                        }
                        repaint = true;
                    } else {
                        tip_pointer = Some((x, y));
                        button_tip.hover(
                            app.then(|| pet_button_at(x as f32, y as f32, w as f32, h as f32))
                                .flatten(),
                            now,
                        );
                        window.set_cursor(hover_cursor(x, y));
                    }
                }
                PointerEvent::Release { x, y, .. } if gesture.active() => {
                    window.set_cursor(hover_cursor(x, y));
                    pose_invalidated = true;
                    match std::mem::take(&mut gesture) {
                        PointerGesture::Idle => unreachable!("active gesture was checked"),
                        PointerGesture::Pet(pet) => match pet.release() {
                            HeadPetRelease::Click => {
                                let roll = SystemTime::now()
                                    .duration_since(UNIX_EPOCH)
                                    .unwrap_or_default()
                                    .as_nanos() as u64
                                    ^ index;
                                mood_until = Some(now + Duration::from_millis(1600));
                                expressions.react(
                                    ExpressionLook(Eyes::Smile, Mouth::Open),
                                    now + Duration::from_millis(1400),
                                );
                                dialogue.say(brain.on_pat(roll), now);
                                squash_started = Some((now, 0.5));
                            }
                            HeadPetRelease::Satisfied => {
                                dialogue.say("呼噜呼噜……好舒服", now);
                                squash_started = Some((now, 0.35));
                            }
                            HeadPetRelease::More => {
                                dialogue.say("再摸一会儿嘛", now);
                                squash_started = Some((now, 0.35));
                            }
                        },
                        PointerGesture::Drag(_) => {
                            clock.change(now, false, clock.slow);
                            expressions.react(
                                ExpressionLook(Eyes::Wow, Mouth::Wow),
                                now + Duration::from_secs(1),
                            );
                            squash_started = Some((now, 0.9));
                            let roll = SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .unwrap_or_default()
                                .as_nanos() as u64
                                ^ index;
                            if let Some(line) = brain.on_drop(roll) {
                                dialogue.say(line, now);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if pose_invalidated || wardrobe_child.is_some() {
            // Recompute pose before presenting a released gesture, including frozen poses.
            repaint = true;
            continue;
        }
        let look = expressions.look(now);
        let mut expression_changed = false;
        for (layer_index, &(item, _, _, _, _, _, _, role)) in local_layers.iter().enumerate() {
            if matches!(role, 1..=7 | 13) {
                let alpha = look.alpha(role, has_idle_blink_sheet);
                if expression_alphas[layer_index] != alpha {
                    expression_alphas[layer_index] =
                        look.set_layer_visibility(&mut server, item, role, has_idle_blink_sheet);
                    repaint = true;
                    expression_changed = true;
                }
            }
        }
        if perf && expression_changed {
            eprintln!(
                "YouZiPet perf: expression {look:?}, {} visible outfit layers",
                expression_alphas
                    .iter()
                    .filter(|&&alpha| alpha != 0)
                    .count()
            );
        }
        let visible_dialogue = dialogue.visible(now, show_bubble, app).map(|line| {
            if app && dialogue_font.is_none() && !line.is_ascii() {
                "..."
            } else {
                line
            }
        });
        if visible_dialogue != shown_dialogue {
            for item in [bubble, tail, text] {
                server.set_visible(item, visible_dialogue.is_some());
            }
            if let Some(line) = visible_dialogue {
                server.set_text(text, &LabelState::new(line, 10.0));
            }
            shown_dialogue = visible_dialogue;
            repaint = true;
        }
        let candidate = if app && !gesture.active() {
            tip_pointer.and_then(|(x, y)| pet_button_at(x as f32, y as f32, w as f32, h as f32))
        } else {
            None
        };
        button_tip.hover(candidate, now);
        let visible_tip = button_tip.visible(now);
        if visible_tip != shown_tip {
            if let (Some(background), Some(label)) = (tip_background, tip_label) {
                for item in [background, label] {
                    server.set_visible(item, visible_tip.is_some());
                }
                if let Some(index) = visible_tip {
                    let (message, _, _) = tips[index];
                    let mut label_state = LabelState::new(message, TIP_FONT_SIZE);
                    label_state.color = [255, 255, 255, 255];
                    server.set_text(label, &label_state);
                }
            }
            shown_tip = visible_tip;
            repaint = true;
        }
        if !draw_due && !repaint {
            std::thread::sleep(Duration::from_millis(if animated { 8 } else { 32 }));
            continue;
        }
        next_frame = now + Duration::from_millis(if power_saver { 67 } else { 16 });
        if let Some(line) = visible_dialogue {
            let [width, height] = DIALOGUE_SIZE;
            let (x, y, label_x, label_y) = if app {
                let anchor = interaction_bounds.map_or(Vec2::new(144.0, 76.0), |bounds| {
                    Vec2::new(bounds.head_center_x(), bounds.head[1])
                });
                let (x, y) = dialogue_position(heart_canvas.apply(anchor), w as f32);
                let advance = dialogue_font.as_ref().map_or_else(
                    || line.chars().count() as f32 * 16.0,
                    |font| {
                        line.chars()
                            .map(|ch| {
                                font.advance(
                                    font.glyph_index(ch)
                                        .unwrap_or(nes_render_wgpu::ttf::TtfFont::NOTDEF),
                                    10.0,
                                )
                                .unwrap_or(0.0)
                            })
                            .sum()
                    },
                );
                (x, y, x + (width - advance).max(0.0) * 0.5, y + 14.0)
            } else {
                (ox + 52.0, oy + 5.0, ox + 69.0, oy + 22.0)
            };
            server.set_transform(bubble, sprite_rect(x, y, width, height));
            server.set_transform(tail, sprite_rect(x + 82.0, y + 43.0, 20.0, 12.0));
            server.set_transform(text, Affine2::translation(label_x, label_y));
        }
        if !using_local {
            server.set_transform(
                shadow,
                character_transform(ox, oy, W as f32, mirror)
                    .mul(&sprite_rect(73.0, 197.0, 142.0, 24.0)),
            );
            for (item, x, y, w, h) in [
                (leaf, 110.0, 52.0, 68.0, 48.0),
                (body, 68.0, 79.0, 152.0, 130.0),
                (face, 84.0, 111.0, 120.0, 68.0),
            ] {
                server.set_transform(item, character.mul(&sprite_rect(x, y, w, h)));
            }
        }
        for (index, (&button, &label)) in button_items.iter().zip(&button_labels).enumerate() {
            let (x, y) = pet_button_position(index, app, w as f32, h as f32);
            let (x, y) = if app { (x, y) } else { (ox + x, oy + y) };
            server.set_transform(
                button,
                sprite_rect(x, y, PET_BUTTON_WIDTH, PET_BUTTON_HEIGHT),
            );
            server.set_transform(
                label,
                Affine2::translation(
                    x + (PET_BUTTON_WIDTH - 16.0) * 0.5,
                    y + (PET_BUTTON_HEIGHT - 16.0) * 0.5,
                ),
            );
        }
        if let (Some(index), Some(background), Some(label)) =
            (visible_tip, tip_background, tip_label)
        {
            let (_, width, _) = tips[index];
            let (x, y) = tip_position(index, width, w as f32, h as f32);
            server.set_transform(background, sprite_rect(x, y, width, TIP_HEIGHT));
            server.set_transform(label, Affine2::translation(x + 8.0, y + 6.0));
        }
        hearts
            .0
            .retain(|(start, _)| now.duration_since(*start) < Duration::from_millis(1100));
        for (slot, &heart) in heart_items.iter().enumerate() {
            if let Some((start, origin)) = hearts.0.get(slot).copied() {
                let age = now.duration_since(start).as_secs_f32() / 1.1;
                let (rise, alpha) = heart_motion(age);
                server.set_visible(heart, true);
                server.set_tint(heart, [255, 255, 255, alpha]);
                server.set_transform(heart, sprite_rect(origin.x, origin.y - rise, 16.0, 16.0));
            } else {
                server.set_visible(heart, false);
            }
        }
        for (rank, &(item, x, y, layer_w, layer_h, eye, bone, role)) in
            local_layers.iter().enumerate()
        {
            // Inactive expressions keep their last transform while hidden. A visibility
            // change forces this frame, so a revealed layer receives the current pose
            // below before the full snapshot is submitted.
            if expression_alphas[rank] == 0 {
                continue;
            }
            if arm_up {
                let z = match role {
                    8 => Some(3800),
                    9 => Some(3801),
                    10 => Some(3802),
                    11 => Some(3000),
                    _ => None,
                };
                if let Some(z) = z {
                    server.set_z(item, z, 0);
                }
            } else if (8..=11).contains(&role) {
                server.set_z(item, 1 + rank as i32, 0);
            }
            let posed = eye_layer_pose_for(x, y, layer_w, layer_h, eye, bone, role);
            server.set_transform(item, character.mul(&posed));
        }
        let visible_character_layers = if using_local {
            expression_alphas
                .iter()
                .filter(|&&alpha| alpha != 0)
                .count()
        } else {
            4
        };
        let dialogue_glyphs = visible_dialogue.map_or(0, |line| {
            line.chars()
                .filter(|&ch| {
                    ch != ' '
                        && dialogue_font
                            .as_ref()
                            .map_or(('!'..='~').contains(&ch), |font| {
                                font.glyph_index(ch).is_some()
                            })
                })
                .count() as u64
        });
        let size = Vec2::new(w as f32, h as f32);
        let mut camera = Camera2DState::new(size);
        camera.transform = Affine2::translation(size.x / 2.0, size.y / 2.0);
        server.set_camera(&camera);
        commands.clear();
        let profile_frame = (perf
            && (index % 60 == 0 || outfit_pending_present || reload_job.is_some()))
        .then(Instant::now);
        server.submit_into(&FrameInfo::new(index, 0.016, t, size), &mut commands);
        let profile_submit = profile_frame.map(|start| start.elapsed());
        let rendered = consumer.consume_to_surface(&commands, &surface);
        if let (Some(start), Some(submit)) = (profile_frame, profile_submit) {
            eprintln!(
                "YouZiPet perf: frame {index}: snapshot {:.2} ms, surface {:.2} ms ({} commands)",
                submit.as_secs_f64() * 1000.0,
                (start.elapsed() - submit).as_secs_f64() * 1000.0,
                commands.len()
            );
        }
        match rendered {
            Ok(stats)
                if stats.driver_errors == 0
                    && stats.from_registry as usize
                        == visible_character_layers
                            + button_count
                            + hearts.0.len()
                            + usize::from(visible_tip.is_some())
                            + if visible_dialogue.is_some() { 2 } else { 0 }
                    && stats.glyphs
                        == button_labels.len() as u64
                            + dialogue_glyphs
                            + visible_tip.map_or(0, |index| tips[index].2) =>
            {
                repaint = false;
                if outfit_pending_present {
                    wardrobe_stamp("presented");
                    outfit_pending_present = false;
                }
                if !presented {
                    eprintln!(
                        "NES pet presented: {} sprite layers and {} glyphs (X11 window {:#x})",
                        stats.from_registry,
                        stats.glyphs,
                        window.xid()
                    );
                    if let Some(started) = startup_started {
                        eprintln!(
                            "YouZiPet perf: startup run-to-first-present {:.2} ms",
                            started.elapsed().as_secs_f64() * 1000.0
                        );
                    }
                    presented = true;
                    if prewarm_enabled {
                        prewarm_at = Some(Instant::now() + Duration::from_millis(250));
                    }
                }
            }
            Ok(stats) => return Err(format!("unexpected pet frame: {stats:?}").into()),
            Err(BackendError::Timeout(_)) => repaint = true,
            Err(err) => return Err(err.into()),
        }
        index += 1;
        std::thread::sleep(Duration::from_millis(4));
    }
    if perf {
        eprintln!("YouZiPet perf: exit submitted frames {index}");
    }
    if let Err(error) = progress.flush(&brain, &progress_path) {
        eprintln!("cannot save pet progress before exit: {error}");
    }
    Ok(())
}
