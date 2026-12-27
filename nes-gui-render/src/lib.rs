//! Retained NES viewport overlay. Hosts supply a dedicated z lane and own frame submission.
use nes_gui_api::{Color, GuiPrimitive, GuiRenderOutput};
use nes_render_api::{ControlState, ItemHandle, LabelState, Rect, RenderAssetKey, RenderServer};

#[derive(Debug, PartialEq, Eq)]
pub enum OverlayError {
    InvalidOutput,
    UnsupportedRadius,
}

fn rgba(c: Color) -> [u8; 4] {
    [c.r, c.g, c.b, c.a].map(|v| (v.clamp(0., 1.) * 255.).round() as u8)
}

fn intersect(a: Rect, b: Rect) -> Rect {
    let x = a.x.max(b.x);
    let y = a.y.max(b.y);
    Rect::new(
        x,
        y,
        ((a.x + a.w).min(b.x + b.w) - x).max(0.),
        ((a.y + a.h).min(b.y + b.h) - y).max(0.),
    )
}

/// Scoped to one server; dropping the overlay removes only its own items.
pub struct Overlay<'a, S: RenderServer + ?Sized> {
    server: &'a mut S,
    z: i32,
    slots: Vec<(ItemHandle, bool)>,
    clips: Vec<Rect>,
}
impl<'a, S: RenderServer + ?Sized> Overlay<'a, S> {
    pub fn new(server: &'a mut S, z: i32) -> Self {
        Self {
            server,
            z,
            slots: Vec::new(),
            clips: Vec::new(),
        }
    }
    pub fn server(&mut self) -> &mut S {
        self.server
    }
    fn truncate(&mut self, n: usize) {
        for (handle, _) in self.slots.drain(n..) {
            self.server.destroy_item(handle);
        }
    }
    /// Reject malformed or rounded geometry before changing any live items.
    /// Text uses the server default font. Cursor and redraw remain host policy.
    pub fn submit(&mut self, output: &GuiRenderOutput) -> Result<(), OverlayError> {
        if !output.is_valid() {
            return Err(OverlayError::InvalidOutput);
        }
        if output
            .primitives
            .iter()
            .any(|p| matches!(p,GuiPrimitive::Rect{radius,..} if *radius!=0.))
        {
            return Err(OverlayError::UnsupportedRadius);
        }
        let mut count = 0;
        for p in &output.primitives {
            let (offsets, fill, label) = match p {
                GuiPrimitive::ClipPush(r) => {
                    let next = Rect::new(r.x, r.y, r.width, r.height);
                    self.clips.push(
                        self.clips
                            .last()
                            .map_or(next, |parent| intersect(*parent, next)),
                    );
                    continue;
                }
                GuiPrimitive::ClipPop => {
                    self.clips.pop();
                    continue;
                }
                GuiPrimitive::Rect {
                    bounds: r, color, ..
                } => (
                    [r.x, r.y, r.x + r.width, r.y + r.height],
                    rgba(*color),
                    None,
                ),
                GuiPrimitive::Text {
                    position,
                    text,
                    size,
                    color,
                } => {
                    // WGPU places a label on a Control at its top-left plus 4px.
                    let (x, y) = (position.x - 4., position.y - 4.);
                    let mut label = LabelState::new(text.as_str(), *size);
                    label.color = rgba(*color);
                    ([x, y, x, y], [0; 4], Some(label))
                }
            };
            let clip = self.clips.last().copied();
            if matches!(clip,Some(r) if r.w==0. || r.h==0.) {
                continue;
            }
            let is_text = label.is_some();
            // RenderServer cannot unset a label: replace the handle on type changes.
            if let Some((handle, old)) = self.slots.get_mut(count) {
                if *old != is_text {
                    self.server.destroy_item(*handle);
                    *handle = self.server.create_item(RenderAssetKey::NIL);
                    *old = is_text;
                }
            } else {
                self.slots
                    .push((self.server.create_item(RenderAssetKey::NIL), is_text));
            }
            let handle = self.slots[count].0;
            self.server.set_z(handle, self.z, count as u64);
            if let Some(text) = label {
                self.server.set_text(handle, &text);
            }
            let mut rect = ControlState::new([0.; 4], offsets);
            rect.fill = fill;
            rect.border = [0; 4];
            self.server.set_rect(handle, &rect);
            self.server.set_clip(handle, clip);
            count += 1;
        }
        self.truncate(count);
        Ok(())
    }
}
impl<S: RenderServer + ?Sized> Drop for Overlay<'_, S> {
    fn drop(&mut self) {
        self.truncate(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nes_gui_api::{GuiPrimitive::*, Rect as Bounds, Vec2};
    use nes_render_api::{NullRenderServer, Rect as Clip};
    fn panel(radius: f32) -> GuiPrimitive {
        GuiPrimitive::Rect {
            bounds: Bounds::new(3., 4., 10., 20.),
            color: Color {
                r: 1.,
                g: 0.,
                b: 0.,
                a: 0.5,
            },
            radius,
        }
    }
    fn frame(primitives: Vec<GuiPrimitive>) -> GuiRenderOutput {
        GuiRenderOutput {
            primitives,
            ..Default::default()
        }
    }
    #[test]
    fn nested_clip_reuse_and_scene_survival() {
        let mut server = NullRenderServer::new();
        let scene = server.create_item(RenderAssetKey::NIL);
        {
            let mut overlay = Overlay::new(&mut server, 10);
            overlay
                .submit(&frame(vec![
                    ClipPush(Bounds::new(0., 0., 9., 9.)),
                    ClipPush(Bounds::new(5., 2., 7., 10.)),
                    panel(0.),
                    ClipPop,
                    ClipPop,
                ]))
                .unwrap();
            let id = overlay.server().draw_order()[1];
            assert_eq!(
                overlay.server().clip_of(id),
                Some(&Clip::new(5., 2., 4., 7.))
            );
            assert_eq!(overlay.server().rect_of(id).unwrap().fill, [255, 0, 0, 128]);
            overlay.submit(&frame(vec![panel(0.)])).unwrap();
            assert_eq!(overlay.server().draw_order(), vec![scene, id]);
            assert_eq!(overlay.server().clip_of(id), None);
        }
        assert_eq!(server.draw_order(), vec![scene]);
    }
    #[test]
    fn invalid_frame_preserves_text_and_type_switch_clears_it() {
        let mut server = NullRenderServer::new();
        let mut overlay = Overlay::new(&mut server, 5);
        overlay
            .submit(&frame(vec![Text {
                position: Vec2 { x: 12., y: 6. },
                text: "柚".into(),
                size: 16.,
                color: Color::WHITE,
            }]))
            .unwrap();
        let id = overlay.server().draw_order()[0];
        assert_eq!(
            overlay.submit(&frame(vec![panel(0.), ClipPop])),
            Err(OverlayError::InvalidOutput)
        );
        assert_eq!(
            overlay.submit(&frame(vec![panel(2.)])),
            Err(OverlayError::UnsupportedRadius)
        );
        assert_eq!(overlay.server().label_of(id).unwrap().text.as_ref(), "柚");
        assert_eq!(overlay.server().rect_of(id).unwrap().offset_left, 8.);
        overlay.submit(&frame(vec![panel(0.)])).unwrap();
        assert!(overlay.server().item(id).is_none());
        assert_eq!(overlay.server().len(), 1);
        overlay.submit(&frame(vec![])).unwrap();
        assert!(overlay.server().is_empty());
    }
}
