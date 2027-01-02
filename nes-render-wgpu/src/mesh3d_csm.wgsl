
// One pipeline per depth attachment; no per-pass rewrites of a shared uniform.
@group(2) @binding(1) var middle_map: texture_depth_2d;
@group(2) @binding(2) var far_map: texture_depth_2d;
fn project_cascade(p:vec4f, layer:u32)->vec3f {
    let i=14u+3u*layer;
    return vec3f(dot(p,frame[i]),dot(p,frame[i+1u]),0.5-0.5*dot(p,frame[i+2u]));
}
@vertex fn vs_near(@location(0) pos:vec4f,model:Model,@location(7) mapping:vec4f,@location(2) color:vec4f)->ShadowOut {
    if color.w < -65536. {return ShadowOut(vec4f(0.,0.,-1.,1.),mapping);}
    return ShadowOut(vec4f(project_cascade(world(model,pos),0u),1.),mapping);
}
@vertex fn vs_middle(@location(0) pos:vec4f,model:Model,@location(7) mapping:vec4f,@location(2) color:vec4f)->ShadowOut {
    if color.w < -65536. {return ShadowOut(vec4f(0.,0.,-1.,1.),mapping);}
    return ShadowOut(vec4f(project_cascade(world(model,pos),1u),1.),mapping);
}
@vertex fn vs_far(@location(0) pos:vec4f,model:Model,@location(7) mapping:vec4f,@location(2) color:vec4f)->ShadowOut {
    if color.w < -65536. {return ShadowOut(vec4f(0.,0.,-1.,1.),mapping);}
    return ShadowOut(vec4f(project_cascade(world(model,pos),2u),1.),mapping);
}

// Normalize the tent per receiver so coverage stays continuous at texel edges.
fn pcf(map:texture_depth_2d, p:vec3f, bias:f32)->f32 {
    if any(abs(p.xy)>=vec2f(1.)) || p.z<=0. || p.z>=1. {return 1.;}
    let size=vec2i(textureDimensions(map));
    let uv=(p.xy*vec2f(0.5,-0.5)+0.5)*vec2f(size);
    let pixel=vec2i(uv);
    let sub=fract(uv)-0.5;
    var lit=0.; var total=0.;
    for(var y=-1;y<=1;y++) {
        for(var x=-1;x<=1;x++) {
            let offset=vec2i(x,y);
            let weight=1.5-abs(vec2f(offset)-sub);
            let w=weight.x*weight.y;
            let depth=textureLoad(map,clamp(pixel+offset,vec2i(0),size-1),0);
            lit+=select(0.,w,p.z-bias<=depth);
            total+=w;
        }
    }
    return lit/total;
}
fn sample_cascade(layer:u32,p:vec4f,slope:f32)->f32 {
    let q=project_cascade(p,layer);
    let bias=frame[23][layer]*(0.35+2.12*slope);
    if layer==0u {return pcf(shadow_map,q,bias);}
    if layer==1u {return pcf(middle_map,q,bias);}
    return pcf(far_map,q,bias);
}
fn cascade_visibility(in:Out,front:bool)->f32 {
    var direct=in.shadow.w;
    if !front && in.mapping.z>1.5 && (record(material_origin(in.mapping)).w&4u)!=0u {
        direct=max(0.,-dot(normalize(in.normal),in.sun_emission.xyz));
    }
    let p=vec4f(in.world,1.);
    let z=dot(frame[2],p);
    let ends=frame[12].xyz;
    if direct<=0. || z>=ends.z {return 1.;}
    let layer=u32(z>=ends.x)+u32(z>=ends.y);
    let slope=sqrt(max(0.,1.-direct*direct))/max(direct,0.12);
    let light=sample_cascade(layer,p,slope);
    let fade=frame[13][layer];
    if z<=fade {return light;}
    var next=1.;
    if layer<2u {next=sample_cascade(layer+1u,p,slope);}
    return mix(light,next,smoothstep(fade,ends[layer],z));
}
fn cascaded(in:Out,front:bool)->Shading {
    let g=gradients(in);
    return surface(in,cascade_visibility(in,front),g,front);
}
@fragment fn fs_indirect_csm(in:Out,@builtin(front_facing) front:bool)->IndirectOutput {
    return indirect_only(cascaded(in,front));
}
@fragment fn fs_reflect_csm(in:Out,@builtin(front_facing) front:bool)->Shading {
    return cascaded(in,front);
}
@fragment fn fs_csm(in:Out,@builtin(front_facing) front:bool)->@location(0) vec4f {
    return cascaded(in,front).color;
}
