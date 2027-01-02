@group(0) @binding(0) var albedo: texture_2d<f32>;
@group(0) @binding(1) var nearest: sampler;

@group(1) @binding(0) var<uniform> frame: array<vec4f,30>;
struct Model { @location(3) x:vec4f, @location(4) y:vec4f, @location(5) z:vec4f }
fn world(m:Model,p:vec4f)->vec4f {return vec4f(dot(m.x,p),dot(m.y,p),dot(m.z,p),1.);}
fn world_normal(m:Model,n:vec3f)->vec3f {
    let a=m.x.xyz; let b=m.y.xyz; let c=m.z.xyz;
    if all(a==vec3f(1,0,0)) && all(b==vec3f(0,1,0)) && all(c==vec3f(0,0,1)) {return n;}
    let v=vec3f(dot(cross(b,c),n),dot(cross(c,a),n),dot(cross(a,b),n));
    return v/max(length(v),1e-20);
}
@group(2) @binding(0) var shadow_map: texture_depth_2d;

// Orthographic light volume centred at world origin, radius 6, depth ±10.
fn light_space(p: vec3f, sun: vec3f) -> vec3f {
    let axis = select(vec3f(0,1,0),vec3f(0,0,1),abs(sun.y)>0.98);
    let right = normalize(cross(axis,sun));
    let up = cross(sun,right);
    return vec3f(dot(p,right)/6.,dot(p,up)/6.,0.5-dot(p,sun)/20.);
}

struct ShadowOut { @builtin(position) position: vec4f, @location(0) mapping: vec4f }
@vertex fn vs_shadow(@location(0) pos: vec4f, model:Model, @location(7) mapping: vec4f, @location(2) color:vec4f) -> ShadowOut {
    if color.w < -65536. {return ShadowOut(vec4f(0.,0.,-1.,1.),mapping);}
    return ShadowOut(vec4f(light_space(world(model,pos).xyz,frame[3].xyz),1.),mapping);
}

struct Out {
    @builtin(position) position: vec4f,
    @location(0) color: vec4f, // w: apply camera fog only to main geometry
    @location(1) mapping: vec4f,
    @location(2) shadow: vec4f,
    @location(3) world: vec3f,
    @location(4) normal: vec3f,
    @location(5) direct_rgb: vec4f,
    @location(6) ambient: vec4f,
    @location(7) prior_clip: vec4f,
    @location(8) @interpolate(flat) rgb0: vec4f,
    @location(9) @interpolate(flat) axis0: vec4f,
    @location(10) @interpolate(flat) pos1: vec4f,
    @location(11) @interpolate(flat) rgb1: vec4f,
    @location(12) @interpolate(flat) axis1: vec4f,
    @location(13) @interpolate(flat) eye_mode: vec4f,
    @location(14) @interpolate(flat) sun_emission: vec4f,
    // Environment coordinates share the four light .w lanes to leave room for front_facing.
}

