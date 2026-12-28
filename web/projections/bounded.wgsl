// A map with a border: nothing beyond it, an outline along it, and no grid line
// by it, as the command line draws one.
//
// What map.wgsl asks of a projection:
//   place(point)    the rest vector at a plane point, and how far inside the
//                   map's border the point is, to any scale, negative outside
//   lined           whether grid lines are drawn at a place so near the border
//   trimmed         what a sample's colour is so near the border
//   framed          what is made of a pixel's colour
//   MAP_WIDTH       how wide the map is, in plane units
// `lined` and `trimmed` take that distance and how it changes to a pixel, which
// give it in pixels.

// The command line counts the steps from a sample to the nearest one off the
// map, across and down, half a pixel each; this is what one step changes by.
fn a_step(rise: vec2f) -> f32 {
  return 0.5 * view.dpr * max(abs(rise.x), abs(rise.y));
}

fn lined(edge: f32, rise: vec2f) -> bool {
  return edge > 2.0 * CLEARANCE * a_step(rise);
}

fn trimmed(colour: vec3f, edge: f32, rise: vec2f) -> vec3f {
  if (edge < 0.0) {
    return BACKGROUND;
  }
  if (edge < a_step(rise)) {
    return mix(colour, OUTLINE, OUTLINE_ALPHA);
  }
  return colour;
}

fn framed(colour: vec3f, point: vec2f) -> vec3f {
  return colour;
}

