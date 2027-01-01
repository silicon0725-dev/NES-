@group(1) @binding(1) var<storage,read> lights:LightList;
@group(1) @binding(2) var<storage,read> masks:array<u32>;
fn accumulate(in:Out, b:Brdf, initial:vec3f) -> vec3f {
    var sum = initial;
    if dot(in.normal,in.normal)==0. { return sum; } // sky or unlit
    if lights.reference != 0u {
        for (var i=0u; i<lights.count; i++) {
            let l = lights.items[i];
            sum += local_light(in,l.sphere,l.color_cutoff,l.axis,b);
        }
        return sum;
    }
    // Fragment position.w is 1/clip.w. Half-octave slices, last extends to infinity.
    let depth_ratio = max(1., 1./(in.position.w*frame[3].w));
    let slice = min(SLICES-1u, u32(2.*log2(depth_ratio)));
    let base = mask_base(vec3u(vec2u(in.position.xy)/TILE,slice), grid_size(lights.size));
    for (var w=0u; w*32u<lights.count; w++) {
        var bits = masks[base+w];
        while bits!=0u {
            let i = w*32u + firstTrailingBit(bits);
            let l = lights.items[i];
            sum += local_light(in,l.sphere,l.color_cutoff,l.axis,b);
            bits &= bits-1u;
        }
    }
    return sum;
}
