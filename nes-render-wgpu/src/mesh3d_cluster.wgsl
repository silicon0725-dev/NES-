@group(0) @binding(0) var<uniform> frame:array<vec4f,12>;
@group(0) @binding(1) var<storage,read> lights:LightList;
@group(0) @binding(2) var<storage,read_write> masks:array<u32>;

// Pull clip half-spaces back to world space. Retain boundary cases; the
// fragment stage tests the exact radius and spot cone. No opaque depth input:
// transparent layers and off-screen emitters reaching into view are valid.
fn plane(p:vec4f) -> vec4f { return p / length(p.xyz); }
@compute @workgroup_size(8,4,1)
fn cluster(@builtin(global_invocation_id) cell:vec3u) {
    let grid = grid_size(lights.size);
    if any(cell.xy >= grid) { return; }
    let step = 2. * f32(TILE) / vec2f(lights.size);
    let lo = vec2f(cell.xy)*step - 1.;
    let hi = lo + step;
    let z = frame[2];
    let left = plane(frame[0] - lo.x*z);
    let right = plane(hi.x*z - frame[0]);
    let top = plane(-frame[1] - lo.y*z);
    let bottom = plane(hi.y*z + frame[1]);
    let near = frame[3].w * exp2(0.5*f32(cell.z));
    let far = near * sqrt(2.);
    var bits:array<u32,8>;
    for (var i=0u; i<lights.count; i++) {
        let s = lights.items[i].sphere;
        let p = vec4f(s.xyz,1.);
        let d = dot(z,p);
        let r = s.w + 0.00002 * max(1.,max(abs(d),s.w));
        if s.w<=0. || d+r<near || (cell.z+1u<SLICES && d-r>far) { continue; }
        if min(min(dot(left,p),dot(right,p)),min(dot(top,p),dot(bottom,p))) >= -r {
            bits[i/32u] |= u32(lights.items[i].axis.w);
        }
    }
    let base = mask_base(cell,grid);
    // Always replace every word, including those vacated since the last frame.
    for (var w=0u; w<WORDS; w++) { masks[base+w] = bits[w]; }
}
