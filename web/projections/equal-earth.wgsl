// Equal Earth, as crates/mapalicious/src/projections/equal_earth.rs has it.

// The height of the parallel at `t`, and its derivative.
fn height(t: f32) -> f32 {
  let t2 = t * t;
  return t * (EE_A.x + t2 * (EE_A.y + t2 * t2 * (EE_A.z + EE_A.w * t2)));
}

fn slope(t: f32) -> f32 {
  let t2 = t * t;
  return EE_A.x + t2 * (3.0 * EE_A.y + t2 * t2 * (7.0 * EE_A.z + 9.0 * EE_A.w * t2));
}

fn place(point: vec2f) -> vec4f {
  let third = PI / 3.0;
  var t = point.y / EE_A.x;
  for (var i = 0u; i < EE_STEPS; i++) {
    t = clamp(t - (height(t) - point.y) / slope(t), -third, third);
  }
  let width = cos(t) / (EE_M * slope(t));
  let lon = point.x / width;
  let sin_lat = sin(t) / EE_M;
  // `EE_M^2 - sin^2 t` as a product, which keeps its digits near a pole.
  let cos_lat = sqrt(max(sin(third - t) * sin(third + t), 0.0)) / EE_M;
  let edge = min(EE_TOP - abs(point.y), PI * width - abs(point.x));
  return vec4f(cos_lat * sin(lon), sin_lat, cos_lat * cos(lon), edge);
}
