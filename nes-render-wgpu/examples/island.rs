//! NES 3D prototype: shared software and wgpu preview.
#[path = "island/demo.rs"]
mod demo;
#[path = "island/raster.rs"]
mod raster;
#[cfg(test)]
use demo::camera;
use demo::Mesh;
use raster::*;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    demo::run(
        Mesh::island(),
        V(-0.5, 1., 0.65),
        None,
        None,
        None,
        None,
        &[],
    )
}
#[test]
#[ignore = "requires wgpu-native and an adapter"]
fn native_matches_software_across_views() {
    let ctx = nes_render_wgpu::GpuContext::open().unwrap();
    let mesh = Mesh::island();
    let vertices: Vec<_> = mesh.0.iter().flat_map(Face::vertices).collect();
    let mut pass = nes_render_wgpu::mesh3d::MeshPass::new(&ctx, 320, 240, &vertices).unwrap();
    let mut reference = Image::new(320, 240);
    let sun = V(-0.5, 1., 0.65);
    for (yaw, pitch, distance) in [(0.57, 0.49, 13.4), (-1., 0.9, 8.), (2.3, 0.2, 12.)] {
        let cam = camera(yaw, pitch, distance);
        let native = pass.draw(cam.rows(320. / 240., sun)).unwrap();
        reference.render(&mesh.0, cam, sun);
        assert_eq!(native.rgba.len(), reference.rgba.len());
        // Allow UNORM rounding plus sparse coverage differences on shared edges.
        let different = native
            .rgba
            .chunks_exact(4)
            .zip(reference.rgba.chunks_exact(4))
            .filter(|(a, b)| a.iter().zip(*b).any(|(x, y)| x.abs_diff(*y) > 2))
            .count();
        println!("yaw {yaw}: {different}/76800 pixels outside tolerance");
        assert!(different < 384);
    }
    assert_eq!(ctx.errors_len(), 0);
}
