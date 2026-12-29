// The parity checks: what gpu.test.mjs requires of the viewer's shaders, and
// what breakages.mjs requires to fail when they are deliberately broken.

import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFile, readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { root } from './harness.mjs';
import { writePng } from './png.mjs';

const ORIENTATION = (q, slide) => JSON.stringify({ version: 1, projection: 'tetra-rect',
  mesh: 'n16-w0.5-smooth', quaternion: q, ...slide !== undefined && { frame: 'wide', slide } });

// Rest, an arbitrary turn that shows both poles and the antimeridian, and the
// same in the wide frame.
const TURNED = [0.7933533, 0.2126311, 0.5533, -0.1394];
const ORIENTATIONS = {
  rest: ORIENTATION([1, 0, 0, 0]),
  turned: ORIENTATION(TURNED),
  wide: ORIENTATION(TURNED, 0.8125),
};

// The pictures of the command line that the viewer is compared with, and how far
// apart they may be, in levels of 255: the mean over all channels, the worst
// where the command line's map is flat, the worst anywhere, and the share of
// pixels more than 8 levels off.
//
// Software drivers round more pixels the other way than a graphics chip does,
// which the means allow for.
//
// Both take four bilinear samples to a pixel while the source is no more than
// two texels to a pixel, which these are (but for the last), so away from edges
// only rounding and the GPU's 8-bit texture weights part them. The viewer places
// a pixel's samples, and finds the lines' slope, from the change across
// neighbouring pixels rather than at each sample, so at a sharp edge one of the
// four can fall the other side of it, a quarter of the step, and lines differ by
// part of their contrast.
const PICTURES = [
  // The colour steps twice, and neither time at the antimeridian, where a seam
  // would show in the flat, about 100 levels of it.
  { name: 'seam', source: 'seam', width: 1000, graticule: false,
    mean: 0.05, flat: 2, max: 62, over: 1e-3 },
  { name: 'flat colours', source: 'political', width: 1000, graticule: false,
    mean: 0.08, flat: 2, max: 50, over: 4e-4 },
  // Eight texels round the globe, so that whether the source wraps in longitude
  // shows over a wide band.
  { name: 'wraps', source: 'tiny', width: 600, graticule: false,
    mean: 0.2, flat: 2, max: 40, over: 1e-4 },
  { name: 'smooth', source: 'waves', width: 1000, graticule: false,
    mean: 0.25, flat: 1, max: 1, over: 0 },
  { name: 'graticule', source: 'waves', width: 1000, graticule: true,
    mean: 0.25, flat: 2, max: 40, over: 5e-4 },
  // Thinner lines, as on any map under 1000 pixels wide.
  { name: 'graticule, narrow', source: 'waves', width: 400, graticule: true,
    mean: 0.6, flat: 3, max: 45, over: 1.5e-3 },
  // So small that a line is narrower than a sample, and fades.
  { name: 'graticule, thumbnail', source: 'grey', width: 64, graticule: true,
    mean: 0.65, flat: 2, max: 40, over: 0.012 },
  // Nine texels to a pixel: the viewer's levels of detail against the command
  // line's averaging, which blur differently.
  // In the wide frame as many pixels to a face side are 2 / sqrt(3) as wide.
  { name: 'shrunk', source: 'ripples', width: 160, wideWidth: 185, graticule: false,
    mean: 3.5, flat: 26, max: 26, over: 0.25 },
];

async function pictures(files) {
  const made = {
    seam: [1024, 512, (x) => Math.abs((x + 0.5) / 1024 * 360 - 180) > 120
      ? [20, 40, 200] : [250, 200, 40]],
    waves: [2048, 1024, (x, y) => {
      const lon = x / 2048 * 2 * Math.PI, lat = y / 1024 * Math.PI;
      return [128 + 100 * Math.sin(3 * lon) * Math.sin(lat), 128 + 100 * Math.cos(4 * lat),
        128 + 100 * Math.sin(2 * lon + 3 * lat) * Math.sin(lat)].map(Math.round);
    }],
    ripples: [2048, 1024, (x, y) => [x, y].map(c => Math.round(128 + 120 * Math.sin(c * Math.PI / 24)))
      .concat(128)],
    stripes: [2048, 1024, x => Array(3).fill(x % 2 * 255)],
    checks: [2048, 1024, (x, y) => Array(3).fill((x + y) % 2 * 255)],
    white: [64, 32, () => [255, 255, 255]],
    grey: [64, 32, () => [90, 90, 90]],
    tiny: [8, 4, (x, y) => [x === 7 ? 250 : 10, 60 * y, 120]],
  };
  for (const [name, [width, height, colour]] of Object.entries(made)) {
    await writePng(join(files, `${name}.png`), width, height, colour);
  }
}

