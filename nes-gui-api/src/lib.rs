//! Backend-neutral GUI boundary for NES.
//!
//! This crate owns the lifecycle and data contracts only. It deliberately does
//! not depend on egui, Slint, RmlUi, GPUI, or a window implementation.

use std::fmt;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vec2 {
    pub x: f32,
    pub y: f32,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
    pub fn is_valid(self) -> bool {
        self.x.is_finite()
            && self.y.is_finite()
            && self.width.is_finite()
            && self.height.is_finite()
            && self.width >= 0.0
            && self.height >= 0.0
            && (self.x + self.width).is_finite()
            && (self.y + self.height).is_finite()
    }
    pub fn contains(self, point: Vec2) -> bool {
        self.is_valid()
            && point.x.is_finite()
            && point.y.is_finite()
            && point.x >= self.x
            && point.y >= self.y
            && point.x < self.x + self.width
            && point.y < self.y + self.height
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct WindowId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GuiContext {
    pub window_id: WindowId,
    pub viewport: Rect,
    pub dpi_scale: f32,
    pub frame_index: u64,
    pub time_seconds: f32,
}

impl GuiContext {
    pub const fn new(window_id: WindowId, viewport: Rect, dpi_scale: f32) -> Self {
        Self {
            window_id,
            viewport,
            dpi_scale,
            frame_index: 0,
            time_seconds: 0.0,
        }
    }

    /// Sanitize caller-provided fields before any backend sees the window.
    /// Invalid metrics have no previous value at startup: use an empty viewport and 1x DPI.
    pub fn normalized_for_host(self) -> Self {
        let mut context = Self::new(self.window_id, Rect::default(), 1.0);
        context.update_window_metrics(self.viewport, self.dpi_scale);
        context.frame_index = self.frame_index;
        if self.time_seconds.is_finite() && self.time_seconds >= 0.0 {
            context.time_seconds = self.time_seconds;
        }
        context
    }

    pub fn next_frame(&mut self, delta_seconds: f32) {
        self.frame_index = self.frame_index.saturating_add(1);
        let delta_seconds = if delta_seconds.is_finite() {
            delta_seconds.max(0.0)
        } else {
            0.0
        };
        let next_time = self.time_seconds + delta_seconds;
        self.time_seconds = if next_time.is_finite() {
            next_time
        } else {
            f32::MAX
        };
    }

    /// Updates the logical window metrics without changing the window identity.
    pub fn update_window_metrics(&mut self, viewport: Rect, dpi_scale: f32) {
        if viewport.is_valid() {
            self.viewport = viewport;
        }
        if dpi_scale.is_finite() && dpi_scale > 0.0 {
            self.dpi_scale = dpi_scale;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerButton {
    Primary,
    Secondary,
    Middle,
    Other(u8),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyCode {
    Enter,
    Escape,
    Tab,
    Backspace,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Character(char),
    Other(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum GuiInput {
    PointerMoved {
        position: Vec2,
    },
    PointerButton {
        button: PointerButton,
        pressed: bool,
        position: Vec2,
    },
    Keyboard {
        key: KeyCode,
        pressed: bool,
    },
    TextInput {
        text: String,
    },
    Scroll {
        delta: Vec2,
    },
    FocusChanged {
        focused: bool,
    },
}

impl GuiInput {
    /// Rejects pointer and scroll events containing non-finite coordinates.
    pub fn is_valid(&self) -> bool {
        let finite = |value: Vec2| value.x.is_finite() && value.y.is_finite();
        match self {
            Self::PointerMoved { position } | Self::PointerButton { position, .. } => {
                finite(*position)
            }
            Self::Scroll { delta } => finite(*delta),
            Self::Keyboard { .. } | Self::TextInput { .. } | Self::FocusChanged { .. } => true,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GuiInputResponse {
    pub consumed_pointer: bool,
    pub consumed_keyboard: bool,
    pub wants_text_input: bool,
    pub request_redraw: bool,
}

impl GuiInputResponse {
    /// Only consumption of the current event's category stops propagation.
    pub fn consumes(self, input: &GuiInput) -> bool {
        match input {
            GuiInput::PointerMoved { .. }
            | GuiInput::PointerButton { .. }
            | GuiInput::Scroll { .. } => self.consumed_pointer,
            GuiInput::Keyboard { .. } | GuiInput::TextInput { .. } => self.consumed_keyboard,
            // Focus changes affect both navigation and pointer focus; either category
            // consuming the transition should prevent lower layers from duplicating it.
            GuiInput::FocusChanged { .. } => self.consumed_pointer || self.consumed_keyboard,
        }
    }
    pub const NONE: Self = Self {
        consumed_pointer: false,
        consumed_keyboard: false,
        wants_text_input: false,
        request_redraw: false,
    };
    pub const fn consumed_pointer(self) -> Self {
        Self {
            consumed_pointer: true,
            ..self
        }
    }
    pub const fn consumed_keyboard(self) -> Self {
        Self {
            consumed_keyboard: true,
            ..self
        }
    }
    pub const fn text_input(self) -> Self {
        Self {
            wants_text_input: true,
            ..self
        }
    }
    pub const fn redraw(self) -> Self {
        Self {
            request_redraw: true,
            ..self
        }
    }
    pub fn merge(self, other: Self) -> Self {
        Self {
            consumed_pointer: self.consumed_pointer || other.consumed_pointer,
            consumed_keyboard: self.consumed_keyboard || other.consumed_keyboard,
            wants_text_input: self.wants_text_input || other.wants_text_input,
            request_redraw: self.request_redraw || other.request_redraw,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    pub const WHITE: Self = Self {
        r: 1.0,
        g: 1.0,
        b: 1.0,
        a: 1.0,
    };
    pub const CLEAR: Self = Self {
        r: 0.0,
        g: 0.0,
        b: 0.0,
        a: 0.0,
    };
}

#[derive(Clone, Debug, PartialEq)]
pub enum GuiPrimitive {
    Rect {
        bounds: Rect,
        color: Color,
        radius: f32,
    },
    Text {
        position: Vec2,
        text: String,
        size: f32,
        color: Color,
    },
    ClipPush(Rect),
    ClipPop,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct GuiRenderOutput {
    pub primitives: Vec<GuiPrimitive>,
    pub cursor: Option<Vec2>,
    pub request_redraw: bool,
}

impl GuiRenderOutput {
    /// Checks finite geometry and requires clip commands to be balanced.
    pub fn is_valid(&self) -> bool {
        let valid_color = |color: Color| {
            color.r.is_finite() && color.g.is_finite() && color.b.is_finite() && color.a.is_finite()
        };
        let mut clip_depth = 0usize;
        for primitive in &self.primitives {
            let valid = match primitive {
                GuiPrimitive::Rect {
                    bounds,
                    color,
                    radius,
                } => {
                    bounds.is_valid() && valid_color(*color) && radius.is_finite() && *radius >= 0.0
                }
                GuiPrimitive::Text {
                    position,
                    size,
                    color,
                    ..
                } => {
                    position.x.is_finite()
                        && position.y.is_finite()
                        && size.is_finite()
                        && *size > 0.0
                        && valid_color(*color)
                }
                GuiPrimitive::ClipPush(bounds) => {
                    clip_depth = clip_depth.saturating_add(1);
                    bounds.is_valid()
                }
                GuiPrimitive::ClipPop => {
                    if clip_depth == 0 {
                        false
                    } else {
                        clip_depth -= 1;
                        true
                    }
                }
            };
            if !valid {
                return false;
            }
        }
        clip_depth == 0
            && self
                .cursor
                .map_or(true, |cursor| cursor.x.is_finite() && cursor.y.is_finite())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GuiError {
    NotInitialized,
    AlreadyInitialized,
    BackendFailure,
    LayerIdExhausted,
}

impl fmt::Display for GuiError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "{self:?}")
    }
}

pub trait GuiBackend {
    fn initialize(&mut self, context: &GuiContext) -> Result<(), GuiError>;
    fn handle_input(&mut self, input: &GuiInput) -> Result<GuiInputResponse, GuiError>;
    fn update(&mut self, context: &GuiContext, delta_seconds: f32) -> Result<(), GuiError>;
    fn prepare_render(&mut self, context: &GuiContext) -> Result<GuiRenderOutput, GuiError>;
    fn shutdown(&mut self) -> Result<(), GuiError>;
}

pub struct GuiHost<B: GuiBackend> {
    backend: B,
    context: GuiContext,
    initialized: bool,
}

impl<B: GuiBackend> GuiHost<B> {
    pub fn new(backend: B, context: GuiContext) -> Self {
        Self {
            backend,
            context: context.normalized_for_host(),
            initialized: false,
        }
    }
    pub fn initialize(&mut self) -> Result<(), GuiError> {
        if self.initialized {
            return Err(GuiError::AlreadyInitialized);
        }
        if let Err(error) = self.backend.initialize(&self.context) {
            let _ = self.backend.shutdown();
            return Err(error);
        }
        self.initialized = true;
        Ok(())
    }
    pub fn handle_input(&mut self, input: &GuiInput) -> Result<GuiInputResponse, GuiError> {
        if !self.initialized {
            return Err(GuiError::NotInitialized);
        }
        if !input.is_valid() {
            return Ok(GuiInputResponse::NONE);
        }
        self.backend.handle_input(input)
    }
    pub fn frame(&mut self, delta_seconds: f32) -> Result<GuiRenderOutput, GuiError> {
        if !self.initialized {
            return Err(GuiError::NotInitialized);
        }
        let delta_seconds = if delta_seconds.is_finite() {
            delta_seconds.max(0.0)
        } else {
            0.0
        };
        self.context.next_frame(delta_seconds);
        self.backend.update(&self.context, delta_seconds)?;
        let output = self.backend.prepare_render(&self.context)?;
        if !output.is_valid() {
            return Err(GuiError::BackendFailure);
        }
        Ok(output)
    }
    pub fn shutdown(&mut self) -> Result<(), GuiError> {
        if !self.initialized {
            return Err(GuiError::NotInitialized);
        }
        let result = self.backend.shutdown();
        // Shutdown is terminal for this host, even when the backend reports an
        // error. Drop must not call a possibly partially-destroyed backend twice.
        self.initialized = false;
        result
    }
    pub fn update_window_metrics(&mut self, viewport: Rect, dpi_scale: f32) {
        self.context.update_window_metrics(viewport, dpi_scale);
    }
    pub fn context(&self) -> &GuiContext {
        &self.context
    }
    pub fn backend(&self) -> &B {
        &self.backend
    }
    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }
}

impl<B: GuiBackend> Drop for GuiHost<B> {
    fn drop(&mut self) {
        if self.initialized {
            let _ = self.backend.shutdown();
            self.initialized = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Probe {
        initialized: bool,
        frames: u64,
        inputs: usize,
        shutdowns: usize,
        fail_initialize: bool,
        fail_shutdown: bool,
        invalid_render: bool,
    }
    impl GuiBackend for Probe {
        fn initialize(&mut self, _: &GuiContext) -> Result<(), GuiError> {
            if self.fail_initialize {
                return Err(GuiError::BackendFailure);
            }
            self.initialized = true;
            Ok(())
        }
        fn handle_input(&mut self, input: &GuiInput) -> Result<GuiInputResponse, GuiError> {
            self.inputs += 1;
            Ok(match input {
                GuiInput::TextInput { .. } => {
                    GuiInputResponse::NONE.text_input().consumed_keyboard()
                }
                _ => GuiInputResponse::NONE,
            })
        }
        fn update(&mut self, context: &GuiContext, _: f32) -> Result<(), GuiError> {
            self.frames = context.frame_index;
            Ok(())
        }
        fn prepare_render(&mut self, _: &GuiContext) -> Result<GuiRenderOutput, GuiError> {
            if self.invalid_render {
                Ok(GuiRenderOutput {
                    primitives: vec![GuiPrimitive::ClipPop],
                    ..GuiRenderOutput::default()
                })
            } else {
                Ok(GuiRenderOutput::default())
            }
        }
        fn shutdown(&mut self) -> Result<(), GuiError> {
            self.shutdowns += 1;
            if self.fail_shutdown {
                return Err(GuiError::BackendFailure);
            }
            self.initialized = false;
            Ok(())
        }
    }

    #[test]
    fn invalid_rects_are_rejected_by_geometry_helpers() {
        let valid = Rect::new(0.0, 0.0, 10.0, 20.0);
        assert!(valid.is_valid());
        assert!(valid.contains(Vec2 { x: 5.0, y: 5.0 }));
        assert!(!Rect::new(0.0, 0.0, -1.0, 20.0).is_valid());
        assert!(!Rect::new(f32::MAX, 0.0, f32::MAX, 1.0).is_valid());
        assert!(!Rect::new(0.0, f32::MAX, 1.0, f32::MAX).is_valid());
        assert!(!Rect::new(f32::NAN, 0.0, 10.0, 20.0).is_valid());
        assert!(!valid.contains(Vec2 {
            x: f32::NAN,
            y: 5.0
        }));
    }

    #[test]
    fn input_validation_rejects_non_finite_pointer_and_scroll_data() {
        assert!(!GuiInput::PointerMoved {
            position: Vec2 {
                x: f32::NAN,
                y: 0.0
            }
        }
        .is_valid());
        assert!(!GuiInput::PointerButton {
            button: PointerButton::Primary,
            pressed: true,
            position: Vec2 {
                x: 0.0,
                y: f32::INFINITY
            }
        }
        .is_valid());
        assert!(!GuiInput::Scroll {
            delta: Vec2 {
                x: 0.0,
                y: f32::NEG_INFINITY
            }
        }
        .is_valid());
        assert!(GuiInput::Keyboard {
            key: KeyCode::Enter,
            pressed: true
        }
        .is_valid());
        assert!(GuiInput::TextInput {
            text: String::new()
        }
        .is_valid());
    }

    #[test]
    fn accumulated_frame_time_saturates_instead_of_overflowing() {
        let mut context = GuiContext::new(WindowId(1), Rect::default(), 1.0);
        context.next_frame(f32::MAX);
        context.next_frame(f32::MAX);
        assert_eq!(context.time_seconds, f32::MAX);
        assert!(context.time_seconds.is_finite());
    }

    #[test]
    fn render_output_rejects_invalid_geometry_and_unbalanced_clips() {
        let rect = GuiPrimitive::Rect {
            bounds: Rect::new(0.0, 0.0, 10.0, 10.0),
            color: Color::WHITE,
            radius: 2.0,
        };
        assert!(GuiRenderOutput {
            primitives: vec![
                GuiPrimitive::ClipPush(Rect::default()),
                rect.clone(),
                GuiPrimitive::ClipPop
            ],
            cursor: Some(Vec2 { x: 1.0, y: 2.0 }),
            request_redraw: false,
        }
        .is_valid());
        assert!(!GuiRenderOutput {
            primitives: vec![GuiPrimitive::ClipPop],
            ..GuiRenderOutput::default()
        }
        .is_valid());
        assert!(!GuiRenderOutput {
            primitives: vec![GuiPrimitive::ClipPush(Rect::default())],
            ..GuiRenderOutput::default()
        }
        .is_valid());
        assert!(!GuiRenderOutput {
            primitives: vec![GuiPrimitive::Text {
                position: Vec2::default(),
                text: String::new(),
                size: f32::NAN,
                color: Color::WHITE,
            }],
            ..GuiRenderOutput::default()
        }
        .is_valid());
        assert!(!GuiRenderOutput {
            primitives: vec![GuiPrimitive::Rect {
                bounds: Rect::default(),
                color: Color::WHITE,
                radius: -1.0,
            }],
            ..GuiRenderOutput::default()
        }
        .is_valid());
    }

    #[test]
    fn host_enforces_lifecycle_and_advances_context() {
        let context = GuiContext::new(WindowId(7), Rect::new(0.0, 0.0, 640.0, 480.0), 1.5);
        let mut host = GuiHost::new(Probe::default(), context);
        assert_eq!(host.frame(0.1), Err(GuiError::NotInitialized));
        host.initialize().unwrap();
        assert_eq!(host.initialize(), Err(GuiError::AlreadyInitialized));
        host.frame(0.25).unwrap();
        assert_eq!(host.context().frame_index, 1);
        assert!((host.context().time_seconds - 0.25).abs() < f32::EPSILON);
        host.shutdown().unwrap();
        assert_eq!(host.backend().shutdowns, 1);
    }

    #[test]
    fn input_response_merges_without_losing_consumption() {
        let response = GuiInputResponse::NONE
            .consumed_pointer()
            .merge(GuiInputResponse::NONE.text_input().redraw());
        assert!(response.consumed_pointer && response.wants_text_input && response.request_redraw);
    }

    #[test]
    fn non_finite_frame_delta_does_not_poison_context() {
        let mut context = GuiContext::new(WindowId(1), Rect::default(), 1.0);
        context.next_frame(f32::NAN);
        context.next_frame(f32::INFINITY);
        context.next_frame(f32::NEG_INFINITY);
        context.next_frame(-1.0);
        assert_eq!(context.frame_index, 4);
        assert_eq!(context.time_seconds, 0.0);
        context.next_frame(0.25);
        assert_eq!(context.time_seconds, 0.25);
    }

    #[test]
    fn host_initialization_failure_shuts_down_backend() {
        let mut host = GuiHost::new(
            Probe {
                fail_initialize: true,
                ..Probe::default()
            },
            GuiContext::new(WindowId(2), Rect::default(), 1.0),
        );
        assert_eq!(host.initialize(), Err(GuiError::BackendFailure));
        assert_eq!(host.backend().shutdowns, 1);
        assert_eq!(host.frame(0.1), Err(GuiError::NotInitialized));
    }

    #[test]
    fn host_shutdown_error_is_terminal_and_not_repeated_by_drop() {
        let mut host = GuiHost::new(
            Probe {
                fail_shutdown: true,
                ..Probe::default()
            },
            GuiContext::new(WindowId(4), Rect::default(), 1.0),
        );
        host.initialize().unwrap();
        assert_eq!(host.shutdown(), Err(GuiError::BackendFailure));
        assert_eq!(host.backend().shutdowns, 1);
        assert_eq!(host.shutdown(), Err(GuiError::NotInitialized));
    }

    #[test]
    fn host_repairs_invalid_initial_context_before_initialize() {
        let mut context = GuiContext::new(WindowId(7), Rect::new(0.0, 0.0, -1.0, 5.0), f32::NAN);
        context.time_seconds = -1.0;
        context.frame_index = 9;
        let mut gui = GuiHost::new(Probe::default(), context);
        assert_eq!(gui.context().viewport, Rect::default());
        assert_eq!(gui.context().dpi_scale, 1.0);
        assert_eq!(gui.context().time_seconds, 0.0);
        assert_eq!(gui.context().window_id, WindowId(7));
        assert_eq!(gui.context().frame_index, 9);
        gui.initialize().unwrap();
        gui.frame(0.25).unwrap();
        assert_eq!(gui.context().time_seconds, 0.25);
    }

    #[test]
    fn host_updates_metrics_without_accepting_invalid_dpi() {
        let mut host = GuiHost::new(
            Probe::default(),
            GuiContext::new(WindowId(3), Rect::new(0.0, 0.0, 10.0, 20.0), 1.0),
        );
        host.update_window_metrics(Rect::new(2.0, 3.0, 40.0, 50.0), 2.0);
        assert_eq!(host.context().viewport, Rect::new(2.0, 3.0, 40.0, 50.0));
        assert_eq!(host.context().dpi_scale, 2.0);
        host.update_window_metrics(Rect::default(), f32::NAN);
        assert_eq!(host.context().dpi_scale, 2.0);
        host.update_window_metrics(Rect::default(), 0.0);
        assert_eq!(host.context().dpi_scale, 2.0);
        host.update_window_metrics(Rect::new(0.0, 0.0, -1.0, 10.0), 3.0);
        assert_eq!(host.context().viewport, Rect::default());
        assert_eq!(host.context().dpi_scale, 3.0);
    }

    #[test]
    fn host_rejects_invalid_backend_render_output() {
        let mut host = GuiHost::new(
            Probe {
                invalid_render: true,
                ..Probe::default()
            },
            GuiContext::new(WindowId(6), Rect::default(), 1.0),
        );
        host.initialize().unwrap();
        assert_eq!(host.frame(0.016), Err(GuiError::BackendFailure));
    }

    #[test]
    fn host_ignores_invalid_pointer_input_before_backend_dispatch() {
        let mut host = GuiHost::new(
            Probe::default(),
            GuiContext::new(WindowId(5), Rect::default(), 1.0),
        );
        host.initialize().unwrap();
        let response = host
            .handle_input(&GuiInput::PointerMoved {
                position: Vec2 {
                    x: 0.0,
                    y: f32::NAN,
                },
            })
            .unwrap();
        assert_eq!(response, GuiInputResponse::NONE);
        assert_eq!(host.backend().inputs, 0);

        let response = host
            .handle_input(&GuiInput::Scroll {
                delta: Vec2 {
                    x: 0.0,
                    y: f32::INFINITY,
                },
            })
            .unwrap();
        assert_eq!(response, GuiInputResponse::NONE);
        assert_eq!(host.backend().inputs, 0);

        host.handle_input(&GuiInput::PointerMoved {
            position: Vec2 { x: 1.0, y: 1.0 },
        })
        .unwrap();
        assert_eq!(host.backend().inputs, 1);
    }

    #[test]
    fn text_input_is_consumed_by_backend() {
        let mut host = GuiHost::new(
            Probe::default(),
            GuiContext::new(WindowId(1), Rect::default(), 1.0),
        );
        host.initialize().unwrap();
        let response = host
            .handle_input(&GuiInput::TextInput { text: "猫".into() })
            .unwrap();
        assert!(response.consumed_keyboard && response.wants_text_input);
        assert_eq!(host.backend().inputs, 1);
    }
}
