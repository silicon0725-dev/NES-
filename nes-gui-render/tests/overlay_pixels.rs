//! Opt-in: requires a compatible wgpu-native library and adapter.
use nes_gui_api::{
    Color,
    GuiPrimitive::{ClipPop, ClipPush, Rect},
    GuiRenderOutput, Rect as Bounds,
};
use nes_gui_render::Overlay;
use nes_render_api::{FrameInfo, RenderServer, Vec2};
use nes_render_wgpu::{CommandConsumer, GpuContext, RenderTarget, SpriteAtlas, WgpuRenderServer};

#[test]
#[ignore = "requires wgpu-native and an offscreen adapter"]
fn clipped_overlay_pixels_and_cleanup() {
    let ctx = GpuContext::open().unwrap();
    let target = RenderTarget::with_size(&ctx, 128, 96).unwrap();
    let atlas = SpriteAtlas::new(&ctx).unwrap();
    let mut canvas = CommandConsumer::new(ctx, target, atlas).unwrap();
    let mut server = WgpuRenderServer::new();
    let mut overlay = Overlay::new(&mut server, 10);
    let red = Rect {
        bounds: Bounds::new(4., 8., 64., 48.),
        color: Color {
            r: 1.,
            g: 0.,
            b: 0.,
            a: 1.,
        },
        radius: 0.,
    };
    let blue = Rect {
        bounds: Bounds::new(24., 24., 32., 32.),
        color: Color {
            r: 0.,
            g: 0.,
            b: 1.,
            a: 1.,
        },
        radius: 0.,
    };
    for (i, primitives) in [
        vec![
            ClipPush(Bounds::new(12., 0., 52., 40.)),
            ClipPush(Bounds::new(0., 16., 48., 64.)),
            red.clone(),
            ClipPop,
            blue,
            ClipPop,
        ],
        vec![red],
        vec![],
    ]
    .into_iter()
    .enumerate()
    {
        overlay
            .submit(&GuiRenderOutput {
                primitives,
                ..Default::default()
            })
            .unwrap();
        let mut commands = Vec::new();
        overlay.server().submit_into(
            &FrameInfo::new(i as u64, 0., 0., Vec2::new(128., 96.)),
            &mut commands,
        );
        let image = canvas.consume_transparent(&commands).unwrap().image;
        assert_eq!(image.rgba.len(), 128 * 96 * 4);
        for (index, pixel) in image.rgba.chunks_exact(4).enumerate() {
            let (x, y) = (index % 128, index / 128);
            let expected = match i {
                0 if (24..56).contains(&x) && (24..40).contains(&y) => [0, 0, 255, 255],
                0 if (12..48).contains(&x) && (16..40).contains(&y) => [255, 0, 0, 255],
                1 if (4..68).contains(&x) && (8..56).contains(&y) => [255, 0, 0, 255],
                _ => [0; 4],
            };
            assert_eq!(pixel, expected, "frame {i}, pixel {x},{y}");
        }
    }
}
/// Compare the same prefix with and without a CJK glyph, since some fallback
/// fonts leave Latin characters blank but still advance the pen.
#[test]
#[ignore = "requires wgpu-native, an offscreen adapter, and a system CJK font"]
fn text_overlay_emits_cjk_pixels() {
    let font = [
        "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
        "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
    ]
    .into_iter()
    .find_map(|path| std::fs::read(path).ok())
    .expect("install Droid Sans Fallback or WenQuanYi Zen Hei");
    let ctx = GpuContext::open().unwrap();
    let target = RenderTarget::with_size(&ctx, 320, 96).unwrap();
    let atlas = SpriteAtlas::new(&ctx).unwrap();
    let mut canvas = CommandConsumer::new(ctx, target, atlas).unwrap();
    canvas.set_ttf_default(&font).unwrap();
    let mut server = WgpuRenderServer::new();
    let mut overlay = Overlay::new(&mut server, 10);
    let mut render = |canvas: &mut CommandConsumer, i, text: &str, x: f32| {
        overlay
            .submit(&GuiRenderOutput {
                primitives: vec![nes_gui_api::GuiPrimitive::Text {
                    position: nes_gui_api::Vec2 { x, y: 18. },
                    text: text.into(),
                    size: 20.,
                    color: Color::WHITE,
                }],
                ..Default::default()
            })
            .unwrap();
        let mut commands = Vec::new();
        overlay.server().submit_into(
            &FrameInfo::new(i, 0., 0., Vec2::new(320., 96.)),
            &mut commands,
        );
        let image = canvas.consume_transparent(&commands).unwrap().image;
        assert_eq!(image.rgba.len(), 320 * 96 * 4);
        image.rgba
    };
    let prefix = render(&mut canvas, 0, "NES GUI ", 12.);
    let full = render(&mut canvas, 1, "NES GUI 柚", 12.);
    let added: Vec<_> = full
        .chunks_exact(4)
        .zip(prefix.chunks_exact(4))
        .enumerate()
        .filter_map(|(i, (a, b))| (a[3] > b[3]).then_some(i % 320))
        .collect();
    assert!(added.len() > 80, "only {} added pixels", added.len());
    eprintln!(
        "prefix ink: {}, added pixels: {}, first added column: {}",
        prefix.chunks_exact(4).filter(|p| p[3] != 0).count(),
        added.len(),
        added.iter().min().unwrap()
    );
    let single = render(&mut canvas, 2, "柚", 12.);
    assert!(single.chunks_exact(4).filter(|p| p[3] != 0).count() > 80);
    let shifted = render(&mut canvas, 3, "柚", 24.);
    let latin = std::fs::read("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf").unwrap();
    canvas.add_ttf_fallback(&latin).unwrap();
    let letters = render(&mut canvas, 4, "NES GUI ", 12.);
    let digits = render(&mut canvas, 5, "0123456789", 12.);
    for image in [&letters, &digits] {
        let ink = image.chunks_exact(4).filter(|p| p[3] != 0).count();
        eprintln!("fallback ink: {ink}");
        assert!(ink > 80);
    }
    let mixed = render(&mut canvas, 6, "NES GUI 柚", 12.);
    assert!(
        mixed
            .chunks_exact(4)
            .zip(letters.chunks_exact(4))
            .filter(|(a, b)| a[3] > b[3])
            .count()
            > 80
    );
    assert_eq!(single, render(&mut canvas, 7, "柚", 12.));
    assert!(canvas.add_ttf_fallback(b"bad font").is_err());
    assert_eq!(mixed, render(&mut canvas, 8, "NES GUI 柚", 12.));
    for (a, b) in single
        .chunks_exact(320 * 4)
        .zip(shifted.chunks_exact(320 * 4))
    {
        assert_eq!(&a[..308 * 4], &b[12 * 4..]);
    }
}
