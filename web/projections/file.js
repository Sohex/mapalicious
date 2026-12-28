// The orientation file, the same one `mapalicious solve` writes and `render
// --orientation` reads, and the address of a view in another projection than the
// tetrahedral rectangle. The checks and messages follow
// crates/mapalicious-cli/src/orientation_file.rs, and in their order;
// ../tests/orientation-cases.json holds both to them.

import { VERSION, PROJECTIONS, MESH, UNSMOOTHED_MESH } from './format.js';

const TETRA = PROJECTIONS[0];

const isObject = v => typeof v === 'object' && v !== null && !Array.isArray(v);

// A Dymaxion's net as crates/mapalicious/src/projections/dymaxion.rs takes it:
// a tree over the icosahedron's `faces`, joining only faces that share a side.
function readNet(net, faces) {
  const fail = why => new Error(`"net": ${why}`);
  if (!isObject(net)) throw fail('invalid type: expected an object');
  for (const field of ['tree_parent', 'angle']) {
    if (!(field in net)) throw fail(`missing field \`${field}\``);
  }
  const { tree_parent: tree, angle } = net;
  if (!Array.isArray(tree) || !tree.every(Number.isInteger)) {
    throw fail('invalid type: tree_parent must be a list of whole numbers');
  }
  if (typeof angle !== 'number' || !Number.isFinite(angle)) {
    throw fail(`invalid type: ${angle === null ? 'null' : typeof angle}, expected a number`);
  }
  if (tree.length !== faces.length) {
    throw fail(`tree_parent must have 20 entries, one a face, not ${tree.length}`);
  }
  tree.forEach((parent, face) => {
    if (parent === -1) return;
    if (!faces[parent]) {
      throw fail(`face ${face} has the parent ${parent}, which is neither a face, 0 to 19, nor -1`);
    }
    if (faces[face].filter(v => faces[parent].includes(v)).length !== 2) {
      throw fail(`face ${face} cannot be unfolded from face ${parent}: they share no side`);
    }
  });
  const roots = tree.filter(parent => parent === -1).length;
  if (roots !== 1) throw fail(`tree_parent must have exactly one -1, the root, not ${roots}`);
  tree.forEach((_, face) => {
    // A path to the root passes each face at most once.
    let at = face;
    for (let step = 0; step < tree.length && at !== -1; step++) at = tree[at];
    if (at !== -1) {
      throw fail(`tree_parent is no tree: face ${face}'s parents never reach the root`);
    }
  });
  return { tree_parent: tree, angle };
}

// Whether `frame` and `slide` name the wide frame: as `read_frame` in the
// command line's reader.
function isWide(frame, slide) {
  if (frame === null || frame === 'classic') {
    if (slide !== null) throw new Error('a slide is for the wide frame, not the classic one');
    return false;
  }
  if (frame !== 'wide') {
    throw new Error(`frame "${frame}" is not supported, only "classic" and "wide"`);
  }
  if (slide === null) throw new Error('not an orientation file: missing field `slide`');
  if (!(slide >= 0 && slide < 2)) {
    throw new Error(`the slide must be at least 0 and less than 2, not ${slide}`);
  }
  return true;
}

// `rotationOf` normalises four numbers, or gives null for zeros.
export function parseOrientation(text, faces, rotationOf) {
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
  for (const field of ['projection', 'quaternion']) {
    if (!(field in file)) throw new Error(`not an orientation file: missing field \`${field}\``);
  }
  const {
    projection, mesh = null, frame = null, slide = null, quaternion, net = null, score = null,
  } = file;
  if (typeof projection !== 'string' || !(mesh === null || typeof mesh === 'string')
      || !(frame === null || typeof frame === 'string')
      || !(slide === null || typeof slide === 'number')
      || !Array.isArray(quaternion) || !quaternion.every(c => typeof c === 'number')
      || !(score === null || isObject(score))) {
    throw new Error('not an orientation file: a field is of the wrong kind');
  }
  if (!PROJECTIONS.includes(projection)) {
    throw new Error(
      `projection "${projection}" is not supported, only ${PROJECTIONS.join(', ')}`);
  }
  if (projection === TETRA && mesh !== MESH) {
    if (mesh === null) throw new Error('not an orientation file: missing field `mesh`');
    if (mesh === UNSMOOTHED_MESH) {
      throw new Error(`mesh "${mesh}" is the map as it was before it was smoothed: `
        + `solve again to get an orientation for "${MESH}"`);
    }
    throw new Error(`mesh "${mesh}" is not supported, only "${MESH}"`);
  }
  const wide = projection === TETRA && isWide(frame, slide);
  if (quaternion.length !== 4) {
    throw new Error(`the quaternion must be four numbers, w x y z, not ${quaternion.length}`);
  }
  const q = rotationOf(quaternion);
  if (!q) throw new Error('the quaternion is all zeros, which is no rotation');
  // Read through and found good, so that this is all that is wrong with it.
  if (wide) {
    throw new Error('it is for the wide frame of the tetrahedral rectangle, which this page '
      + 'cannot draw yet: draw it with `mapalicious render`');
  }
  return {
    projection,
    quaternion: q,
    net: projection === 'dymaxion' && net !== null ? readNet(net, faces) : null,
    score,
  };
}

export function formatOrientation(projection, quaternion, score = null, net = null) {
  const file = { version: VERSION, projection };
  if (projection === TETRA) file.mesh = MESH;
  file.quaternion = quaternion;
  if (projection === 'dymaxion' && net) file.net = net;
  if (score) file.score = score;
  return `${JSON.stringify(file, null, 2)}\n`;
}

// The net goes as its angle and then each face's parent.
export const formatHash = (projection, q, net = null) =>
  `#p=${projection}&q=${q.map(c => +c.toFixed(6)).join(',')}`
  + (net ? `&net=${[net.angle, ...net.tree_parent]}` : '');

// What an address's hash asks for, or null if it is nothing of the sort.
// `parseQuaternion` reads the older `#q=` form.
export function parseHash(hash, faces, parseQuaternion) {
  const [, projection, q, net] = /^#p=([^&]+)&q=([^&]+)(?:&net=([^&]+))?$/.exec(hash) ?? [];
  const quaternion = q && parseQuaternion(`#q=${q}`);
  if (!quaternion || !PROJECTIONS.includes(projection)) return null;
  if (net === undefined || projection !== 'dymaxion') return { projection, quaternion, net: null };
  const [angle, ...tree] = net.split(',').map(v => (v === '' ? NaN : Number(v)));
  try {
    return { projection, quaternion, net: readNet({ tree_parent: tree, angle }, faces) };
  } catch {
    return null;
  }
}
