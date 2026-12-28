// Winkel tripel, by Newton's method with the exact derivatives, as
// crates/mapalicious/src/projections/winkel.rs has it.

fn place(point: vec2f) -> vec4f {
  let top = PI / 2.0;
  var lat = clamp(point.y, -top, top);
  var lon = clamp(2.0 * point.x / (WINKEL_COS + cos(lat)), -WINKEL_BEYOND, WINKEL_BEYOND);
  for (var i = 0u; i < WINKEL_STEPS; i++) {
    let sin_lat = sin(lat);
    let cos_lat = cos(lat);
    let sin_half = sin(lon / 2.0);
    let cos_half = cos(lon / 2.0);
    let cos_a = cos_lat * cos_half;
    let across = cos_lat * sin_half;
    let sin_a = sqrt(sin_lat * sin_lat + across * across);
    let a = atan2(sin_a, cos_a);
    var ratio = 1.0;
    if (sin_a > 0.0) {
      ratio = a / sin_a;
    }
    var change = 1.0 / 3.0 + a * a * (2.0 / 15.0);
    if (a > 0.05) {
      change = (sin_a - a * cos_a) / (sin_a * sin_a * sin_a);
    }
    let by_lat = change * sin_lat * cos_half;
    let by_lon = change * cos_lat * sin_half / 2.0;
    let off_x = (lon * WINKEL_COS + 2.0 * cos_lat * sin_half * ratio) / 2.0 - point.x;
    let off_y = (lat + sin_lat * ratio) / 2.0 - point.y;
    let xx = (WINKEL_COS + cos_lat * cos_half * ratio + 2.0 * cos_lat * sin_half * by_lon) / 2.0;
    let xy = -sin_lat * sin_half * ratio + cos_lat * sin_half * by_lat;
    let yx = sin_lat * by_lon / 2.0;
    let yy = (1.0 + cos_lat * ratio + sin_lat * by_lat) / 2.0;
    let det = xx * yy - xy * yx;
    lon = clamp(lon - (off_x * yy - off_y * xy) / det, -WINKEL_BEYOND, WINKEL_BEYOND);
    lat = clamp(lat - (off_y * xx - off_x * yx) / det, -top, top);
  }
  let edge = min(top - abs(point.y), PI - abs(lon));
  return vec4f(cos(lat) * sin(lon), sin(lat), cos(lat) * cos(lon), edge);
}