@vertex fn vs_main(@builtin(vertex_index) id: u32,model:Model,
    @location(0) local:vec4f,@location(1) normal:vec4f,@location(2) color:vec4f,@location(7) mapping:vec4f)->Out {
    return project_mesh(id,model,local,normal,color,mapping);
}
// Keep the same draw list, clipping all three vertices of each water face.
@vertex fn vs_bed(@builtin(vertex_index) id: u32,model:Model,
    @location(0) local:vec4f,@location(1) normal:vec4f,@location(2) color:vec4f,@location(7) mapping:vec4f)->Out {
    if color.w < -65536. {
        var clipped:Out;
        clipped.position=vec4f(0.,0.,-1.,1.);
        return clipped;
    }
    var bed=project_mesh(id,model,local,normal,color,mapping);
    bed.color.w=0.;
    return bed;
}
fn project_mesh(id:u32,model:Model,local:vec4f,normal:vec4f,color:vec4f,mapping:vec4f)->Out {
    let right=frame[0]; let up=frame[1]; let forward=frame[2]; let light=frame[3];
    let ambient=frame[4]; let sunlight=frame[5];
    let c0=frame[7]; let a0=frame[8];
    let p1=frame[9]; let c1=frame[10]; let a1=frame[11];
    var pos=world(model,local);
    var normal_in=normal.xyz;
    var uv=mapping;
    if color.w < -65536. {
        let wave=waves(local.xz,frame[23].w,normal.w);
        pos=world(model,vec4f(local.xyz+wave.delta,1.));
        normal_in=normalize(cross(wave.dz,wave.dx));
        uv=vec4f(frame[23].w,normal.w,0.,0.);
    }
    let env = vec4f(ambient.w,sunlight.w,a0.w,a1.w);
    // Full-screen triangle at the far end of the depth range.
    if id < 3u {
        let xy = array<vec2f,3>(vec2f(-1,-1),vec2f(3,-1),vec2f(-1,3))[id];
        let sky = (vec3f(18,33,65) + vec3f(29,60,57) * (0.5 - xy.y * 0.5)) / 255.;
        var sky_out: Out;
        sky_out.position = vec4f(xy, 0.999999, 1.);
        sky_out.color = vec4f(sky,0.);
        sky_out.ambient = vec4f(vec3f(1.),env.x);
        sky_out.direct_rgb.w = env.y;
        sky_out.axis0.w = env.z;
        sky_out.axis1.w = env.w;
        if env.z != 0. {
            sky_out.sun_emission = vec4f(light.xyz,0.);
            // Interpolate unnormalized camera rays across the full-screen triangle.
            sky_out.mapping.z = -1.;
            sky_out.world = forward.xyz + xy.x*right.xyz/dot(right.xyz,right.xyz)
                + xy.y*up.xyz/dot(up.xyz,up.xyz);
        }
        return sky_out;
    }
    let distance = dot(pos, forward);
    // Infinite far plane, WebGPU depth in [0,1], near distance in light.w.
    let xy=vec2f(dot(pos,right), dot(pos,up))+frame[25].xy*distance;
    let clip = vec4f(xy, distance - light.w, distance);
    // Pack response in the spare normal/color lanes; position.w stays homogeneous.
    let unlit = color.w > 0.5;
    let n = select(world_normal(model,normal_in), vec3f(0.), unlit);
    let fill = select(ambient.rgb, vec3f(1.), unlit) + vec3f(normal.w);
    let direct = max(0.,dot(n,light.xyz));
    // Orthogonal view rows include projection scale. Undo it to recover the eye.
    var eye = vec3f(0.);
    if color.w < 0. || frame[24].x!=0. {
        eye = -right.xyz * (right.w / dot(right.xyz,right.xyz))
            - up.xyz * (up.w / dot(up.xyz,up.xyz))
            - forward.xyz * (forward.w / dot(forward.xyz,forward.xyz));
    }
    return Out(clip, vec4f(color.rgb,1.), uv,vec4f(light_space(pos.xyz,light.xyz),direct),
        pos.xyz, n, vec4f(select(sunlight.rgb * direct,sunlight.rgb,color.w<0.),env.y),
        vec4f(select(fill,ambient.rgb,color.w<0.),env.x), vec4f(0.),c0,a0,p1,c1,a1,
        vec4f(eye,color.w),vec4f(light.xyz,normal.w));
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
    // LINEAR_OUTPUT is specialized with the render target format.
    if LINEAR_OUTPUT { return vec4f(clamp(hdr,vec3f(0.),vec3f(65504.)),1.); }
    let mapped = hdr/(1.+hdr);
    let display = select(1.055*pow(mapped,vec3f(1./2.4))-0.055,12.92*mapped,mapped<=vec3f(0.0031308));
    return vec4f(display,1.);
}
// Atlas metadata uses integer texel loads; each image keeps its own resolution.
fn origin(tile: i32) -> vec2i {
    let side = i32(textureDimensions(albedo).x)/256;
    return vec2i(tile%side,tile/side)*256;
}
fn record(p: vec2i) -> vec4u { return vec4u(round(textureLoad(albedo,p,0)*255.)); }
fn scalar(p: vec2i) -> f32 {
    let a = record(p);
    return bitcast<f32>(a.x | (a.y<<8u) | (a.z<<16u) | (a.w<<24u));
}
fn address(i: i32, size: i32, mode: u32) -> i32 {
    if mode == 1u {return clamp(i,0,size-1);}
    let period = select(size,size*2,mode==2u);
    let q = ((i%period)+period)%period;
    return select(q,period-1-q,q>=size);
}
struct Page { first:i32, size:vec2i, start:i32, flags:u32, color:bool }
fn texel(page:Page, pos:vec2i) -> vec4f {
    let x = address(pos.x,page.size.x,page.flags&3u);
    let y = address(pos.y,page.size.y,(page.flags>>2u)&3u);
    let k = page.start + y*page.size.x+x;
    let p = origin(page.first+k/65536)+vec2i(k%256,(k/256)%256);
    let c = textureLoad(albedo,p,0);
    if page.color {return vec4f(linear_rgb(c.rgb), c.a);}
    return c;
}
fn filtered(page:Page, uv:vec2f, linear:bool) -> vec4f {
    let p = uv*vec2f(page.size);
    if !linear {return texel(page,vec2i(floor(p)));}
    let i = vec2i(floor(p-0.5));
    let f = fract(p-0.5);
    let a = mix(texel(page,i),texel(page,i+vec2i(1,0)),f.x);
    let b = mix(texel(page,i+vec2i(0,1)),texel(page,i+vec2i(1,1)),f.x);
    return mix(a,b,f.y);
}
fn down(page:Page) -> Page {
    return Page(page.first,max(page.size/2,vec2i(1)),page.start+page.size.x*page.size.y,page.flags,page.color);
}
fn channel(p: vec2i, uv: vec2f, fallback: vec3f, g:Grad, color:bool) -> vec3f {
    return rgba(p,uv,fallback,g,color).rgb;
}
fn rgba(p: vec2i, uv: vec2f, fallback: vec3f, g:Grad, color:bool) -> vec4f {
    let a = record(p);
    let tile = i32(a.x+256u*a.y);
    if tile == 65535 { return vec4f(fallback,1.); }
    let d = record(p+vec2i(10,0));
    let size = vec2i(d.xz+d.yw*256u);
    var page = Page(tile,size,0,a.z,color);
    if a.w==1u {return texel(page,vec2i(floor(saturate(uv)*vec2f(size-1)+0.5)));}
    let dx = g.u*vec2f(size);
    let dy = g.v*vec2f(size);
    let rho2 = max(dot(dx,dx),dot(dy,dy));
    if rho2<=1. {return filtered(page,uv,(a.z&16u)!=0u);}
    let linear = (a.z&32u)!=0u;
    let mip = a.z>>6u;
    if mip==0u {return filtered(page,uv,linear);}
    let last = f32(firstLeadingBit(u32(max(size.x,size.y))));
    let lod = min(last,0.5*log2(rho2));
    let level = i32(select(round(lod),floor(lod),mip==2u));
    for(var k=0;k<level;k++){page=down(page);}
    let c = filtered(page,uv,linear);
    if mip==2u && f32(level)<last {return mix(c,filtered(down(page),uv,linear),fract(lod));}
    return c;
}
fn material_origin(mapping:vec4f) -> vec2i {
    let id = i32(round(mapping.z))-2;
    return origin(i32(round(mapping.w))) + vec2i((id%16)*16,id/16);
}
fn linear_rgb(c: vec3f) -> vec3f {
    return select(pow((c+0.055)/1.055,vec3f(2.4)),c/12.92,c<=vec3f(0.04045));
}
struct Grad { x: vec3f, y: vec3f, u: vec2f, v: vec2f }
// Derivatives must be evaluated before divergent sky and shadow branches.
fn gradients(i: Out) -> Grad {
    return Grad(dpdx(i.world),dpdy(i.world),dpdx(i.mapping.xy),dpdy(i.mapping.xy));
}
fn perturb(n: vec3f, g: Grad, data: vec3f, scale: f32) -> vec3f {
    let det = g.u.x*g.v.y-g.u.y*g.v.x;
    let du = (g.x*g.v.y-g.y*g.u.y)*sign(det);
    let dv = (g.y*g.u.x-g.x*g.v.x)*sign(det);
    let t = du-n*dot(n,du);
    if abs(det)<1e-12 || dot(t,t)<1e-24 { return n; }
    let tangent = normalize(t);
    let bitangent = cross(n,tangent)*sign(dot(cross(n,tangent),dv));
    let local = (2.*data-1.)*vec3f(scale,scale,1.);
    let result = tangent*local.x + bitangent*local.y + n*local.z;
    if dot(result,result)<1e-12 { return n; }
    return normalize(result);
}
// Flags live in byte 3 of the base material word. Legacy maps keep their winding.
fn coverage(p:vec2i, flags:u32, alpha:f32, front:bool) -> f32 {
    if (flags&6u)==2u && !front { discard; }
    let mode = flags>>3u;
    if mode==1u && alpha<scalar(p+vec2i(15,0)) { discard; }
    if mode==2u { return alpha*scalar(p+vec2i(15,0)); }
    return 1.;
}
@fragment fn fs_caster(in: ShadowOut, @builtin(front_facing) front:bool) {
    let uv=in.mapping.xy;
    let g=Grad(vec3f(0.),vec3f(0.),dpdx(uv),dpdy(uv));
    if in.mapping.z>1.5 {
        let p=material_origin(in.mapping);
        let flags=record(p).w;
        var a=1.;
        if (flags>>3u)==1u { a=rgba(p,uv,vec3f(1.),g,false).a; }
        _ = coverage(p,flags,a,front);
    }
}
// Keep the single-target and AO-only entry points independent of the water MRT.
struct IndirectOutput { @location(0) color:vec4f, @location(1) indirect:vec4f }
struct Shading { @location(0) color:vec4f, @location(1) indirect:vec4f, @location(2) water:vec4f }
fn shaded(color:vec4f, indirect:vec4f)->Shading { return Shading(color,indirect,vec4f(0.)); }
fn indirect_only(s:Shading)->IndirectOutput {return IndirectOutput(s.color,s.indirect);}
fn surface(in: Out, visibility: f32, g: Grad, front:bool) -> Shading {
    let s=material_surface(in,visibility,g,front);
    if frame[24].x==0. || in.color.w<0.5 {return s;}
    return fog_surface(in,s);
}
struct MeshPbr {
    base:vec3f, n:vec3f, metal:f32, rough:f32, emissive:vec3f, ao:f32, opacity:f32,
}
fn decode_pbr(in:Out,g:Grad,front:bool)->MeshPbr {
    var opacity=1.;
    let packed = u32(-1.-in.eye_mode.w);
    var rough = f32(packed & 255u)/255.;
    var metal = f32(packed >> 8u)/255.;
    var n = normalize(in.normal);
    var ao = 1.;
    var emissive = vec3f(0.);
    var base = linear_rgb(in.color.rgb);
    if in.mapping.z > 1.5 {
        let p = material_origin(in.mapping);
        let uv = in.mapping.xy;
        let tex = rgba(p,uv,vec3f(1.),g,true);
        let flags = record(p).w;
        opacity = coverage(p,flags,tex.a,front);
        base *= tex.rgb;
        let mr = channel(p+vec2i(1,0),uv,vec3f(1.),g,false);
        rough *= mr.g;
        metal *= mr.b;
        ao = mix(1.,channel(p+vec2i(2,0),uv,vec3f(1.),g,false).r,scalar(p+vec2i(6,0)));
        let normal = channel(p+vec2i(3,0),uv,vec3f(0.5,0.5,1.),g,false);
        n = perturb(n,g,normal,scalar(p+vec2i(5,0)));
        if !front && (flags&4u)!=0u { n = -n; }
        emissive = channel(p+vec2i(4,0),uv,vec3f(1.),g,true) *
            vec3f(scalar(p+vec2i(7,0)),scalar(p+vec2i(8,0)),scalar(p+vec2i(9,0)));
    }
    rough = max(0.08,rough);
    return MeshPbr(base,n,metal,rough,emissive,ao,opacity);
}
fn shade_pbr(in:Out,visibility:f32,env:vec4f,m:MeshPbr)->Shading {
    let base=m.base; let n=m.n; let metal=m.metal; let rough=m.rough;
    let emissive=m.emissive; let ao=m.ao; let opacity=m.opacity;
    let b = Brdf(base, n, normalize(in.eye_mode.xyz-in.world),metal,rough*rough*rough*rough);
    let direct = reflectance(b,in.sun_emission.xyz)*in.direct_rgb.rgb*visibility;
    let local = accumulate(in,b,vec3f(0.));
    if env.z < 0. {
        let spec = day_sky(reflect(-b.v,n),in.sun_emission.xyz,false);
        let fill = in.ambient.rgb;
        let fresnel = mix(vec3f(0.04),base,metal);
        let ibl = (base*(1.-metal)*fill + fresnel*mix(spec,fill,rough*rough))*ao;
        return shaded(vec4f(display_color(direct+local+ibl+emissive+base*in.sun_emission.w).rgb,opacity),vec4f(ibl,0.));
    }
    if env.z > 0. {
        let ibl = image_light(env,b,rough)*ao;
        return shaded(vec4f(display_color(direct + local + ibl + emissive + base*in.sun_emission.w).rgb,opacity),vec4f(ibl,0.));
    }
    return shaded(vec4f(display_color(direct + local + emissive + base*(in.ambient.rgb*ao + in.sun_emission.w)).rgb,opacity),
                   vec4f(base*in.ambient.rgb*ao,0.));
}
fn material_surface(in: Out, visibility: f32, g: Grad, front:bool) -> Shading {
    let env=vec4f(in.ambient.w,in.direct_rgb.w,in.axis0.w,in.axis1.w);
    if in.mapping.z < 0. && env.z < 0. { return shaded(display_color(day_sky(normalize(in.world),in.sun_emission.xyz,true)),vec4f(0.)); }
    if in.mapping.z < 0. { return shaded(display_color(environment(env,normalize(in.world),0)),vec4f(0.)); }
    if in.eye_mode.w < -65536. {return lake_surface(in,env,visibility);}
    var b: Brdf;
    if in.eye_mode.w < 0. {
        return shade_pbr(in,visibility,env,decode_pbr(in,g,front));
    }
    let illumination = accumulate(in,b,in.ambient.rgb + in.direct_rgb.rgb * visibility);
    var pigment = in.color.rgb;
    if LINEAR_OUTPUT { pigment = linear_rgb(pigment); }
    let lit = pigment * illumination;
    let indirect = select(vec3f(0.),pigment * max(in.ambient.rgb-in.sun_emission.w,vec3f(0.)),
                          in.eye_mode.w<=0.5 && dot(in.normal,in.normal)>0.);
    if in.mapping.z > 0.5 {
        let p=material_origin(in.mapping);
        let base = rgba(p,in.mapping.xy,vec3f(1.),g,LINEAR_OUTPUT);
        let alpha = coverage(p,record(p).w,base.a,front);
        if LINEAR_OUTPUT { return shaded(vec4f(display_color(lit * base.rgb).rgb,alpha),vec4f(indirect*base.rgb,0.)); }
        return shaded(vec4f(lit * base.rgb,alpha),vec4f(0.));
    }
    if LINEAR_OUTPUT { return shaded(display_color(lit),vec4f(indirect,0.)); }
    return shaded(vec4f(lit, 1.),vec4f(0.));
}

