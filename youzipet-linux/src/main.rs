#[cfg(target_os = "linux")]
mod brain;
#[cfg(target_os = "linux")]
mod face_capture;
#[cfg(target_os = "linux")]
mod motion;
#[cfg(target_os = "linux")]
mod pet;
#[cfg(target_os = "linux")]
mod tracker_process;

#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    pet::run(true)
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("YouZiPet Linux requires X11 or XWayland on Linux.");
    std::process::exit(1);
}
