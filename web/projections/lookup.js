// What dragging needs of a map with a border and cuts: the rest vector at a plane
// point, looked up in a grid over the map's box that the map's own shader works
// out, so that there is no second copy of any inverse here. Each node holds the
// vector and how far inside the border it is.

const COLUMNS = 1024;

const length = v => Math.hypot(...v);

// With `bent`, the rows close up towards the top and bottom of the box, for a map
// that changes without limit there. `inverse` takes the nodes, x and y in turn,
// and gives four numbers for each.
export async function bounded([x0, y0, width, height], inverse, bent = false) {
  const columns = COLUMNS, rows = Math.round(COLUMNS * height / width);
  // Where up the box row `v` is, from 0 to 1, and the row there.
  const up = v => (bent ? (Math.sin((v / rows - 0.5) * Math.PI) + 1) / 2 : v / rows);
  const row = h => (bent ? Math.asin(2 * h - 1) / Math.PI + 0.5 : h) * rows;
  const points = new Float32Array(2 * (columns + 1) * (rows + 1));
  for (let j = 0, at = 0; j <= rows; j++) {
    for (let i = 0; i <= columns; i++) {
      points[at++] = x0 + i / columns * width;
      points[at++] = y0 + up(j) * height;
    }
  }
  const nodes = await inverse(points);
  const start = (i, j) => 4 * (j * (columns + 1) + i);
  const inside = (i, j) => nodes[start(i, j) + 3];
  const vector = (i, j) => [0, 1, 2].map(axis => nodes[start(i, j) + axis]);
  // Neighbours further apart than this are on the two sides of a cut.
  const step = width / columns, torn = 8 * step;

  // The rest vector at a plane point, or null off the map.
  function rest(x, y) {
    const u = (x - x0) / width * columns, h = (y - y0) / height;
    // Asked this way round so that a NaN is off the map.
    if (!(u >= 0 && u <= columns && h >= 0 && h <= 1)) return null;
    const v = row(h);
    const i = Math.min(Math.floor(u), columns - 1), j = Math.min(Math.floor(v), rows - 1);
    const a = u - i, b = v - j;
    const low = (1 - a) * inside(i, j) + a * inside(i + 1, j);
    const high = (1 - a) * inside(i, j + 1) + a * inside(i + 1, j + 1);
    if (!((1 - b) * low + b * high >= 0)) return null;
    // From the nearest node on the map, along the slopes there.
    const [ci, cj] = [[i, j], [i + 1, j], [i, j + 1], [i + 1, j + 1]]
      .filter(node => inside(...node) >= 0)
      .sort((p, q) => Math.hypot(u - p[0], v - p[1]) - Math.hypot(u - q[0], v - q[1]))[0] ?? [];
    if (ci === undefined) return null;
    const here = vector(ci, cj);
    // The change to one node along (di, dj), from a neighbour on the same side
    // of any border and cut, on the side of `toward` first.
    const slope = (di, dj, toward) => {
      for (const s of [toward, -toward]) {
        const mi = ci + s * di, mj = cj + s * dj;
        if (mi < 0 || mi > columns || mj < 0 || mj > rows || !(inside(mi, mj) >= 0)) continue;
        const change = vector(mi, mj).map((c, k) => (c - here[k]) * s);
        if (length(change) < torn) return change;
      }
      return [0, 0, 0];
    };
    const across = slope(1, 0, ci === i ? 1 : -1), along = slope(0, 1, cj === j ? 1 : -1);
    const found = here.map((c, k) => c + across[k] * (u - ci) + along[k] * (v - cj));
    return found.map(c => c / length(found));
  }

  // Whether the straight way between two plane points stays on the map and
  // crosses no cut.
  function joined(from, to) {
    const steps = Math.ceil(Math.hypot(to[0] - from[0], to[1] - from[1]) / step);
    let last = rest(...from);
    for (let k = 1; k <= steps && last; k++) {
      const next = rest(...from.map((c, i) => c + (to[i] - c) * k / steps));
      last = next && length(next.map((c, i) => c - last[i])) < torn ? next : null;
    }
    return last !== null;
  }

  // Where the keys take hold: the rest vectors at the point nearest `from` with
  // room about it, and `to - from` further on, or if that leaves the map, at that
  // far back and there, which is the same motion.
  function stroke(from, to, reach) {
    const at = near(...from, reach);
    if (!at) return [null, null];
    const by = to.map((c, i) => c - from[i]);
    const ahead = rest(...at.map((c, i) => c + by[i]));
    return ahead ? [rest(...at), ahead]
      : [rest(...at.map((c, i) => c - by[i])), rest(...at)];
  }

  // The point nearest (x, y), looked for in rings, that has the map `reach` to
  // each side of it, or null.
  function near(x, y, reach) {
    const fits = (x, y) => [[0, 0], [1, 0], [-1, 0], [0, 1], [0, -1]]
      .every(([i, j]) => rest(x + i * reach, y + j * reach));
    const far = Math.hypot(width, height);
    const ring = Math.max(reach, far / 200);
    for (let r = 0; r <= far; r += ring) {
      for (let k = 0; k < (r ? 32 : 1); k++) {
        const point = [x + r * Math.cos(k * Math.PI / 16), y + r * Math.sin(k * Math.PI / 16)];
        if (fits(...point)) return point;
      }
    }
    return null;
  }

  return { rest, joined, near, stroke };
}
