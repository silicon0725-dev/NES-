//! Linear latitude-longitude sampling for the existing RGBM environment bake.
use nes_media::image::{decode_hdr, HdrImage};
use nes_render_wgpu::mesh3d::EnvironmentMap;
use std::{
    f32::consts::{PI, TAU},
    io::Read,
};

pub fn load(path: &str, ev: f32) -> Result<EnvironmentMap, String> {
    const LIMIT: u64 = 48 * 1024 * 1024;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("{path}: {e}"))?;
    if bytes.len() as u64 > LIMIT {
        return Err("HDR exceeds 48 MiB".into());
    }
    let image = decode_hdr(&bytes).map_err(|e| format!("{path}: {e}"))?;
    if image.width != 2 * image.height {
        return Err("expected 2:1 equirectangular HDR".into());
    }
    let gain = ev.exp2();
    Ok(EnvironmentMap::bake(|dir| {
        sample(&image, dir).map(|v| v * gain)
    }))
}

// Texel centers; wrap across the -X seam and clamp at the poles.
fn sample(image: &HdrImage, [x, y, z]: [f32; 3]) -> [f32; 3] {
    let (w, h) = (image.width as i32, image.height as i32);
    let u = (z.atan2(x) / TAU + 0.5) * w as f32 - 0.5;
    let v = y.clamp(-1., 1.).acos() / PI * h as f32 - 0.5;
    let (i, j) = (u.floor() as i32, v.floor() as i32);
    let (a, b) = (u - i as f32, v - j as f32);
    let offset = |col: i32, row: i32| 3 * (row.clamp(0, h - 1) * w + col.rem_euclid(w)) as usize;
    let [p, q, r, s] = [
        offset(i, j),
        offset(i + 1, j),
        offset(i, j + 1),
        offset(i + 1, j + 1),
    ];
    let rgb = &image.rgb;
    std::array::from_fn(|k| {
        ((1. - a) * rgb[p + k] + a * rgb[q + k]) * (1. - b)
            + ((1. - a) * rgb[r + k] + a * rgb[s + k]) * b
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn radiance_preserves_highlights_and_rejects_truncation() {
        let bytes = include_bytes!("../assets/twilight.hdr");
        let img = decode_hdr(bytes).unwrap();
        assert_eq!((img.width, img.height), (128, 64));
        assert!(img.rgb.iter().any(|&v| v > 8.));
        assert!(decode_hdr(&bytes[..100]).is_err());
        assert!(decode_hdr(include_bytes!("../assets/wave.png")).is_err());
    }
    #[test]
    fn seam_poles_and_axis_convention() {
        let img = HdrImage {
            width: 4,
            height: 2,
            rgb: (0..8).flat_map(|v| [v as f32; 3]).collect(),
        };
        let at = |d| sample(&img, d)[0];
        assert_eq!(at([0., 1., 0.]), 1.5);
        assert_eq!(at([0., -1., 0.]), 5.5);
        assert_eq!(at([0., 0., 1.]), 4.5);
        assert_eq!(at([0., 0., -1.]), 2.5);
        assert_eq!(at([-1., 0., 0.]), 3.5);
        assert_eq!(at([-1., 0., -0.]), 3.5);
    }
}
