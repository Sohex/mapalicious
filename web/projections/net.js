// A net of triangles as net.wgsl takes it. The butterfly's comes ready from
// generated.js; a Dymaxion's is unfolded here, as
// crates/mapalicious/src/projections/{dymaxion,net}.rs unfold it, which
// ../tests/nets.json holds this to.

// The barycentric weights' rows, about the third corner.
function face(plane, sphere) {
  const [a, b, c] = plane;
  const det = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
  return {
    origin: c,
    rows: [[(b[1] - c[1]) / det, (c[0] - b[0]) / det], [(c[1] - a[1]) / det, (a[0] - c[0]) / det]],
    sphere,
  };
}

// The faces, the sides where the map stops, and the box round them, of the
// icosahedron unfolded as `tree_parent`, a tree, and turned by `angle`.
export function unfold({ VERTICES, FACES, ROOT, PAD }, { tree_parent: tree, angle }) {
  const corners = [];
  const root = tree.indexOf(-1);
  corners[root] = ROOT;
  const waiting = [root];
  while (waiting.length) {
    const parent = waiting.pop();
    tree.forEach((from, child) => {
      if (from !== parent) return;
      const at = v => corners[parent][FACES[parent].indexOf(v)];
      const [p, q] = FACES[parent].filter(v => FACES[child].includes(v));
      const odd = FACES[parent].find(v => v !== p && v !== q);
      // Across the side from the parent's third corner.
      const third = at(p).map((c, i) => c + at(q)[i] - at(odd)[i]);
      corners[child] = FACES[child].map(v => (v === p || v === q ? at(v) : third));
      waiting.push(child);
    });
  }
  const turn = angle % (2 * Math.PI);
  const sin = Math.sin(turn), cos = Math.cos(turn);
  const planes = corners.map(plane => plane.map(([x, y]) => [cos * x - sin * y, sin * x + cos * y]));
  const cuts = [];
  planes.forEach((plane, f) => {
    for (const [i, j] of [[0, 1], [1, 2], [2, 0]]) {
      const g = FACES.findIndex((other, g) =>
        g !== f && other.includes(FACES[f][i]) && other.includes(FACES[f][j]));
      if (tree[f] !== g && tree[g] !== f) cuts.push([...plane[i], ...plane[j]]);
    }
  });
  const [xs, ys] = [0, 1].map(axis => planes.flat().map(corner => corner[axis]));
  const pad = PAD * (Math.max(...xs) - Math.min(...xs));
  const low = [Math.min(...xs) - pad, Math.min(...ys) - pad];
  return {
    faces: planes.map((plane, f) => face(plane, FACES[f].map(v => VERTICES[v]))),
    cuts,
    box: [...low, Math.max(...xs) + pad - low[0], Math.max(...ys) + pad - low[1]],
  };
}

// The bytes of net.wgsl's Net, which has room for `most` faces and, the joins
// taking two sides each, `most` + 2 cuts.
export function pack({ faces, cuts }, most) {
  const cutsAt = 20 * most, countAt = cutsAt + 4 * (most + 2);
  const bytes = new ArrayBuffer(4 * (countAt + 4));
  const floats = new Float32Array(bytes);
  faces.forEach(({ origin, rows, sphere }, i) => {
    floats.set([...origin, ...rows[0], ...rows[1]], 20 * i);
    sphere.forEach((corner, k) => floats.set(corner, 20 * i + 8 + 4 * k));
  });
  cuts.forEach((cut, i) => floats.set(cut, cutsAt + 4 * i));
  new Uint32Array(bytes, 4 * countAt, 2).set([faces.length, cuts.length]);
  return bytes;
}
