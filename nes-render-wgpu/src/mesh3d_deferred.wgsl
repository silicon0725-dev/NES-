
// Opaque and MASK only. BLEND draws over the lit scene using Forward.
@group(3) @binding(0) var g_base: texture_2d<f32>;
@group(3) @binding(1) var g_normal: texture_2d<f32>;
@group(3) @binding(2) var g_emission: texture_2d<f32>;
@group(3) @binding(3) var g_depth: texture_depth_2d;

const G_LAMBERT = -1.;
const G_UNLIT = -2.;
const G_SKY = -3.;
struct GBuffer {
    @location(0) base: vec4f,     // linear RGB, metallic or negative mode
    @location(1) normal: vec4f,   // world normal, roughness
    @location(2) emission: vec4f, // linear RGB including legacy emission, AO
}
struct GBufferMotion {
    @location(0) base: vec4f,
    @location(1) normal: vec4f,
    @location(2) emission: vec4f,
    @location(3) motion: vec4f,
}
fn encode_gbuffer(i:Out,front:bool,g:Grad)->GBuffer {
    if i.eye_mode.w < -65536. {discard;}
    if i.color.w<0.5 {
        // Includes both the untextured gradient and environment skies.
        let env=vec4f(i.ambient.w,i.direct_rgb.w,i.axis0.w,i.axis1.w);
        var sky=display_color(linear_rgb(i.color.rgb)).rgb;
        if i.mapping.z<0. {
            if env.z<0. {sky=display_color(day_sky(normalize(i.world),i.sun_emission.xyz,true)).rgb;}
            else{sky=display_color(environment(env,normalize(i.world),0)).rgb;}
        }
        return GBuffer(vec4f(sky,G_SKY),vec4f(0.),vec4f(0.,0.,0.,1.));
    }
    if i.eye_mode.w<0. {
        let m=decode_pbr(i,g,front);
        return GBuffer(vec4f(m.base,m.metal),vec4f(m.n,m.rough),
                       vec4f(m.emissive+m.base*i.sun_emission.w,m.ao));
    }
    var base=linear_rgb(i.color.rgb);
    if i.mapping.z>0.5 {
        let p=material_origin(i.mapping);
        let tex=rgba(p,i.mapping.xy,vec3f(1.),g,true);
        _ = coverage(p,record(p).w,tex.a,front);
        base*=tex.rgb;
    }
    let mode=select(G_LAMBERT,G_UNLIT,i.eye_mode.w>0.5);
    // Legacy emission is interpolated in ambient, while the old AO split uses
    // the provoking vertex's flat scalar. Preserve both through separate lanes.
    let fill=select(frame[4].rgb,vec3f(1.),mode==G_UNLIT);
    let emissive=base*(i.ambient.rgb-fill);
    return GBuffer(vec4f(base,mode),vec4f(i.normal,1.),vec4f(emissive,i.sun_emission.w));
}
@fragment fn fs_gbuffer(i:Out,@builtin(front_facing) front:bool)->GBuffer {
    return encode_gbuffer(i,front,gradients(i));
}
@fragment fn fs_gbuffer_motion(i:Out,@builtin(front_facing) front:bool)->GBufferMotion {
    let g=encode_gbuffer(i,front,gradients(i));
    return GBufferMotion(g.base,g.normal,g.emission,velocity(i));
}

@vertex fn vs_deferred(@builtin(vertex_index) id:u32)->@builtin(position) vec4f {
    let xy=array<vec2f,3>(vec2f(-1,-1),vec2f(3,-1),vec2f(-1,3))[id];
    return vec4f(xy,0.,1.);
}
// Invert project_mesh's orthogonal scaled rows and infinite-far projection.
fn deferred_input(pixel:vec2f,depth:f32,normal:vec3f,pbr:bool)->Out {
    let right=frame[0]; let up=frame[1]; let forward=frame[2];
    let x=right.xyz/dot(right.xyz,right.xyz);
    let y=up.xyz/dot(up.xyz,up.xyz);
    let z=forward.xyz/dot(forward.xyz,forward.xyz);
    let eye= -right.w*x-up.w*y-forward.w*z;
    let ndc=pixel/vec2f(textureDimensions(g_depth))*vec2f(2.,-2.)+vec2f(-1.,1.)-frame[25].xy;
    let view_z=frame[3].w/(1.-depth);
    var i:Out;
    i.position=vec4f(pixel,depth,1./view_z);
    i.world=eye+view_z*(ndc.x*x+ndc.y*y+z);
    i.eye_mode=vec4f(eye,select(0.,-1.,pbr));
    i.normal=normal;
    i.ambient=frame[4]; i.direct_rgb=frame[5];
    i.rgb0=frame[7]; i.axis0=frame[8];
    i.pos1=frame[9]; i.rgb1=frame[10]; i.axis1=frame[11];
    i.sun_emission=vec4f(frame[3].xyz,0.);
    // G1 stores the final (possibly mapped, back-face flipped) normal, so
    // receiver slope bias can differ from Forward's geometric normal bias.
    i.shadow=vec4f(light_space(i.world,frame[3].xyz),max(0.,dot(normal,frame[3].xyz)));
    return i;
}
fn deferred_surface(pixel:vec2f)->Shading {
    let p=vec2i(pixel);
    let depth=textureLoad(g_depth,p,0);
    let base=textureLoad(g_base,p,0);
    if depth>=1. || base.w==G_SKY {return shaded(vec4f(base.rgb,1.),vec4f(0.));}
    let nr=textureLoad(g_normal,p,0);
    let ea=textureLoad(g_emission,p,0);
    let debug=frame[29].w;
    if debug==1. {return shaded(vec4f(base.rgb,1.),vec4f(0.));}
    if debug==2. {return shaded(vec4f(nr.xyz*0.5+0.5,1.),vec4f(0.));}
    if debug==3. {return shaded(vec4f(max(0.,base.w),nr.w,select(1.,ea.w,base.w>=0.),1.),vec4f(0.));}

    let pbr=base.w>=0.;
    var n=nr.xyz;
    if pbr {n=normalize(n);}
    let i=deferred_input(pixel,depth,n,pbr);
    var visibility=1.;
    if frame[29].z==1. {visibility=fixed_visibility(i,true);}
    if frame[29].z==3. {visibility=cascade_visibility(i,true);}
    var s:Shading;
    if pbr {
        let env=vec4f(i.ambient.w,i.direct_rgb.w,i.axis0.w,i.axis1.w);
        s=shade_pbr(i,visibility,env,MeshPbr(base.rgb,n,base.w,nr.w,ea.rgb,ea.w,1.));
    } else if base.w==G_UNLIT {
        s=shaded(display_color(base.rgb+ea.rgb),vec4f(0.));
    } else {
        var b:Brdf;
        let illumination=accumulate(i,b,i.ambient.rgb+i.direct_rgb.rgb*i.shadow.w*visibility);
        let indirect=select(vec3f(0.),max(base.rgb*i.ambient.rgb+ea.rgb-base.rgb*ea.w,vec3f(0.)),dot(n,n)>0.);
        s=shaded(display_color(base.rgb*illumination+ea.rgb),vec4f(indirect,0.));
    }
    if frame[24].x!=0. {return fog_surface(i,s);}
    return s;
}
@fragment fn fs_deferred(@builtin(position) pos:vec4f)->@location(0) vec4f {
    return deferred_surface(pos.xy).color;
}
@fragment fn fs_deferred_ao(@builtin(position) pos:vec4f)->IndirectOutput {
    return indirect_only(deferred_surface(pos.xy));
}
