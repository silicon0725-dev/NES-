//! One bridge per NES window. Feed ordered events before snapshot folding.
//! Positions stay in client pixels, scroll in notches. The host owns DPI and
//! resize policy. Never infer committed text from keyboard presses.
use nes_gui_api::{GuiError, GuiInput, GuiInputResponse, KeyCode, PointerButton, Vec2};
use nes_render_api::input::{InputEvent, Key, MouseButton};

#[derive(Debug, PartialEq)]
pub enum RoutedEvent {
    Gui(GuiInput),
    /// Resize and modifier keys have no corresponding GuiInput variant.
    Host(InputEvent),
    /// Pending surrogate, malformed coordinate or non-printable text.
    NoInput,
}

#[derive(Default)]
pub struct InputBridge {
    pointer: Vec2,
    high: Option<u16>,
}

impl InputBridge {
    /// Reset unfinished text on focus loss; retain the last mouse position.
    pub fn focus(&mut self, focused: bool) -> GuiInput {
        if !focused {
            self.high = None;
        }
        GuiInput::FocusChanged { focused }
    }

    /// Offer one event to a GUI host, then pass unclaimed input to the next
    /// consumer. Resize/modifiers bypass GUI. Pending or rejected units are
    /// suppressed; a complete UTF-16 pair is forwarded together at its low unit.
    /// Keep physical held-state tracking independent of this filtered stream.
    pub fn dispatch(
        &mut self,
        event: InputEvent,
        gui: impl FnOnce(&GuiInput) -> Result<GuiInputResponse, GuiError>,
        mut forward: impl FnMut(InputEvent),
    ) -> Result<GuiInputResponse, GuiError> {
        match self.route(event) {
            RoutedEvent::Host(raw) => forward(raw),
            RoutedEvent::NoInput => (),
            RoutedEvent::Gui(input) => {
                let response = gui(&input)?;
                if !response.consumes(&input) {
                    if let GuiInput::TextInput { text } = input {
                        for unit in text.encode_utf16() {
                            forward(InputEvent::Char(u32::from(unit)));
                        }
                    } else {
                        forward(event);
                    }
                }
                return Ok(response);
            }
        }
        Ok(GuiInputResponse::NONE)
    }

    pub fn route(&mut self, event: InputEvent) -> RoutedEvent {
        use RoutedEvent::*;
        let input = match event {
            InputEvent::MouseMove { x, y } => {
                if !x.is_finite() || !y.is_finite() {
                    return NoInput;
                }
                self.pointer = Vec2 { x, y };
                GuiInput::PointerMoved {
                    position: self.pointer,
                }
            }
            InputEvent::MouseButton { button, down } => GuiInput::PointerButton {
                position: self.pointer,
                pressed: down,
                button: match button {
                    MouseButton::Left => PointerButton::Primary,
                    MouseButton::Middle => PointerButton::Middle,
                    MouseButton::Right => PointerButton::Secondary,
                },
            },
            InputEvent::Wheel { x, y } => GuiInput::Scroll {
                delta: Vec2 { x, y },
            },
            InputEvent::Resize { .. } => return Host(event),
            InputEvent::Key { key, down } => {
                let Some(key) = key_code(key) else {
                    return Host(event);
                };
                GuiInput::Keyboard { key, pressed: down }
            }
            InputEvent::Char(unit) => {
                let high = self.high.take();
                let scalar = match unit {
                    0xd800..=0xdbff => {
                        self.high = Some(unit as u16);
                        return NoInput;
                    }
                    0xdc00..=0xdfff => {
                        let Some(high) = high else { return NoInput };
                        0x10000 + ((high as u32 - 0xd800) << 10) + unit - 0xdc00
                    }
                    0..=0xffff => unit,
                    _ => return NoInput,
                };
                let Some(ch) = char::from_u32(scalar).filter(|c| !c.is_control()) else {
                    return NoInput;
                };
                GuiInput::TextInput {
                    text: ch.to_string(),
                }
            }
        };
        if input.is_valid() {
            Gui(input)
        } else {
            NoInput
        }
    }
}

