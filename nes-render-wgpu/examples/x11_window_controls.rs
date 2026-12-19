//! NES-rendered controls on an X11/XWayland per-pixel-alpha window.

#[cfg(target_os = "linux")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    use std::{
        rc::Rc,
        time::{Duration, Instant},
    };

    use nes_render_api::{
        Affine2, Camera2DState, FrameInfo, LabelState, RenderAssetKey, RenderServer, Vec2,
    };
    use nes_render_wgpu::{
        bmp,
        x11::{ArgbWindow, WindowDrag},
        BackendError, CommandConsumer, FontParams, GpuContext, RenderTarget, SpriteAtlas,
        SurfaceTarget, WgpuRenderServer,
    };

    const WIDTH: u32 = 640;
    const HEIGHT: u32 = 210;
    const BUTTON_W: i32 = 106;
    const BUTTON_H: i32 = 42;
    const GAP: i32 = 8;
    const LABELS: [&str; 5] = ["Close", "Minimize", "Max/Restore", "Move", "Resize"];
    const FONT_SIZE: f32 = 9.0;
    const ROW_W: i32 = BUTTON_W * LABELS.len() as i32 + GAP * (LABELS.len() as i32 - 1);
    const PADDING: i32 = 12;
    let ctx = GpuContext::open()?;
    let target = RenderTarget::with_size(&ctx, WIDTH, HEIGHT)?;
    let atlas = SpriteAtlas::new(&ctx)?;
    let mut consumer = CommandConsumer::new(ctx, target, atlas)?;
    let (width, height, rgba) = bmp::load_rgba(include_bytes!("assets/font_atlas.bmp"))?;
    // Metrics from the checked-in font fixture (font_metrics.txt).
    consumer.set_default_font(
        FontParams {
            width,
            height,
            cell_w: 16,
            cell_h: 16,
            cols: 16,
            first_char: 32,
            count: 95,
            advance: 16.0,
            line_height: 16.0,
        },
        &rgba,
    )?;
    let asset = RenderAssetKey::from_parts(16, 1);
    let pixels: Vec<u8> = (0..BUTTON_H)
        .flat_map(|y| {
            (0..BUTTON_W).flat_map(move |x| {
                if x == 0 || x == BUTTON_W - 1 || y == 0 || y == BUTTON_H - 1 {
                    [140, 188, 224, 240]
                } else {
                    [24, 46, 70, 232]
                }
            })
        })
        .collect();
    consumer.register_texture(asset, BUTTON_W as u32, BUTTON_H as u32, &pixels)?;
    let mut server = WgpuRenderServer::new();
    let buttons = LABELS.map(|label| {
        let background = server.create_item(asset);
        let text = server.create_item(RenderAssetKey::NIL);
        server.set_z(text, 1, 0);
        server.set_text(text, &LabelState::new(label, FONT_SIZE));
        (background, text, label)
    });
    let window = Rc::new(ArgbWindow::open(
        c"NES Native Transparent Controls",
        WIDTH,
        HEIGHT,
    )?);
    window.set_min_size(
        (ROW_W + 2 * PADDING) as u16,
        (BUTTON_H + 2 * PADDING) as u16,
    )?;
    window.show();
    let mut surface = SurfaceTarget::new_x11(consumer.ctx(), Rc::clone(&window))?;
    let start = Instant::now();
    let mut commands = Vec::new();
    let mut index = 0;
    'frames: loop {
        if window.poll_close_requested() {
            break;
        }
        let (width, height) = window.client_size()?;
        if surface.size() != (width, height) {
            surface.reconfigure(width, height)?;
        }
        let x0 = ((width as i32 - ROW_W) / 2).max(0);
        let y0 = ((height as i32 - BUTTON_H) / 2).max(0);
        while let Some(press) = window.poll_left_press() {
            let dx = press.x - x0;
            if !(0..ROW_W).contains(&dx)
                || !(y0..y0 + BUTTON_H).contains(&press.y)
                || dx % (BUTTON_W + GAP) >= BUTTON_W
            {
                continue;
            }
            let action = dx / (BUTTON_W + GAP);
            eprintln!("Window control: {}", LABELS[action as usize]);
            match action {
                0 => break 'frames,
                1 => window.minimize()?,
                2 => window.toggle_maximized()?,
                3 => window.begin_drag(press, WindowDrag::Move)?,
                4 => window.begin_drag(press, WindowDrag::ResizeBottomRight)?,
                _ => unreachable!(),
            }
        }
        for (i, &(background, text, label)) in buttons.iter().enumerate() {
            let x = (x0 + i as i32 * (BUTTON_W + GAP)) as f32;
            let y = y0 as f32;
            server.set_transform(background, Affine2::translation(x, y));
            server.set_transform(
                text,
                Affine2::translation(
                    x + (BUTTON_W as f32 - label.len() as f32 * FONT_SIZE) / 2.0,
                    y + (BUTTON_H as f32 - FONT_SIZE) / 2.0,
                ),
            );
        }
        let size = Vec2::new(width as f32, height as f32);
        let mut camera = Camera2DState::new(size);
        camera.transform = Affine2::translation(size.x / 2.0, size.y / 2.0);
        server.set_camera(&camera);
        commands.clear();
        server.submit_into(
            &FrameInfo::new(index, 0.016, start.elapsed().as_secs_f64(), size),
            &mut commands,
        );
        match consumer.consume_to_surface(&commands, &surface) {
            Ok(stats) if stats.driver_errors == 0 => {
                if index == 0 {
                    eprintln!("NES presented first frame: {stats:?}");
                }
            }
            Ok(stats) => return Err(format!("render failed: {stats:?}").into()),
            Err(BackendError::Timeout(_)) => {}
            Err(err) => return Err(err.into()),
        }
        index += 1;
        std::thread::sleep(Duration::from_millis(16));
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("This example requires Linux with X11 or XWayland.");
    std::process::exit(1);
}
