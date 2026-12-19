//! Real-GPU regression for the pet application's inactive expression layers.
//!
//! The alpha-zero reference and visibility-culling scene must produce identical
//! premultiplied RGBA through `consume_transparent`. This equivalence is specific
//! to the application's transparent source-over composition. The renderer must
//! continue submitting visible alpha-zero sprites, with no global alpha cull.
//! Synthetic packed textures keep this test independent of installed pet assets.

use std::sync::{Mutex, MutexGuard, OnceLock};

use nes_render_api::{
    Affine2, FrameInfo, ItemHandle, RenderAssetKey, RenderCommand, RenderServer, Vec2,
};
use nes_render_wgpu::{
    BackendError, CommandConsumer, FrameOutcome, GpuContext, RenderTarget, SpriteAtlas,
    WgpuRenderServer,
};

const WIDTH: u32 = 128;
const HEIGHT: u32 = 96;
const ROLES: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 13];
const ITEM_COUNT: u64 = 10;
const HIDDEN_COUNT: u64 = 6;

fn gpu_lock() -> MutexGuard<'static, ()> {
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    LOCK.get_or_init(|| Mutex::new(()))
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn open_canvas() -> Option<CommandConsumer> {
    let ctx = match GpuContext::open() {
        Ok(ctx) => ctx,
        Err(BackendError::NoLibraryCandidates(tried)) => {
            eprintln!("[skip GPU test] wgpu-native library unavailable, tried {tried}");
            return None;
        }
        Err(error) => panic!("GPU initialization failed with an available library: {error}"),
    };
    let target = RenderTarget::with_size(&ctx, WIDTH, HEIGHT).expect("offscreen target");
    let atlas = SpriteAtlas::new(&ctx).expect("sprite atlas");
    Some(CommandConsumer::new(ctx, target, atlas).expect("command consumer"))
}

fn texture_key(generation: u32) -> RenderAssetKey {
    RenderAssetKey::from_parts(300, generation)
}

fn tile_uv(index: usize) -> [f32; 4] {
    [
        (index % 4) as f32 / 4.0,
        (index / 4) as f32 / 4.0,
        0.25,
        0.25,
    ]
}

fn packed_texture(generation: u32) -> Vec<u8> {
    let mut rgba = vec![0; 64 * 64 * 4];
    for tile in 0..10 {
        for y in 0..16 {
            for x in 0..16 {
                let color = if tile == 9 {
                    // An opaque center makes incorrect glint depth observable.
                    [
                        250,
                        248,
                        200,
                        if (4..12).contains(&x) && (4..12).contains(&y) {
                            255
                        } else {
                            96
                        },
                    ]
                } else {
                    let alpha = if tile < 8 && (x == 0 || y == 0 || x == 15 || y == 15) {
                        0
                    } else if (x / 4 + y / 4) % 2 == 0 {
                        192
                    } else {
                        128
                    };
                    [
                        30 + tile as u8 * 17,
                        45 + generation as u8 * 31,
                        220 - tile as u8 * 13,
                        alpha,
                    ]
                };
                let offset = (((tile / 4 * 16 + y) * 64 + tile % 4 * 16 + x) * 4) as usize;
                rgba[offset..offset + 4].copy_from_slice(&color);
            }
        }
    }
    rgba
}

fn rect(x: f32, y: f32, width: f32, height: f32) -> Affine2 {
    Affine2::translation(x, y).mul(&Affine2::scale(width / 16.0, height / 16.0))
}

fn role_pose(role: u8, origin: (f32, f32)) -> Affine2 {
    let local = if matches!(role, 2 | 4 | 6) {
        rect(8.0, 12.0, 24.0, 24.0)
    } else {
        rect(0.0, 0.0, 32.0, 24.0)
    };
    Affine2::translation(origin.0, origin.1).mul(&local)
}

struct Scene {
    server: WgpuRenderServer,
    roles: Vec<(u8, ItemHandle)>,
    background: ItemHandle,
    glint: ItemHandle,
    cull_inactive: bool,
}

impl Scene {
    fn new(cull_inactive: bool, generation: u32) -> Self {
        let mut scene = Self {
            server: WgpuRenderServer::new(),
            roles: Vec::new(),
            background: ItemHandle::NIL,
            glint: ItemHandle::NIL,
            cull_inactive,
        };
        scene.create_outfit(generation);
        scene
    }

    fn create_outfit(&mut self, generation: u32) {
        let key = texture_key(generation);
        // Deliberately create in a different order from the required depth order.
        self.glint = self.server.create_item(key);
        self.server.set_uv(self.glint, tile_uv(9));
        self.server.set_z(self.glint, 30, 0);
        for (index, &role) in ROLES.iter().enumerate().rev() {
            let handle = self.server.create_item(key);
            self.server.set_uv(handle, tile_uv(index));
            self.server.set_z(
                handle,
                if matches!(role, 2 | 4 | 6) { 20 } else { 10 },
                index as u64,
            );
            self.server
                .set_transform(handle, role_pose(role, (0.0, 0.0)));
            self.roles.push((role, handle));
        }
        self.background = self.server.create_item(key);
        self.server.set_uv(self.background, tile_uv(8));
        self.server.set_z(self.background, 0, 0);
        self.server
            .set_transform(self.background, rect(4.0, 4.0, 112.0, 80.0));
    }

