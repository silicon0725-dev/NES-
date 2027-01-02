//! Shared, dependency-free S20.2/S20.3 stage clamp logic.
//! Kept as a path module so the editor shell and Linux-native logic tests run
//! the exact same implementation without linking the platform-specific runtime.

/// Stage rectangle in world coordinates: (x0, y0, width, height).
pub const STAGE: (f32, f32, f32, f32) = (0.0, 0.0, 768.0, 432.0);
/// Sprite reference cell used by the stage-origin clamp.
pub const STAGE_CELL: f32 = 16.0;
/// Session default: keep gizmo drags inside the stage.
pub const CLAMP_DEFAULT: bool = true;

pub const SLOT_ACCENT_NAME: &str = "accent";
pub const SLOT_DANGER_NAME: &str = "danger";

/// Clamp only gizmo drag landing positions; disabled mode is passthrough.
pub fn clamp_to_stage(pos: (f32, f32), enabled: bool) -> (f32, f32) {
    if !enabled {
        return pos;
    }
    let (x0, y0, w, h) = STAGE;
    (
        pos.0.clamp(x0, x0 + w - STAGE_CELL),
        pos.1.clamp(y0, y0 + h - STAGE_CELL),
    )
}

/// Report only an actual correction, not a point exactly on the boundary.
pub fn stage_clamp_feedback(pos: (f32, f32), enabled: bool) -> ((f32, f32), bool) {
    let landed = clamp_to_stage(pos, enabled);
    (landed, enabled && landed != pos)
}

/// Use danger only for a visible stage border during an active clamped preview.
pub fn stage_border_slot(stage_on: bool, visible: bool, overflow: bool) -> &'static str {
    if stage_on && visible && overflow {
        SLOT_DANGER_NAME
    } else {
        SLOT_ACCENT_NAME
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// T-SB-04: boundary, interior, overshoot, single-axis, disabled, and re-entry.
    #[test]
    fn tsb04_clamp_feedback_only_when_position_is_corrected() {
        let (edge, warn) = stage_clamp_feedback((752.0, 416.0), true);
        assert_eq!(edge, (752.0, 416.0));
        assert!(!warn, "exact clamp boundary is not overshoot");
        assert_eq!(
            stage_clamp_feedback((751.0, 416.0), true),
            ((751.0, 416.0), false)
        );
        assert_eq!(
            stage_clamp_feedback((752.01, 416.0), true),
            ((752.0, 416.0), true)
        );
        assert_eq!(
            stage_clamp_feedback((400.0, 900.0), true),
            ((400.0, 416.0), true)
        );
        assert_eq!(
            stage_clamp_feedback((900.0, 900.0), false),
            ((900.0, 900.0), false)
        );
        // Feedback is per-frame: re-entry immediately clears the warning.
        assert_eq!(
            stage_clamp_feedback((300.0, 200.0), true),
            ((300.0, 200.0), false)
        );
        assert_eq!(stage_border_slot(true, true, true), SLOT_DANGER_NAME);
        assert_eq!(stage_border_slot(true, true, false), SLOT_ACCENT_NAME);
        assert_eq!(stage_border_slot(true, false, true), SLOT_ACCENT_NAME);
        assert_eq!(stage_border_slot(false, true, true), SLOT_ACCENT_NAME);
    }
}
