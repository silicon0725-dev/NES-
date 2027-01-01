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
    @location(13) @interpolate(flat) eye_mode: vec4f,
    @location(14) @interpolate(flat) sun_emission: vec4f,
    @location(15) @interpolate(flat) environment: vec4f,
}

// One instance record holds the three view-projection rows and sun direction.
@vertex fn vs_main(@builtin(vertex_index) id: u32,
    @location(0) pos: vec4f, @location(1) normal: vec4f, @location(2) color: vec4f,
    @location(3) right: vec4f, @location(4) up: vec4f, @location(5) forward: vec4f,
    @location(6) light: vec4f, @location(7) mapping: vec4f,
    @location(8) ambient: vec4f, @location(9) sunlight: vec4f,
    @location(10) p0: vec4f, @location(11) c0: vec4f, @location(12) a0: vec4f,
    @location(13) p1: vec4f, @location(14) c1: vec4f, @location(15) a1: vec4f) -> Out {
    let env = vec4f(ambient.w,sunlight.w,a0.w,a1.w);
    // Full-screen triangle at the far end of the depth range.
    if id < 3u {
        let xy = array<vec2f,3>(vec2f(-1,-1),vec2f(3,-1),vec2f(-1,3))[id];
        let sky = (vec3f(18,33,65) + vec3f(29,60,57) * (0.5 - xy.y * 0.5)) / 255.;
        var sky_out: Out;
        sky_out.position = vec4f(xy, 0.999999, 1.);
        sky_out.color = sky;
        sky_out.ambient = vec3f(1.);
        sky_out.environment = env;
        if env.z > 0. {
            // Interpolate unnormalized camera rays across the full-screen triangle.
            sky_out.mapping.z = -1.;
            sky_out.world = forward.xyz + xy.x*right.xyz/dot(right.xyz,right.xyz)
                + xy.y*up.xyz/dot(up.xyz,up.xyz);
        }
        return sky_out;
    }
    let distance = dot(pos, forward);
    // Infinite far plane, WebGPU depth in [0,1], near distance in light.w.
    let clip = vec4f(dot(pos,right), dot(pos,up), distance - light.w, distance);
    // Pack response in the spare normal/color lanes; position.w stays homogeneous.
    let unlit = color.w > 0.5;
    let n = select(normal.xyz, vec3f(0.), unlit);
    let fill = select(ambient.rgb, vec3f(1.), unlit) + vec3f(normal.w);
    let direct = max(0.,dot(n,light.xyz));
    // Orthogonal view rows include projection scale. Undo it to recover the eye.
    var eye = vec3f(0.);
    if color.w < 0. {
        eye = -right.xyz * (right.w / dot(right.xyz,right.xyz))
            - up.xyz * (up.w / dot(up.xyz,up.xyz))
            - forward.xyz * (forward.w / dot(forward.xyz,forward.xyz));
    }
    return Out(clip, color.rgb, mapping.xyz,vec4f(light_space(pos.xyz,light.xyz),direct),
        pos.xyz, n, select(sunlight.rgb * direct,sunlight.rgb,color.w<0.),
        select(fill,ambient.rgb,color.w<0.), p0,c0,a0,p1,c1,a1,
        vec4f(eye,color.w),vec4f(light.xyz,normal.w),env);
}

