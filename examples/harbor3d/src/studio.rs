//! Procedural material inspection meshes, in local space.
use super::{Face, Mesh, V};
use std::f32::consts::{PI, TAU};

// Cofactor matrix is proportional to inverse transpose for positive scale.
pub fn transform_normals(world: [[f32; 3]; 4], ns: [V; 3]) -> [V; 3] {
    let [a, b, c, _] = world.map(|[x, y, z]| V(x, y, z));
    ns.map(|V(x, y, z)| (b.cross(c) * x + c.cross(a) * y + a.cross(b) * z).unit())
}
pub fn sphere() -> Mesh {
    let mut m = Mesh::default();
    let point = |i: usize, j: usize| {
        if j == 0 {
            return V(0., -1., 0.);
        }
        if j == 48 {
            return V(0., 1., 0.);
        }
        let (s, c) = (TAU * (i % 96) as f32 / 96.).sin_cos();
        let (y, r) = (PI * (j as f32 / 48. - 0.5)).sin_cos();
        V(c * r, y, s * r)
    };
    let mut push = |p| {
        let mut f = Face::new(p, [255; 3], None);
        f.4 = Some(p);
        m.0.push(f)
    };
    for i in 0..96 {
        for j in 0..48 {
            let (a, b, c, d) = (
                point(i, j),
                point(i, j + 1),
                point(i + 1, j),
                point(i + 1, j + 1),
            );
            if j != 0 {
                push([a, b, c])
            }
            if j != 47 {
                push([c, b, d])
            }
        }
    }
    m
}
/// Thin torus around Y, with matching normals across both seams.
pub fn ring() -> Mesh {
    let mut m = Mesh::default();
    let vertex = |i: usize, j: usize| {
        let (s, c) = (TAU * (i % 128) as f32 / 128.).sin_cos();
        let (y, r) = (TAU * (j % 12) as f32 / 12.).sin_cos();
        let n = V(c * r, y, s * r);
        (V(c, 0., s) + n * 0.017, n)
    };
    for i in 0..128 {
        for j in 0..12 {
            let (a, b, c, d) = (
                vertex(i, j),
                vertex(i, j + 1),
                vertex(i + 1, j),
                vertex(i + 1, j + 1),
            );
            for tri in [[a, b, c], [c, b, d]] {
                let mut face = Face::new(tri.map(|v| v.0), [255; 3], None);
                face.4 = Some(tri.map(|v| v.1));
                m.0.push(face);
            }
        }
    }
    m
}
pub fn plinth() -> Mesh {
    let mut m = Mesh::default();
    m.layer(V(0., -0.25, 0.), 1., 1., 0.20, 96, 0xb4bbc7);
    m.layer(V(0., -0.05, 0.), 1., 0.96, 0.05, 96, 0xffffff);
    m
}