    fn handles(&self) -> Vec<ItemHandle> {
        let mut handles = vec![self.background, self.glint];
        handles.extend(self.roles.iter().map(|&(_, handle)| handle));
        handles
    }

    fn replace_outfit(&mut self, generation: u32) {
        let old_handles = self.handles();
        for &handle in &old_handles {
            self.server.destroy_item(handle);
        }
        self.roles.clear();
        self.create_outfit(generation);
        for handle in old_handles {
            assert!(
                self.server.item(handle).is_none(),
                "old outfit handle survived"
            );
            assert!(
                !self.handles().contains(&handle),
                "destroyed handle was reused"
            );
        }
        assert_eq!(self.server.len(), ITEM_COUNT as usize);
    }

    fn apply(&mut self, eyes: u8, mouth: u8, origin: (f32, f32)) {
        for &(role, handle) in &self.roles {
            let active = role == eyes || role == mouth;
            let previous = self.server.item(handle).unwrap().transform;
            if !self.cull_inactive {
                self.server
                    .set_tint(handle, [255, 255, 255, if active { 255 } else { 0 }]);
            }
            // The application leaves tint at its default when using visibility.
            self.server
                .set_visible(handle, !self.cull_inactive || active);
            if !self.cull_inactive || active {
                // Reactivation receives the latest pose before the next submit.
                self.server.set_transform(handle, role_pose(role, origin));
                assert_eq!(
                    self.server.item(handle).unwrap().transform,
                    role_pose(role, origin)
                );
            } else {
                assert_eq!(
                    self.server.item(handle).unwrap().transform,
                    previous,
                    "inactive role {role} must skip transform updates"
                );
            }
        }
        self.server
            .set_transform(self.glint, rect(origin.0 + 12.0, origin.1 + 12.0, 8.0, 8.0));
        assert!(self.server.item(self.background).unwrap().visible);
        assert!(self.server.item(self.glint).unwrap().visible);
        let order = self.server.draw_order();
        assert_eq!(order.first(), Some(&self.background));
        assert_eq!(order.last(), Some(&self.glint));
        let eye_position = order
            .iter()
            .position(|handle| *handle == self.role_handle(eyes))
            .unwrap();
        let mouth_position = order
            .iter()
            .position(|handle| *handle == self.role_handle(mouth))
            .unwrap();
        assert!(
            eye_position < mouth_position,
            "mouth must retain its depth above eyes"
        );
    }

    fn role_handle(&self, role: u8) -> ItemHandle {
        self.roles
            .iter()
            .find(|(candidate, _)| *candidate == role)
            .unwrap()
            .1
    }

    fn submit(&mut self, consumer: &mut CommandConsumer, frame_index: u64) -> FrameOutcome {
        let mut commands = Vec::new();
        self.server.submit_into(
            &FrameInfo::new(
                frame_index,
                0.0,
                0.0,
                Vec2::new(WIDTH as f32, HEIGHT as f32),
            ),
            &mut commands,
        );
        // The existing full-snapshot protocol retains hidden transforms. Only
        // the pet's pose calculation and submitted GPU instances are reduced.
        assert_eq!(
            commands
                .iter()
                .filter(|command| matches!(command, RenderCommand::SetTransform { .. }))
                .count(),
            ITEM_COUNT as usize
        );
        consumer
            .consume_transparent(&commands)
            .expect("transparent source-over frame")
    }
}

#[derive(Default)]
struct Totals {
    frames: u64,
    reference_instances: u64,
    culled_instances: u64,
}

