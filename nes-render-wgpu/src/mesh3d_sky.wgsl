
// Analytic art-directed sky in linear radiance. Not a physical atmosphere LUT.
fn day_sky(ray:vec3f,sun:vec3f,disks:bool)->vec3f {
    let h=max(0.,ray.y);
    let day=smoothstep(-0.14,0.35,sun.y);
    let dusk=smoothstep(-0.19,0.,sun.y)*(1.-smoothstep(0.,0.38,sun.y));
    let mu=clamp(dot(ray,sun),-1.,1.);
    let haze=exp(-4.*h);
    let rayleigh=0.75*(1.+mu*mu);
    let blue=mix(vec3f(0.045,0.19,0.56)*rayleigh,vec3f(0.56,0.81,1.15),haze);
    let night=mix(vec3f(0.002,0.004,0.021),vec3f(0.022,0.043,0.103),haze);
    var color=mix(night,blue,day);
    let warm=vec3f(1.,0.23,0.038);
    let sunset=mix(vec3f(0.12,0.064,0.24),warm*(0.54+0.9*max(mu,0.)),exp(-7.*h));
    color=mix(color,sunset,dusk*exp(-1.9*h));
    let sunny=smoothstep(-0.10,0.025,sun.y);
    let tint=mix(vec3f(1.,0.43,0.11),vec3f(1.,0.94,0.78),smoothstep(0.,0.28,sun.y));
    // Narrow forward scattering lobe. Avoid counting the solar disk again in specular IBL.
    color += tint*sunny*(0.012/(1.012-mu)+0.22*exp(-6.*(1.-mu)));
    if disks {
        let stars=ray*350.;
        let seed=fract(sin(dot(floor(stars),vec3f(12.9898,78.233,37.719)))*43758.54);
        let point=1.-smoothstep(0.05,0.48,length(fract(stars)-0.5));
        color += vec3f(0.7,0.84,1.)*point*smoothstep(0.993,1.,seed)*smoothstep(0.,0.28,h)*(1.-day)*(1.-dusk);
        // Below the horizon only the scattered glow remains.
        color += tint*12.*sunny*smoothstep(0.,0.002,h)*(1.-smoothstep(0.013,0.016,length(ray-sun)));
        color += vec3f(0.58,0.72,1.)*(1.-day)*(1.-smoothstep(0.011,0.014,length(ray+sun)));
    }
    // Fade to distant ground instead of mirroring the sun below the horizon.
    let ground=mix(vec3f(0.009,0.018,0.038),vec3f(0.12,0.23,0.34),day)+dusk*vec3f(0.09,0.027,0.02);
    return mix(ground,color,smoothstep(-0.16,0.,ray.y));
}
