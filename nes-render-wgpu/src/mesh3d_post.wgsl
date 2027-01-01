// Input and scratch buffers store scene-linear radiance. Only tone_map writes sRGB.
@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var glow: texture_2d<f32>;
struct Settings { x:f32, y:f32, z:f32, strength:f32, radius:f32, pad0:f32, pad1:f32, pad2:f32 }
@group(0) @binding(2) var<uniform> settings: Settings;

@vertex fn fullscreen(@builtin(vertex_index) id: u32) -> @builtin(position) vec4f {
    let xy = array<vec2f,3>(vec2f(-1,-1),vec2f(3,-1),vec2f(-1,3))[id];
    return vec4f(xy,0.,1.);
}

// Threshold before the 4x4 reduction so a small bright emitter can still bloom.
@fragment fn bright_pass(@builtin(position) pos:vec4f) -> @location(0) vec4f {
    let origin = vec2i(pos.xy)*4;
    let count = min(vec2i(4),vec2i(textureDimensions(source))-origin);
    var sum = vec3f(0.);
    for (var y=0; y<count.y; y++) {
        for (var x=0; x<count.x; x++) {
            let c = textureLoad(source,origin+vec2i(x,y),0).rgb;
            let peak = max(c.r,max(c.g,c.b));
            sum += c * (max(peak-settings.z,0.)/max(peak,0.00001));
        }
    }
    return vec4f(sum/f32(count.x*count.y),1.);
}

// Separable, normalized 17-tap Gaussian. Clamp rather than wrapping across edges.
fn blur(p:vec2i, axis:vec2i) -> vec4f {
    let last = vec2i(textureDimensions(source))-1;
    var sum = vec3f(0.);
    var weight = 0.;
    for (var i=-8; i<=8; i++) {
        let w = exp(-f32(i*i)/24.5);
        sum += w*textureLoad(source,clamp(p+axis*i,vec2i(0),last),0).rgb;
        weight += w;
    }
    return vec4f(sum/weight,1.);
}
@fragment fn blur_x(@builtin(position) pos:vec4f) -> @location(0) vec4f {
    return blur(vec2i(pos.xy),vec2i(1,0));
}
@fragment fn blur_y(@builtin(position) pos:vec4f) -> @location(0) vec4f {
    return blur(vec2i(pos.xy),vec2i(0,1));
}
fn tap(p:vec2i) -> vec3f {
    return textureLoad(glow,clamp(p,vec2i(0),vec2i(textureDimensions(glow))-1),0).rgb;
}
fn upsample(xy:vec2f) -> vec3f {
    let p = xy*0.25-0.5;
    let q = vec2i(floor(p));
    let f = fract(p);
    return mix(mix(tap(q),tap(q+vec2i(1,0)),f.x),
               mix(tap(q+vec2i(0,1)),tap(q+vec2i(1)),f.x),f.y);
}
@fragment fn tone_map(@builtin(position) pos:vec4f) -> @location(0) vec4f {
    var c = textureLoad(source,vec2i(pos.xy),0).rgb;
    if settings.y>0. { c += settings.y*upsample(pos.xy); }
    // ACES filmic approximation (not a full ACES color-management transform).
    let x = c * settings.x;
    let m = saturate((x*(2.51*x+0.03))/(x*(2.43*x+0.59)+0.14));
    let srgb = select(1.055*pow(m,vec3f(1./2.4))-0.055,12.92*m,m<=vec3f(0.0031308));
    return vec4f(srgb,1.);
}
