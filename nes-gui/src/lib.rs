//! NES-owned GUI host services.
//!
//! The host composes backend implementations without exposing their concrete
//! framework types. Backends are registered bottom-to-top; input is offered to
//! the topmost layer first, while render output is emitted bottom-to-top.

use nes_gui_api::{GuiBackend, GuiContext, GuiError, GuiInput, GuiInputResponse, GuiRenderOutput};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct GuiLayerId(u64);

impl GuiLayerId {
    pub const fn get(self) -> u64 {
        self.0
    }
}

struct Layer {
    id: GuiLayerId,
    backend: Box<dyn GuiBackend>,
}

pub struct GuiManager {
    context: GuiContext,
    layers: Vec<Layer>,
    next_id: u64,
    initialized: bool,
}

impl GuiManager {
    pub fn new(context: GuiContext) -> Self {
        Self {
            context: context.normalized_for_host(),
            layers: Vec::new(),
            next_id: 1,
            initialized: false,
        }
    }

    pub fn add_backend<B: GuiBackend + 'static>(
        &mut self,
        backend: B,
    ) -> Result<GuiLayerId, GuiError> {
        let id = GuiLayerId(self.next_id);
        let next_id = self
            .next_id
            .checked_add(1)
            .ok_or(GuiError::LayerIdExhausted)?;
        let mut layer = Layer {
            id,
            backend: Box::new(backend),
        };
        if self.initialized {
            if let Err(error) = layer.backend.initialize(&self.context) {
                let _ = layer.backend.shutdown();
                return Err(error);
            }
        }
        self.layers.push(layer);
        self.next_id = next_id;
        Ok(id)
    }

    pub fn remove_backend(&mut self, id: GuiLayerId) -> Result<bool, GuiError> {
        let Some(index) = self.layers.iter().position(|layer| layer.id == id) else {
            return Ok(false);
        };
        let mut layer = self.layers.remove(index);
        if self.initialized {
            layer.backend.shutdown()?;
        }
        Ok(true)
    }

    pub fn initialize(&mut self) -> Result<(), GuiError> {
        if self.initialized {
            return Err(GuiError::AlreadyInitialized);
        }
        for (initialized, layer) in self.layers.iter_mut().enumerate() {
            if let Err(error) = layer.backend.initialize(&self.context) {
                let _ = layer.backend.shutdown();
                for previous in self.layers[..initialized].iter_mut().rev() {
                    let _ = previous.backend.shutdown();
                }
                return Err(error);
            }
        }
        self.initialized = true;
        Ok(())
    }

    pub fn handle_input(&mut self, input: &GuiInput) -> Result<GuiInputResponse, GuiError> {
        self.require_initialized()?;
        if !input.is_valid() {
            return Ok(GuiInputResponse::NONE);
        }
        let mut combined = GuiInputResponse::NONE;
        for layer in self.layers.iter_mut().rev() {
            let response = layer.backend.handle_input(input)?;
            combined = combined.merge(response);
            if response.consumes(input) {
                return Ok(combined);
            }
        }
        Ok(combined)
    }

    pub fn frame(&mut self, delta_seconds: f32) -> Result<GuiRenderOutput, GuiError> {
        self.require_initialized()?;
        let delta_seconds = if delta_seconds.is_finite() {
            delta_seconds.max(0.0)
        } else {
            0.0
        };
        self.context.next_frame(delta_seconds);
        for layer in &mut self.layers {
            layer.backend.update(&self.context, delta_seconds)?;
        }

        let mut output = GuiRenderOutput::default();
        for layer in &mut self.layers {
            let layer_output = layer.backend.prepare_render(&self.context)?;
            if !layer_output.is_valid() {
                return Err(GuiError::BackendFailure);
            }
            output.request_redraw |= layer_output.request_redraw;
            if layer_output.cursor.is_some() {
                output.cursor = layer_output.cursor;
            }
            // Adopt the first drawing layer's allocation, not its cursor/redraw state.
            if output.primitives.is_empty() {
                output.primitives = layer_output.primitives;
            } else {
                output.primitives.extend(layer_output.primitives);
            }
        }
        Ok(output)
    }

    pub fn shutdown(&mut self) -> Result<(), GuiError> {
        self.require_initialized()?;
        let mut first_error = None;
        for layer in self.layers.iter_mut().rev() {
            if let Err(error) = layer.backend.shutdown() {
                if first_error.is_none() {
                    first_error = Some(error);
                }
            }
        }
        self.initialized = false;
        first_error.map_or(Ok(()), Err)
    }

    pub fn update_window_metrics(&mut self, viewport: nes_gui_api::Rect, dpi_scale: f32) {
        self.context.update_window_metrics(viewport, dpi_scale);
    }

    pub fn context(&self) -> &GuiContext {
        &self.context
    }
    pub fn layer_count(&self) -> usize {
        self.layers.len()
    }
    pub fn is_initialized(&self) -> bool {
        self.initialized
    }

    fn require_initialized(&self) -> Result<(), GuiError> {
        if self.initialized {
            Ok(())
        } else {
            Err(GuiError::NotInitialized)
        }
    }
}

