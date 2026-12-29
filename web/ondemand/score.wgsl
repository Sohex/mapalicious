// The score of one orientation, for many at once: rotate each sample, look up
// the mask, add up. It follows Solver::score (crates/mapalicious/src/solve),
// which the Rust judges the search's finalists with, and a test holds the two
// together. A change to one needs the same change in the other. The samples and
// what they count for come from the Rust.

struct World {
  size: vec2u,     // the mask's sides in pixels
  each: u32,       // points of `banks` to a slide
  long_share: f32, // the part of the wide frame's cut that its long sides are
  frames: u32,     // whose cuts are wanted: 1 the classic frame, 2 the wide
  // One over the area of each corner's zone, where sizes are grossly wrong, to
  // give the worst zone's share of land, or zeros to give the missized share
  // of all the land.
  per_zone: vec4f,
}

@group(0) @binding(0) var<uniform> world: World;
// A bit for each pixel, set for land, row by row from the north, each row
// running from longitude -180 to 180.
@group(0) @binding(1) var<storage, read> land: array<u32>;
@group(0) @binding(2) var<storage, read> border: array<vec4f>;
// With the area of the globe that each stands for in w.
@group(0) @binding(3) var<storage, read> interior: array<vec4f>;
// How far shapes are from true there, and more than 0 where sizes are grossly
// wrong: see PackedSamples::marks.
@group(0) @binding(4) var<storage, read> marks: array<vec2f>;
// Quaternions, w first.
@group(0) @binding(5) var<storage, read> turns: array<vec4f>;
// The classic frame's cut, shape excess, the missized share that
// `World.per_zone` asks for and the wide frame's cut.
@group(0) @binding(6) var<storage, read_write> scores: array<vec4f>;
// The wide frame's long sides, which show the same at any slide, and both banks
// of its short side at each slide tried.
@group(0) @binding(7) var<storage, read> sides: array<vec4f>;
@group(0) @binding(8) var<storage, read> banks: array<vec4f>;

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
  let column = u32(floor((lon / (2.0 * PI) + 0.5) * f32(world.size.x))) % world.size.x;
  let row = min(u32(max(floor((0.5 - lat / PI) * f32(world.size.y)), 0.0)), world.size.y - 1u);
  let at = row * world.size.x + column;
  return (land[at / 32u] >> (at % 32u) & 1u) == 1u;
}

@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3u) {
  if (id.x >= arrayLength(&turns)) {
    return;
  }
  let q = turns[id.x];
  var cut = 0.0;
  if ((world.frames & 1u) != 0u) {
    var torn = 0u;
    for (var i = 0u; i < arrayLength(&border); i++) {
      torn += u32(is_land(turned(q, border[i].xyz)));
    }
    cut = f32(torn) / f32(arrayLength(&border));
  }
  // At whichever slide cuts through least land.
  var wide = 0.0;
  if ((world.frames & 2u) != 0u) {
    var long = 0u;
    for (var i = 0u; i < arrayLength(&sides); i++) {
      long += u32(is_land(turned(q, sides[i].xyz)));
    }
    var least = world.each;
    for (var at = 0u; at < arrayLength(&banks); at += world.each) {
      var torn = 0u;
      for (var i = at; i < at + world.each; i++) {
        torn += u32(is_land(turned(q, banks[i].xyz)));
      }
      least = min(least, torn);
    }
    wide = world.long_share * f32(long) / f32(arrayLength(&sides))
      + (1.0 - world.long_share) * f32(least) / f32(world.each);
  }
  var area = 0.0;
  var shape = 0.0;
  var wrong = 0.0;
  // The missized land nearest each corner of the tetrahedron.
  var corners = vec4f();
  for (var i = 0u; i < arrayLength(&interior); i++) {
    let sample = interior[i];
    if (is_land(turned(q, sample.xyz))) {
      area += sample.w;
      shape += sample.w * marks[i].x;
      wrong += sample.w * min(marks[i].y, 1.0);
      corners += select(vec4f(), vec4f(sample.w), vec4f(marks[i].y) == vec4f(1.0, 2.0, 3.0, 4.0));
    }
  }
  // Islands can fall between all the samples: then none of them is distorted.
  let per = select(0.0, 1.0 / area, area > 0.0);
  var missized = wrong * per;
  if (any(world.per_zone > vec4f())) {
    let zones = corners * world.per_zone;
    missized = max(max(zones.x, zones.y), max(zones.z, zones.w));
  }
  scores[id.x] = vec4f(cut, shape * per, missized, wide);
}
