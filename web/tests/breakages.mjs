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
const score = (name, from, to) => one('ondemand/score.wgsl', name, from, to);
const map = (name, from, to) => one('map.wgsl', name, from, to);
const picture = (name, from, to) => one('picture.wgsl', name, from, to);
const projected = file => (name, from, to) => one(`projections/${file}`, name, from, to);
const bounded = projected('bounded.wgsl');
const equalEarth = projected('equal-earth.wgsl');
const lambert = projected('lambert.wgsl');
const winkel = projected('winkel.wgsl');
const net = projected('net.wgsl');
const tint = (name, from, to) => one('ondemand/overlay.wgsl', name, from, to);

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
  map('rotation transposed, computing', 'view.rotation * at.xyz, at.w',
    'at.xyz * view.rotation, at.w'),
  // The picture.
  map('rotation transposed, drawing', 'let v = view.rotation * at.xyz;',
    'let v = at.xyz * view.rotation;'),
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
  map('edge in the wrong place', 'vec2f(SQRT_3, 1.0)', 'vec2f(1.0, 1.0)'),
  // The wide frame.
  map('wide frame drawn as the classic', 'if (view.slide >= 0.0) {', 'if (false) {'),
  map('slide backwards', 'point.x + view.slide', 'point.x - view.slide'),
  map('wide rows mirrored', 'view.slide - p / 2.0', 'view.slide + p / 2.0'),
  map('wide coordinates swapped', 'pq = vec2f(p, point.x + view.slide - p / 2.0);',
    'pq = vec2f(point.x + view.slide - p / 2.0, p);'),
  map('wide frame as high as the classic', 'vec2f(2.0, SQRT_3 / 2.0)', 'vec2f(2.0, 1.0)'),
  map('wide frame as narrow as the classic', 'vec2f(2.0, SQRT_3 / 2.0)',
    'vec2f(SQRT_3, SQRT_3 / 2.0)'),
  map('lines of the wide frame by the classic width', 'select(MAP_WIDTH, 2.0, view.slide >= 0.0)',
    'MAP_WIDTH'),
  one('renderer.js', 'no slide sent', 'slide ?? -1', '-1'),
  one('projections/frame.js', 'looked up in the classic frame', 'return [(q + 1) * width / 2, p + q / 2];',
    'return [x, y];'),
  // A map with a border.
  bounded('drawn beyond the border', 'edge < 0.0', 'edge < -1e9'),
  bounded('no outline', 'edge < a_step(rise)', 'false'),
  bounded('outline too wide', 'return 0.5 * view.dpr', 'return view.dpr'),
  bounded('grid lines run into the border', '2.0 * CLEARANCE * a_step(rise)', '0.0'),
  // The other inverses.
  equalEarth('one step of Newton', 'i < EE_STEPS', 'i < 1u'),
  equalEarth('wrong derivative', '7.0 * EE_A.z', '5.0 * EE_A.z'),
  equalEarth('no pole lines', 'min(EE_TOP - abs(point.y),', 'min(1e3,'),
  lambert('discs swapped', 'frames[u32(right)]', 'frames[1u - u32(right)]'),
  lambert('height on the disc', '1.0 - r2 / 2.0', '1.0 - r2 / 4.0'),
  lambert('discs too large', 'LAMBERT_RADIUS - sqrt(r2)', 'LAMBERT_RADIUS + 0.1 - sqrt(r2)'),
  one('projections/start.js', 'polar plate in the other\'s frames',
    'FRAMES = LAMBERT_POLAR', 'FRAMES = LAMBERT'),
  winkel('one step of Newton, Winkel', 'i < WINKEL_STEPS', 'i < 1u'),
  winkel('derivative by longitude halved', 'cos_lat * sin_half / 2.0;', 'cos_lat * sin_half / 4.0;'),
  winkel('no arc over its sine', 'ratio = a / sin_a;', 'ratio = 1.0;'),
  winkel('no end at the antimeridian', 'PI - abs(lon)', '4.0 - abs(lon)'),
  net('first face only', 'low > most', 'i == 0u'),
  net('third weight', '1.0 - w.x - w.y', 'w.x - w.y'),
  net('rows of the face swapped', 'dot(net.faces[i].row0, p), dot(net.faces[i].row1, p)',
    'dot(net.faces[i].row1, p), dot(net.faces[i].row0, p)'),
  net('cracks along folds', 'most >= -NET_EDGE', 'most >= 1e-7'),
  net('overrun at cuts', 'most >= -NET_EDGE', 'most >= -0.01'),
  net('no distance to the cuts', 'min(far, length(past - h * along))', 'min(far, 1.0)'),
  net('cuts taken as whole lines', 'clamp(dot(past, along) / dot(along, along), 0.0, 1.0)',
    'dot(past, along) / dot(along, along)'),
  net('on the sphere without normalising', 'let v = normalize(', 'let v = 1.001 * ('),
  one('projections/net.js', 'net turned the wrong way', 'sin * x + cos * y', 'cos * y - sin * x'),
  one('projections/net.js', 'cuts packed short', 'cutsAt + 4 * i', 'cutsAt + 2 * i'),
  one('projections/lookup.js', 'looked up without slopes',
    'c + across[k] * (u - ci) + along[k] * (v - cj)', 'c'),
  // The land tint.
  tint('tint over what is off the map', 'colour.a * shows / (4.0 * 255.0)', 'colour.a'),
  tint('tint covers the outline and has a hard edge', 'let edge = at.w + dot(offset, rise);',
    'let edge = select(-1.0, 1e3, at.w >= 0.0);'),
  tint('tint not faded on the repeats',
    'framed(trimmed(vec3f(255.0), edge, rise), point).x\n      - framed(trimmed(vec3f(0.0), edge, rise), point).x',
    'trimmed(vec3f(255.0), edge, rise).x - trimmed(vec3f(0.0), edge, rise).x'),
  tint('coast drawn against what is off the map', 'dot(change, both)', '(change.x + change.y)'),
  tint('no coast', 'dot(change, both) * view.dpr', '-1.0'),
  tint('tint not turned with the globe', 'angles(view.rotation * at.xyz)', 'angles(at.xyz)'),
  tint('mask upside down in the tint', '0.5 - here.y / 180.0', '0.5 + here.y / 180.0'),
  tint('land and sea tints swapped', 'select(SEA_TINT, LAND_TINT,', 'select(LAND_TINT, SEA_TINT,'),
  tint('tint not premultiplied', 'colour.rgb * alpha', 'colour.rgb'),
  one('ondemand/overlay.js', 'tint blended by its own colour alone',
    "dstFactor: 'one-minus-src-alpha'", "dstFactor: 'zero'"),
  one('renderer.js', 'every map drawn over with the first\'s shader', '({ ...kind, uniform })',
    '({ ...tetra, uniform })'),
  // The levels of detail.
  picture('halving off by half a texel', 'pixel.xy / size, 0.0', '(pixel.xy + 0.5) / size, 0.0'),
  picture('rows not averaged', 'clamp(size.x / (2.0 * size.y * cos(latitude)), 1.0, size.x)', '1.0'),
  picture('rows averaged by the wrong angle', 'cos(latitude)', 'sin(latitude)'),
  // What feeds the shaders.
  one('renderer.js', 'matrix sent by rows', 'rotation.map(row => row[column])', 'rotation[column]'),
  one('renderer.js', 'longitude does not wrap', "addressModeU: 'repeat', ", ''),
  one('table.js', 'weights not permuted to their corners', 'face[order[k]]', 'face[k]'),
  // The scorer.
  score('turned the wrong way', 'v + q.x * t', 'v - q.x * t'),
  score('second cross reversed', 'cross(q.yzw, t)', 'cross(t, q.yzw)'),
  score('longitude arguments swapped', 'atan2(east, v.z)', 'atan2(v.z, east)'),
  score('mask upside down', '0.5 - lat / PI', '0.5 + lat / PI'),
  score('longitude not measured from the antimeridian', '(2.0 * PI) + 0.5)', '(2.0 * PI))'),
  score('rows of the wrong length', 'row * world.size.x', 'row * world.size.y'),
  score('wrong word of the mask', 'at / 32u', 'at / 31u'),
  score('wrong bit of the word', 'at % 32u', 'at % 31u'),
  score('cut not a share of the border', 'cut = f32(torn) / f32(arrayLength(&border))',
    'cut = f32(torn) / f32(arrayLength(&interior))'),
  score('globe weights ignored', 'area += sample.w;', 'area += 1.0;'),
  score('excess taken for oversize', 'sample.w * marks[i].x', 'sample.w * marks[i].y'),
  score('oversize not weighted', 'wrong += sample.w * min(marks[i].y, 1.0)',
    'wrong += min(marks[i].y, 1.0)'),
  score('a corner\'s number counted as area', 'min(marks[i].y, 1.0)', 'marks[i].y'),
  score('a corner\'s sum dropped', 'vec4f(1.0, 2.0, 3.0, 4.0)', 'vec4f(1.0, 2.0, 3.0, -1.0)'),
  score('corners mixed up', 'vec4f(marks[i].y) ==', 'vec4f(min(marks[i].y, 3.0)) =='),
  score('two corners counted as one', 'vec4f(1.0, 2.0, 3.0, 4.0)', 'vec4f(1.0, 2.0, 2.0, 4.0)'),
  score('the corners added up, not the worst', 'max(max(zones.x, zones.y), max(zones.z, zones.w))',
    '(zones.x + zones.y + zones.z + zones.w)'),
  score('each zone\'s area doubled', 'corners * world.per_zone;', 'corners * world.per_zone * 0.5;'),
  score('one zone\'s area for all', 'corners * world.per_zone;', 'corners * world.per_zone.x;'),
  score('a corner\'s share never given', 'any(world.per_zone > vec4f())', 'false'),
  one('ondemand/scorer.js', 'zones\' areas not sent',
    'new Float32Array(about.buffer).set(perZone, 8);', ''),
  score('no guard for no land', 'select(0.0, 1.0 / area, area > 0.0)', '1.0 / area'),
  score('long sides alone', '+ (1.0 - world.long_share) * f32(least) / f32(world.each)', ''),
  score('the last slide, not the least', 'least = min(least, torn);', 'least = torn;'),
  score('the sides weighted as the banks', 'world.long_share * f32(long)', '0.5 * f32(long)'),
  score('first slide only', 'at < arrayLength(&banks)', 'at < world.each'),
  score('wide cut never wanted', '(world.frames & 2u) != 0u', 'false'),
  score('wide cut in the wrong frame\'s place', 'vec4f(cut, shape * per, wrong * per, wide)',
    'vec4f(wide, shape * per, wrong * per, cut)'),
  one('ondemand/scorer.js', 'frames wanted not sent', 'Uint32Array.of(wants)', 'Uint32Array.of(3)'),
  one('ondemand/scorer.js', 'jobs not offset', 'offset: 16 * from', 'offset: 0'),
  one('ondemand/scorer.js', 'last orientations of a job left out',
    'Math.ceil(length / 64)', 'Math.floor(length / 64)'),
  // Saving a picture.
  one('ondemand/export.js', 'every tile drawn as the first row',
    'up - tile.y / height * up', 'up'),
  one('ondemand/export.js', 'every tile drawn as the first column',
    'tile.x * across / width', '0'),
  one('ondemand/export.js', 'part tiles left out', 'x < width; x += side', 'x + side < width; x += side'),
  one('ondemand/export.js', 'rows of the read buffer unpadded', 'y * stride + 4 * tile.width',
    '4 * y * tile.width + 4 * tile.width'),
  one('ondemand/export.js', 'red and blue not swapped', "format.startsWith('bgra')", 'false'),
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
  // `file` is what is broken, whose own checks go first.
  const firstFailure = async (prefix, file = '') => {
    await browser.page.goto('/web/tests/blank.html');
    const call = caller(browser.page, prefix);
    const own = file.includes('export') ? 'saved' : file.includes('scor') ? 'scores'
      : file.includes('overlay') ? 'tint' : file.includes('lookup') ? 'looking' : file.includes('frame') ? 'the wide frame' : file.includes('bounded') ? 'picture: ' : 'vectors';
    const ordered = [...list].sort((a, b) => b[0].startsWith(own) - a[0].startsWith(own));
    for (const [name, check] of ordered) {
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
    const found = await firstFailure(`/broken/${i}`, breakage.file);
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
