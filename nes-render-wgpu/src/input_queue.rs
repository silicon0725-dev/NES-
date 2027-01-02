//! Platform-neutral, bounded input event queue shared by window and headless hosts.
use nes_render_api::input::InputEvent;
use std::sync::Mutex;
static EVENTS: Mutex<Vec<InputEvent>> = Mutex::new(Vec::new());
const EVENTS_CAP: usize = 1024;
/// Drain events in arrival order.
pub fn drain_input() -> Vec<InputEvent> {
    let mut events = EVENTS.lock().unwrap_or_else(|p| p.into_inner());
    std::mem::take(&mut *events)
}
/// Enqueue one event; drop new events when the 1024-event queue is full.
pub fn inject_input(event: InputEvent) {
    let mut events = EVENTS.lock().unwrap_or_else(|p| p.into_inner());
    if events.len() < EVENTS_CAP {
        events.push(event);
    }
}
