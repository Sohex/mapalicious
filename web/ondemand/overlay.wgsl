// Marks land and sea over the map as `mapalicious mask --preview` marks them.
// The shader of the map's projection, up to here the viewer's own, and then
// tints.wgsl go in front of this: it has the inverse, place(), what is made of a
// place near the border, trimmed() and framed(), and the view.

// 1 on land and 0 on sea, equirectangular.
@group(0) @binding(7) var mask: texture_2d<f32>;
@group(0) @binding(8) var around: sampler;

@fragment fn tint(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
  let point = view.origin + pixel.xy * view.step;
  let at = place(point);
  let here = angles(view.rotation * at.xyz);
  let uv = vec2f(here.x / 360.0 + 0.5, 0.5 - here.y / 180.0);
  let value = textureSampleLevel(mask, around, uv, 0.0).r;
  let rise = vec2f(dpdxFine(at.w), dpdyFine(at.w));
  // Where the value is crossing a half, to about a CSS pixel. A pixel off the
  // map stands for no place on it, so the change to one says nothing of a coast.
  let on = step(0.0, at.w);
  let both = vec2f(1.0) - abs(vec2f(dpdxFine(on), dpdyFine(on)));
  let change = abs(vec2f(dpdxFine(value), dpdyFine(value)));
  var colour = vec4f(select(SEA_TINT, LAND_TINT, value >= 0.5), 0.5);
  if (abs(value - 0.5) < dot(change, both) * view.dpr) {
    colour = vec4f(COAST_TINT, 1.0);
  }
  // How much of the tint shows here: what the map makes of white less what it
  // makes of black, over the pixel's four samples. None off the map, less on
  // its outline and on the repeats beyond the tetrahedral map's edges.
  var shows = 0.0;
  for (var i = 0u; i < 4u; i++) {
    let offset = (vec2f(f32(i & 1u), f32(i >> 1u)) - 0.5) / SUPERSAMPLE;
    let edge = at.w + dot(offset, rise);
    shows += framed(trimmed(vec3f(255.0), edge, rise), point).x
      - framed(trimmed(vec3f(0.0), edge, rise), point).x;
  }
  let alpha = colour.a * shows / (4.0 * 255.0);
  return vec4f(colour.rgb * alpha, alpha);
}
