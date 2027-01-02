// Single bounce, opaque scene only. The other post entry points don't use binding 5.
@group(0) @binding(5) var lake: texture_2d<f32>;

fn reflection_direction(oct:vec2f)->vec3f {
    var v=vec3f(oct,1.-abs(oct.x)-abs(oct.y));
    let fold=max(0.,-v.z);
    v.x-=select(-fold,fold,v.x>=0.);
    v.y-=select(-fold,fold,v.y>=0.);
    let r=normalize(v);
    return vec3f(dot(r,normalize(camera[0].xyz)),dot(r,normalize(camera[1].xyz)),dot(r,normalize(camera[2].xyz)));
}

// With a later transparent draw keep the individual MSAA samples at silhouettes.
// The input is still a separate, resolved image, never the active attachment.
@fragment fn water_ssr_msaa(@builtin(position) pos:vec4f)->@location(0) vec4f {
    if textureLoad(lake,vec2i(pos.xy),0).w<7. {discard;}
    return trace_lake(pos);
}
@fragment fn water_ssr(@builtin(position) pos:vec4f)->@location(0) vec4f {
    return trace_lake(pos);
}
fn trace_lake(pos:vec4f)->vec4f {
    let p=vec2i(pos.xy);
    let original=textureLoad(source,p,0);
    let water=textureLoad(lake,p,0);
    if water.w<7. {return original;}
    let start=view_point(p);
    if start.z<=0. {return original;}
    let r=reflection_direction(vec2f(textureLoad(glow,p,0).w,water.w-8.));
    // A straight projected line with linear reciprocal z. s is measured in pixels.
    let size=vec2f(textureDimensions(source));
    let scale=0.5*vec2f(size.x,-size.y)*vec2f(length(camera[0].xyz),length(camera[1].xyz));
    let projected=scale*(r.xy-start.xy*(r.z/start.z));
    let span=length(projected);
    if span<1. {return original;}
    let dir=projected/span;
    let slope=r.z/span;
    var prev=1.5;
    for(var i=0;i<72;i++) {
        let s=prev+min(7.,1.5+f32(i)*0.12);
        let uv=pos.xy+dir*s;
        let inv=1.-slope*s;
        if inv<=0.02 || any(uv<vec2f(0.)) || any(uv>=size) {break;}
        let q=vec2i(uv);
        let z=start.z/inv;
        if z<=camera[3].w {break;}
        let d=view_point(q).z;
        if d==0. || z<d || textureLoad(lake,q,0).w>0. {prev=s; continue;}
        // Refine the first crossing, rejecting discontinuities rather than
        // sampling a foreground silhouette unrelated to the reflected ray.
        var lo=prev;
        var hi=s;
        var hit=q;
        var depth=d;
        for(var j=0;j<5;j++) {
            let m=(lo+hi)*0.5;
            let h=vec2i(pos.xy+dir*m);
            let scene_z=view_point(h).z;
            if scene_z>0. && start.z/(1.-slope*m)>=scene_z && textureLoad(lake,h,0).w==0. {
                hi=m; hit=h; depth=scene_z;
            } else {lo=m;}
        }
        let error=start.z/(1.-slope*hi)-depth;
        let confidence=1.-smoothstep(0.01,0.045,error/depth);
        let border=min(vec2f(hit)+0.5,size-vec2f(hit)-0.5)/size;
        let weight=confidence*smoothstep(0.,0.055,min(border.x,border.y))*(1.-smoothstep(255.,358.,hi));
        // dot(I,R)=1-2*(N.V)^2. Replace just the original sky contribution;
        // lighting, foam-colored shallows and sun highlights are not re-lit.
        let nv=sqrt(saturate(0.5-0.5*dot(normalize(start),r)));
        let f=0.02+0.98*pow(1.-nv,5.);
        let delta=textureLoad(source,hit,0).rgb*f-water.rgb;
        return vec4f(max(vec3f(0.),original.rgb+(weight*original.a)*delta),original.a);
    }
    return original;
}