fn compare_frame(
    reference: &mut Scene,
    culled: &mut Scene,
    reference_gpu: &mut CommandConsumer,
    culled_gpu: &mut CommandConsumer,
    lifecycle: (u64, u64),
    origin: (f32, f32),
    totals: &mut Totals,
) -> Vec<u8> {
    let frame_index = totals.frames;
    let expected = reference.submit(reference_gpu, frame_index);
    let actual = culled.submit(culled_gpu, frame_index);
    assert_eq!(
        expected.image.rgba, actual.image.rgba,
        "exact transparent RGBA mismatch at frame {frame_index}"
    );
    for outcome in [&expected, &actual] {
        assert_eq!((outcome.image.width, outcome.image.height), (WIDTH, HEIGHT));
        assert_eq!((outcome.stats.creates, outcome.stats.destroys), lifecycle);
        assert_eq!(outcome.stats.frame_index, frame_index);
        assert_eq!(outcome.stats.ignored, 0);
        assert_eq!(outcome.stats.driver_errors, 0);
        assert_eq!(outcome.stats.controls + outcome.stats.glyphs, 0);
        assert_eq!(outcome.image.pixel(0, 0), Some([0, 0, 0, 0]));
        assert_eq!(
            outcome
                .image
                .pixel(origin.0 as u32 + 16, origin.1 as u32 + 16),
            Some([250, 248, 200, 255]),
            "glint must remain above the expression layers"
        );
        let background = outcome.image.pixel(6, 6).unwrap();
        assert!(
            background[3] > 0 && background[3] < 255,
            "textured translucent background missing"
        );
    }
    assert_eq!(
        expected.stats.drawn, ITEM_COUNT,
        "visible alpha-zero sprites must still be submitted"
    );
    assert_eq!(expected.stats.from_registry, ITEM_COUNT);
    assert_eq!(expected.stats.skipped, 0);
    assert_eq!(actual.stats.drawn, ITEM_COUNT - HIDDEN_COUNT);
    assert_eq!(actual.stats.from_registry, ITEM_COUNT - HIDDEN_COUNT);
    assert_eq!(actual.stats.skipped, HIDDEN_COUNT);
    assert_eq!(expected.stats.drawn - actual.stats.drawn, HIDDEN_COUNT);
    totals.frames += 1;
    totals.reference_instances += expected.stats.drawn;
    totals.culled_instances += actual.stats.drawn;
    actual.image.rgba
}

#[test]
fn pet_inactive_expression_visibility_matches_transparent_reference() {
    let _guard = gpu_lock();
    let Some(mut reference_gpu) = open_canvas() else {
        return;
    };
    let mut culled_gpu = open_canvas().expect("second GPU consumer");
    let mut reference = Scene::new(false, 1);
    let mut culled = Scene::new(true, 1);
    let mut totals = Totals::default();
    let mut previous_generation_image = None;

    for generation in 1..=2 {
        for consumer in [&mut reference_gpu, &mut culled_gpu] {
            consumer
                .register_texture(texture_key(generation), 64, 64, &packed_texture(generation))
                .expect("register packed outfit generation");
        }
        if generation == 2 {
            reference.replace_outfit(generation);
            culled.replace_outfit(generation);
        }
        // Every eye/mouth combination includes the idle-blink sheet (role 13).
        // Between activations the old expression moves while the next one is
        // hidden, so a stale pose on reactivation changes the image immediately.
        let mut first = true;
        for eyes in [1, 3, 5, 7, 13] {
            for mouth in [2, 4, 6] {
                let staging_eyes = if eyes == 1 { 13 } else { 1 };
                let staging_mouth = if mouth == 2 { 6 } else { 2 };
                let staging_origin = (18.0, 14.0);
                reference.apply(staging_eyes, staging_mouth, staging_origin);
                culled.apply(staging_eyes, staging_mouth, staging_origin);
                let lifecycle = if first {
                    (ITEM_COUNT, if generation == 2 { ITEM_COUNT } else { 0 })
                } else {
                    (0, 0)
                };
                compare_frame(
                    &mut reference,
                    &mut culled,
                    &mut reference_gpu,
                    &mut culled_gpu,
                    lifecycle,
                    staging_origin,
                    &mut totals,
                );
                first = false;

                // Move twice with the target roles hidden before activating.
                for origin in [(24.0, 18.0), (32.0, 22.0)] {
                    reference.apply(staging_eyes, staging_mouth, origin);
                    culled.apply(staging_eyes, staging_mouth, origin);
                    compare_frame(
                        &mut reference,
                        &mut culled,
                        &mut reference_gpu,
                        &mut culled_gpu,
                        (0, 0),
                        origin,
                        &mut totals,
                    );
                }
                let origin = (40.0, 26.0);
                reference.apply(eyes, mouth, origin);
                culled.apply(eyes, mouth, origin);
                let activated = compare_frame(
                    &mut reference,
                    &mut culled,
                    &mut reference_gpu,
                    &mut culled_gpu,
                    (0, 0),
                    origin,
                    &mut totals,
                );
                let repeated = compare_frame(
                    &mut reference,
                    &mut culled,
                    &mut reference_gpu,
                    &mut culled_gpu,
                    (0, 0),
                    origin,
                    &mut totals,
                );
                assert_eq!(activated, repeated, "unchanged repeated frame drifted");
                if eyes == 1 && mouth == 2 {
                    if let Some(previous) = previous_generation_image.take() {
                        assert_ne!(
                            activated, previous,
                            "new outfit generation must sample new pixels"
                        );
                    }
                    previous_generation_image = Some(activated);
                }
            }
        }
    }
    let reduction = totals.reference_instances - totals.culled_instances;
    assert_eq!(reduction, totals.frames * HIDDEN_COUNT);
    eprintln!(
        "pet visibility real-GPU regression passed across {} frame pairs, including first/repeated frames and two outfit generations; actual submitted instances {} -> {}, reduced by {} (60%)",
        totals.frames, totals.reference_instances, totals.culled_instances, reduction,
    );
}
