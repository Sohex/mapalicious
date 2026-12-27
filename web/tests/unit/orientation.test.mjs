import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { test } from 'node:test';
import { formatHash, formatOrientation, parseHash, parseOrientation } from '../../orientation.js';

// The same cases the command line's parser is held to.
const cases = JSON.parse(await readFile(new URL('../orientation-cases.json', import.meta.url)));

const near = (got, want, within = 1e-15) => {
  assert.equal(got.length, want.length);
  got.forEach((v, i) => assert.ok(Math.abs(v - want[i]) < within, `${got} is not ${want}`));
};

for (const { name, text, quaternion, error } of cases) {
  test(`orientation file: ${name}`, () => {
    if (error) {
      assert.throws(() => parseOrientation(text), e => e.message.includes(error)
        || assert.fail(`${e.message} does not say ${error}`));
    } else {
      near(parseOrientation(text).quaternion, quaternion);
    }
  });
}

test('what is written is the documented layout, and reads back', () => {
  const text = formatOrientation([1, 0, 0, 0]);
  assert.deepEqual(JSON.parse(text), { version: 1, projection: 'tetra-rect',
    mesh: 'n16-w0.5-smooth', quaternion: [1, 0, 0, 0] });
  assert.ok(text.endsWith('}\n'));
  const back = parseOrientation(formatOrientation([0.5, 0.5, -0.5, 0.5], { cut: 0.1 }));
  assert.deepEqual(back, { quaternion: [0.5, 0.5, -0.5, 0.5], score: { cut: 0.1 } });
});

test('a quaternion goes into the address and comes back', () => {
  assert.equal(formatHash([1, 0, 0, 0]), '#q=1,0,0,0');
  assert.equal(formatHash([0.1234567, -1 / 3, 0, 0]), '#q=0.123457,-0.333333,0,0');
  near(parseHash('#q=0,3,0,4'), [0, 0.6, 0, 0.8]);
  for (const bad of ['', '#', '#q=1,0,0', '#q=1,0,0,0,0', '#q=a,0,0,0', '#q=0,0,0,0',
    '#q=1e999,0,0,0', '#other']) {
    assert.equal(parseHash(bad), null, bad);
  }
});
