// Written by crates/mapalicious/src/web.rs. Do not edit.
const EE_A: vec4f = vec4f(1.340264, -0.081106, 0.000893, 0.003796);
const EE_M: f32 = 0.8660254037844386;
const EE_STEPS: u32 = 6u;
const EE_TOP: f32 = 1.3173627591574135;
const LAMBERT_RADIUS: f32 = 1.4142135623730951;
const LAMBERT_MIDDLE: f32 = 1.4990663761154808;
const LAMBERT: array<mat3x3f, 2> = array<mat3x3f, 2>(mat3x3f(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), vec3f(0.0, 0.0, 1.0)), mat3x3f(vec3f(-1.0, 0.0, 0.0), vec3f(0.0, 1.0, 0.0), vec3f(0.0, 0.0, -1.0)));
const LAMBERT_POLAR: array<mat3x3f, 2> = array<mat3x3f, 2>(mat3x3f(vec3f(1.0, 0.0, 0.0), vec3f(0.0, 0.0, -1.0), vec3f(0.0, 1.0, 0.0)), mat3x3f(vec3f(-1.0, 0.0, 0.0), vec3f(0.0, 0.0, -1.0), vec3f(0.0, -1.0, 0.0)));
const WINKEL_COS: f32 = 0.6366197723675814;
const WINKEL_BEYOND: f32 = 3.641592653589793;
const WINKEL_STEPS: u32 = 4u;
const MOST_FACES: u32 = 20u;
const MOST_CUTS: u32 = 22u;
const NET_EDGE: f32 = 2e-6;
const OUTLINE: vec3f = vec3f(196.0, 204.0, 214.0);
const OUTLINE_ALPHA: f32 = 0.55;
const CLEARANCE: f32 = 2.0;
