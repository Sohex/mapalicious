import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { clampView, home, pan, scale, toPlane, zoomAt } from '../../geometry.js';
import * as data from '../../projections/generated.js';
import { bounded } from '../../projections/lookup.js';
import { pack, unfold } from '../../projections/net.js';

// What the Rust unfolds: see crates/mapalicious/src/web/projections.rs.
const nets = JSON.parse(await readFile(new URL('../nets.json', import.meta.url)));

const near = (got, want, within, what) => {
  assert.equal(got.length, want.length, what);
  got.forEach((v, i) => assert.ok(Math.abs(v - want[i]) < within, `${what}: ${got} is not ${want}`));
};
// Sides in one order, whichever end comes first.
const sides = cuts => cuts.map(([a, b, c, d]) => (a - c || b - d) < 0 ? [a, b, c, d] : [c, d, a, b])
  .sort((p, q) => p.reduce((found, v, i) => found || (Math.abs(v - q[i]) > 1e-9 ? v - q[i] : 0), 0));

test('a net is unfolded as the Rust unfolds it', () => {
  const unfolded = nets.filter(net => net.tree_parent);
  assert.ok(unfolded.length >= 4);
  for (const { tree_parent, angle, faces, cuts, box } of unfolded) {
    const got = unfold(data, { tree_parent, angle });
    assert.equal(got.faces.length, 20);
    got.faces.forEach((face, i) => {
      near(face.origin, faces[i].origin, 1e-11, `origin ${i}`);
      near(face.rows.flat(), faces[i].rows.flat(), 1e-10, `rows ${i}`);
      near(face.sphere.flat(), faces[i].sphere.flat(), 1e-15, `corners ${i}`);
    });
    assert.equal(got.cuts.length, 22);
    sides(got.cuts).forEach((cut, i) => near(cut, sides(cuts)[i], 1e-11, `cut ${i}`));
    near(got.box, box, 1e-11, 'box');
  }
});

test('a net is packed as the shader lays it out', () => {
  const layout = data.BUTTERFLY;
  const bytes = pack(layout, 20);
  // 20 faces of 80 bytes, 22 cuts of 16, and the two counts.
  assert.equal(bytes.byteLength, 20 * 80 + 22 * 16 + 16);
  const floats = new Float32Array(bytes);
  const at = (from, count) => [...floats.slice(from / 4, from / 4 + count)];
  layout.faces.forEach(({ origin, rows, sphere }, i) => {
    near(at(80 * i, 6), [...origin, ...rows.flat()], 1e-6, `face ${i}`);
    sphere.forEach((corner, k) => near(at(80 * i + 32 + 16 * k, 3), corner, 1e-6, `corner ${k}`));
  });
  layout.cuts.forEach((cut, i) => near(at(1600 + 16 * i, 4), cut, 1e-6, `cut ${i}`));
  assert.deepEqual([...new Uint32Array(bytes, 1952, 2)], [layout.faces.length, layout.cuts.length]);
});

// Two discs apart, each a patch of the globe by longitude and latitude from its
// middle: far enough apart on the globe that going from one to the other shows.
const DISCS = [[1, 1, 0], [3.5, 1, 2.5]];
const globe = (x, y, turn) => {
  const [lon, lat] = [(x - 1) * 0.9 + turn, (y - 1) * 0.9];
  return [Math.cos(lat) * Math.sin(lon), Math.sin(lat), Math.cos(lat) * Math.cos(lon)];
};
function shaded(x, y) {
  const [edge, cx, turn] = DISCS.map(([cx, cy, turn]) => [1 - Math.hypot(x - cx, y - cy), cx, turn])
    .sort((a, b) => b[0] - a[0])[0];
  return [...globe(x - cx + 1, y, turn), edge];
}
const inverse = of => async points => {
  const out = new Float64Array(2 * points.length);
  for (let i = 0; i < points.length / 2; i++) out.set(of(points[2 * i], points[2 * i + 1]), 4 * i);
  return out;
};
const BOX = [-0.1, -0.1, 4.7, 2.2];
const map = await bounded(BOX, inverse(shaded));
const apart = (a, b) => Math.hypot(...a.map((v, i) => v - b[i]));

