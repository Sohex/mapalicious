// Unpacks table.bin into the shader's texture of control points. The file keeps
// the corner weights of one point of each set that symmetry repeats; how it was
// packed is in crates/mapalicious/src/web.rs, which writes it.

import { N, QUANTUM, CORNERS, FACES } from './generated.js';

// The orbits in the file's order: rows of equal smallest integer k.
function rows() {
  return Array.from({ length: Math.floor(N / 3) + 1 }, (_, k) =>
    Array.from({ length: N - 2 * k - Math.ceil((N - k) / 2) + 1 }, (_, x) => {
      const i = Math.ceil((N - k) / 2) + x;
      return [i, N - k - i, k];
    }));
}

// The first two corner weights of each orbit, keyed by its two largest integers.
function weights(bytes) {
  const orbits = rows().flat();
  if (bytes.length !== 4 * orbits.length) throw new Error('table.bin is the wrong size');
  const found = new Map(orbits.map(([i, j]) => [i * 256 + j, [i / N, j / N]]));
  let at = 0;
  for (let part = 0; part < 2; part++) {
    for (const row of rows()) {
      let a = 0, b = 0, c = 0; // the last three values, c the latest
      row.forEach(([i, j], x) => {
        const zigzag = bytes[at] | bytes[at + 2 * orbits.length] << 8;
        at++;
        const guess = x > 2 ? 3 * c - 3 * b + a : x > 1 ? 2 * c - b : c;
        const value = guess + ((zigzag >>> 1) ^ -(zigzag & 1));
        [a, b, c] = [b, c, value];
        found.get(i * 256 + j)[part] += value * QUANTUM;
      });
    }
  }
  return found;
}

// The points over one period of the lattice, two faces each way, as RGBA floats:
// texel (column b, row a) is table point (a, b).
export function unpackTable(bytes) {
  const found = weights(bytes);
  const size = 2 * N;
  const texels = new Float32Array(4 * size * size);
  for (const [i, j, step, ...face] of FACES) {
    for (let u = 0; u <= N; u++) {
      for (let v = 0; v <= N - u; v++) {
        const ijk = [N - u - v, u, v];
        // Sorting the integers says which corner takes which weight.
        const order = [0, 1, 2].sort((x, y) => ijk[y] - ijk[x]);
        const [first, second] = found.get(ijk[order[0]] * 256 + ijk[order[1]]);
        const weight = [first, second, 1 - first - second];
        const point = [0, 1, 2].map(axis =>
          weight.reduce((sum, w, k) => sum + w * CORNERS[face[order[k]]][axis], 0));
        const length = Math.hypot(...point);
        const a = (i * N + step * u + size) % size;
        const b = (j * N + step * v + size) % size;
        texels.set(point.map(c => c / length), 4 * (a * size + b));
      }
    }
  }
  return texels;
}
