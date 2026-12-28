// A net of flat triangles, each the gnomonic image of a spherical one, as
// crates/mapalicious/src/projections/net.rs has it. net.js fills Net.

struct Face {
  origin: vec2f, // the third corner
  row0: vec2f,   // weight 0 is dot(row0, point - origin), and so weight 1
  row1: vec2f,
  a: vec3f,      // the corners on the globe
  b: vec3f,
  c: vec3f,
}

struct Net {
  faces: array<Face, MOST_FACES>,
  cuts: array<vec4f, MOST_CUTS>, // the sides where the map stops, end to end
  count: vec2u,                  // of faces and of cuts
}

@group(0) @binding(9) var<uniform> net: Net;

fn weights(i: u32, point: vec2f) -> vec3f {
  let p = point - net.faces[i].origin;
  let w = vec2f(dot(net.faces[i].row0, p), dot(net.faces[i].row1, p));
  return vec3f(w, 1.0 - w.x - w.y);
}

fn place(point: vec2f) -> vec4f {
  // The face the point is furthest inside, or least outside.
  var best = 0u;
  var most = -1e30;
  for (var i = 0u; i < net.count.x; i++) {
    let w = weights(i, point);
    let low = min(w.x, min(w.y, w.z));
    if (low > most) {
      most = low;
      best = i;
    }
  }
  var far = 1e30;
  for (var i = 0u; i < net.count.y; i++) {
    let past = point - net.cuts[i].xy;
    let along = net.cuts[i].zw - net.cuts[i].xy;
    let h = clamp(dot(past, along) / dot(along, along), 0.0, 1.0);
    far = min(far, length(past - h * along));
  }
  let w = weights(best, point);
  let face = net.faces[best];
  let v = normalize(w.x * face.a + w.y * face.b + w.z * face.c);
  return vec4f(v, select(-far, far, most >= -NET_EDGE));
}
