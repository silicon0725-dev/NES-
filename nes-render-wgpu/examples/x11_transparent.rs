//! X11/XWayland transparent presentation smoke test (requires a compositor).

#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    use nes_render_api::{Affine2, Camera2DState, FrameInfo, RenderAssetKey, RenderServer, Vec2};
    use nes_render_wgpu::x11::ArgbWindow;
    use nes_render_wgpu::{
        BackendError, CommandConsumer, GpuContext, RenderTarget, SpriteAtlas, SurfaceTarget,
        WgpuRenderServer,
    };

    const W: u32 = 321;
    const H: u32 = 192;
    let hold_open = std::env::args_os().any(|arg| arg == "--hold");
    let ctx = GpuContext::open()?;
    let target = RenderTarget::with_padded_size(&ctx, W, H)?;
    let atlas = SpriteAtlas::new(&ctx)?;
    let mut consumer = CommandConsumer::new(ctx, target, atlas)?;
    let window = Rc::new(ArgbWindow::open(c"NES X11 alpha test", W, H)?);
    window.show();
    let mut surface = SurfaceTarget::new_x11(consumer.ctx(), Rc::clone(&window))?;
    assert!(surface.is_transparent());

    let mut server = WgpuRenderServer::new();
    for (i, x, y, rgba) in [
        (16, 48.0, 40.0, [255, 0, 0, 96]),
        (17, 112.0, 64.0, [0, 0, 255, 160]),
    ] {
        let key = RenderAssetKey::from_parts(i, 1);
        consumer.register_texture(key, 1, 1, &rgba)?;
        let item = server.create_item(key);
        server.set_transform(
            item,
            Affine2::translation(x, y).mul(&Affine2::scale(8.0, 6.0)),
        );
        server.set_z(item, i as i32, 0);
    }

    eprintln!(
        "Check the two translucent blocks and the clear background. {}",
        if hold_open {
            "Use the window close button to exit."
        } else {
            "The demo exits after 12 seconds."
        }
    );
    let start = Instant::now();
    let mut index = 0;
    let mut presented = 0;
    let mut commands = Vec::new();
    let mut closed = false;
    while hold_open || start.elapsed() < Duration::from_secs(12) {
        if window.poll_close_requested() {
            closed = true;
            break;
        }
        let (width, height) = window.client_size()?;
        if (width, height) != surface.size() {
            surface.reconfigure(width, height)?;
            eprintln!("reconfigured {width}x{height}");
        }
        let size = Vec2::new(width as f32, height as f32);
        let mut camera = Camera2DState::new(size);
        camera.transform = Affine2::translation(size.x / 2.0, size.y / 2.0);
        server.set_camera(&camera);
        let elapsed = start.elapsed().as_secs_f32();
        let frame = FrameInfo::new(index, elapsed.into(), 0.0, size);
        commands.clear();
        server.submit_into(&frame, &mut commands);
        match consumer.consume_to_surface(&commands, &surface) {
            Ok(stats) if stats.driver_errors == 0 && stats.drawn == 2 => {
                presented += 1;
                if presented == 1 {
                    eprintln!("Presented first transparent frame");
                }
            }
            Ok(stats) => return Err(format!("unexpected frame stats: {stats:?}").into()),
            Err(BackendError::Timeout(_)) => {}
            Err(err) => return Err(err.into()),
        }
        index += 1;
        std::thread::sleep(Duration::from_millis(16));
    }
    if closed && presented == 0 {
        eprintln!("Closed before presentation; visual check not run.");
        return Ok(());
    }
    if presented == 0 {
        return Err("no frames were presented".into());
    }
    eprintln!("Presented {presented} frames; desktop compositing is a visual check.");
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("This example requires Linux with X11 or XWayland.");
    std::process::exit(1);
}
