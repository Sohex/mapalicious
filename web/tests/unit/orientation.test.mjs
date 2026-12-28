import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { formatHash, parseHash, rotationOf } from '../../geometry.js';
import * as file from '../../projections/file.js';
import { PROJECTIONS } from '../../projections/format.js';
import { FACES, STANDARD } from '../../projections/generated.js';

// The same cases the command line's parser is held to.
const cases = JSON.parse(await readFile(new URL('../orientation-cases.json', import.meta.url)));
const parse = text => file.parseOrientation(text, FACES, rotationOf);
const parseProjected = hash => file.parseHash(hash, FACES, parseHash);

const near = (got, want, within = 1e-15) => {
  assert.equal(got.length, want.length);
  got.forEach((v, i) => assert.ok(Math.abs(v - want[i]) < within, `${got} is not ${want}`));
};

for (const each of cases) {
  const { name, text, quaternion, projection = 'tetra-rect', net, slide = null, error } = each;
  test(`orientation file: ${name}`, () => {
    if (error) {
      assert.throws(() => parse(text), e => e.message.includes(error)
        || assert.fail(`${e.message} does not say ${error}`));
    } else {
      const got = parse(text);
      near(got.quaternion, quaternion);
      assert.equal(got.projection, projection);
      assert.deepEqual(got.net, net ?? null);
      assert.equal(got.slide, slide);
    }
  });
}

test('what is written is the documented layout, and reads back', () => {
  const text = file.formatOrientation('tetra-rect', [1, 0, 0, 0]);
  assert.deepEqual(JSON.parse(text), { version: 1, projection: 'tetra-rect',
    mesh: 'n16-w0.5-smooth', quaternion: [1, 0, 0, 0] });
  assert.ok(text.endsWith('}\n'));
  const q = [0.5, 0.5, -0.5, 0.5];
  for (const projection of PROJECTIONS) {
    const net = projection === 'dymaxion' ? STANDARD : null;
    const written = file.formatOrientation(projection, q, { cut: 0.1 }, net);
    assert.deepEqual(parse(written),
      { projection, quaternion: q, net, score: { cut: 0.1 }, slide: null });
    const keys = ['version', 'projection', projection === 'tetra-rect' && 'mesh', 'quaternion',
      net && 'net', 'score'].filter(Boolean);
    assert.deepEqual(Object.keys(JSON.parse(written)), keys);
  }
  // A wide frame's file is laid out as the command line writes it, and no other
  // projection has a frame to write.
  const wide = file.formatOrientation('tetra-rect', q, null, null, 0.3125);
  assert.deepEqual(Object.keys(JSON.parse(wide)),
    ['version', 'projection', 'mesh', 'frame', 'slide', 'quaternion']);
  assert.deepEqual([JSON.parse(wide).frame, parse(wide).slide], ['wide', 0.3125]);
  // A slide of nothing is still the wide frame.
  assert.equal(parse(file.formatOrientation('tetra-rect', q, null, null, 0)).slide, 0);
  assert.ok(!/frame|slide/.test(file.formatOrientation('lambert', q, null, null, 0.5)));
  // Only the Dymaxion has a net.
  assert.ok(!file.formatOrientation('butterfly', q, null, STANDARD).includes('net'));
  assert.ok(!file.formatOrientation('dymaxion', q).includes('net'));
});

test('a quaternion goes into the address and comes back', () => {
  assert.equal(formatHash([1, 0, 0, 0]), '#q=1,0,0,0');
  assert.equal(formatHash([0.1234567, -1 / 3, 0, 0]), '#q=0.123457,-0.333333,0,0');
  near(parseHash('#q=0,3,0,4'), [0, 0.6, 0, 0.8]);
  for (const bad of ['', '#', '#q=1,0,0', '#q=1,0,0,0,0', '#q=a,0,0,0', '#q=0,0,0,0',
    '#q=1e999,0,0,0', '#other', '#p=lambert&q=1,0,0,0']) {
    assert.equal(parseHash(bad), null, bad);
  }
});

test('the address carries the projection, and the Dymaxion its net', () => {
  assert.equal(file.formatHash('winkel-tripel', [1, 0, 0, 0]), '#p=winkel-tripel&q=1,0,0,0');
  const net = { tree_parent: STANDARD.tree_parent, angle: -0.1234567890123 };
  const hash = file.formatHash('dymaxion', [0, 0.6, 0, 0.8], net);
  assert.equal(hash, `#p=dymaxion&q=0,0.6,0,0.8&net=-0.1234567890123,${net.tree_parent}`);
  const got = parseProjected(hash);
  near(got.quaternion, [0, 0.6, 0, 0.8]);
  assert.deepEqual([got.projection, got.net], ['dymaxion', net]);
  for (const projection of PROJECTIONS) {
    assert.deepEqual(parseProjected(file.formatHash(projection, [1, 0, 0, 0])),
      { projection, quaternion: [1, 0, 0, 0], net: null, slide: null });
  }
  // The tetrahedral rectangle's wide frame, which the others have not.
  for (const slide of [0, 0.3125, 1.999]) {
    assert.equal(parseProjected(`#p=tetra-rect&q=1,0,0,0&slide=${slide}`).slide, slide);
  }
  assert.equal(parseProjected('#p=lambert&q=1,0,0,0&slide=0.5').slide, null);
  for (const slide of ['2', '-0.5', 'x', 'NaN', '']) {
    assert.equal(parseProjected(`#p=tetra-rect&q=1,0,0,0&slide=${slide}`), null, slide);
  }
  // A net means nothing to the others.
  assert.equal(parseProjected('#p=lambert&q=1,0,0,0&net=1').net, null);
  const tree = STANDARD.tree_parent;
  for (const bad of ['', '#q=1,0,0,0', '#p=lambert', '#p=mollweide&q=1,0,0,0',
    '#p=lambert&q=1,0,0', '#p=lambert&q=0,0,0,0', '#p=dymaxion&q=1,0,0,0&net=1,2',
    `#p=dymaxion&q=1,0,0,0&net=,${tree}`, `#p=dymaxion&q=1,0,0,0&net=x,${tree}`,
    `#p=dymaxion&q=1,0,0,0&net=1,${tree.map(() => -1)}`]) {
    assert.equal(parseProjected(bad), null, bad);
  }
});