// The other projections, each drawn turned: coastlines and grid lines, and flat
// colours, where an edge or an outline a pixel out shows. They are wide enough for
// the command line to take 2 x 2 samples to a pixel, as the page does.
const OTHERS = ['equal-earth', 'lambert', 'lambert-polar', 'winkel-tripel', 'butterfly',
  'dymaxion'];
const DRAWN = [
  { name: 'graticule', source: 'waves', width: 1400, graticule: true,
    mean: 0.18, flat: 4, max: 140, over: 1.2e-3 },
  { name: 'flat colours', source: 'political', width: 1400, graticule: false,
    mean: 0.05, flat: 2, max: 140, over: 1.2e-3 },
];

// Plenty of coast.
const TINTED = 'fixtures/testworlds/synth-political_land.png';

const projected = (projection, quaternion, net) => JSON.stringify(
  { version: 1, projection, quaternion, net });

// Writes the test pictures into `files` and has the command line draw its maps
// of them there. Returns the cases.
export async function prepare(files) {
  // What the page loads to solve with.
  execFileSync(join(root, 'scripts/build-web.sh'), { cwd: root, stdio: ['ignore', 'ignore', 'inherit'] });
  await pictures(files);
  await writeFile(join(files, 'political.png'),
    await readFile(join(root, 'fixtures/testworlds/synth-political.png')));
  let binary = process.env.MAPALICIOUS_BIN;
  if (!binary) {
    execFileSync('cargo', ['build', '--release', '--locked', '-p', 'mapalicious-cli'],
      { cwd: root, stdio: ['ignore', 'ignore', 'inherit'] });
    binary = join(process.env.CARGO_TARGET_DIR ?? join(root, 'target'), 'release/mapalicious');
  }
  const cases = [];
  for (const picture of PICTURES) {
    for (const [turn, orientation] of Object.entries(ORIENTATIONS)) {
      const file = `${cases.length}`;
      await writeFile(join(files, `${file}.json`), orientation);
      execFileSync(binary, ['render', join(files, `${picture.source}.png`),
        '--orientation', join(files, `${file}.json`),
        '--width', `${turn === 'wide' && picture.wideWidth || picture.width}`,
        ...picture.graticule ? [] : ['--no-graticule'], '-o', join(files, `cli-${file}.png`)],
      { stdio: ['ignore', 'ignore', 'pipe'] });
      cases.push({
        ...picture,
        name: `${picture.name}, ${turn}`,
        args: {
          picture: `/scratch/${picture.source}.png`, cli: `/scratch/cli-${file}.png`,
          orientation, graticule: picture.graticule,
        },
      });
    }
  }
  const nets = JSON.parse(await readFile(join(root, 'web/tests/nets.json'), 'utf8'));
  // A haphazard net, so that not only the standard one is drawn.
  const { tree_parent, angle } = nets[2];
  const others = [
    ...OTHERS.map(name => [name, name]), ['dymaxion, its own net', 'dymaxion', { tree_parent, angle }],
  ];
  for (const [label, projection, net] of others) {
    for (const picture of DRAWN) {
      const file = `${cases.length}`;
      const orientation = projected(projection, [0.7933533, 0.2126311, 0.5533, -0.1394], net);
      await writeFile(join(files, `${file}.json`), orientation);
      execFileSync(binary, ['render', join(files, `${picture.source}.png`),
        '--orientation', join(files, `${file}.json`), '--width', `${picture.width}`,
        ...picture.graticule ? [] : ['--no-graticule'], '-o', join(files, `cli-${file}.png`)],
      { stdio: ['ignore', 'ignore', 'pipe'] });
      cases.push({
        ...picture,
        name: `${label}, ${picture.name}`,
        args: {
          picture: `/scratch/${picture.source}.png`, cli: `/scratch/cli-${file}.png`,
          orientation, graticule: picture.graticule,
        },
      });
    }
  }
  // For the land tint, the command line's map of a mask drawn as the world.
  await copyFile(join(root, TINTED), join(files, 'land.png'));
  const tints = [];
  for (const [label, projection, net] of [['tetra-rect', 'tetra-rect'], ...others]) {
    const file = `tint-${tints.length}`;
    const orientation = projection === 'tetra-rect' ? ORIENTATIONS.turned
      : projected(projection, [0.7933533, 0.2126311, 0.5533, -0.1394], net);
    await writeFile(join(files, `${file}.json`), orientation);
    execFileSync(binary, ['render', join(files, 'land.png'), '--orientation',
      join(files, `${file}.json`), '--width', '1400', '--no-graticule',
      '-o', join(files, `cli-${file}.png`)], { stdio: ['ignore', 'ignore', 'pipe'] });
    tints.push({
      name: label,
      args: {
        grey: '/scratch/grey.png', mask: '/scratch/land.png',
        cli: `/scratch/cli-${file}.png`, orientation,
      },
    });
  }
  // And the wide frame's.
  await writeFile(join(files, 'tint-wide.json'), ORIENTATIONS.wide);
  execFileSync(binary, ['render', join(files, 'land.png'), '--orientation',
    join(files, 'tint-wide.json'), '--width', '1400', '--no-graticule',
    '-o', join(files, 'cli-tint-wide.png')], { stdio: ['ignore', 'ignore', 'pipe'] });
  const wide = { ...tints[0].args, orientation: ORIENTATIONS.wide, cli: '/scratch/cli-tint-wide.png' };
  tints.push({ name: 'tetra-rect, wide', args: wide });
  // The repeats beyond the tetrahedral map's edges, a period to the right.
  tints.push({ name: 'tetra-rect, a repeat', args: { ...tints[0].args, aside: true } });
  tints.push({ name: 'tetra-rect, wide, a repeat', args: { ...wide, aside: true } });
  return { cases, binary, tints };
}

