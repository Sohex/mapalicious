// cargo-mutants cannot see the shaders or the page. This breaks them on purpose,
// one way at a time, and requires a parity check to fail for each. It exits
// nonzero if one is missed. Settings as harness.mjs has them.
//
//   node web/tests/breakages.mjs [NAME...]

import { AssertionError } from 'node:assert';
import { rm } from 'node:fs/promises';
import { open, scratch } from './harness.mjs';
import { caller, checks, prepare } from './suite.mjs';

const one = (file, name, from, to) => ({ file, name, from, to });
const map = (name, from, to) => one('map.wgsl', name, from, to);
const picture = (name, from, to) => one('picture.wgsl', name, from, to);

const BREAKAGES = [
  // The inverse.
  map('table index swapped', 'wrapped.yx', 'wrapped.xy'),
  map('table wrap missing', 'p & vec2i(2 * TABLE_N - 1)', 'p'),
  map('table wraps at one face', 'vec2i(2 * TABLE_N - 1)', 'vec2i(TABLE_N - 1)'),
  map('corner weight', '24.0 * s * s', '12.0 * s * s'),
  map('across weight', '(a2 + b2) + 12.0 * p', '(a2 + b2) + 6.0 * p'),
  map('outer weight', '(a + 2.0 * other)', '(a + other)'),
  map('weight arguments swapped', 'across(v, w, u)', 'across(v, u, w)'),
  map('stencil index swapped', 's * STENCIL[3]', 's * STENCIL[4]'),
  map('upper half not turned', 's = -1;', 's = 1;'),
  map('upper half not mirrored', 'g = 1.0 - g;', ''),
  map('halves chosen the wrong way', 'g.x + g.y > 1.0', 'g.x + g.y < 1.0'),
  map('lattice sign', 'point.y - q / 2.0', 'point.y + q / 2.0'),
  map('lattice origin', '(2.0 / SQRT_3) - 1.0', '(2.0 / SQRT_3) + 1.0'),
  map('no cone at the vertices', 'near >= 1.0', 'near >= 0.0'),
  map('cone blend', '(3.0 - 2.0 * near)', '(2.0 - near)'),
  map('cone not drawn in to the vertex', 'tip + out * (', 'tip + ('),
  map('vertex table point', 'vec2i(vertex) * TABLE_N', 'vec2i(vertex)'),
  map('not normalised', 'return normalize(smoothed);', 'return smoothed;'),
  map('rotation transposed, computing', 'view.rotation * inverse(points[i])',
    'inverse(points[i]) * view.rotation'),
  // The picture.
  map('rotation transposed, drawing', 'view.rotation * inverse(point);',
    'inverse(point) * view.rotation;'),
  map('atan2 arguments swapped', 'atan2(east, v.z)', 'atan2(v.z, east)'),
  map('picture upside down', '0.5 - sample.y / 180.0', '0.5 + sample.y / 180.0'),
  map('one sample a pixel', '- 0.5) / SUPERSAMPLE;', '- 0.5) * 0.0;'),
  map('level of detail from longitude', 'let lod = log2(max(texels, 1.0));',
    'let bad = angles(v).x; let lod = log2(max(max(abs(dpdx(bad)), abs(dpdy(bad))) / 360.0 * size.x, 1.0));'),
  map('no levels of detail', 'log2(max(texels, 1.0))', '0.0'),
  map('levels of detail for a whole pixel',
    'sqrt(length(cross(right, down))) / SUPERSAMPLE', 'sqrt(length(cross(right, down)))'),
  map('always filtered', 'textureSampleLevel(picture, smoothly, uv, lod), filtered)',
    'textureSampleLevel(picture, smoothly, uv, lod), 1.0)'),
  map('never filtered', 'textureSampleLevel(picture, smoothly, uv, lod), filtered)',
    'textureSampleLevel(picture, smoothly, uv, lod), 0.0)'),
  map('rows not narrowing to the poles', 'max(cos(radians(sample.y)), 1e-6)', '1.0'),
  // The graticule.
  map('longitude change not wrapped', 'change.x - 360.0 * round(change.x / 360.0)', 'change.x'),
  map('slope across only', 'length(vec2f(across_x.x, across_y.x))', 'abs(across_x.x)'),
  map('line clamp missing', 'min(2.0 * half_width, 1.0)', '1.0'),
  map('line colours out of order', 'colours[i]', 'colours[5 - i]'),
  map('latitude and longitude swapped', 'select(here.y, here.x, meridians)',
    'select(here.x, here.y, meridians)'),
  map('lines not thinned when small', 'sqrt(min(map_width / FULL_LINES, 1.0))', '1.0'),
  map('lines thinned too fast', 'sqrt(min(map_width / FULL_LINES, 1.0))',
    'min(map_width / FULL_LINES, 1.0)'),
  map('pixel ratio ignored', 'SUPERSAMPLE * view.dpr * sqrt', 'SUPERSAMPLE * sqrt'),
  // Beyond the edges.
  map('repeats not faded', 'mix(colour, BACKGROUND, view.dim)', 'colour'),
  map('edge in the wrong place', 'SQRT_3 - point.x', '1.0 - point.x'),
  // The levels of detail.
  picture('halving off by half a texel', 'pixel.xy / size, 0.0', '(pixel.xy + 0.5) / size, 0.0'),
  picture('rows not averaged', 'clamp(size.x / (2.0 * size.y * cos(latitude)), 1.0, size.x)', '1.0'),
  picture('rows averaged by the wrong angle', 'cos(latitude)', 'sin(latitude)'),
  // What feeds the shaders.
  one('renderer.js', 'matrix sent by rows', 'rotation.map(row => row[column])', 'rotation[column]'),
  one('renderer.js', 'longitude does not wrap', "addressModeU: 'repeat', ", ''),
  one('table.js', 'weights not permuted to their corners', 'face[order[k]]', 'face[k]'),
];

const chosen = process.argv.slice(2);
const breakages = chosen.length ? BREAKAGES.filter(b => chosen.includes(b.name)) : BREAKAGES;
const files = await scratch();
const browser = await open({ files, breakages });
if (browser.skip) {
  console.log(`SKIP: ${browser.skip}`);
  await rm(files, { recursive: true, force: true });
  process.exit(0);
}
let missed = 0;
try {
  const list = checks(await prepare(files));
  // Each check, in turn, until one fails; with no breakage, all must pass.
  const firstFailure = async prefix => {
    await browser.page.goto('/web/tests/blank.html');
    const call = caller(browser.page, prefix);
    for (const [name, check] of list) {
      try {
        await check(call, () => {});
      } catch (e) {
        return { name, caught: e instanceof AssertionError, why: e.message };
      }
    }
    return null;
  };
  const sound = await firstFailure('');
  if (sound) throw new Error(`fails unbroken: ${sound.name}: ${sound.why}`);
  for (const [i, breakage] of breakages.entries()) {
    // An error other than a failed check, a shader that does not compile say,
    // shows nothing about the checks.
    const found = await firstFailure(`/broken/${i}`);
    if (!found?.caught) missed++;
    console.log(`${found?.caught ? 'caught' : found ? 'ERROR ' : 'MISSED'}  ${breakage.name}`
      + (found ? `  (${found.caught ? found.name : found.why.slice(0, 200)})` : ''));
  }
  console.log(`${breakages.length - missed} of ${breakages.length} caught`);
} finally {
  await browser.close();
  await rm(files, { recursive: true, force: true });
}
process.exit(missed ? 1 : 0);
