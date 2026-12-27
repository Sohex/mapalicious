// Marks land and sea over the map as `mapalicious mask --preview` marks them.
// generated.wgsl, map.wgsl and tints.wgsl go in front of this, for the inverse
// and the view it is drawn with.

// 1 on land and 0 on sea, equirectangular.
@group(0) @binding(7) var mask: texture_2d<f32>;
@group(0) @binding(8) var around: sampler;

@fragment fn tint(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
  let point = view.origin + pixel.xy * view.step;
  let here = angles(view.rotation * inverse(point));
  let uv = vec2f(here.x / 360.0 + 0.5, 0.5 - here.y / 180.0);
  let value = textureSampleLevel(mask, around, uv, 0.0).r;
  // Where the value is crossing a half, to about a CSS pixel.
  let coast = abs(value - 0.5) < fwidth(value) * view.dpr;
  var colour = vec4f(select(SEA_TINT, LAND_TINT, value >= 0.5), 0.5);
  if (coast) {
    colour = vec4f(COAST_TINT, 1.0);
  }
  // Fainter on the repeats beyond the map's edges.
  let edge = min(min(point.x, SQRT_3 - point.x), min(point.y, 1.0 - point.y));
  let alpha = colour.a * mix(1.0 - view.dim, 1.0, clamp(edge / view.step.x + 0.5, 0.0, 1.0));
  return vec4f(colour.rgb * alpha, alpha);
}