// How near the border, in plane units, the shaders may differ from the Python
// about what is on a map.
const BORDER = 2e-6;
// Where 32 bits cannot be as near as elsewhere: at Equal Earth's pole lines the
// latitude changes without limit with the height.
const LOOSER = { 'equal-earth': { near_pole: 3e-4, just_inside: 6e-5 } };

// The net the Python's Dymaxion fixtures were made with.
async function dymaxionNet() {
  const manifest = JSON.parse(await readFile(join(root, 'fixtures/points/manifest.json'), 'utf8'));
  const { tree_parent, angle } = manifest.dymaxion.configurations.rest;
  return { tree_parent, angle };
}

// Each check measures in the page and then asserts. `call` runs a function of
// parity.js there.
export function checks({ cases, tints }) {
  return [
    ['scores', async (call, report) => {
      const got = await call('scores');
      const shown = list => list.map(v => v.toExponential(1)).join(' ');
      for (const [world, worst] of Object.entries(got.fixtures)) {
        report(`${world}: cut, shape, missized off the fixtures by ${shown(worst)}`);
      }
      report(`off the Rust on the page's samples, and the wide cut, by ${shown(got.rust)}`);
      report(`with the worst area's share, up to ${got.largest.toFixed(3)} and ${got.apart.toFixed(3)} `
        + `from the land's, by ${shown(got.corner)}`);
      assert.equal(Object.keys(got.fixtures).length, 8);
      assert.deepEqual(got.alone, [true, true]);
      assert.equal(got.rust.length, 4);
      assert.equal(got.corner.length, 4);
      // Or the corners would not be told from the land, or from one another.
      assert.ok(got.largest > 0.3 && got.apart > 0.1, JSON.stringify(got));
      for (const worst of [...Object.values(got.fixtures), got.rust]) {
        for (const off of worst) assert.ok(off <= 2e-3, JSON.stringify(got));
      }
      // A zone is so small that one sample the other side of a pixel's edge
      // moves its share by up to 0.01.
      got.corner.forEach((off, i) => assert.ok(off <= (i === 2 ? 1.2e-2 : 2e-3),
        JSON.stringify(got)));
      assert.equal(got.none, 0);
    }],
    // Small tiles, so that there are many of them and many edges.
    ...cases.filter(c => c.name === 'graticule, turned' || c.name === 'smooth, turned'
      || c.name === 'graticule, wide' || c.name === 'lambert, graticule' || c.name === 'dymaxion, its own net, graticule')
      .map(c => [`saved in tiles: ${c.name}`, async (call, report) => {
        const got = await call('exported', { ...c.args, side: 130 });
        report(`against the command line: mean ${got.against.mean.toFixed(3)}, worst `
          + `${got.against.max}; against one drawing: worst ${got.seams.max}`);
        assert.ok(got.against.mean <= c.mean && got.against.flatMax <= c.flat
          && got.against.max <= c.max && got.against.over <= c.over, JSON.stringify(got));
        // At a map's edge a sample all but on it may fall either side, by the
        // rounding of its place in another tile.
        const stray = c.name.includes('lambert') || c.name.includes('dymaxion') ? 4e-6 : 0;
        assert.ok(got.seams.over <= stray && (stray || got.seams.max <= 1)
          && got.seams.mean < 0.01, JSON.stringify(got));
      }]),
    ['vectors', async (call, report) => {
      const got = await call('vectors');
      report(`${got.count} points: at rest ${got.rest.toExponential(2)}, turned `
        + `${Math.max(...got.turned).toExponential(2)}`);
      assert.ok(got.rest < 1e-5, `at rest ${got.rest}`);
      assert.equal(got.turned.length, 5);
      for (const turned of got.turned) assert.ok(turned < 1e-5, `turned ${turned}`);
    }],
    ['the wide frame', async (call, report) => {
      const got = await call('slid');
      report(`${got.count} points: the shader ${got.worst.toExponential(2)} off the library; `
        + `looked up, median ${got.median.toExponential(2)}, worst ${got.max.toExponential(2)}`);
      assert.equal(got.count, 645);
      assert.ok(got.worst < 1e-5 && got.median < 2e-5 && got.max < 1.5e-3, JSON.stringify(got));
    }],
    ['the grid for dragging', async (call, report) => {
      const got = await call('grid');
      report(`${got.nodes} nodes: median ${got.median.toExponential(2)}, `
        + `worst ${got.max.toExponential(2)} radians`);
      // A tenth of a pixel on a 4000 wide map, and at worst, near the cone
      // points, a pixel.
      assert.ok(got.median < 2e-5 && got.max < 1.5e-3, JSON.stringify(got));
    }],
    ...cases.map(c => [`picture: ${c.name}`, async (call, report) => {
      const got = await call('against', c.args);
      report(`mean ${got.mean.toFixed(3)}, worst ${got.max} (flat ${got.flatMax}), over 8 levels `
        + `${(100 * got.over).toFixed(3)}%`);
      assert.ok(got.mean <= c.mean && got.flatMax <= c.flat && got.max <= c.max && got.over <= c.over,
        `${c.name}: ${JSON.stringify(got)}`);
    }]),
    ...OTHERS.map(name => [`vectors: ${name}`, async (call, report) => {
      const net = name === 'dymaxion' ? await dymaxionNet() : null;
      const [loose, near] = [6e-6, BORDER];
      for (const quaternion of [[1, 0, 0, 0], [0.5, -0.5, 0.5, 0.5]]) {
        const got = await call('projected', { name, net, quaternion });
        report(`${got.on} of ${got.count} points on the map, worst ${Object.entries(got.worst)
          .map(([kind, off]) => `${kind} ${off.toExponential(1)}`).join(', ')}; `
          + `${JSON.stringify(got.differ)} on the other side of the border, by up to `
          + `${got.edge.toExponential(1)}`);
        assert.ok(got.on > 5000, JSON.stringify(got));
        for (const [kind, off] of Object.entries(got.worst)) {
          assert.ok(off < (LOOSER[name]?.[kind] ?? loose), `${name} ${kind}: ${off}`);
        }
        // Inside and outside agree, but for points all but on the border.
        assert.ok(got.edge <= near, JSON.stringify(got));
        for (const kind of ['uniform', 'special']) assert.ok(!got.differ[kind], JSON.stringify(got));
      }
    }]),
    ['nets: sides and folds', async (call, report) => {
      for (const got of await call('sides')) {
        report(`${got.name}: ${got.points} points at the sides, worst ${got.worst.toExponential(1)}, `
          + `${got.wrong} wrong; ${got.cracks} cracks in ${got.folds} points along folds`);
        assert.ok(got.worst < 2e-6 && got.wrong === 0 && got.cracks === 0 && got.folds > 40_000,
          JSON.stringify(got));
      }
    }],
    ...OTHERS.map(name => [`looking up for dragging: ${name}`, async (call, report) => {
      const got = await call('lookups', { name });
      report(`${got.on} points: median ${got.median.toExponential(1)}, 999 in 1000 within `
        + `${got.most.toExponential(1)}, worst ${got.max.toExponential(1)} radians; `
        + `${(100 * got.differ).toFixed(3)}% on the other side of the border`);
      assert.ok(got.on > 8000 && got.median < 2e-5 && got.most < 1e-3 && got.max < 3e-3
        && got.differ < 1e-3, JSON.stringify(got));
    }]),
    ...tints.map(({ name, args }) => [`tint: ${name}`, async (call, report) => {
      const got = await call('tinted', args);
      report(JSON.stringify(got));
      // Plenty of each, and of coast, with and without a map to be off.
      assert.ok(got.land > 30_000 && got.sea > 60_000 && (got.coasts > 400 || name.endsWith('repeat'))
        && (got.off > 10_000 || name.startsWith('tetra')), JSON.stringify(got));
      assert.ok(got.wrong <= 1e-4 * (got.land + got.sea) && got.stray === 0
        && got.missed <= 0.01 * got.coasts, JSON.stringify(got));
      // Every coast is between land and sea, at the edges and cuts too: but for
      // small islands, and along Equal Earth's pole lines, each of which is
      // one point of the globe drawn out, land and sea by turns.
      const most = name.startsWith('tetra') && !args.aside ? 20 : { 'equal-earth': 300 }[name] ?? 0;
      assert.ok(got.alone <= most,
        JSON.stringify(got));
      // The map's outline shows through the tint: 0.45 of the tint on it, less
      // than all where part of a pixel is on it.
      assert.ok(name.startsWith('tetra') || (got.outline > 200 && got.veil < 0.85),
        JSON.stringify(got));
    }]),
    ['no aliasing when shrunk', async (call, report) => {
      // A one texel chequer drawn small is an even grey.
      const got = await call('range', { picture: '/scratch/checks.png', width: 200, height: 115, beyond: 0 });
      report(`red ${got.low} to ${got.high}, ${got.outside} pixels of ${got.count} not grey`);
      // A few pixels may be off at the tetrahedron's vertices, where pixels
      // either side show the same place and the footprint seems to be nothing.
      assert.ok(got.outside <= 4, JSON.stringify(got));
    }],
    ['no aliasing at the poles', async (call, report) => {
      // One texel stripes, which near a pole are far finer than a pixel.
      const got = await call('range', { picture: '/scratch/stripes.png', width: 1000, height: 577, beyond: 85 });
      report(`red ${got.low} to ${got.high} over ${got.count} pixels`);
      assert.ok(got.count > 500 && got.low >= 105 && got.high <= 150, JSON.stringify(got));
    }],
    ['beyond the edges', async (call, report) => {
      const got = await call('beyond',
        { white: '/scratch/white.png', picture: '/scratch/waves.png', width: 600, height: 346 });
      report(`faded ${got.corner}; a period away: worst ${got.left.max} and ${got.right.max}`);
      // White, 0.6 of the way to the background (13, 16, 21).
      assert.deepEqual(got.corner, [110, 112, 115]);
      assert.deepEqual(got.centre, [255, 255, 255]);
      for (const colour of got.edges.inside) assert.deepEqual(colour, [255, 255, 255]);
      for (const colour of got.edges.outside) assert.deepEqual(colour, [110, 112, 115]);
      for (const side of [got.left, got.right]) {
        assert.ok(side.mean < 0.05 && side.max <= 4, JSON.stringify(side));
      }
    }],
    ['line widths follow the screen', async (call, report) => {
      const got = await call('sharper', { picture: '/scratch/white.png', width: 1000, height: 577 });
      report(`mean ${got.mean.toFixed(3)}, worst ${got.max}`);
      assert.ok(got.mean < 0.6 && got.max <= 70, JSON.stringify(got));
    }],
  ];
}

export const caller = (page, prefix = '') => (name, args) => page.run(
  async (url, name, args) => (await import(url))[name](args),
  [`${prefix}/web/tests/parity.js`, name, args ?? null]);