@fragment fn fs_main(in: Out, @builtin(front_facing) front:bool) -> @location(0) vec4f {
    return surface(in,1.,gradients(in),front).color;
}
@fragment fn fs_indirect(in: Out, @builtin(front_facing) front:bool) -> IndirectOutput {
    return indirect_only(surface(in,1.,gradients(in),front));
}
@fragment fn fs_reflect(in: Out, @builtin(front_facing) front:bool) -> Shading {
    return surface(in,1.,gradients(in),front);
}
@fragment fn fs_indirect_shadow(in: Out, @builtin(front_facing) front:bool) -> IndirectOutput {
    return indirect_only(shadowed(in,front));
}
@fragment fn fs_reflect_shadow(in: Out, @builtin(front_facing) front:bool) -> Shading {
    return shadowed(in,front);
}
@fragment fn fs_shadow(in: Out, @builtin(front_facing) front:bool) -> @location(0) vec4f {
    return shadowed(in,front).color;
}
fn shadowed(in:Out, front:bool) -> Shading {
    let g = gradients(in);
    return surface(in,fixed_visibility(in,front),g,front);
}
fn fixed_visibility(in:Out,front:bool)->f32 {
    let p = in.shadow.xyz;
    var direct = in.shadow.w;
    if !front && in.mapping.z>1.5 && (record(material_origin(in.mapping)).w&4u)!=0u {
        direct=max(0.,-dot(normalize(in.normal),in.sun_emission.xyz));
    }
    if direct <= 0. || any(abs(p.xy)>=vec2f(1.)) || p.z<=0. || p.z>=1. { return 1.; }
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
    return 1.-blocked/9.;
}