fn key_code(key: Key) -> Option<KeyCode> {
    Some(match key {
        Key::A => KeyCode::Character('A'),
        Key::B => KeyCode::Character('B'),
        Key::C => KeyCode::Character('C'),
        Key::D => KeyCode::Character('D'),
        Key::E => KeyCode::Character('E'),
        Key::F => KeyCode::Character('F'),
        Key::G => KeyCode::Character('G'),
        Key::H => KeyCode::Character('H'),
        Key::I => KeyCode::Character('I'),
        Key::J => KeyCode::Character('J'),
        Key::K => KeyCode::Character('K'),
        Key::L => KeyCode::Character('L'),
        Key::M => KeyCode::Character('M'),
        Key::N => KeyCode::Character('N'),
        Key::O => KeyCode::Character('O'),
        Key::P => KeyCode::Character('P'),
        Key::Q => KeyCode::Character('Q'),
        Key::R => KeyCode::Character('R'),
        Key::S => KeyCode::Character('S'),
        Key::T => KeyCode::Character('T'),
        Key::U => KeyCode::Character('U'),
        Key::V => KeyCode::Character('V'),
        Key::W => KeyCode::Character('W'),
        Key::X => KeyCode::Character('X'),
        Key::Y => KeyCode::Character('Y'),
        Key::Z => KeyCode::Character('Z'),
        Key::Num0 => KeyCode::Character('0'),
        Key::Num1 => KeyCode::Character('1'),
        Key::Num2 => KeyCode::Character('2'),
        Key::Num3 => KeyCode::Character('3'),
        Key::Num4 => KeyCode::Character('4'),
        Key::Num5 => KeyCode::Character('5'),
        Key::Num6 => KeyCode::Character('6'),
        Key::Num7 => KeyCode::Character('7'),
        Key::Num8 => KeyCode::Character('8'),
        Key::Num9 => KeyCode::Character('9'),
        Key::Space => KeyCode::Character(' '),
        Key::ArrowLeft => KeyCode::Left,
        Key::ArrowRight => KeyCode::Right,
        Key::ArrowUp => KeyCode::Up,
        Key::ArrowDown => KeyCode::Down,
        Key::Enter => KeyCode::Enter,
        Key::Escape => KeyCode::Escape,
        Key::Backspace => KeyCode::Backspace,
        Key::Tab => KeyCode::Tab,
        Key::Other(code) => KeyCode::Other(code),
        Key::LShift | Key::RShift | Key::LCtrl | Key::RCtrl | Key::LAlt | Key::RAlt => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use RoutedEvent::*;
    #[test]
    fn dispatch_forwards_only_unclaimed_categories() {
        let mut bridge = InputBridge::default();
        let mut next = Vec::new();
        let wheel = InputEvent::Wheel { x: 0., y: 1. };
        let key = InputEvent::Key {
            key: Key::Enter,
            down: true,
        };
        let resize = InputEvent::Resize { w: 900, h: 600 };
        let response = GuiInputResponse::NONE.consumed_keyboard().redraw();
        for event in [key, wheel, resize] {
            let got = bridge
                .dispatch(
                    event,
                    |_| {
                        assert_ne!(event, resize);
                        Ok(response)
                    },
                    |e| next.push(e),
                )
                .unwrap();
            assert_eq!(got.request_redraw, event != resize);
        }
        assert_eq!(next, [wheel, resize]);
        assert_eq!(
            bridge.dispatch(key, |_| Err(GuiError::NotInitialized), |_| panic!()),
            Err(GuiError::NotInitialized)
        );
    }

    #[test]
    fn dispatch_never_leaks_half_a_surrogate_pair() {
        let mut bridge = InputBridge::default();
        let pair = [InputEvent::Char(0xd83d), InputEvent::Char(0xde00)];
        for consumed in [true, false] {
            let mut calls = 0;
            let mut next = Vec::new();
            for event in pair {
                bridge
                    .dispatch(
                        event,
                        |input| {
                            calls += 1;
                            assert_eq!(
                                *input,
                                GuiInput::TextInput {
                                    text: "😀".into()
                                }
                            );
                            Ok(GuiInputResponse {
                                consumed_keyboard: consumed,
                                ..GuiInputResponse::NONE
                            })
                        },
                        |e| next.push(e),
                    )
                    .unwrap();
            }
            assert_eq!(calls, 1);
            assert_eq!(next.as_slice(), if consumed { &[][..] } else { &pair[..] });
        }
    }

    #[test]
    fn click_uses_last_valid_position_and_wheel_keeps_notches() {
        let mut b = InputBridge::default();
        b.route(InputEvent::MouseMove { x: 15., y: 23. });
        assert_eq!(
            b.route(InputEvent::MouseMove { x: f32::NAN, y: 0. }),
            NoInput
        );
        for down in [true, false] {
            assert_eq!(
                b.route(InputEvent::MouseButton {
                    button: MouseButton::Right,
                    down
                }),
                Gui(GuiInput::PointerButton {
                    position: Vec2 { x: 15., y: 23. },
                    button: PointerButton::Secondary,
                    pressed: down
                })
            );
        }
        assert_eq!(
            b.route(InputEvent::Wheel { x: -1., y: 0.5 }),
            Gui(GuiInput::Scroll {
                delta: Vec2 { x: -1., y: 0.5 }
            })
        );
        assert_eq!(
            b.route(InputEvent::Wheel {
                x: 0.,
                y: f32::INFINITY
            }),
            NoInput
        );
    }
    #[test]
    fn utf16_survives_interleaved_pointer_but_not_focus_loss() {
        let mut b = InputBridge::default();
        let send = InputEvent::Char;
        assert_eq!(b.route(send(0xd83d)), NoInput);
        b.route(InputEvent::MouseMove { x: 1., y: 0. });
        assert_eq!(
            b.route(send(0xde00)),
            Gui(GuiInput::TextInput {
                text: "😀".into()
            })
        );
        b.route(send(0xd83d));
        b.focus(false);
        assert_eq!(b.route(send(0xde00)), NoInput);
        b.route(send(0xd83d));
        assert_eq!(
            b.route(send('柚' as u32)),
            Gui(GuiInput::TextInput { text: "柚".into() })
        );
        assert_eq!(b.route(send(13)), NoInput);
    }
    #[test]
    fn keyboard_does_not_commit_text_or_steal_host_events() {
        let mut b = InputBridge::default();
        for e in [
            InputEvent::Resize { w: 640, h: 480 },
            InputEvent::Key {
                key: Key::LCtrl,
                down: true,
            },
        ] {
            assert_eq!(b.route(e), Host(e));
        }
        assert_eq!(
            b.route(InputEvent::Key {
                key: Key::A,
                down: true
            }),
            Gui(GuiInput::Keyboard {
                key: KeyCode::Character('A'),
                pressed: true
            })
        );
        assert_eq!(
            b.route(InputEvent::Char(97)),
            Gui(GuiInput::TextInput { text: "a".into() })
        );
    }
}
