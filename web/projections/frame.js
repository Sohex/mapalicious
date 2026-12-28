// The tetrahedral rectangle's other frame, 2 by sqrt(3)/2, its long sides along
// rows of lattice points, slid along them: see Frame in the Rust. The shader
// draws it from the slide alone. The rest of what the page needs of it is here,
// loaded when a wide map is first wanted, and main.js asks the frame for it.
// Without one the map is in its classic frame.

export function wideFrame(slide, g) {
  const width = g.TETRA[2];
  return {
    slide,
    box: [0, 0, 2, width / 2],
    // Where the classic frame's plane shows what this one shows at (x, y): the
    // wide one's rows lie at 30 degrees to it.
    classic(x, y) {
      const p = y * 2 / width, q = x + slide - p / 2;
      return [(q + 1) * width / 2, p + q / 2];
    },
    // As another projection's address.
    hash: q => `#p=tetra-rect&${g.formatHash(q).slice(1)}&slide=${slide}`,
  };
}

// Puts the tetrahedral map, which is the one shown, in the wide frame slid by
// `slide`, or for null in the classic one. A change of frame shows the whole of
// the new one.
export function setFrame(app, slide) {
  const { state, geometry: g, tetra } = app;
  const other = (slide === null) !== (state.frame === null);
  state.frame = slide === null ? null : wideFrame(slide, g);
  if (other) state.view = g.home(tetra.box);
  app.redraw();
}
