import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { CORNERS, N, WIDTH } from '../../generated.js';
import { unpackTable } from '../../table.js';
import { parseNpy } from '../npy.js';

const file = async path => {
  const bytes = await readFile(new URL(path, import.meta.url));
  return bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength);
};
const table = unpackTable(new Uint8Array(await file('../../table.bin')));
const side = 2 * N;
const at = (a, b) => {
  const wrap = c => ((c % side) + side) % side;
  const i = 4 * (wrap(a) * side + wrap(b));
  return [table[i], table[i + 1], table[i + 2]];
};
const near = (got, want, within = 1e-7) => assert.ok(
  Math.hypot(...got.map((v, i) => v - want[i])) < within, `${got} is not ${want}`);
const unit = v => v.map(c => c / Math.hypot(...v));

test('every control point is a unit vector', () => {
  assert.equal(table.length, 4 * side * side);
  for (let a = 0; a < side; a++) {
    for (let b = 0; b < side; b++) assert.ok(Math.abs(Math.hypot(...at(a, b)) - 1) < 1e-6);
  }
});

// The map is exact at the tetrahedron's vertices, and the fixtures' `pinch`
// points are those on the rectangle's sides.
test('the control points at the vertices are where the Python puts them', async () => {
  const points = parseNpy(await file('../../../fixtures/points/tetra-rect_points.npy'));
  const vectors = parseNpy(await file('../../../fixtures/points/tetra-rect_vectors.npy'));
  const classes = parseNpy(await file('../../../fixtures/points/tetra-rect_class.npy'));
  const manifest = JSON.parse(await readFile(
    new URL('../../../fixtures/points/manifest.json', import.meta.url)));
  const names = manifest['tetra-rect'].classes;
  let found = 0;
  classes.data.forEach((kind, i) => {
    if (names[kind] !== 'pinch') return;
    found++;
    const [x, y] = [points.data[2 * i], points.data[2 * i + 1]];
    const q = 2 * x / WIDTH - 1, p = y - q / 2;
    near(at(Math.round(p * N), Math.round(q * N)), [...vectors.data.slice(3 * i, 3 * i + 3)]);
  });
  assert.ok(found >= 4, `${found}`);
});

test('corners, edge midpoints and the half turn fall where symmetry says', () => {
  const corners = CORNERS.map(unit);
  const vertices = [[0, 0], [1, 0], [0, 1], [1, 1]].map(([i, j]) => at(i * N, j * N));
  // The four parities are the four corners, each once.
  const which = vertices.map(v => corners.findIndex(c => Math.hypot(...v.map((x, i) => x - c[i])) < 1e-6));
  assert.deepEqual([...which].sort(), [0, 1, 2, 3]);
  // Half way along an edge is half way between its corners.
  near(at(N / 2, 0), unit(vertices[0].map((v, i) => v + vertices[1][i])), 1e-5);
  near(at(0, N / 2), unit(vertices[0].map((v, i) => v + vertices[2][i])), 1e-5);
  for (const [a, b] of [[1, 2], [17, 100], [200, 3], [128, 129]]) near(at(-a, -b), at(a, b));
});

test('a file of the wrong length is refused', () => {
  assert.throws(() => unpackTable(new Uint8Array(5719)), /wrong size/);
});
