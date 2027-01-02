
// Previous clip coordinates use perspective interpolation BEFORE division by w.
// This also tracks non-rigid CPU skinning, provided triangle indices stay stable.
@vertex fn vs_water(@builtin(vertex_index) id:u32,model:Model,@location(0) local:vec4f,
    @location(1) normal:vec4f,@location(2) color:vec4f,@location(7) mapping:vec4f)->Out {
    if id<3u || color.w>=-65536. {return clipped_dry();}
    return project_mesh(id,model,local,normal,color,mapping);
}
fn clipped_dry()->Out {
    var o:Out;
    o.position=vec4f(0.,0.,-1.,1.);
    return o;
}
@vertex fn vs_water_motion(@builtin(vertex_index) id:u32, model:Model,
    @location(0) local:vec4f,@location(1) normal:vec4f,@location(2) color:vec4f,@location(7) mapping:vec4f,
    @location(8) old:vec4f,@location(9) old_normal:vec4f,
    @location(10) x:vec4f,@location(11) y:vec4f,@location(12) z:vec4f)->Out {
    if id<3u || color.w>=-65536. {return clipped_dry();}
    return motion_vertex(id,model,local,normal,color,mapping,old,old_normal,x,y,z);
}
@vertex fn vs_motion(@builtin(vertex_index) id:u32, model:Model,
    @location(0) local:vec4f,@location(1) normal:vec4f,@location(2) color:vec4f,@location(7) mapping:vec4f,
    @location(8) old:vec4f,@location(9) old_normal:vec4f,
    @location(10) x:vec4f,@location(11) y:vec4f,@location(12) z:vec4f)->Out {
    return motion_vertex(id,model,local,normal,color,mapping,old,old_normal,x,y,z);
}
fn motion_vertex(id:u32,model:Model,local:vec4f,normal:vec4f,color:vec4f,mapping:vec4f,
    old:vec4f,old_normal:vec4f,x:vec4f,y:vec4f,z:vec4f)->Out {
    var out=project_mesh(id,model,local,normal,color,mapping);
    if id>=3u && frame[25].z>0. {
        var prev=old;
        if color.w < -65536. {
            prev=vec4f(old.xyz+waves(old.xz,frame[29].y,old_normal.w).delta,1.);
        }
        let p=world(Model(x,y,z),prev);
        out.prior_clip=vec4f(dot(frame[26],p),dot(frame[27],p),dot(frame[28],p),1.);
    }
    return out;
}
// Backward UV offset, expected previous view depth, valid coverage. No jitter.
fn velocity(i:Out)->vec4f {
    let old=i.prior_clip.xyz;
    if old.z<=0.00001 {return vec4f(0.);}
    let p=vec4f(i.world,1.);
    let now=vec2f(dot(frame[0],p),dot(frame[1],p))/max(0.00001,dot(frame[2],p));
    let uv=(old.xy/old.z-now)*vec2f(0.5,-0.5);
    return vec4f(clamp(uv,vec2f(-2.),vec2f(2.)),min(old.z,65504.),1.);
}
struct Velocity_color { @location(0) color:vec4f, @location(1) velocity:vec4f }
@fragment fn motion_color(i:Out,@builtin(front_facing) front:bool)->Velocity_color {
    let s=surface(i,1.,gradients(i),front);
    return Velocity_color(s.color,velocity(i));
}
@fragment fn motion_color_shadow(i:Out,@builtin(front_facing) front:bool)->Velocity_color {
    let s=shadowed(i,front);
    return Velocity_color(s.color,velocity(i));
}
@fragment fn motion_color_csm(i:Out,@builtin(front_facing) front:bool)->Velocity_color {
    let s=cascaded(i,front);
    return Velocity_color(s.color,velocity(i));
}
struct Velocity_ao { @location(0) color:vec4f, @location(1) indirect:vec4f, @location(2) velocity:vec4f }
@fragment fn motion_ao(i:Out,@builtin(front_facing) front:bool)->Velocity_ao {
    let s=surface(i,1.,gradients(i),front);
    return Velocity_ao(s.color,s.indirect,velocity(i));
}
@fragment fn motion_ao_shadow(i:Out,@builtin(front_facing) front:bool)->Velocity_ao {
    let s=shadowed(i,front);
    return Velocity_ao(s.color,s.indirect,velocity(i));
}
@fragment fn motion_ao_csm(i:Out,@builtin(front_facing) front:bool)->Velocity_ao {
    let s=cascaded(i,front);
    return Velocity_ao(s.color,s.indirect,velocity(i));
}
struct Velocity_water { @location(0) color:vec4f, @location(1) indirect:vec4f, @location(2) water:vec4f, @location(3) velocity:vec4f }
@fragment fn motion_water(i:Out,@builtin(front_facing) front:bool)->Velocity_water {
    let s=surface(i,1.,gradients(i),front);
    return Velocity_water(s.color,s.indirect,s.water,velocity(i));
}
@fragment fn motion_water_shadow(i:Out,@builtin(front_facing) front:bool)->Velocity_water {
    let s=shadowed(i,front);
    return Velocity_water(s.color,s.indirect,s.water,velocity(i));
}
@fragment fn motion_water_csm(i:Out,@builtin(front_facing) front:bool)->Velocity_water {
    let s=cascaded(i,front);
    return Velocity_water(s.color,s.indirect,s.water,velocity(i));
}
