import assert from 'node:assert/strict';
import { test } from 'node:test';
import * as g from '../../geometry.js';
import { wideFrame } from '../../projections/frame.js';

const W = Math.sqrt(3);
const near = (got, want, within = 1e-12) => {
  assert.equal(got.length, want.length);
  got.forEach((v, i) => assert.ok(Math.abs(v - want[i]) < within, `${got} is not ${want}`));
};
const unit = v => v.map(c => c / Math.hypot(...v));
// Half the angle of a rotation, from its quaternion's first number.
const halfAngle = w => Math.acos(Math.min(1, Math.abs(w)));
const X = [1, 0, 0], Y = [0, 1, 0], Z = [0, 0, 1];

test('rotations turn as the right hand does, and compose first then second', () => {
  const quarterY = g.axisAngle(Y, Math.PI / 2), quarterX = g.axisAngle(X, Math.PI / 2);
  near(g.rotate(quarterY, Z), X);
  near(g.rotate(quarterX, Y), Z);
  // Y to Z by the first, and Z to X by the second.
  near(g.rotate(g.compose(quarterX, quarterY), Y), X);
  near(g.rotate(g.compose(quarterY, quarterX), Y), Z);
  near(g.matrix(quarterY).flat(), [0, 0, 1, 0, 1, 0, -1, 0, 0]);
  near(g.axisAngle([0, 5, 0], Math.PI / 2), quarterY);
});

test('between takes one vector to another the shortest way', () => {
  for (const [a, b] of [[X, Y], [unit([1, 2, 3]), unit([-3, 1, 0.5])], [Z, Z]]) {
    const q = g.between(a, b);
    near(g.rotate(q, a), b);
    // Its angle is that between the two.
    const dot = a.reduce((s, v, i) => s + v * b[i], 0);
    assert.ok(Math.abs(2 * halfAngle(q[0]) - Math.acos(Math.min(1, dot))) < 1e-7);
  }
  for (const a of [X, Y, Z, unit([1, -1, 0.2])]) {
    const q = g.between(a, a.map(c => -c));
    near(g.rotate(q, a), a.map(c => -c));
    assert.ok(Math.abs(q[0]) < 1e-12);
  }
});

test('a drag puts the grabbed point under the cursor, turning no further than it must', () => {
  const start = g.axisAngle([1, 2, -1], 0.7);
  const rest0 = unit([0.3, 0.1, 0.9]), rest1 = unit([-0.5, 0.6, 0.4]);
  const grabbed = g.rotate(start, rest0);
  const q = g.drag(start, grabbed, rest1);
  near(g.rotate(q, rest1), grabbed);
  const was = g.rotate(start, rest1);
  const turned = g.compose([start[0], ...start.slice(1).map(c => -c)], q);
  const least = Math.acos(was.reduce((s, v, i) => s + v * grabbed[i], 0));
  assert.ok(Math.abs(2 * halfAngle(turned[0]) - least) < 1e-7, `${2 * halfAngle(turned[0])} ${least}`);
  // Dragging nowhere turns nothing.
  near(g.drag(start, grabbed, rest0), start);
});

test('at home the whole map fits, in the middle, with y up', () => {
  // A canvas wider than the map is limited by its height, a taller one by width.
  assert.equal(g.scale(g.HOME, 1000, 100), 100);
  assert.equal(g.scale(g.HOME, 100, 1000), 100 / W);
  near(g.toPlane(g.HOME, 800, 600, 400, 300), [W / 2, 0.5]);
  near(g.toPlane(g.HOME, W * 100, 100, 0, 0), [0, 1]);
  near(g.toPlane(g.HOME, W * 100, 100, W * 100, 100), [W, 0]);
});

test('zooming keeps the point under the cursor, within the limits', () => {
  const [width, height] = [1000, 500];
  for (const [px, py] of [[500, 250], [320, 140], [700, 400]]) {
    const before = g.toPlane(g.HOME, width, height, px, py);
    const view = g.zoomAt(g.HOME, width, height, px, py, 4);
    assert.equal(view.zoom, 4);
    near(g.toPlane(view, width, height, px, py), before);
  }
  assert.equal(g.zoomAt(g.HOME, width, height, 1, 1, 0.5).zoom, 1);
  near(Object.values(g.zoomAt(g.HOME, width, height, 1, 1, 0.5)), Object.values(g.HOME));
  assert.equal(g.zoomAt(g.HOME, width, height, 1, 1, 1e9).zoom, g.MAX_ZOOM);
  assert.equal(g.MAX_ZOOM, 64);
});

