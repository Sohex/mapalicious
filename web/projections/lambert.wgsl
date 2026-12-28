// The two Lambert plates, as crates/mapalicious/src/projections/lambert.rs has
// them. FRAMES says where each disc's right, up and middle point.

fn place(point: vec2f) -> vec4f {
  let right = point.x >= 0.0;
  let across = point.x - select(-LAMBERT_MIDDLE, LAMBERT_MIDDLE, right);
  let r2 = across * across + point.y * point.y;
  let k = sqrt(max(1.0 - r2 / 4.0, 0.0));
  var frames = FRAMES;
  let v = frames[u32(right)] * vec3f(across * k, point.y * k, 1.0 - r2 / 2.0);
  return vec4f(v, LAMBERT_RADIUS - sqrt(r2));
}
