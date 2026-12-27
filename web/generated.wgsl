// Written by crates/mapalicious/src/web.rs. Do not edit.
const TABLE_N: i32 = 128;
const BLEND: f32 = 0.02;
const SQRT_3: f32 = 1.7320508075688772;
const STENCIL = array<vec2i, 12>(vec2i(0, 0), vec2i(1, 0), vec2i(0, 1), vec2i(1, -1), vec2i(-1, 1), vec2i(1, 1), vec2i(-1, 0), vec2i(0, -1), vec2i(2, 0), vec2i(2, -1), vec2i(0, 2), vec2i(-1, 2));
const BACKGROUND: vec3f = vec3f(13.0, 16.0, 21.0);
const SUPERSAMPLE: f32 = 2.0;
const FULL_LINES: f32 = 1000.0;
// Half width, alpha, degrees between lines, and 1 for meridians.
const LINES = array<vec4f, 6>(
  vec4f(1.7, 0.32, 30.0, 0.0),
  vec4f(1.7, 0.32, 30.0, 1.0),
  vec4f(0.65, 0.6, 30.0, 0.0),
  vec4f(0.65, 0.6, 30.0, 1.0),
  vec4f(0.95, 0.8, 180.0, 0.0),
  vec4f(0.95, 0.8, 180.0, 1.0),
);
const LINE_COLOURS = array<vec3f, 6>(
  vec3f(6.0, 10.0, 16.0),
  vec3f(6.0, 10.0, 16.0),
  vec3f(255.0, 255.0, 255.0),
  vec3f(255.0, 255.0, 255.0),
  vec3f(255.0, 255.0, 255.0),
  vec3f(255.0, 255.0, 255.0),
);
