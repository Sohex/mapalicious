// Making the picture's levels of detail. Each level is first halved from the one
// below, and then each of its rows averaged along its length towards the poles,
// where an equirectangular picture has far more columns than the globe has room
// for. So a level's texels cover as much of the globe across as down.

@group(0) @binding(0) var source: texture_2d<f32>;
@group(0) @binding(1) var smoothly: sampler;

@vertex fn whole(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {
  return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
}

// Half the size, rounded down: each texel the mean of the four under it.
@fragment fn halve(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
  let size = vec2f(max(textureDimensions(source) / 2u, vec2u(1u)));
  return textureSampleLevel(source, smoothly, pixel.xy / size, 0.0);
}

// The same size, each row averaged over one row height of arc along itself.
@fragment fn along_rows(@builtin(position) pixel: vec4f) -> @location(0) vec4f {
  let size = vec2f(textureDimensions(source));
  let latitude = 3.141592653589793 * (0.5 - pixel.y / size.y);
  let window = clamp(size.x / (2.0 * size.y * cos(latitude)), 1.0, size.x);
  let taps = u32(min(ceil(window - 0.01), 512.0));
  var sum = vec4f(0.0);
  for (var i = 0u; i < taps; i++) {
    let column = pixel.x + ((f32(i) + 0.5) / f32(taps) - 0.5) * window;
    sum += textureSampleLevel(source, smoothly, vec2f(column, pixel.y) / size, 0.0);
  }
  return sum / f32(taps);
}
