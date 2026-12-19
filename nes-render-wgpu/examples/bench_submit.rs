//! CPU snapshot microbenchmark. No GPU, surface, font or asset I/O is included.
//! Run `cargo run --release --example bench_submit` for paired reference/cached measurements.
use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Instant;

use nes_render_api::{
    Affine2, FrameInfo, ItemHandle, NullRenderServer, RenderAssetKey, RenderCommand, RenderServer,
    Vec2,
};
use nes_render_wgpu::WgpuRenderServer;

struct CountingAllocator;
static COUNTING: AtomicBool = AtomicBool::new(false);
static ALLOCATIONS: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        if COUNTING.load(Ordering::Relaxed) {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        if COUNTING.load(Ordering::Relaxed) {
            ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        }
        unsafe { System.realloc(ptr, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

// NullRenderServer still sorts its map values on every submit. It also maintains
// diagnostic counters, so this is a reference comparison, not a historic binary.
struct Scene<S> {
    server: S,
    handles: Vec<ItemHandle>,
    commands: Vec<RenderCommand>,
    frame: FrameInfo,
}

impl<S: RenderServer> Scene<S> {
    fn new(mut server: S, count: usize) -> Self {
        let mut handles = Vec::with_capacity(count);
        for index in 0..count {
            let item = server.create_item(RenderAssetKey::from_parts(index as u32 + 1, 1));
            server.set_z(
                item,
                (index * 37 % 31) as i32 - 15,
                (index * 17 % 23) as u64,
            );
            server.set_tint(item, [255, 230, 210, 200]);
            server.set_uv(item, [0.0, 0.0, 1.0, 1.0]);
            handles.push(item);
        }
        Self {
            server,
            handles,
            commands: Vec::new(),
            frame: FrameInfo::new(0, 0.0, 0.0, Vec2::new(288.0, 258.0)),
        }
    }

    fn submit(&mut self, index: usize, animate: bool) {
        if animate {
            for (offset, &item) in self.handles.iter().enumerate() {
                self.server.set_transform(
                    item,
                    Affine2::translation((index % 97) as f32, offset as f32),
                );
                self.server.set_z(
                    item,
                    (offset * 37 % 31) as i32 - 15,
                    (offset * 17 % 23) as u64,
                );
            }
        }
        self.server.submit_into(&self.frame, &mut self.commands);
        black_box(&self.commands);
    }

    fn measure(&mut self, batch: usize, frames: usize, animate: bool) -> (f64, f64) {
        ALLOCATIONS.store(0, Ordering::Relaxed);
        COUNTING.store(true, Ordering::Relaxed);
        let start = Instant::now();
        for index in 0..frames {
            self.submit(index + batch * frames, animate);
        }
        let elapsed = start.elapsed();
        COUNTING.store(false, Ordering::Relaxed);
        (
            elapsed.as_secs_f64() * 1_000_000.0 / frames as f64,
            ALLOCATIONS.load(Ordering::Relaxed) as f64 / frames as f64,
        )
    }
}

fn run(count: usize, animate: bool) {
    let mut reference = Scene::new(NullRenderServer::new(), count);
    let mut cached = Scene::new(WgpuRenderServer::new(), count);
    for index in 0..32 {
        reference.submit(index, animate);
        cached.submit(index, animate);
        assert_eq!(reference.commands, cached.commands);
    }
    let frames = (100_000 / count).clamp(20, 2000);
    let mut samples = [[0.0_f64; 12]; 4];
    for batch in 0..12 {
        let (a, b) = if batch % 2 == 0 {
            (
                reference.measure(batch, frames, animate),
                cached.measure(batch, frames, animate),
            )
        } else {
            let b = cached.measure(batch, frames, animate);
            (reference.measure(batch, frames, animate), b)
        };
        assert_eq!(reference.commands, cached.commands);
        for (row, value) in samples.iter_mut().zip([a.0, b.0, a.1, b.1]) {
            row[batch] = value;
        }
    }
    let [a, b, aa, ba] = samples.map(|mut xs| {
        xs.sort_by(f64::total_cmp);
        (xs[5] + xs[6]) * 0.5
    });
    println!("items={count} animated={animate} reference_us={a:.4} cached_us={b:.4} alloc_per_frame={aa:.2}->{ba:.2} frames_per_sample={frames} samples=12");
}

fn main() {
    for count in [50, 500, 5_000] {
        for animate in [false, true] {
            run(count, animate);
        }
    }
}
