@group(0) @binding(0) var albedo: texture_2d<f32>;
@group(0) @binding(1) var nearest: sampler;

@group(1) @binding(0) var shadow_map: texture_depth_2d;

// Orthographic light volume centred at world origin, radius 6, depth ±10.
fn light_space(p: vec3f, sun: vec3f) -> vec3f {
    let axis = select(vec3f(0,1,0),vec3f(0,0,1),abs(sun.y)>0.98);
    let right = normalize(cross(axis,sun));
    let up = cross(sun,right);
    return vec3f(dot(p,right)/6.,dot(p,up)/6.,0.5-dot(p,sun)/20.);
}

@vertex fn vs_shadow(@location(0) pos: vec4f, @location(6) light: vec4f) -> @builtin(position) vec4f {
    return vec4f(light_space(pos.xyz,light.xyz),1.);
}

struct Out {
    @builtin(position) position: vec4f,
    @location(0) color: vec3f,
    @location(1) mapping: vec3f,
    @location(2) shadow: vec4f,
    @location(3) world: vec3f,
    @location(4) normal: vec3f,
    @location(5) direct_rgb: vec3f,
    @location(6) ambient: vec3f,
    @location(7) @interpolate(flat) pos0: vec4f,
    @location(8) @interpolate(flat) rgb0: vec4f,
    @location(9) @interpolate(flat) axis0: vec4f,
    @location(10) @interpolate(flat) pos1: vec4f,
    @location(11) @interpolate(flat) rgb1: vec4f,
    @location(12) @interpolate(flat) axis1: vec4f,
}

// One instance record holds the three view-projection rows and sun direction.
@vertex fn vs_main(@builtin(vertex_index) id: u32,
    @location(0) pos: vec4f, @location(1) normal: vec4f, @location(2) color: vec4f,
    @location(3) right: vec4f, @location(4) up: vec4f, @location(5) forward: vec4f,
    @location(6) light: vec4f, @location(7) mapping: vec4f,
    @location(8) ambient: vec4f, @location(9) sunlight: vec4f,
    @location(10) p0: vec4f, @location(11) c0: vec4f, @location(12) a0: vec4f,
    @location(13) p1: vec4f, @location(14) c1: vec4f, @location(15) a1: vec4f) -> Out {
    // Full-screen triangle at the far end of the depth range.
    if id < 3u {
        let xy = array<vec2f,3>(vec2f(-1,-1),vec2f(3,-1),vec2f(-1,3))[id];
        let sky = (vec3f(18,33,65) + vec3f(29,60,57) * (0.5 - xy.y * 0.5)) / 255.;
        var sky_out: Out;
        sky_out.position = vec4f(xy, 0.999999, 1.);
        sky_out.color = sky;
        sky_out.ambient = vec3f(1.);
        return sky_out;
    }
    let distance = dot(pos, forward);
    // Infinite far plane, WebGPU depth in [0,1], near distance in light.w.
    let clip = vec4f(dot(pos,right), dot(pos,up), distance - light.w, distance);
    let direct = max(0.,dot(normal.xyz,light.xyz));
    return Out(clip, color.rgb, mapping.xyz,vec4f(light_space(pos.xyz,light.xyz),direct),
        pos.xyz, normal.xyz, sunlight.rgb * direct, ambient.rgb, p0,c0,a0,p1,c1,a1);
}

fn local_light(in: Out, p: vec4f, rgb: vec4f, axis: vec4f) -> vec3f {
    let delta = p.xyz - in.world;
    let d2 = dot(delta,delta);
    if p.w <= 0. || d2 >= p.w*p.w || d2 < 1e-10 { return vec3f(0.); }
    let dir = delta * inverseSqrt(d2);
    let falloff = 1. - d2/(p.w*p.w);
    var power = max(0., dot(dir,in.normal))*falloff*falloff;
    if dot(axis.xyz,axis.xyz) > 0.5 {
        power *= smoothstep(rgb.w, mix(rgb.w,1.,0.4), -dot(axis.xyz,dir));
    }
    return rgb.xyz * power;
}
fn surface(in: Out, visibility: f32) -> vec4f {
    let lit = in.color * (in.ambient + in.direct_rgb * visibility
        + local_light(in,in.pos0,in.rgb0,in.axis0) + local_light(in,in.pos1,in.rgb1,in.axis1));
    if in.mapping.z > 0.5 {
        let base = textureSampleLevel(albedo, nearest, in.mapping.xy, 0.).rgb;
        return vec4f(lit * base, 1.);
    }
    return vec4f(lit, 1.);
}

@fragment fn fs_main(in: Out) -> @location(0) vec4f { return surface(in,1.); }

@fragment fn fs_shadow(in: Out) -> @location(0) vec4f {
    let p = in.shadow.xyz;
    let direct = in.shadow.w;
    if direct <= 0. || any(abs(p.xy)>=vec2f(1.)) || p.z<=0. || p.z>=1. { return surface(in,1.); }
    let size = vec2i(textureDimensions(shadow_map));
    let pixel = vec2i((p.xy*vec2f(0.5,-0.5)+0.5)*vec2f(size));
    let bias = 0.00055 + 0.0017*(1.-direct);
    var blocked = 0.;
    for(var y = -1; y <= 1; y++) {
        for(var x = -1; x <= 1; x++) {
            let tap = clamp(pixel+vec2i(x,y),vec2i(0),size-1);
            if p.z-bias > textureLoad(shadow_map,tap,0) { blocked += 1.; }
        }
    }
    // Keep ambient illumination; attenuate only the directional component.
    return surface(in,1.-blocked/9.);
}
