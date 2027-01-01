// Must match cluster::Grid and the 16 + N*48 byte host upload.
struct Emitter { sphere:vec4f, color_cutoff:vec4f, axis:vec4f }
struct LightList { size:vec2u, count:u32, reference:u32, items:array<Emitter> }
const TILE = 32u;
const SLICES = 24u;
const WORDS = 8u;
fn grid_size(size:vec2u) -> vec2u { return (size + (TILE-1u)) / TILE; }
fn mask_base(cell:vec3u, grid:vec2u) -> u32 {
    return ((cell.z * grid.y + cell.y) * grid.x + cell.x) * WORDS;
}
