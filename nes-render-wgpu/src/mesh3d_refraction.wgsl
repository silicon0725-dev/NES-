
// The bed pass shares this camera but omits all water. Inputs are single-sample
// linear HDR and infinite-far-plane depth, including on a multisampled surface.
@group(1) @binding(3) var bed_color:texture_2d<f32>;
@group(1) @binding(4) var bed_depth:texture_depth_2d;

fn bed_z(p:vec2i)->f32 {
    let d=textureLoad(bed_depth,p,0);
    if d>=0.999999 {return 0.;}
    return frame[3].w/(1.-d);
}
// Interpolate projected depth (linear in 1/z) to avoid quantizing the crossing
// to a pixel on shallow slopes. Reject depth cliffs rather than blending shores.
fn bed_sample(uv:vec2f)->f32 {
    let last=vec2i(textureDimensions(bed_depth))-1;
    let a=clamp(uv-0.5,vec2f(0.),vec2f(last));
    let p=vec2i(a);
    let q=min(p+1,last);
    let d=vec4f(textureLoad(bed_depth,p,0),textureLoad(bed_depth,vec2i(q.x,p.y),0),
                textureLoad(bed_depth,vec2i(p.x,q.y),0),textureLoad(bed_depth,q,0));
    let far=max(max(d.x,d.y),max(d.z,d.w));
    let near=min(min(d.x,d.y),min(d.z,d.w));
    if far>=0.999999 || far-near>0.10*(1.-near) {return 0.;}
    let f=fract(a);
    let v=mix(d.xz,d.yw,f.x);
    return frame[3].w/(1.-mix(v.x,v.y,f.y));
}
fn transmit(i:Out,n:vec3f,v:vec3f)->Transmission {
    let none=Transmission(vec3f(0.),vec3f(0.));
    if (u32(frame[13].w)&1u)==0u || dot(v,n)<=0. {return none;}
    let ray=refract(-v,n,1./1.333);
    let size=vec2f(textureDimensions(bed_color));
    let z0=dot(frame[2],vec4f(i.world,1.));
    let dz=dot(frame[2].xyz,ray);
    let pixel=vec2i(i.position.xy);
    let floor_z=bed_z(pixel);
    if z0<=0. || floor_z<=z0 || dz<=0.001 {return none;}
    let eye_dir=-v;
    let straight=(floor_z-z0)/max(dot(frame[2].xyz,eye_dir),0.001);
    let center=textureLoad(bed_color,pixel,0).rgb;
    // Beer-Lambert extinction per world unit. Blue-green outlasts red.
    let extinction=vec3f(1.65,0.76,0.54);
    let fallback=Transmission(center,exp(-extinction*straight));
    let delta=vec2f(dot(frame[0].xyz,ray),dot(frame[1].xyz,ray))*size*vec2f(0.5,-0.5)
        -(i.position.xy-size*(0.5+frame[25].xy*vec2f(0.5,-0.5)))*dz;
    // Project a refracted segment and bisect its first depth crossing. The
    // world-unit stride grows with distance; beyond 10 units <0.5% survives.
    var lo=0.;
    var hi=0.;
    var hit=pixel;
    var z=floor_z;
    for(var k=0;k<24;k++) {
        hi+=0.035+f32(k)*0.035;
        let q=i.position.xy+delta*hi/(z0+dz*hi);
        // Overshooting the floor onto a nearer slope is still a crossing.
        // Only reject invalid samples *after* refining the bracket.
        hit=vec2i(clamp(q,vec2f(0.),size-1.));
        z=bed_sample(q);
        if z<=z0+dz*hi {break;}
        lo=hi;
    }
    if lo==hi {return none;}
    for(var j=0;j<8;j++) {
        let mid=(lo+hi)*0.5;
        let q=i.position.xy+delta*mid/(z0+dz*mid);
        let d=bed_sample(q);
        if d<=z0+dz*mid {hi=mid;hit=vec2i(clamp(q,vec2f(0.),size-1.));z=d;} else {lo=mid;}
    }
    // Reject shore/foreground silhouettes instead of stretching them into water.
    let uv=(i.position.xy+delta*hi/(z0+dz*hi))/size;
    if z<=z0 {return fallback;}
    let edge=min(uv,1.-uv);
    let trust=smoothstep(0.,0.07,min(edge.x,edge.y))*(1.-smoothstep(0.01,0.06,z0+dz*hi-z));
    let radiance=textureLoad(bed_color,hit,0).rgb;
    let weight=mix(fallback.weight,exp(-extinction*hi),trust);
    return Transmission(mix(center,radiance,trust),weight);
}