test('a looked up point is the map\'s, and off the map is nothing', () => {
  let on = 0;
  for (let k = 0; k < 20000; k++) {
    const x = BOX[0] + (k * 0.754877666 % 1) * BOX[2], y = BOX[1] + (k * 0.569840296 % 1) * BOX[3];
    const want = shaded(x, y);
    const got = map.rest(x, y);
    // Within a fifth of a node of the border it may go either way.
    if (Math.abs(want[3]) < 0.001) continue;
    assert.equal(got !== null, want[3] > 0, `${x}, ${y}`);
    if (got) {
      on++;
      near(got, want.slice(0, 3), 3e-5, `${x}, ${y}`);
      assert.ok(Math.abs(Math.hypot(...got) - 1) < 1e-12);
    }
  }
  assert.ok(on > 10000);
  for (const [x, y] of [[NaN, 1], [1, NaN], [-1, 1], [5, 1], [1, -0.2], [1, 2.2], [2.25, 1]]) {
    assert.equal(map.rest(x, y), null, `${x}, ${y}`);
  }
});

test('two points are joined only by a way that stays on the map', () => {
  assert.ok(map.joined([0.5, 1], [1.5, 1.2]));
  assert.ok(!map.joined([1.5, 1], [3, 1]));
  assert.ok(!map.joined([1, 1], [1, 2.1]));
  assert.ok(!map.joined([2.25, 1], [1, 1]));
});

test('the keys take hold inside the map, with room', () => {
  const inside = ([x, y], reach) => [[0, 0], [reach, 0], [-reach, 0], [0, reach], [0, -reach]]
    .every(([i, j]) => shaded(x + i, y + j)[3] > -0.001);
  // Where there is room, there.
  assert.deepEqual(map.near(1, 1, 0.3), [1, 1]);
  for (const from of [[2.25, 1], [1, 1.95], [-0.1, -0.1]]) {
    const got = map.near(...from, 0.3);
    assert.ok(inside(got, 0.3), `${got}`);
    assert.ok(Math.hypot(got[0] - from[0], got[1] - from[1]) < 1.6, `${got}`);
  }
  assert.equal(map.near(1, 1, 1.5), null);

  const [at, ahead] = map.stroke([1, 1], [1.2, 1], 0.1);
  near(at, globe(1, 1, 0), 3e-5, 'from');
  near(ahead, globe(1.2, 1, 0), 3e-5, 'to');
  // Past the edge: the same motion, ending where it would have begun.
  const [back, there] = map.stroke([1.8, 1], [2.1, 1], 0.1);
  near(back, globe(1.5, 1, 0), 3e-5, 'from');
  near(there, globe(1.8, 1, 0), 3e-5, 'to');
  assert.deepEqual(map.stroke([1, 1], [1.1, 1], 1.5), [null, null]);
});

test('rows close up where a map changes without limit', async () => {
  // Latitude by the arcsine of the height: infinitely steep at both edges.
  const steep = (x, y) => {
    const lat = Math.asin(Math.max(-1, Math.min(1, y)));
    return [Math.cos(lat) * Math.sin(x), Math.sin(lat), Math.cos(lat) * Math.cos(x), 1 - Math.abs(y)];
  };
  const worst = async bent => {
    const { rest } = await bounded([-1, -1, 2, 2], inverse(steep), bent);
    let off = 0;
    for (let k = 0; k <= 2000; k++) {
      const x = 0.37, y = 1 - k * 2e-6;
      off = Math.max(off, apart(rest(x, y), steep(x, y).slice(0, 3)));
    }
    return off;
  };
  const [even, bent] = [await worst(false), await worst(true)];
  assert.ok(bent < 2e-3 && bent < even / 4, `${even} ${bent}`);
});

test('a view goes by the box of its map', () => {
  const box = [-3, -2, 6, 4];
  assert.deepEqual(home(box), { x: 0, y: 0, zoom: 1 });
  // 6 by 4 in 600 by 600: across is the tighter.
  const s = scale(home(box), 600, 600, box);
  assert.equal(s, 100);
  near(toPlane(home(box), 600, 600, 300 + s, 300 - s, box), [1, 1], 1e-12, 'a pixel');
  const far = clampView({ x: 9, y: -9, zoom: 2 }, 600, 600, box);
  near([far.x, far.y], [1.5, -0.5], 1e-12, 'clamped');
  const zoomed = zoomAt(home(box), 600, 600, 100, 200, 2, box);
  near(toPlane(zoomed, 600, 600, 100, 200, box), toPlane(home(box), 600, 600, 100, 200, box),
    1e-12, 'zoomed about the pointer');
  const moved = pan(zoomed, 600, 600, -10, -20, box);
  near(toPlane(moved, 600, 600, 90, 180, box), toPlane(zoomed, 600, 600, 100, 200, box),
    1e-12, 'panned');
});
