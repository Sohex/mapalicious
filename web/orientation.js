// The orientation file, the same one `mapalicious solve` writes and `render
// --orientation` reads, and the quaternion in the page's address. The checks and
// messages follow crates/mapalicious-cli/src/orientation_file.rs, and
// tests/orientation-cases.json holds both to them.

import { VERSION, PROJECTION, MESH, UNSMOOTHED_MESH } from './format.js';
import { normalise } from './geometry.js';

const isObject = v => typeof v === 'object' && v !== null && !Array.isArray(v);

function rotation(numbers) {
  const largest = Math.max(...numbers.map(Math.abs));
  if (largest === 0) return null;
  // Dividing first keeps the squares from overflowing.
  return normalise(numbers.map(c => c / largest));
}

export function parseOrientation(text) {
  let file;
  try {
    file = JSON.parse(text.replace(/^\ufeff/, ''), (_, v) => {
      if (typeof v === 'number' && !Number.isFinite(v)) throw new Error('a number is out of range');
      return v;
    });
  } catch (e) {
    throw new Error(`not JSON: ${e.message}`);
  }
  if (!isObject(file) || !('version' in file)) {
    throw new Error('not an orientation file: it has no "version"');
  }
  if (file.version !== VERSION) {
    throw new Error(`version ${JSON.stringify(file.version)} is not supported, only version ${VERSION}`);
  }
  for (const field of ['projection', 'mesh', 'quaternion']) {
    if (!(field in file)) throw new Error(`not an orientation file: missing field \`${field}\``);
  }
  const { projection, mesh, quaternion, score = null } = file;
  if (typeof projection !== 'string' || typeof mesh !== 'string' || !Array.isArray(quaternion)
      || !quaternion.every(c => typeof c === 'number') || !(score === null || isObject(score))) {
    throw new Error('not an orientation file: a field is of the wrong kind');
  }
  if (projection !== PROJECTION) {
    throw new Error(`projection "${projection}" is not supported, only "${PROJECTION}"`);
  }
  if (mesh === UNSMOOTHED_MESH) {
    throw new Error(`mesh "${mesh}" is the map as it was before it was smoothed: `
      + `solve again to get an orientation for "${MESH}"`);
  }
  if (mesh !== MESH) throw new Error(`mesh "${mesh}" is not supported, only "${MESH}"`);
  if (quaternion.length !== 4) {
    throw new Error(`the quaternion must be four numbers, w x y z, not ${quaternion.length}`);
  }
  const q = rotation(quaternion);
  if (!q) throw new Error('the quaternion is all zeros, which is no rotation');
  return { quaternion: q, score };
}

export function formatOrientation(quaternion, score = null) {
  const file = { version: VERSION, projection: PROJECTION, mesh: MESH, quaternion };
  if (score) file.score = score;
  return `${JSON.stringify(file, null, 2)}\n`;
}

export const formatHash = q => `#q=${q.map(c => +c.toFixed(6)).join(',')}`;

// The rotation in an address's hash, or null if it has none.
export function parseHash(hash) {
  const parts = /^#q=([^,]+),([^,]+),([^,]+),([^,]+)$/.exec(hash)?.slice(1).map(Number);
  return parts?.every(Number.isFinite) ? rotation(parts) : null;
}
