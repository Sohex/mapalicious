// Rotations, the view of the plane and the drag, as plain functions.
//
// Quaternions are [w, x, y, z] and act actively. Plane coordinates have y up and
// screen coordinates y down. A map's box is [left, bottom, width, height]; TETRA's
// plane repeats beyond it.

import { WIDTH } from './generated.js';

export const MAX_ZOOM = 64;

export const IDENTITY = [1, 0, 0, 0];

export function normalise(v) {
  const length = Math.hypot(...v);
  return v.map(c => c / length);
}

const dot = (a, b) => a[0] * b[0] + a[1] * b[1] + a[2] * b[2];

const cross = (a, b) =>
  [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];

// The rotation `second` after `first`: the product second * first.
export function compose(first, second) {
  const [a, ...u] = second, [b, ...v] = first;
  const c = cross(u, v);
  return normalise([a * b - dot(u, v), ...u.map((x, i) => a * v[i] + b * x + c[i])]);
}

export function axisAngle(axis, radians) {
  const s = Math.sin(radians / 2);
  return [Math.cos(radians / 2), ...normalise(axis).map(c => c * s)];
}

export function rotate([w, ...u], v) {
  const t = cross(u, v).map(c => 2 * c);
  const s = cross(u, t);
  return v.map((c, i) => c + w * t[i] + s[i]);
}

// The smallest rotation taking unit vector `from` to unit vector `to`.
export function between(from, to) {
  const w = 1 + dot(from, to);
  // Opposite vectors: half a turn about any axis square to them.
  if (w < 1e-12) {
    const spare = Math.abs(from[0]) < 0.9 ? [1, 0, 0] : [0, 1, 0];
    return [0, ...normalise(cross(from, spare))];
  }
  return normalise([w, ...cross(from, to)]);
}

// The rotation that puts the point of the globe `grabbed` where the rest
// position shows `rest`, turning no further than it has to from `q`.
export function drag(q, grabbed, rest) {
  return compose(q, between(rotate(q, rest), grabbed));
}

export const TETRA = [0, 0, WIDTH, 1];

// A view is { zoom, x, y }: the plane point at the middle of the canvas, and the
// magnification over the zoom at which the whole map just fits.
export const home = ([x0, y0, w, h]) => ({ zoom: 1, x: x0 + w / 2, y: y0 + h / 2 });

export const HOME = home(TETRA);

// Pixels to a plane unit.
export const scale = (view, width, height, box = TETRA) =>
  view.zoom * Math.min(width / box[2], height / box[3]);

export function toPlane(view, width, height, px, py, box) {
  const s = scale(view, width, height, box);
  return [view.x + (px - width / 2) / s, view.y - (py - height / 2) / s];
}

// Keeps the view on the map: it may show beyond an edge only where the map is
// narrower than the canvas, and then it is centred.
export function clampView({ zoom, x, y }, width, height, box = TETRA) {
  zoom = Math.min(Math.max(zoom, 1), MAX_ZOOM);
  const s = scale({ zoom }, width, height, box);
  const within = (centre, size, low, extent) => {
    const half = size / s / 2;
    return low + (2 * half >= extent
      ? extent / 2 : Math.min(Math.max(centre - low, half), extent - half));
  };
  return { zoom, x: within(x, width, box[0], box[2]), y: within(y, height, box[1], box[3]) };
}

// Zooms by `factor` keeping what is under pixel (px, py) there, as far as the
// limits and the edges of the map allow.
export function zoomAt(view, width, height, px, py, factor, box) {
  const [x, y] = toPlane(view, width, height, px, py, box);
  const zoom = Math.min(Math.max(view.zoom * factor, 1), MAX_ZOOM);
  const s = scale({ zoom }, width, height, box);
  return clampView(
    { zoom, x: x - (px - width / 2) / s, y: y + (py - height / 2) / s }, width, height, box);
}

// Moves the map with the pointer by (dx, dy) pixels.
export function pan(view, width, height, dx, dy, box) {
  const s = scale(view, width, height, box);
  return clampView(
    { zoom: view.zoom, x: view.x - dx / s, y: view.y + dy / s }, width, height, box);
}

// The rest vectors at the nodes of a grid over one period of the plane, which is
// what dragging looks points up in. The GPU works them out, with the shader that
// draws, so there is no second copy of the projection here.
export const GRID = { columns: 512, rows: 592, width: WIDTH, height: 2 };

export function gridPoints({ columns, rows, width, height } = GRID) {
  const points = new Float32Array(2 * (columns + 1) * (rows + 1));
  for (let row = 0, at = 0; row <= rows; row++) {
    for (let column = 0; column <= columns; column++) {
      points[at++] = column / columns * width;
      points[at++] = row / rows * height;
    }
  }
  return points;
}

// Where plane point (x, y) is in the grid's period: the plane repeats every
// (WIDTH, 1) and every (0, 2).
export function fold(x, y) {
  const turns = Math.floor(x / WIDTH);
  const up = (y - turns) % 2;
  return [x - turns * WIDTH, up < 0 ? up + 2 : up];
}

// The rest vector at a plane point, from vectors at the grid's nodes, four
// numbers to each.
export function lookup(vectors, x, y, { columns, rows, width, height } = GRID) {
  const [fx, fy] = fold(x, y);
  const u = fx / width * columns, v = fy / height * rows;
  const i = Math.min(Math.floor(u), columns - 1), j = Math.min(Math.floor(v), rows - 1);
  const at = (i, j, axis) => vectors[4 * (j * (columns + 1) + i) + axis];
  const mix = (a, b, t) => a + (b - a) * t;
  return normalise([0, 1, 2].map(axis => mix(
    mix(at(i, j, axis), at(i + 1, j, axis), u - i),
    mix(at(i, j + 1, axis), at(i + 1, j + 1, axis), u - i),
    v - j)));
}

// The rotation's matrix, by rows.
export function matrix(q) {
  const columns = [[1, 0, 0], [0, 1, 0], [0, 0, 1]].map(axis => rotate(q, axis));
  return [0, 1, 2].map(row => columns.map(column => column[row]));
}

// From a quaternion of any length, or null from zeros.
export function rotationOf(numbers) {
  const largest = Math.max(...numbers.map(Math.abs));
  if (largest === 0) return null;
  // Dividing first keeps the squares from overflowing.
  return normalise(numbers.map(c => c / largest));
}

export const formatHash = q => `#q=${q.map(c => +c.toFixed(6)).join(',')}`;

// The rotation in an address's hash, or null if it has none.
export function parseHash(hash) {
  const parts = /^#q=([^,]+),([^,]+),([^,]+),([^,]+)$/.exec(hash)?.slice(1).map(Number);
  return parts?.every(Number.isFinite) ? rotationOf(parts) : null;
}
