
// Integral of exp(-falloff * max(y-base,0)) along the active segment.
// Sort endpoints so the exponential never sees a positive argument, even
// looking steeply down from high altitude. Use the limit near horizontal.
fn air_length(length_m:f32,y0:f32,y1:f32,base:f32,k:f32)->f32 {
    if k==0. {return length_m;}
    let low=min(y0,y1)-base;
    let high=max(y0,y1)-base;
    if high<=0. {return length_m;}
    let above=max(0.,low);
    let x=k*(high-above);
    var mean=1.-0.5*x;
    if x>0.001 {mean=(1.-exp(-x))/x;}
    let below=clamp(-low/max(high-low,1e-8),0.,1.);
    return length_m*mix(exp(-k*above)*mean,1.,below);
}
fn fog_surface(i:Out,s:Shading)->Shading {
    let fog=frame[24];
    let eye=i.eye_mode.xyz;
    let delta=i.world-eye;
    let d=length(delta);
    if d<=fog.y {return s;}
    let ray=delta/d;
    let path=air_length(d-fog.y,eye.y+ray.y*fog.y,i.world.y,fog.z,fog.w);
    var transmittance=1.;
    if fog.x<0. {transmittance=saturate(1.+fog.x*path);}
    else {transmittance=exp(-fog.x*path);}
    // Horizon-biased incident radiance; no sun disk or stars in the haze.
    let horizon=normalize(vec3f(ray.x,max(0.055,ray.y*0.32),ray.z));
    let env=vec4f(i.ambient.w,i.direct_rgb.w,i.axis0.w,i.axis1.w);
    var tint=0.8*frame[4].rgb+0.13*frame[5].rgb;
    if env.z<0. {tint=day_sky(horizon,frame[3].xyz,false);}
    if env.z>0. {tint=environment(env,horizon,3);}
    var result=s;
    result.color=vec4f(mix(tint,s.color.rgb,transmittance),s.color.a);
    // AO only subtracts transmitted indirect light. SSR replaces only the
    // attenuated sky term. Never scale opacity on ordinary BLEND surfaces.
    result.indirect=vec4f(s.indirect.rgb*transmittance,s.indirect.w);
    if i.eye_mode.w < -65536. {
        result.water=vec4f(s.water.rgb*transmittance,s.water.w);
        result.color.a*=transmittance;
    }
    return result;
}
