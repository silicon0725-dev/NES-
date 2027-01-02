// Shared depth reconstruction for the optional SSAO and SSR paths.
// The depth variant supplies depth_map and scene_depth for 1x or 4x.
@group(0) @binding(4) var<uniform> camera: array<vec4f,29>;

// View space: +X right, +Y up, +Z forward. Infinite far projection d=1-near/z.
// Treat the sky triangle (0.999999) and cleared pixels as missing geometry.
fn view_point(p:vec2i) -> vec3f {
    let size = vec2i(textureDimensions(depth_map));
    if any(p<vec2i(0)) || any(p>=size) { return vec3f(0.); }
    let d = scene_depth(p);
    if d>=0.999999 { return vec3f(0.); }
    let z = camera[3].w/(1.-d);
    let ndc = ((vec2f(p)+0.5)/vec2f(size)-0.5)*vec2f(2.,-2.)-camera[25].xy;
    let k = vec2f(length(camera[0].xyz),length(camera[1].xyz));
    return vec3f(ndc/k,1.)*z;
}
// Pick the less discontinuous side of each derivative at silhouettes.
fn tangent_at(p:vec2i, c:vec3f, axis:vec2i) -> vec3f {
    let a = view_point(p-axis);
    let b = view_point(p+axis);
    if a.z>0. && (b.z==0. || abs(a.z-c.z)<abs(b.z-c.z)) { return c-a; }
    if b.z>0. { return b-c; }
    return vec3f(0.);
}
fn geometric_normal(p:vec2i, c:vec3f) -> vec3f {
    let n = cross(tangent_at(p,c,vec2i(1,0)),tangent_at(p,c,vec2i(0,1)));
    return n/max(length(n),1e-20);
}
fn focal_pixels() -> f32 {
    return 0.5*f32(textureDimensions(depth_map).y)*length(camera[1].xyz);
}

// One representative per 2x2 block, including the last partial block on odd targets.
// Store the geometric normal alongside the obscurance for the two edge-aware filters.
@fragment fn estimate_ao(@builtin(position) pos:vec4f) -> @location(0) vec4f {
    let p = vec2i(pos.xy)*2;
    let c = view_point(p);
    if c.z==0. { return vec4f(0.); }
    let n = geometric_normal(p,c);
    let r = settings.radius;
    let pixels = min(r*focal_pixels()/c.z,128.);
    if pixels<1. { return vec4f(n,0.); }
    // Deterministic interleaved gradient noise rotates the horizon probes per pixel.
    let rotation = fract(52.982*fract(dot(pos.xy,vec2f(0.06711056,0.00583715))));
    var occ = 0.;
    for (var i=0; i<8; i++) {
        let angle = (f32(i)+rotation)*0.78539816;
        let dir = vec2f(cos(angle),sin(angle));
        var horizon = 0.;
        for (var j=1; j<=4; j++) {
            let offset = dir*max(1.,pixels*f32(j*j)/20.);
            let q = view_point(p+vec2i(round(offset)));
            if q.z==0. { continue; }
            let v = q-c;
            let d2 = max(dot(v,v),1e-16);
            let elevation = dot(n,v)*inverseSqrt(d2);
            let falloff = saturate(1.-d2/(r*r));
            horizon = max(horizon,(elevation-0.06)*falloff*falloff);
        }
        occ += horizon;
    }
    return vec4f(n,occ/8.);
}

// Reject dissimilar normals and departures from the receiver's tangent plane.
// Depth alone would reject valid neighbours on foreshortened floors.
fn edge_weight(c:vec3f,n:vec3f,p:vec2i,s:vec4f) -> f32 {
    let normal = saturate(dot(n,s.xyz));
    let delta = view_point(2*p)-c;
    let pixel = c.z/focal_pixels();
    let plane = dot(n,delta)/(0.008*settings.radius+1.5*pixel);
    let dz = delta.z/(0.05*settings.radius+8.*pixel);
    let w = normal*normal;
    return w*w*exp2(-plane*plane-dz*dz);
}
@fragment fn bilateral_ao(@builtin(position) pos:vec4f) -> @location(0) vec4f {
    let p = vec2i(pos.xy);
    let center = textureLoad(source,p,0);
    let c = view_point(2*p);
    if c.z==0. { return vec4f(0.); }
    var sum = 0.;
    var weight = 0.;
    for (var y=-2;y<=2;y++) {
        for (var x=-2;x<=2;x++) {
            let q = p+vec2i(x,y);
            if any(q<vec2i(0)) || any(q>=vec2i(textureDimensions(source))) { continue; }
            let s = textureLoad(source,q,0);
            let w = edge_weight(c,center.xyz,q,s)*exp2(-0.35*f32(x*x+y*y));
            sum += s.w*w;
            weight += w;
        }
    }
    return vec4f(center.xyz,sum/max(weight,0.0001));
}

// Bilinear reconstruction at full resolution with depth/normal rejection. If no
// sample belongs to this surface, prefer no AO over borrowing a foreground halo.
@fragment fn apply_ao(@builtin(position) pos:vec4f) -> @location(0) vec4f {
    let p = vec2i(pos.xy);
    let c = view_point(p);
    let indirect = textureLoad(glow,p,0).rgb;
    if c.z==0. || all(indirect==vec3f(0.)) { return vec4f(0.); }
    let n = geometric_normal(p,c);
    let f = fract(vec2f(p)*0.5);
    var weight = 0.;
    var sum = 0.;
    for (var i=0;i<4;i++) {
        let offset = vec2i(i%2,i/2);
        let q = min(p/2+offset,vec2i(textureDimensions(source))-1);
        let s = textureLoad(source,q,0);
        let t = select(1.-f,f,offset==vec2i(1));
        let w = t.x*t.y*edge_weight(c,n,q,s);
        weight += w;
        sum += s.w*w;
    }
    let obscured = min(0.95,settings.strength*sum/max(weight,0.05));
    return vec4f(indirect*obscured,0.);
}
