// Scene and bloom are linear. FXAA reads the encoded SDR result of tone_map.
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

// FXAA-style directional edge search. Coordinates are integer pixel centers;
// clamp both sides at the image border, including on 1-pixel targets.
fn aa_rgb(p:vec2i) -> vec3f {
    return textureLoad(source,clamp(p,vec2i(0),vec2i(textureDimensions(source))-1),0).rgb;
}
fn aa_luma(c:vec3f) -> f32 { return dot(c,vec3f(0.299,0.587,0.114)); }

// Follow the midpoint between two rows/columns until their average luma
// changes. Signed distance encodes whether the endpoint crosses our edge.
fn aa_span(p:vec2i, along:vec2i, across:vec2i, center:f32, delta:f32) -> f32 {
    for (var i=1; i<=8; i++) {
        let q = p + i*along;
        let deviation = aa_luma(aa_rgb(q)+aa_rgb(q+across)) - 2.*center - delta;
        if abs(deviation) >= 0.5*abs(delta) {
            return select(-f32(i),f32(i),deviation*delta>0.);
        }
    }
    return -9.;
}
@fragment fn fxaa(@builtin(position) pos:vec4f) -> @location(0) vec4f {
    let p = vec2i(pos.xy);
    let x = vec2i(1,0);
    let y = vec2i(0,1);
    let rgb = aa_rgb(p);
    let c = aa_luma(rgb);
    let n = aa_luma(aa_rgb(p-y)); let s = aa_luma(aa_rgb(p+y));
    let w = aa_luma(aa_rgb(p-x)); let e = aa_luma(aa_rgb(p+x));
    let hi = max(c,max(max(n,s),max(w,e)));
    let lo = min(c,min(min(n,s),min(w,e)));
    let contrast = hi-lo;
    if contrast < max(0.03125,hi*0.125) { return vec4f(rgb,1.); }
    let nw = aa_luma(aa_rgb(p-x-y)); let ne = aa_luma(aa_rgb(p+x-y));
    let sw = aa_luma(aa_rgb(p-x+y)); let se = aa_luma(aa_rgb(p+x+y));
    let h = abs(nw+sw-2.*w)+2.*abs(n+s-2.*c)+abs(ne+se-2.*e);
    let v = abs(nw+ne-2.*n)+2.*abs(w+e-2.*c)+abs(sw+se-2.*s);
    let horizontal = h>=v;
    let tangent = select(y,x,horizontal);
    let normal = select(x,y,horizontal);
    let minus = select(w,n,horizontal)-c;
    let plus = select(e,s,horizontal)-c;
    let positive = abs(plus)>=abs(minus);
    let across = select(-normal,normal,positive);
    let delta = select(minus,plus,positive);
    if abs(delta)<0.0001 { return vec4f(rgb,1.); }
    let a = aa_span(p,tangent,across,c,delta);
    let b = aa_span(p,-tangent,across,c,delta);
    let near = select(b,a,abs(a)<abs(b));
    let edge = max(0.,near/(abs(a)+abs(b)));
    let offset = select(0.,0.5-edge,near>0.);
    let avg = (2.*(n+s+w+e)+nw+ne+sw+se)/12.;
    let subpixel = smoothstep(0.,1.,abs(avg-c)/contrast);
    let weight = max(offset,0.5*subpixel*subpixel);
    return vec4f(mix(rgb,aa_rgb(p+across),weight),1.);
}
