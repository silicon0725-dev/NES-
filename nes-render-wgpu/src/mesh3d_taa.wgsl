// HDR history stores log2(1+view distance) in alpha. Zero denotes sky.
@group(0) @binding(6) var velocities:texture_2d<f32>;
@fragment fn taa_resolve(@builtin(position) pos:vec4f)->@location(0) vec4f {
    let p=vec2i(pos.xy);
    let size=vec2i(textureDimensions(source));
    let rgb=textureLoad(source,p,0).rgb;
    let c=view_point(p);
    let fresh=vec4f(rgb,log2(1.+c.z));
    let count=camera[25].z;
    let v=textureLoad(velocities,p,0);
    // The MSAA resolve includes uncovered samples. Undo coverage premultiplication.
    let uvz=v.xyz/max(v.w,0.001);
    let motion=uvz.xy*vec2f(size);
    if settings.pad0>0. {
        let m=-motion*0.18;
        return vec4f(max(m.x,0.)+abs(m.y)*0.35,max(-m.y,0.)+abs(m.x)*0.15,max(-m.x,0.)+max(m.y,0.),1.);
    }
    if count==0. || (c.z>0. && v.w==0.) {return fresh;}
    if c.z==0. && any(camera[28].xyz!=camera[2].xyz) {return fresh;}
    let previous_z=uvz.z;
    let speed=length(motion);
    let q=vec2f(p)+motion;
    if any(q<vec2f(0.)) || any(q>vec2f(size-1)) {return fresh;}
    let f=fract(q);
    var hist=vec3f(0.); var valid=0.;
    for(var k=0;k<4;k++) {
        let off=vec2i(k%2,k/2);
        let h=textureLoad(glow,min(vec2i(q)+off,size-1),0);
        let diff=abs(exp2(h.a)-1.-previous_z);
        // At a stationary silhouette different subpixel samples can legitimately
        // cover background and foreground. Require matching depth during motion.
        let edge=(h.a==0.)!=(c.z==0.);
        if camera[25].w>0. || (!edge && (c.z==0. || diff<max(0.025,0.025*previous_z))) {
            let w=select(1.-f,f,off==vec2i(1));
            hist+=h.rgb*w.x*w.y; valid+=w.x*w.y;
        }
    }
    if valid<0.05 {return fresh;}
    hist/=valid;
    var low=rgb; var high=rgb;
    for(var j=-1;j<=1;j++){for(var i=-1;i<=1;i++){
        let s=textureLoad(source,clamp(p+vec2i(i,j),vec2i(0),size-1),0).rgb;
        low=min(low,s);high=max(high,s);
    }}
    let clipped=clamp(hist,low,high);
    let rejection=length(hist-clipped)/(0.1+length(high));
    let weight=(count/(count+1.))*valid/(1.+0.075*speed+3.*rejection);
    return vec4f(mix(rgb,clipped,weight),fresh.a);
}
@fragment fn store_history(@builtin(position) pos:vec4f)->@location(0) vec4f {
    return textureLoad(source,vec2i(pos.xy),0);
}
