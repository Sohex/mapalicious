// The map: graticule and picture over any projection, then the tetrahedral
// rectangle, in whose place those of projections/ go: see bounded.wgsl there.
// The inverses and the graticule follow the Rust, and tests hold them to it.

struct View {
  rotation: mat3x3f,
  origin: vec2f, // the plane point at the canvas's top left corner
  step: vec2f,   // plane units to a pixel; y is negative
  dpr: f32,      // device pixels to a CSS pixel
  graticule: f32,
  dim: f32,      // how far the repeats beyond the tetrahedral map fade
  slide: f32,    // of the tetrahedral map's wide frame; below 0, its classic one
}

@group(0) @binding(1) var<uniform> view: View;

const PI: f32 = 3.141592653589793;

// The inverse at many points, oriented: for the tests, and for the grid that
// dragging looks points up in.
@group(0) @binding(2) var<storage, read> points: array<vec2f>;
@group(0) @binding(3) var<storage, read_write> vectors: array<vec4f>;

@compute @workgroup_size(64) fn many(@builtin(global_invocation_id) id: vec3u) {
  // Two dimensions of dispatch, since one is limited to 65535 groups.
  let i = id.y * 4096u * 64u + id.x;
  if (i < arrayLength(&points)) {
    let at = place(points[i]);
    vectors[i] = vec4f(view.rotation * at.xyz, at.w);
  }
}

@group(0) @binding(4) var picture: texture_2d<f32>;
@group(0) @binding(5) var smoothly: sampler;
// The picture as it is. `picture` holds its levels of detail, rows averaged.
@group(0) @binding(6) var as_is: texture_2d<f32>;

