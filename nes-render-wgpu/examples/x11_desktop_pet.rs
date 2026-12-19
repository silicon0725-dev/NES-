//! NES preview of the shared YouZiPet desktop renderer.
#[cfg(target_os = "linux")]
use nes_render_wgpu::brain;
#[cfg(target_os = "linux")]
#[path = "../../youzipet-linux/src/face_capture.rs"]
mod face_capture;
#[cfg(target_os = "linux")]
#[path = "../../youzipet-linux/src/motion.rs"]
mod motion;
#[cfg(target_os = "linux")]
#[path = "../../youzipet-linux/src/pet.rs"]
mod pet;
#[cfg(target_os = "linux")]
#[path = "../../youzipet-linux/src/tracker_process.rs"]
mod tracker_process;

#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    pet::run(false)
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("This preview requires Linux with X11 or XWayland.");
    std::process::exit(1);
}