// Cook-Torrance with GGX distribution, separable Smith masking and Schlick Fresnel.
struct Brdf {
    base: vec3f, n: vec3f, v: vec3f, metal: f32, alpha2: f32,
}
fn smith(nd: f32, a2: f32) -> f32 {
    return 2.*nd / (nd + sqrt(a2 + (1.-a2)*nd*nd));
}
fn reflectance(b: Brdf, l: vec3f) -> vec3f {
    let nl = saturate(dot(b.n,l));
    let nv = saturate(dot(b.n,b.v));
    if min(nl,nv) <= 0. { return vec3f(0.); }
    let h = normalize(l+b.v);
    let nh = saturate(dot(b.n,h));
    let f0 = mix(vec3f(0.04),b.base,b.metal);
    let f = f0 + (1.-f0)*pow(1.-saturate(dot(b.v,h)),5.);
    let d = 1.-nh*nh + nh*nh*b.alpha2;
    let distribution = b.alpha2/(3.14159265*d*d);
    let g = smith(nl,b.alpha2)*smith(nv,b.alpha2);
    let diffuse = (1.-f)*(1.-b.metal)*b.base/3.14159265;
    return diffuse*nl + distribution*g*f/(4.*nv);
}
fn local_light(in: Out, p: vec4f, rgb: vec4f, axis: vec4f, b: Brdf) -> vec3f {
    let delta = p.xyz - in.world;
    let d2 = dot(delta,delta);
    if p.w <= 0. || d2 >= p.w*p.w || d2 < 1e-10 { return vec3f(0.); }
    let dir = delta * inverseSqrt(d2);
    let falloff = 1. - d2/(p.w*p.w);
    var power = falloff*falloff;
    if in.eye_mode.w >= 0. { power = max(0., dot(dir,in.normal))*falloff*falloff; }
    if dot(axis.xyz,axis.xyz) > 0.5 {
        power *= smoothstep(rgb.w, mix(rgb.w,1.,0.4), -dot(axis.xyz,dir));
    }
    if in.eye_mode.w < 0. { return rgb.xyz * power * reflectance(b,dir); }
    return rgb.xyz * power;
}
fn env_pixel(origin: vec2i, p: vec2i, band: i32) -> vec3f {
    let q = vec2i((p.x+64)%64, clamp(p.y,0,31)+32*band);
    let rgbm = textureLoad(albedo, origin+q, 0);
    return rgbm.rgb*(8.*rgbm.a);
}
fn environment(env: vec4f, dir: vec3f, band: i32) -> vec3f {
    // Bilinear sampling in linear space after RGBM decode; longitude wraps.
    let origin = vec2i(round(env.xy*vec2f(textureDimensions(albedo))));
    var lon = 0.;
    if abs(dir.x)+abs(dir.z)>1e-7 { lon = atan2(dir.z,dir.x); }
    let uv = vec2f(lon/6.2831853+0.5,acos(clamp(dir.y,-1.,1.))/3.14159265);
    let p = uv*vec2f(64.,32.)-0.5;
    let i = vec2i(floor(p));
    let w = fract(p);
    let a = mix(env_pixel(origin,i,band),env_pixel(origin,i+vec2i(1,0),band),w.x);
    let b = mix(env_pixel(origin,i+vec2i(0,1),band),env_pixel(origin,i+vec2i(1,1),band),w.x);
    return mix(a,b,w.y);
}
fn image_light(env: vec4f, b: Brdf, rough: f32) -> vec3f {
    let nv = saturate(dot(b.n,b.v));
    let f0 = mix(vec3f(0.04),b.base,b.metal);
    // Analytic split-sum DFG fit (no texture LUT).
    let r = rough*vec4f(-1.,-0.0275,-0.572,0.022)+vec4f(1.,0.0425,1.04,-0.04);
    let a = min(r.x*r.x, exp2(-9.28*nv))*r.x+r.y;
    let dfg = vec2f(-1.04,1.04)*a+r.zw;
    let spec_weight = saturate(f0*dfg.x+dfg.y);
    let level = rough*5.;
    let lo = i32(floor(level));
    let ray = reflect(-b.v,b.n);
    let reflected = mix(environment(env,ray,lo),environment(env,ray,min(5,lo+1)),fract(level));
    let diffuse = environment(env,b.n,6)*b.base*(1.-b.metal)*(1.-spec_weight);
    return diffuse + reflected*spec_weight;
}
fn display_color(hdr: vec3f) -> vec4f {
    let mapped = hdr/(1.+hdr);
    let display = select(1.055*pow(mapped,vec3f(1./2.4))-0.055,12.92*mapped,mapped<=vec3f(0.0031308));
    return vec4f(display,1.);
}
fn surface(in: Out, visibility: f32) -> vec4f {
    if in.mapping.z < 0. { return display_color(environment(in.environment,normalize(in.world),0)); }
    var b: Brdf;
    if in.eye_mode.w < 0. {
        let packed = u32(-1.-in.eye_mode.w);
        let rough = max(0.08, f32(packed & 255u)/255.);
        let metal = f32(packed >> 8u)/255.;
        var srgb = in.color;
        if in.mapping.z > 0.5 {
            srgb *= textureSampleLevel(albedo, nearest, in.mapping.xy, 0.).rgb;
        }
        let base = select(pow((srgb+0.055)/1.055,vec3f(2.4)),srgb/12.92,srgb<=vec3f(0.04045));
        b = Brdf(base, normalize(in.normal), normalize(in.eye_mode.xyz-in.world),metal,rough*rough*rough*rough);
        let direct = reflectance(b,in.sun_emission.xyz)*in.direct_rgb*visibility;
        let local = local_light(in,in.pos0,in.rgb0,in.axis0,b)+local_light(in,in.pos1,in.rgb1,in.axis1,b);
        if in.environment.z > 0. {
            return display_color(direct + local + image_light(in.environment,b,rough) + base*in.sun_emission.w);
        }
        return display_color(direct + local + base*(in.ambient + in.sun_emission.w));
    }
    let lit = in.color * (in.ambient + in.direct_rgb * visibility
        + local_light(in,in.pos0,in.rgb0,in.axis0,b) + local_light(in,in.pos1,in.rgb1,in.axis1,b));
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
    var bias = 0.00055 + 0.0017*(1.-direct);
    if in.eye_mode.w < 0. {
        // Bound depth change across the PCF taps on sloping receivers.
        let slope = sqrt(max(0.,1.-direct*direct))/max(direct,0.12);
        bias = max(bias, 2.12 * (12./20.) * slope / f32(size.x));
    }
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