impl Drop for GuiManager {
    fn drop(&mut self) {
        if self.initialized {
            for layer in self.layers.iter_mut().rev() {
                let _ = layer.backend.shutdown();
            }
            self.initialized = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nes_gui_api::{Color, GuiPrimitive, Rect, Vec2, WindowId};
    use std::cell::RefCell;
    use std::rc::Rc;

    struct Probe {
        name: &'static str,
        consume: bool,
        response: Option<GuiInputResponse>,
        calls: Rc<RefCell<Vec<&'static str>>>,
        fail_initialize: bool,
        fail_shutdown: bool,
        invalid_render: bool,
        prepared: Option<GuiRenderOutput>,
    }
    impl Probe {
        fn new(name: &'static str, consume: bool, calls: Rc<RefCell<Vec<&'static str>>>) -> Self {
            Self {
                name,
                consume,
                response: None,
                calls,
                fail_initialize: false,
                fail_shutdown: false,
                invalid_render: false,
                prepared: None,
            }
        }

        fn failing_initialize(mut self) -> Self {
            self.fail_initialize = true;
            self
        }

        fn with_response(mut self, response: GuiInputResponse) -> Self {
            self.response = Some(response);
            self
        }

        fn failing_shutdown(mut self) -> Self {
            self.fail_shutdown = true;
            self
        }

        fn invalid_render(mut self) -> Self {
            self.invalid_render = true;
            self
        }
    }
    impl GuiBackend for Probe {
        fn initialize(&mut self, _: &GuiContext) -> Result<(), GuiError> {
            self.calls.borrow_mut().push("init");
            if self.fail_initialize {
                return Err(GuiError::BackendFailure);
            }
            Ok(())
        }
        fn handle_input(&mut self, _: &GuiInput) -> Result<GuiInputResponse, GuiError> {
            self.calls.borrow_mut().push(self.name);
            Ok(self.response.unwrap_or_else(|| {
                if self.consume {
                    GuiInputResponse::NONE.consumed_pointer()
                } else {
                    GuiInputResponse::NONE
                }
            }))
        }
        fn update(&mut self, _: &GuiContext, _: f32) -> Result<(), GuiError> {
            self.calls.borrow_mut().push("update");
            Ok(())
        }
        fn prepare_render(&mut self, _: &GuiContext) -> Result<GuiRenderOutput, GuiError> {
            self.calls.borrow_mut().push("prepare");
            if let Some(output) = self.prepared.take() {
                return Ok(output);
            }
            Ok(GuiRenderOutput {
                primitives: if self.invalid_render {
                    vec![GuiPrimitive::ClipPop]
                } else {
                    vec![GuiPrimitive::Rect {
                        bounds: Rect::new(0.0, 0.0, 1.0, 1.0),
                        color: Color::WHITE,
                        radius: 0.0,
                    }]
                },
                cursor: Some(Vec2 { x: 1.0, y: 2.0 }),
                request_redraw: false,
            })
        }
        fn shutdown(&mut self) -> Result<(), GuiError> {
            self.calls.borrow_mut().push("shutdown");
            if self.fail_shutdown {
                return Err(GuiError::BackendFailure);
            }
            Ok(())
        }
    }

    fn manager() -> GuiManager {
        GuiManager::new(GuiContext::new(
            WindowId(9),
            Rect::new(0.0, 0.0, 100.0, 100.0),
            1.0,
        ))
    }

    #[test]
    fn initialization_failure_shuts_down_failed_and_previous_layers() {
        let mut manager = manager();
        let calls = Rc::new(RefCell::new(Vec::new()));
        manager
            .add_backend(Probe::new("bottom", false, Rc::clone(&calls)))
            .unwrap();
        manager
            .add_backend(Probe::new("top", false, Rc::clone(&calls)).failing_initialize())
            .unwrap();
        assert_eq!(manager.initialize(), Err(GuiError::BackendFailure));
        assert!(!manager.is_initialized());
        assert_eq!(&*calls.borrow(), &["init", "init", "shutdown", "shutdown"]);
    }

    #[test]
    fn manager_ignores_invalid_pointer_input_before_backend_dispatch() {
        let mut manager = manager();
        let calls = Rc::new(RefCell::new(Vec::new()));
        manager
            .add_backend(Probe::new("backend", false, Rc::clone(&calls)))
            .unwrap();
        manager.initialize().unwrap();
        calls.borrow_mut().clear();

        let response = manager
            .handle_input(&GuiInput::PointerMoved {
                position: Vec2 {
                    x: f32::NAN,
                    y: 1.0,
                },
            })
            .unwrap();

        assert_eq!(response, GuiInputResponse::NONE);
        assert!(calls.borrow().is_empty());

        let response = manager
            .handle_input(&GuiInput::Scroll {
                delta: Vec2 {
                    x: f32::NEG_INFINITY,
                    y: 0.0,
                },
            })
            .unwrap();
        assert_eq!(response, GuiInputResponse::NONE);
        assert!(calls.borrow().is_empty());

        manager
            .handle_input(&GuiInput::PointerMoved {
                position: Vec2 { x: 1.0, y: 1.0 },
            })
            .unwrap();
        assert_eq!(&*calls.borrow(), &["backend"]);
    }

    #[test]
    fn input_routes_topmost_first_and_stops_when_consumed() {
        let mut manager = manager();
        let calls = Rc::new(RefCell::new(Vec::new()));
        manager
            .add_backend(Probe::new("bottom", false, Rc::clone(&calls)))
            .unwrap();
        manager
            .add_backend(Probe::new("top", true, Rc::clone(&calls)))
            .unwrap();
        manager.initialize().unwrap();
        calls.borrow_mut().clear();
        let response = manager
            .handle_input(&GuiInput::PointerMoved {
                position: Vec2::default(),
            })
            .unwrap();
        assert!(response.consumed_pointer);
        assert_eq!(&*calls.borrow(), &["top"]);
    }

    #[test]
    fn input_merges_non_consuming_response_before_consuming_layer() {
        let mut manager = manager();
        let calls = Rc::new(RefCell::new(Vec::new()));
        manager
            .add_backend(Probe::new("bottom", true, Rc::clone(&calls)))
            .unwrap();
        manager
            .add_backend(
                Probe::new("top", false, Rc::clone(&calls))
                    .with_response(GuiInputResponse::NONE.text_input().redraw()),
            )
            .unwrap();
        manager.initialize().unwrap();
        calls.borrow_mut().clear();
        let response = manager
            .handle_input(&GuiInput::PointerMoved {
                position: Vec2::default(),
            })
            .unwrap();
        assert!(response.consumed_pointer);
        assert!(response.wants_text_input);
        assert!(response.request_redraw);
        assert_eq!(&*calls.borrow(), &["top", "bottom"]);
    }

    #[test]
    fn input_consumption_is_scoped_to_event_category() {
        let mut manager = manager();
        let calls = Rc::new(RefCell::new(Vec::new()));
        manager
            .add_backend(Probe::new("bottom", false, Rc::clone(&calls)))
            .unwrap();
        manager
            .add_backend(
                Probe::new("top", false, Rc::clone(&calls))
                    .with_response(GuiInputResponse::NONE.consumed_keyboard()),
            )
            .unwrap();
        manager.initialize().unwrap();

        calls.borrow_mut().clear();
        let pointer_response = manager
            .handle_input(&GuiInput::PointerMoved {
                position: Vec2::default(),
            })
            .unwrap();
        assert!(pointer_response.consumed_keyboard);
        assert_eq!(&*calls.borrow(), &["top", "bottom"]);

        calls.borrow_mut().clear();
        manager
            .handle_input(&GuiInput::Keyboard {
                key: nes_gui_api::KeyCode::Enter,
                pressed: true,
            })
            .unwrap();
        assert_eq!(&*calls.borrow(), &["top"]);
    }

    #[test]
    fn non_finite_frame_delta_does_not_poison_manager_context() {
        let mut manager = manager();
        manager.initialize().unwrap();
        manager.frame(f32::NAN).unwrap();
        manager.frame(f32::INFINITY).unwrap();
        assert_eq!(manager.context().frame_index, 2);
        assert_eq!(manager.context().time_seconds, 0.0);
    }

    #[test]
    fn shutdown_attempts_all_layers_and_is_terminal_after_error() {
        let mut manager = manager();
        let calls = Rc::new(RefCell::new(Vec::new()));
        manager
            .add_backend(Probe::new("bottom", false, Rc::clone(&calls)).failing_shutdown())
            .unwrap();
        manager
            .add_backend(Probe::new("top", false, Rc::clone(&calls)))
            .unwrap();
        manager.initialize().unwrap();
        calls.borrow_mut().clear();
        assert_eq!(manager.shutdown(), Err(GuiError::BackendFailure));
        assert!(!manager.is_initialized());
        assert_eq!(&*calls.borrow(), &["shutdown", "shutdown"]);
        assert_eq!(manager.shutdown(), Err(GuiError::NotInitialized));
    }

    #[test]
    fn removing_backend_with_shutdown_error_does_not_retry_shutdown() {
        let mut manager = manager();
        let calls = Rc::new(RefCell::new(Vec::new()));
        let id = manager
            .add_backend(Probe::new("bad", false, Rc::clone(&calls)).failing_shutdown())
            .unwrap();
        manager.initialize().unwrap();
        calls.borrow_mut().clear();
        assert_eq!(manager.remove_backend(id), Err(GuiError::BackendFailure));
        assert_eq!(manager.layer_count(), 0);
        assert!(manager.is_initialized());
        assert_eq!(&*calls.borrow(), &["shutdown"]);
        manager.shutdown().unwrap();
        assert_eq!(&*calls.borrow(), &["shutdown"]);
    }

    #[test]
    fn manager_repairs_invalid_initial_context_before_initialize() {
        let mut context = GuiContext::new(WindowId(7), Rect::new(0.0, 0.0, -1.0, 5.0), f32::NAN);
        context.time_seconds = f32::INFINITY;
        context.frame_index = 9;
        let mut gui = GuiManager::new(context);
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
    fn manager_updates_metrics_without_accepting_invalid_dpi() {
        let mut manager = manager();
        manager.update_window_metrics(Rect::new(2.0, 3.0, 40.0, 50.0), 2.0);
        assert_eq!(manager.context().viewport, Rect::new(2.0, 3.0, 40.0, 50.0));
        assert_eq!(manager.context().dpi_scale, 2.0);
        manager.update_window_metrics(Rect::default(), f32::INFINITY);
        assert_eq!(manager.context().dpi_scale, 2.0);
    }

    #[test]
    fn frame_reuses_first_nonempty_buffer_without_losing_lower_layer_requests() {
        let mut manager = manager();
        let calls = Rc::new(RefCell::new(Vec::new()));
        let mut lower = Probe::new("lower", false, Rc::clone(&calls));
        lower.prepared = Some(GuiRenderOutput {
            request_redraw: true,
            cursor: Some(Vec2::default()),
            ..Default::default()
        });
        let mut upper = Probe::new("upper", false, calls);
        let primitives = vec![
            GuiPrimitive::ClipPush(Rect::new(0.0, 0.0, 1.0, 1.0)),
            GuiPrimitive::ClipPop,
        ];
        let buffer = primitives.as_ptr();
        upper.prepared = Some(GuiRenderOutput {
            primitives,
            ..Default::default()
        });
        manager.add_backend(lower).unwrap();
        manager.add_backend(upper).unwrap();
        manager.initialize().unwrap();
        let output = manager.frame(0.016).unwrap();
        assert!(output.request_redraw);
        assert_eq!(output.cursor, Some(Vec2::default()));
        assert_eq!(output.primitives.as_ptr(), buffer);
    }

    #[test]
    fn frame_merges_layers_in_render_order() {
        let mut manager = manager();
        let calls = Rc::new(RefCell::new(Vec::new()));
        manager
            .add_backend(Probe::new("bottom", false, Rc::clone(&calls)))
            .unwrap();
        manager
            .add_backend(Probe::new("top", false, Rc::clone(&calls)))
            .unwrap();
        manager.initialize().unwrap();
        let output = manager.frame(0.25).unwrap();
        assert_eq!(output.primitives.len(), 2);
        assert_eq!(manager.context().frame_index, 1);
        assert!((manager.context().time_seconds - 0.25).abs() < f32::EPSILON);
    }

    #[test]
    fn frame_updates_every_layer_before_preparing_render_output() {
        let mut manager = manager();
        let calls = Rc::new(RefCell::new(Vec::new()));
        manager
            .add_backend(Probe::new("bottom", false, Rc::clone(&calls)))
            .unwrap();
        manager
            .add_backend(Probe::new("top", false, Rc::clone(&calls)))
            .unwrap();
        manager.initialize().unwrap();
        calls.borrow_mut().clear();

        manager.frame(0.016).unwrap();
        assert_eq!(
            &*calls.borrow(),
            &["update", "update", "prepare", "prepare"]
        );
    }

    #[test]
    fn frame_rejects_invalid_backend_render_output() {
        let mut manager = manager();
        let calls = Rc::new(RefCell::new(Vec::new()));
        manager
            .add_backend(Probe::new("bad", false, calls).invalid_render())
            .unwrap();
        manager.initialize().unwrap();
        assert_eq!(manager.frame(0.01), Err(GuiError::BackendFailure));
    }

    #[test]
    fn failed_dynamic_add_preserves_last_available_layer_id() {
        let mut manager = manager();
        let calls = Rc::new(RefCell::new(Vec::new()));
        manager
            .add_backend(Probe::new("base", false, Rc::clone(&calls)))
            .unwrap();
        manager.initialize().unwrap();
        manager.next_id = u64::MAX - 1;
        calls.borrow_mut().clear();
        assert_eq!(
            manager
                .add_backend(Probe::new("failed", false, Rc::clone(&calls)).failing_initialize()),
            Err(GuiError::BackendFailure)
        );
        assert_eq!(&*calls.borrow(), &["init", "shutdown"]);
        assert_eq!(manager.frame(0.0).unwrap().primitives.len(), 1);
        let id = manager
            .add_backend(Probe::new("retry", false, Rc::clone(&calls)))
            .unwrap();
        assert_eq!(id.get(), u64::MAX - 1);
        calls.borrow_mut().clear();
        assert_eq!(
            manager.add_backend(Probe::new("extra", false, Rc::clone(&calls))),
            Err(GuiError::LayerIdExhausted)
        );
        assert!(calls.borrow().is_empty());
        assert_eq!(manager.frame(0.0).unwrap().primitives.len(), 2);
    }

    #[test]
    fn add_and_remove_backend_after_initialization_has_lifecycle() {
        let mut manager = manager();
        manager.initialize().unwrap();
        let calls = Rc::new(RefCell::new(Vec::new()));
        let id = manager
            .add_backend(Probe::new("late", false, calls))
            .unwrap();
        assert_eq!(manager.layer_count(), 1);
        assert!(manager.remove_backend(id).unwrap());
        assert_eq!(manager.layer_count(), 0);
        manager.shutdown().unwrap();
    }
}
