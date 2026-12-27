// The score of one orientation, for many at once: rotate each sample, look up
// the mask, add up. It follows Solver::score (crates/mapalicious/src/solve),
// which the Rust judges the search's finalists with, and a test holds the two
// together. A change to one needs the same change in the other. The samples and
// what they count for come from the Rust.

// The mask's sides in pixels.
@group(0) @binding(0) var<uniform> size: vec2u;
// A bit for each pixel, set for land, row by row from the north, each row
// running from longitude -180 to 180.
@group(0) @binding(1) var<storage, read> land: array<u32>;
@group(0) @binding(2) var<storage, read> border: array<vec4f>;
// With the area of the globe that each stands for in w.
@group(0) @binding(3) var<storage, read> interior: array<vec4f>;
// How far shapes are from true there, and 1 where sizes are grossly wrong.
@group(0) @binding(4) var<storage, read> marks: array<vec2f>;
// Quaternions, w first.
@group(0) @binding(5) var<storage, read> turns: array<vec4f>;
// Cut, shape excess and mis-scaled share.
@group(0) @binding(6) var<storage, read_write> scores: array<vec4f>;

const PI: f32 = 3.141592653589793;

fn turned(q: vec4f, v: vec3f) -> vec3f {
  let t = 2.0 * cross(q.yzw, v);
  return v + q.x * t + cross(q.yzw, t);
}

fn is_land(v: vec3f) -> bool {
  // atan2(0, 0) is undefined: the pole has no longitude.
  let east = select(v.x, 1e-20, v.x == 0.0 && v.z == 0.0);
  let lon = atan2(east, v.z);
  let lat = atan2(v.y, length(v.xz));
  let column = u32(floor((lon / (2.0 * PI) + 0.5) * f32(size.x))) % size.x;
  let row = min(u32(max(floor((0.5 - lat / PI) * f32(size.y)), 0.0)), size.y - 1u);
  let at = row * size.x + column;
  return (land[at / 32u] >> (at % 32u) & 1u) == 1u;
}

@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3u) {
  if (id.x >= arrayLength(&turns)) {
    return;
  }
  let q = turns[id.x];
  var torn = 0u;
  for (var i = 0u; i < arrayLength(&border); i++) {
    if (is_land(turned(q, border[i].xyz))) {
      torn++;
    }
  }
  var area = 0.0;
  var shape = 0.0;
  var wrong = 0.0;
  for (var i = 0u; i < arrayLength(&interior); i++) {
    let sample = interior[i];
    if (is_land(turned(q, sample.xyz))) {
      area += sample.w;
      shape += sample.w * marks[i].x;
      wrong += sample.w * marks[i].y;
    }
  }
  // Islands can fall between all the samples: then none of them is distorted.
  let per = select(0.0, 1.0 / area, area > 0.0);
  scores[id.x] = vec4f(f32(torn) / f32(arrayLength(&border)), shape * per, wrong * per, 0.0);
}
