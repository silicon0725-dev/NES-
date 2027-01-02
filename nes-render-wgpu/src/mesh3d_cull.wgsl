// Stable compaction. No workgroup depends on the completion order of another.
struct Model { x: vec4f, y: vec4f, z: vec4f }
struct Chunk {
    center: vec4f, extent: vec4f,
    // First input, exclusive batch end, first chunk and exclusive chunk end.
    span: vec4u,
    // First output for each camera LOD and for the shadow pass.
    bases: vec4u,
    // Viewport dimensions, relative hysteresis, shadow map count.
    params: vec4f,
    // Coarse thresholds, batch index, instance count.
    lod: vec4f,
}
@group(0) @binding(0) var<uniform> frame: array<vec4f,30>;
@group(0) @binding(1) var<storage,read> source: array<Model>;
@group(0) @binding(2) var<storage,read> jobs: array<Chunk>;
// x: one-based rank in selected LOD, y: one-based caster rank; zero means culled.
// z: selected zero-based LOD, w: last visible one-based LOD (zero = no history).
@group(0) @binding(3) var<storage,read_write> ranks: array<vec4u>;
@group(0) @binding(4) var<storage,read_write> offsets: array<vec4u>;
@group(0) @binding(5) var<storage,read_write> commands: array<vec4u>;
@group(0) @binding(6) var<storage,read_write> compact: array<Model>;

fn inside(p:vec4f,c:vec3f,e:vec3f)->bool {
    let a=p.xyz*c;
    let r=abs(p.xyz)*e;
    let d=vec3f(1.);
    return p.w+dot(a+r,d) >= -1e-5*(1.+abs(p.w)+dot(abs(a)+r,d));
}
fn visible(c:vec3f,e:vec3f)->bool {
    let z=frame[2];
    return inside(z-vec4f(0.,0.,0.,frame[3].w),c,e) &&
        inside(z+frame[0],c,e) && inside(z-frame[0],c,e) &&
        inside(z+frame[1],c,e) && inside(z-frame[1],c,e);
}
fn casts(c:vec3f,e:vec3f,layer:u32)->bool {
    if frame[12].z>0. {
        for(var j=0u;j<3u;j++) {
            let p=frame[14u+layer*3u+j];
            let r=1.+dot(abs(p.xyz),e);
            let scale=abs(p.w)+dot(abs(p.xyz*c),vec3f(1.));
            if abs(dot(p.xyz,c)+p.w)>r+1e-5*(1.+scale+r) {return false;}
        }
        return true;
    }
    let sun=frame[3].xyz;
    let axis=select(vec3f(0,1,0),vec3f(0,0,1),abs(sun.y)>0.98);
    let right=normalize(cross(axis,sun));
    let up=cross(sun,right);
    return inside(vec4f(right,6.),c,e) && inside(vec4f(-right,6.),c,e) &&
        inside(vec4f(up,6.),c,e) && inside(vec4f(-up,6.),c,e) &&
        inside(vec4f(sun,10.),c,e) && inside(vec4f(-sun,10.),c,e);
}
fn detail(c:vec3f,e:vec3f,job:Chunk,previous:u32)->u32 {
    if job.lod.x==0. {return 0u;}
    var lo=vec2f(3.4e38); var hi=-lo;
    for(var i=0u;i<8u;i++) {
        let p=vec4f(c+select(-e,e,(vec3u(i)&vec3u(1,2,4))!=vec3u(0)),1.);
        let depth=dot(frame[2],p);
        if depth<=frame[3].w {return 0u;}
        let xy=vec2f(dot(frame[0],p),dot(frame[1],p))/depth;
        lo=min(lo,xy); hi=max(hi,xy);
    }
    let span=(hi-lo)*job.params.xy*0.5;
    let px=max(span.x,span.y);
    let h=select(job.params.z,0.,previous==0u);
    let t=job.lod.xy*select(vec2f(1.-h),vec2f(1.+h),vec2u(previous)>vec2u(1,2));
    return u32(px<t.x)+u32(px<t.y);
}
var<workgroup> scan: array<vec4u,64>;
@compute @workgroup_size(64)
fn classify(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32) {
    let job=jobs[group.x]; let i=job.span.x+lane;
    let row=i+group.y*arrayLength(&source);
    var flags=vec4u(0); var level=0u; var history=0u;
    if i<job.span.y {
        let m=source[i]; let p=job.center;
        let c=vec3f(dot(m.x,p),dot(m.y,p),dot(m.z,p));
        let e=vec3f(dot(abs(m.x),job.extent),dot(abs(m.y),job.extent),dot(abs(m.z),job.extent));
        history=ranks[row].w;
        if group.y==0u && visible(c,e) {
            level=detail(c,e,job,history); history=level+1u; flags[level]=1u;
        }
        if job.params.w>0. && casts(c,e,group.y) { flags.w=1u; }
    }
    scan[lane]=flags;
    workgroupBarrier();
    for(var stride=1u;stride<64u;stride*=2u) {
        var sum=scan[lane];
        if lane>=stride {sum+=scan[lane-stride];}
        workgroupBarrier();
        scan[lane]=sum;
        workgroupBarrier();
    }
    if i<job.span.y {
        ranks[row]=vec4u(flags[level]*scan[lane][level],flags.w*scan[lane].w,level,history);
    }
    if lane==63u {offsets[group.x+group.y*arrayLength(&jobs)]=scan[lane];}
}
// One lane per batch scans only its chunk totals, resetting empty draws as well.
@compute @workgroup_size(64)
fn prefix(@builtin(global_invocation_id) id:vec3u) {
    if id.x>=arrayLength(&jobs) {return;}
    let job=jobs[id.x];
    if id.x!=job.span.z {return;}
    let start=id.y*arrayLength(&jobs);
    var counts=vec4u(0);
    for(var i=job.span.z;i<job.span.w;i++) {
        let n=offsets[start+i]; offsets[start+i]=counts; counts+=n;
    }
    let first=u32(job.lod.z)*(3u+max(1u,u32(job.params.w)));
    if id.y==0u {
        for(var j=0u;j<3u;j++) {commands[first+j].y=counts[j];}
    }
    commands[first+3u+id.y].y=counts.w;
}
@compute @workgroup_size(64)
fn scatter(@builtin(workgroup_id) group:vec3u,@builtin(local_invocation_index) lane:u32) {
    let job=jobs[group.x]; let i=job.span.x+lane;
    if i>=job.span.y {return;}
    let base=job.bases+offsets[group.x+group.y*arrayLength(&jobs)];
    let rank=ranks[i+group.y*arrayLength(&source)];
    // Only one invocation owns source i, including when it becomes invisible.
    if group.y==0u && frame[29].x>0. {
        let tail=arrayLength(&compact)-arrayLength(&source);
        if rank.x>0u {compact[tail/2u+base[rank.z]+rank.x-1u]=compact[tail+i];}
        compact[tail+i]=source[i];
    }
    if rank.x>0u {compact[base[rank.z]+rank.x-1u]=source[i];}
    if rank.y>0u {compact[base.w+group.y*u32(job.lod.w)+rank.y-1u]=source[i];}
}
