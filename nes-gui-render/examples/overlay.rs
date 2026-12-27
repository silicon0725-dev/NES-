//! Headless integration example: click a counter over an existing scene.
use nes_gui::GuiManager;
use nes_gui_api::{
    Color, GuiBackend, GuiContext, GuiError, GuiInput, GuiInputResponse, GuiPrimitive,
    GuiRenderOutput, PointerButton, Rect, Vec2, WindowId,
};
use nes_gui_input::InputBridge;
use nes_gui_render::Overlay;
use nes_render_api::{
    input::{InputEvent, MouseButton},
    NullRenderServer, RenderAssetKey, RenderServer,
};

#[derive(Default)]
struct Counter {
    bounds: Rect,
    pressed: bool,
    clicks: u32,
}
impl GuiBackend for Counter {
    fn initialize(&mut self, ctx: &GuiContext) -> Result<(), GuiError> {
        self.update(ctx, 0.)
    }
    fn handle_input(&mut self, input: &GuiInput) -> Result<GuiInputResponse, GuiError> {
        match *input {
            GuiInput::PointerButton {
                button: PointerButton::Primary,
                pressed,
                position,
            } => {
                let inside = self.bounds.contains(position);
                if pressed && inside {
                    self.pressed = true;
                }
                if !self.pressed {
                    return Ok(GuiInputResponse::NONE);
                }
                if !pressed {
                    self.pressed = false;
                    if inside {
                        self.clicks += 1;
                    }
                }
                return Ok(GuiInputResponse::NONE.consumed_pointer().redraw());
            }
            GuiInput::FocusChanged { focused: false } => self.pressed = false,
            _ => {}
        }
        Ok(GuiInputResponse::NONE)
    }
    fn update(&mut self, ctx: &GuiContext, _dt: f32) -> Result<(), GuiError> {
        let s = ctx.dpi_scale;
        self.bounds = Rect::new(ctx.viewport.x, ctx.viewport.y, 96. * s, 32. * s);
        Ok(())
    }
    fn prepare_render(&mut self, ctx: &GuiContext) -> Result<GuiRenderOutput, GuiError> {
        let s = ctx.dpi_scale;
        let position = Vec2 {
            x: self.bounds.x + 6. * s,
            y: self.bounds.y + 6. * s,
        };
        Ok(GuiRenderOutput {
            primitives: vec![
                GuiPrimitive::ClipPush(ctx.viewport),
                GuiPrimitive::Rect {
                    bounds: self.bounds,
                    color: Color {
                        r: 0.1,
                        g: 0.2,
                        b: if self.pressed { 0.8 } else { 0.4 },
                        a: 1.,
                    },
                    radius: 0.,
                },
                GuiPrimitive::Text {
                    position,
                    text: format!("Clicks: {}", self.clicks),
                    size: 14. * s,
                    color: Color::WHITE,
                },
                GuiPrimitive::ClipPop,
            ],
            ..Default::default()
        })
    }
    fn shutdown(&mut self) -> Result<(), GuiError> {
        Ok(())
    }
}

fn main() {
    let viewport = Rect::new(0., 0., 640., 480.);
    let mut gui = GuiManager::new(GuiContext::new(WindowId(1), viewport, 1.));
    let layer = gui.add_backend(Counter::default()).unwrap();
    gui.initialize().unwrap();
    let mut input = InputBridge::default();
    let mut server = NullRenderServer::new();
    let scene = server.create_item(RenderAssetKey::NIL);
    let mut overlay = Overlay::new(&mut server, 100);
    overlay.submit(&gui.frame(0.).unwrap()).unwrap();
    let handles = overlay.server().draw_order();
    assert_eq!(handles.len(), 3);
    assert_eq!(handles[0], scene);
    let label = handles[2];
    assert_eq!(
        overlay.server().label_of(label).unwrap().text.as_ref(),
        "Clicks: 0"
    );
    let mut forwarded = Vec::new();
    // x=120 is outside at 1x, inside at 2x. Releasing outside cancels.
    for (scale, release_x, expected) in [(1., 120., 0), (2., 240., 0), (2., 120., 1)] {
        gui.update_window_metrics(viewport, scale);
        overlay.submit(&gui.frame(0.016).unwrap()).unwrap();
        forwarded.clear();
        for (x, down) in [(120., true), (release_x, false)] {
            for event in [
                InputEvent::MouseMove { x, y: 12. },
                InputEvent::MouseButton {
                    button: MouseButton::Left,
                    down,
                },
            ] {
                input
                    .dispatch(event, |e| gui.handle_input(e), |e| forwarded.push(e))
                    .unwrap();
            }
        }
        assert_eq!(forwarded.len(), if scale == 1. { 4 } else { 2 });
        overlay.submit(&gui.frame(0.016).unwrap()).unwrap();
        assert_eq!(overlay.server().draw_order(), handles);
        let text = overlay.server().label_of(label).unwrap();
        assert_eq!(text.font_size, 14. * scale);
        assert_eq!(text.text.as_ref(), format!("Clicks: {expected}"));
        println!("{scale}x, release x={release_x}: {}", text.text);
    }
    gui.remove_backend(layer).unwrap();
    overlay.submit(&gui.frame(0.016).unwrap()).unwrap();
    assert_eq!(overlay.server().draw_order(), vec![scene]);
    gui.shutdown().unwrap();
}

#[test]
fn counter_over_scene() {
    main();
}
