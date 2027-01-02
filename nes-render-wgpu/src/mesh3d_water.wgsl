
// Analytic Gerstner derivatives, evaluated on a stationary local XZ grid.
struct Wave { delta:vec3f, dx:vec3f, dz:vec3f }
fn swell(p:vec2f,t:f32,dir:vec2f,k:f32,speed:f32,a:f32)->Wave {
    let phase=dot(p,dir)*k-speed*t;
    let c=cos(phase)*a;
    let s=sin(phase)*a;
    let tangent=vec3f(-dir.x*s*0.62,c,-dir.y*s*0.62)*k;
    return Wave(vec3f(dir.x*c*0.62,s,dir.y*c*0.62),tangent*dir.x,tangent*dir.y);
}
fn waves(p:vec2f,t:f32,depth:f32)->Wave {
    let a=swell(p,t,vec2f(0.8,0.6),3.2,9.,0.029);
    let b=swell(p,t,vec2f(-0.6,0.8),5.1,12.,0.017);
    let c=swell(p,t,vec2f(0.96,-0.28),7.8,15.,0.009);
    let w=smoothstep(0.,0.32,depth);
    return Wave((a.delta+b.delta+c.delta)*w,vec3f(1,0,0)+(a.dx+b.dx+c.dx)*w,vec3f(0,0,1)+(a.dz+b.dz+c.dz)*w);
}
struct Transmission { radiance:vec3f, weight:vec3f }
fn lake_surface(i:Out,env:vec4f,visibility:f32)->Shading {
    let p=i.world.xz;
    let t=i.mapping.x;
    let depth=max(0.,i.mapping.y);
    let shallow=exp(-3.6*depth);
    // Capillary ripples are shading-only, keeping the fixed grid inexpensive.
    let r=vec2f(sin(dot(p,vec2f(14.,11.))-21.*t),cos(dot(p,vec2f(-8.,23.))-24.*t));
    let n=normalize(i.normal+vec3f(r.x,0.,r.y)*0.035*(1.-shallow));
    let v=normalize(i.eye_mode.xyz-i.world);
    let ray=reflect(-v,n);
    let sun=i.sun_emission.xyz;
    let fresnel=0.02+0.98*pow(1.-saturate(dot(n,v)),5.);
    var sky=vec3f(0.24,0.45,0.76);
    if env.z<0. { sky=day_sky(ray,sun,false); }
    if env.z>0. { sky=environment(env,ray,1); }
    let base=mix(linear_rgb(i.color.rgb)*vec3f(0.38,0.42,0.65),vec3f(0.105,0.62,0.47),shallow);
    let bed=transmit(i,n,v);
    let medium=base*(1.-bed.weight);
    let indirect=medium*i.ambient.rgb*(1.-fresnel);
    let b=Brdf(base,n,v,0.,0.0016);
    let scatter=medium*max(0.,dot(n,sun))*0.22*(1.-fresnel);
    let glint=pow(saturate(dot(ray,sun)),380.)*(0.35+4.*fresnel);
    let direct=(scatter+vec3f(glint))*i.direct_rgb.rgb*visibility;
    let light=indirect+direct+sky*fresnel+accumulate(i,b,vec3f(0.))+bed.radiance*bed.weight*(1.-fresnel);
    let foam=foam_mask(i,v);
    let tint=vec3f(0.84,0.95,0.97);
    let fill=tint*i.ambient.rgb;
    let white=fill+tint*i.direct_rgb.rgb*(0.38*max(0.,dot(n,sun))*visibility)
        +accumulate(i,Brdf(tint,n,v,0.,0.6),vec3f(0.));
    // Opaque HDR alpha carries the clear-water fraction until SSR. The
    // final tone mapper always outputs opaque alpha.
    let color=vec4f(display_color(mix(light,white,foam)).rgb,1.-foam);
    // Encode the reflection direction in the two spare alpha lanes. Octahedral
    // Full coverage is [7,9]; even 3 of 4 MSAA samples resolve to <= 6.75.
    let oct=ray/(abs(ray.x)+abs(ray.y)+abs(ray.z));
    let folded=(1.-abs(oct.yx))*select(vec2f(-1.),vec2f(1.),oct.xy>=vec2f(0.));
    let uv=select(folded,oct.xy,oct.z>=0.);
    return Shading(color,vec4f(mix(indirect,fill,foam),uv.x),vec4f(sky*fresnel,uv.y+8.));
}