test('the view does not leave the map, and is centred where the map is narrower', () => {
  const [width, height] = [800, 800];
  // At zoom 4 the scale is 4 * 800 / sqrt(3), so half the view is sqrt(3) / 8.
  const half = W / 8;
  near(Object.values(g.clampView({ zoom: 4, x: -5, y: 9 }, width, height)), [4, half, 1 - half]);
  near(Object.values(g.clampView({ zoom: 4, x: 9, y: -5 }, width, height)), [4, W - half, half]);
  // At zoom 1.5 the view is taller than the map.
  near(Object.values(g.clampView({ zoom: 1.5, x: 0, y: 9 }, width, height)), [1.5, W / 3, 0.5]);
  near(Object.values(g.clampView({ zoom: 0.1, x: 0, y: 0 }, width, height)), [1, W / 2, 0.5]);
});

test('panning moves the map with the pointer', () => {
  const view = g.clampView({ zoom: 4, x: W / 2, y: 0.5 }, 800, 800);
  const s = 4 * 800 / W;
  near(Object.values(g.pan(view, 800, 800, 100, 50)), [4, W / 2 - 100 / s, 0.5 + 50 / s]);
});

test('folding keeps to one period of the plane', () => {
  for (const [x, y] of [[0.3, 0.4], [1.5, 1.7], [0, 0]]) {
    for (const [m, n] of [[1, 0], [-1, 0], [0, 1], [3, -2], [-4, 5]]) {
      // The plane repeats every (sqrt(3), 1) and every (0, 2).
      near(g.fold(x + m * W, y + m + 2 * n), [x, y]);
    }
  }
});

test('the grid runs row by row over a period', () => {
  const grid = { columns: 2, rows: 4, width: 6, height: 2 };
  const points = g.gridPoints(grid);
  assert.equal(points.length, 2 * 3 * 5);
  near([...points.slice(0, 8)], [0, 0, 3, 0, 6, 0, 0, 0.5]);
  assert.deepEqual([g.GRID.columns, g.GRID.rows, g.GRID.width, g.GRID.height], [512, 592, W, 2]);
});

test('a lookup is bilinear between the nodes', () => {
  const grid = { columns: 4, rows: 6, width: W, height: 2 };
  // A field that bilinear interpolation gets exactly, then normalised.
  const field = (x, y) => [1 + x, 2 + y, 3 + x * y];
  const points = g.gridPoints(grid);
  const vectors = new Float64Array(2 * points.length);
  for (let i = 0; i < points.length / 2; i++) {
    vectors.set(field(points[2 * i], points[2 * i + 1]), 4 * i);
  }
  for (const [x, y] of [[0, 0], [0.1, 0.2], [1.3, 1.9], [W - 1e-9, 1 - 1e-9], [0.9, 0.5]]) {
    near(g.lookup(vectors, x, y, grid), unit(field(x, y)), 1e-6);
    near(g.lookup(vectors, x + 2 * W, y, grid), unit(field(x, y)), 1e-6);
  }
});

test('the wide frame lies in the plane at 30 degrees, from the middle of the bottom side', () => {
  near(wideFrame(0, g).box, [0, 0, 2, W / 2]);
  // Its corner, at no slide, is the lattice point the classic frame has there.
  near(wideFrame(0, g).classic(0, 0), [W / 2, 0]);
  // One across and one up, turned a twelfth of a turn anticlockwise.
  near(wideFrame(0, g).classic(1, 0), [W, 0.5]);
  near(wideFrame(0, g).classic(0, 1), [W / 2 - 0.5, W / 2]);
  // A slide is a step across.
  near(wideFrame(0.75, g).classic(0.25, 0.5), wideFrame(0, g).classic(1, 0.5));
  assert.equal(wideFrame(0.3125, g).hash([0.5, -0.5, 0.5, -0.5]),
    '#p=tetra-rect&q=0.5,-0.5,0.5,-0.5&slide=0.3125');
});
