@group(0) @binding(3) var depth_map: texture_depth_multisampled_2d;
// Conventional depth (near=0). Never interpolate a silhouette with the far plane.
fn scene_depth(p:vec2i) -> f32 {
    let a = min(textureLoad(depth_map,p,0),textureLoad(depth_map,p,1));
    let b = min(textureLoad(depth_map,p,2),textureLoad(depth_map,p,3));
    return min(a,b);
}
