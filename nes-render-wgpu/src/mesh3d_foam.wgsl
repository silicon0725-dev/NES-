
// Continuous world-space noise. Phase harmonics all close at the 12 s loop.
fn foam_hash(p:vec2f)->f32 {
    var h=fract(vec3f(p.xyx)*vec3f(0.1031,0.1030,0.0973));
    h+=dot(h,h.yzx+33.33);
    return fract((h.x+h.y)*h.z);
}
fn foam_noise(p:vec2f)->f32 {
    let a=floor(p);
    let f=fract(p);
    let w=f*f*(3.-2.*f);
    return mix(mix(foam_hash(a),foam_hash(a+vec2f(1,0)),w.x),
               mix(foam_hash(a+vec2f(0,1)),foam_hash(a+1.),w.x),w.y);
}
fn foam_mask(i:Out,v:vec3f)->f32 {
    if frame[13].w<2. {return 0.;}
    let z=dot(frame[2],vec4f(i.world,1.));
    let behind=bed_z(vec2i(i.position.xy));
    if behind<=z {return 0.;}
    // Same-pixel depth includes submerged props, not just the heightfield.
    // Limit the grazing correction so distant banks don't paint open water.
    let gap=(behind-z)*max(abs(v.y),0.32)/max(-dot(v,frame[2].xyz),0.1);
    if gap>0.22 {return 0.;}
    let p=i.world.xz;
    let t=i.mapping.x;
    let drift=vec2f(cos(3.*t),sin(4.*t));
    let cluster_noise=foam_noise(5.*p+0.53*drift);
    let grain=foam_noise(32.*p+drift*1.4);
    let pulse=sin(dot(p,vec2f(2.8,4.2))-6.*t+3.*cluster_noise);
    let width=0.065+0.085*cluster_noise+0.032*pulse;
    let d=gap/width;
    let line=1.-smoothstep(0.18,0.55,d);
    let fringe=(1.-smoothstep(0.32,1.22,d))*smoothstep(0.29,0.66,grain*0.68+cluster_noise*0.32);
    return 0.93*max(line*(0.68+0.32*grain),fringe);
}