@vertex fn whole(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
  return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

// Longitude and latitude in degrees. Only the vector's direction counts.
fn angles(v: vec3f) -> vec2f {
  // atan2(0, 0) is undefined: the pole has no longitude.
  let east = select(v.x, 1e-20, v.x == 0.0 && v.z == 0.0);
  return degrees(vec2f(atan2(east, v.z), atan2(v.y, length(v.xz))));
}

// A change in longitude, taken the shorter way round.
fn wrapped(change: vec2f) -> vec2f {
  return vec2f(change.x - 360.0 * round(change.x / 360.0), change.y);
}

fn from_multiple(value: f32, period: f32) -> f32 {
  let past = value - period * floor(value / period);
  return min(past, period - past);
}

// A sample's colour under the graticule. `here` is its longitude and latitude,
// `gradient` their change in degrees across a sample, and `width` scales the
// lines from output pixels to samples.
fn graticule(under: vec3f, here: vec2f, gradient: vec2f, width: f32) -> vec3f {
  var colour = under;
  var lines = LINES;
  var colours = LINE_COLOURS;
  for (var i = 0; i < 6; i++) {
    let line = lines[i];
    let meridians = line.w == 1.0;
    let value = select(here.y, here.x, meridians);
    let slope = select(gradient.y, gradient.x, meridians);
    let half_width = line.x * width;
    let distance = from_multiple(value, line.z) / max(slope, 1e-12);
    let covered = clamp(half_width + 0.5 - distance, 0.0, min(2.0 * half_width, 1.0));
    colour = mix(colour, colours[i], covered * line.y);
  }
  return colour;
}

@fragment fn shade(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
  let point = view.origin + pixel.xy * view.step;
  let at = place(point);
  let v = view.rotation * at.xyz;
  // How the distance inside the border changes to a pixel.
  let rise = vec2f(dpdxFine(at.w), dpdyFine(at.w));

  // The picture's level of detail comes from the change in the vector, which has
  // no jump at the antimeridian as longitude does. A sample covers this arc.
  let right = dpdxFine(v);
  let down = dpdyFine(v);
  let arc = sqrt(length(cross(right, down))) / SUPERSAMPLE;
  let size = vec2f(textureDimensions(picture));
  let texels = arc * size.y / PI;
  let lod = log2(max(texels, 1.0));

  // The graticule's distance over gradient, per sample.
  let here = angles(v);
  let across_x = wrapped(dpdxFine(here));
  let across_y = wrapped(dpdyFine(here));
  let gradient = vec2f(length(vec2f(across_x.x, across_y.x)),
    length(vec2f(across_x.y, across_y.y))) / SUPERSAMPLE;
  // The wide frame is 2 across.
  let map_width = select(MAP_WIDTH, 2.0, view.slide >= 0.0) / view.step.x / view.dpr;
  let line_width = SUPERSAMPLE * view.dpr * sqrt(min(map_width / FULL_LINES, 1.0));

  // Four samples to a pixel, as the command line takes, placed by the vector's
  // slope so that the inverse is only worked out once.
  var sum = vec3f(0.0);
  for (var i = 0u; i < 4u; i++) {
    let offset = (vec2f(f32(i & 1u), f32(i >> 1u)) - 0.5) / SUPERSAMPLE;
    let sample = angles(v + offset.x * right + offset.y * down);
    let uv = vec2f(sample.x / 360.0 + 0.5, 0.5 - sample.y / 180.0);
    // The levels of detail are for a sample that covers more than a texel: down
    // the picture, or along a row, which narrows towards the poles. Otherwise
    // the picture is read as it is, so that magnifying loses nothing.
    let covered = texels / max(cos(radians(sample.y)), 1e-6);
    let filtered = clamp(max(covered - 1.0, 4.0 * texels - 3.0), 0.0, 1.0);
    var colour = 255.0 * mix(textureSampleLevel(as_is, smoothly, uv, 0.0),
      textureSampleLevel(picture, smoothly, uv, lod), filtered).rgb;
    if (view.graticule > 0.0 && lined(at.w, rise)) {
      colour = graticule(colour, sample, gradient, line_width);
    }
    sum += trimmed(colour, at.w + dot(offset, rise), rise);
  }
  return vec4f(framed(sum / 4.0, point) / 255.0, 1.0);
}

// --- The tetrahedral rectangle ---

@group(0) @binding(0) var table: texture_2d<f32>;

// The table's control point (a, b). It repeats every two faces.
fn at(p: vec2i) -> vec3f {
  let wrapped = p & vec2i(2 * TABLE_N - 1);
  return textureLoad(table, wrapped.yx, 0).xyz;
}

// Box spline weights: a corner of the triangle, `a` being its coordinate...
fn corner(a: f32, b: f32, c: f32) -> f32 {
  let s = b + c;
  let p = b * c;
  let low = s * s * (s * s + 2.0 * p) + 2.0 * p * p;
  return a * (a * (a * (6.0 * a + 24.0 * s) + 24.0 * s * s + 12.0 * p)
    + 8.0 * s * s * s + 12.0 * s * p) + low;
}

// ...the node across the side joining the corners of `a` and `b`...
fn across(a: f32, b: f32, c: f32) -> f32 {
  let a2 = a * a;
  let b2 = b * b;
  let p = a * b;
  return a2 * a2 + b2 * b2 + p * (6.0 * (a2 + b2) + 12.0 * p)
    + c * (2.0 * (a2 * a + b2 * b) + 6.0 * p * (a + b));
}

// ...and one beyond the corner of `a`, in line with a side from it.
fn outer(a: f32, other: f32) -> f32 {
  return a * a * a * (a + 2.0 * other);
}

// The spline at (p, q), in face sides, not yet normalised.
fn spline(pq: vec2f) -> vec3f {
  let f = pq * f32(TABLE_N);
  var cell = vec2i(floor(f));
  var g = fract(f);
  var s = 1;
  // The upper half of a cell is the lower turned half way round.
  if (g.x + g.y > 1.0) {
    cell += 1;
    g = 1.0 - g;
    s = -1;
  }
  let v = g.x;
  let w = g.y;
  let u = 1.0 - v - w;
  return (corner(u, v, w) * at(cell + s * STENCIL[0])
    + corner(v, w, u) * at(cell + s * STENCIL[1])
    + corner(w, u, v) * at(cell + s * STENCIL[2])
    + across(u, v, w) * at(cell + s * STENCIL[3])
    + across(u, w, v) * at(cell + s * STENCIL[4])
    + across(v, w, u) * at(cell + s * STENCIL[5])
    + outer(u, w) * at(cell + s * STENCIL[6])
    + outer(u, v) * at(cell + s * STENCIL[7])
    + outer(v, w) * at(cell + s * STENCIL[8])
    + outer(v, u) * at(cell + s * STENCIL[9])
    + outer(w, v) * at(cell + s * STENCIL[10])
    + outer(w, u) * at(cell + s * STENCIL[11])) / 12.0;
}

// The rest vector at a plane point, anywhere on the plane.
fn inverse(point: vec2f) -> vec3f {
  let q = point.x * (2.0 / SQRT_3) - 1.0;
  var pq = vec2f(point.y - q / 2.0, q);
  // The wide frame's rows run along the second coordinate.
  if (view.slide >= 0.0) {
    let p = point.y * (2.0 / SQRT_3);
    pq = vec2f(p, point.x + view.slide - p / 2.0);
  }
  let smoothed = spline(pq);
  // Close to a tetrahedron vertex, which are the whole numbers, the spline gives
  // way to a cone.
  let vertex = round(pq);
  let d = pq - vertex;
  let near = (d.x * d.x + d.x * d.y + d.y * d.y) / (BLEND * BLEND);
  if (near >= 1.0) {
    return normalize(smoothed);
  }
  let tip = at(vec2i(vertex) * TABLE_N);
  if (near <= 1e-12) {
    return tip;
  }
  let out = sqrt(near);
  let cone = tip + out * (spline(vertex + d / out) - tip);
  let keep = near * near * (3.0 - 2.0 * near);
  return normalize(mix(cone, smoothed, keep));
}

const MAP_WIDTH: f32 = SQRT_3;

fn place(point: vec2f) -> vec4f {
  return vec4f(inverse(point), 0.0);
}

// Its plane repeats, so it has no border to keep clear of.
fn lined(edge: f32, rise: vec2f) -> bool {
  return true;
}

fn trimmed(colour: vec3f, edge: f32, rise: vec2f) -> vec3f {
  return colour;
}

// Beyond the frame the plane repeats: show it faded.
fn framed(colour: vec3f, point: vec2f) -> vec3f {
  let size = select(vec2f(SQRT_3, 1.0), vec2f(2.0, SQRT_3 / 2.0), view.slide >= 0.0);
  let near = min(point, size - point);
  let edge = min(near.x, near.y);
  let inside = clamp(edge / view.step.x + 0.5, 0.0, 1.0);
  return mix(mix(colour, BACKGROUND, view.dim), colour, inside);
}
