//! Windows desktop smoke test for per-pixel alpha, without an HWND swap chain.

#[cfg(windows)]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use nes_render_api::{Affine2, Camera2DState, FrameInfo, RenderAssetKey, RenderServer, Vec2};
    use nes_render_wgpu::{
        window::LayeredWindow, CommandConsumer, GpuContext, RenderTarget, SpriteAtlas,
        WgpuRenderServer,
    };
    use std::time::{Duration, Instant};

    const W: u32 = 321;
    const H: u32 = 192;
    let ctx = GpuContext::open()?;
    let target = RenderTarget::with_padded_size(&ctx, W, H)?;
    let atlas = SpriteAtlas::new(&ctx)?;
    let mut consumer = CommandConsumer::new(ctx, target, atlas)?;
    let mut server = WgpuRenderServer::new();
    for (i, x, y, color) in [
        (16, 48.0, 40.0, [255, 0, 0, 96]),
        (17, 112.0, 64.0, [0, 0, 255, 160]),
    ] {
        let key = RenderAssetKey::from_parts(i, 1);
        consumer.register_texture(key, 1, 1, &color)?;
        let item = server.create_item(key);
        server.set_transform(
            item,
            Affine2::translation(x, y).mul(&Affine2::scale(8.0, 6.0)),
        );
        server.set_z(item, i as i32, 0);
    }
    let size = Vec2::new(W as f32, H as f32);
    let mut camera = Camera2DState::new(size);
    camera.transform = Affine2::translation(size.x / 2.0, size.y / 2.0);
    server.set_camera(&camera);
    let mut commands = Vec::new();
    server.submit_into(&FrameInfo::new(0, 0.0, 0.0, size), &mut commands);
    let frame = consumer.consume_transparent(&commands)?;
    if frame.stats.driver_errors != 0 || frame.stats.from_registry != 2 {
        return Err(format!("unexpected frame stats: {:?}", frame.stats).into());
    }
    for (x, y, expected) in [
        (0, 0, [0, 0, 0, 0]),
        (60, 50, [96, 0, 0, 96]),
        (220, 100, [0, 0, 160, 160]),
        (128, 90, [36, 0, 160, 196]),
    ] {
        let actual = frame.image.pixel(x, y).ok_or("missing test pixel")?;
        if actual
            .into_iter()
            .zip(expected)
            .any(|(a, b)| a.abs_diff(b) > 1)
        {
            return Err(format!("pixel ({x}, {y}): expected {expected:?}, got {actual:?}").into());
        }
    }

    let mut window = LayeredWindow::open("NES Windows alpha test", W, H)?;
    window.present(&frame.image)?;
    eprintln!("Presented {W}x{H}. Verify the desktop shows through both blocks and their overlap. Alt+F4 or 20 seconds to exit.");
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(20) && window.pump() {
        std::thread::sleep(Duration::from_millis(16));
    }
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("This example requires a Windows desktop session.");
    std::process::exit(1);
}
