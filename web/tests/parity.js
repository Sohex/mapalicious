// Runs in the browser: draws and computes with the viewer's own renderer and
// shaders, and measures how far the results are from the fixtures and from the
// command line's pictures. The thresholds are in gpu.test.mjs.

import { createRenderer } from '../renderer.js';
import { readPicture } from '../picture.js';
import { library } from '../projections/start.js';
import { wideFrame } from '../projections/frame.js';
import * as geometry from '../geometry.js';
import { WIDTH } from '../generated.js';
import { LIMITS, PRIORITIES, SCOPES } from '../ondemand/generated.js';
import { parseNpy } from './npy.js';
import { connect } from '../ondemand/calls.js';
import { createScorer } from '../ondemand/scorer.js';
import { createOverlay } from '../ondemand/overlay.js';
import { drawTiles } from '../ondemand/export.js';
import { BATCH, drive, pieces } from '../ondemand/search.js';

const { GRID, IDENTITY, TETRA, gridPoints, lookup, matrix } = geometry;
const projections = await library(geometry);

const fixture = async name =>
  parseNpy(await (await fetch(`/fixtures/points/tetra-rect_${name}.npy`)).arrayBuffer());

let made = null;
const renderer = () => made ??= createRenderer('rgba8unorm', () => {});

// Infinite if a vector is not a number, so that a maximum cannot lose it.
const distance = (vectors, at, want, from) => {
  const d = Math.hypot(
    vectors[at] - want[from], vectors[at + 1] - want[from + 1], vectors[at + 2] - want[from + 2]);
  return Number.isNaN(d) ? 1e9 : d;
};

// The largest distance between the shader's vectors and the Python's: at rest,
// and turned by each of the fixtures' quaternions.
export async function vectors() {
  const gpu = await renderer();
  const [points, rest, index, quaternions, oriented] = await Promise.all(
    ['points', 'vectors', 'oriented_index', 'oriented_quaternions', 'oriented_vectors']
      .map(fixture));
  const worst = async (chosen, rotation, want, offset) => {
    const got = await gpu.inverse(Float32Array.from(chosen.flatMap(
      i => [points.data[2 * i], points.data[2 * i + 1]])), rotation);
    return chosen.reduce((max, _, k) =>
      Math.max(max, distance(got, 4 * k, want, 3 * (offset + k))), 0);
  };
  const every = Array.from({ length: points.shape[0] }, (_, i) => i);
  const turned = [];
  for (let q = 0; q < quaternions.shape[0]; q++) {
    turned.push(await worst([...index.data],
      matrix(quaternions.data.slice(4 * q, 4 * q + 4)), oriented.data, q * index.data.length));
  }
  return {
    count: every.length,
    rest: await worst(every, matrix(IDENTITY), rest.data, 0),
    turned,
  };
}

// How far the grid that dragging looks in is from the shader's own answer, at
// points over several periods of the plane, as the chord between them.
export async function grid() {
  const count = 20000;
  const gpu = await renderer();
  const table = await gpu.inverse(gridPoints(), matrix(IDENTITY));
  // Spread evenly and not on the grid.
  const points = new Float32Array(2 * count);
  for (let i = 0; i < count; i++) {
    points[2 * i] = ((i * 0.754877666) % 1) * 4 * WIDTH - 2 * WIDTH;
    points[2 * i + 1] = ((i * 0.569840296) % 1) * 4 - 2;
  }
  const want = await gpu.inverse(points, matrix(IDENTITY));
  const errors = [];
  for (let i = 0; i < count; i++) {
    const got = lookup(table, points[2 * i], points[2 * i + 1]);
    errors.push(distance(got, 0, want, 4 * i));
  }
  errors.sort((a, b) => a - b);
  return { nodes: (GRID.columns + 1) * (GRID.rows + 1), median: errors[count >> 1], max: errors.at(-1) };
}

// How far the shader's wide frame is from the library's, at the slides of
// frames.json, and how far the grid that dragging looks in is, seen through the
// frame's classic().
export async function slid() {
  const gpu = await renderer();
  const frames = await (await fetch(new URL('./frames.json', import.meta.url))).json();
  const table = await gpu.inverse(gridPoints(), matrix(IDENTITY));
  const errors = [];
  const found = { count: 0, worst: 0 };
  for (const { slide, points } of frames) {
    const got = await gpu.inverse(Float32Array.from(points.flatMap(p => [p[0], p[1]])),
      matrix(IDENTITY), undefined, slide);
    const frame = wideFrame(slide, geometry);
    points.forEach(([x, y, ...want], i) => {
      found.count++;
      found.worst = Math.max(found.worst, distance(got, 4 * i, want, 0));
      errors.push(distance(lookup(table, ...frame.classic(x, y)), 0, want, 0));
    });
  }
  errors.sort((a, b) => a - b);
  return { ...found, median: errors[errors.length >> 1], max: errors.at(-1) };
}

async function load(url) {
  const gpu = await renderer();
  const { canvas } = await readPicture(await (await fetch(url)).blob(), gpu.maxSide);
  await gpu.setPicture(canvas);
}

// `over` draws over the map before it is read.
async function draw(width, height, view, over) {
  const gpu = await renderer();
  const { device } = gpu;
  const target = device.createTexture({
    size: [width, height], format: 'rgba8unorm',
    usage: GPUTextureUsage.RENDER_ATTACHMENT | GPUTextureUsage.COPY_SRC,
  });
  const stride = Math.ceil(width / 64) * 256;
  const read = device.createBuffer({
    size: stride * height, usage: GPUBufferUsage.MAP_READ | GPUBufferUsage.COPY_DST,
  });
  gpu.draw(target.createView(), view);
  over?.(target.createView());
  const encoder = device.createCommandEncoder();
  encoder.copyTextureToBuffer({ texture: target }, { buffer: read, bytesPerRow: stride },
    [width, height]);
  device.queue.submit([encoder.finish()]);
  await read.mapAsync(GPUMapMode.READ);
  const bytes = new Uint8Array(read.getMappedRange());
  const pixels = new Uint8Array(4 * width * height);
  for (let y = 0; y < height; y++) {
    pixels.set(bytes.subarray(y * stride, y * stride + 4 * width), 4 * width * y);
  }
  target.destroy();
  read.destroy();
  return pixels;
}

// The view that shows the rectangle and nothing else, as the command line draws.
const exactly = (width, height, rotation, graticule, dpr = 1) => ({
  rotation, graticule, dpr, origin: [0, 1], step: [WIDTH / width, -1 / height], dim: 0.6,
});

async function decoded(url) {
  const bitmap = await createImageBitmap(await (await fetch(url)).blob(),
    { colorSpaceConversion: 'none' });
  const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
  const paint = canvas.getContext('2d');
  paint.drawImage(bitmap, 0, 0);
  return paint.getImageData(0, 0, bitmap.width, bitmap.height);
}

// Whether `want` is one colour, to within two levels, about the pixel at byte `i`.
function flat(want, width, i) {
  const around = [-width - 1, -width, -width + 1, -1, 1, width - 1, width, width + 1];
  return around.every(d => [0, 1, 2].every(
    c => Math.abs((want[i + 4 * d + c] ?? want[i + c]) - want[i + c]) <= 2));
}

// The difference of two RGBA pictures' colours, in levels: the mean, the worst,
// the worst where the second is flat (no edge or line to put a level out), and
// the share of pixels more than 8 off.
function compare(got, want, width) {
  let sum = 0, max = 0, flatMax = 0, over = 0;
  for (let i = 0; i < want.length; i += 4) {
    let worst = 0;
    for (let c = 0; c < 3; c++) {
      const off = Math.abs(got[i + c] - want[i + c]);
      sum += off;
      worst = Math.max(worst, off);
    }
    max = Math.max(max, worst);
    if (worst > flatMax && flat(want, width, i)) flatMax = worst;
    if (worst > 8) over++;
  }
  return { mean: sum / (0.75 * want.length), max, flatMax, over: over / (want.length / 4) };
}

// The renderer's view and box of the map an orientation file asks for.
async function asked(gpu, orientation) {
  const { projection, quaternion, net, slide } = projections.parse(orientation);
  const map = projection === 'tetra-rect' ? null : await projections.load(projection, net, gpu);
  const box = map?.box ?? (slide === null ? TETRA : wideFrame(slide, geometry).box);
  return { kind: map?.kind, box, rotation: matrix(quaternion), slide };
}

// The view that shows a map's box and nothing else, as the command line draws.
const whole = ({ box: [x0, y0, across, up], ...rest }, width, height, graticule) => ({
  ...rest, graticule, dpr: 1, origin: [x0, y0 + up], step: [across / width, -up / height], dim: 0.6,
});

// Draws `picture` as `cli`, the command line's map of it, was drawn, and says
// how they differ.
export async function against({ picture, cli, orientation, graticule }) {
  await load(picture);
  const want = await decoded(cli);
  const map = await asked(await renderer(), orientation);
  const got = await draw(want.width, want.height, whole(map, want.width, want.height, graticule));
  return compare(got, want.data, want.width);
}

// The latitude shown at each pixel of an exact view, from the shader's inverse.
async function latitudes(width, height, rotation) {
  const gpu = await renderer();
  const points = new Float32Array(2 * width * height);
  for (let y = 0, at = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      points[at++] = (x + 0.5) * WIDTH / width;
      points[at++] = 1 - (y + 0.5) / height;
    }
  }
  const got = await gpu.inverse(points, rotation);
  return Array.from({ length: width * height },
    (_, i) => Math.asin(Math.max(-1, Math.min(1, got[4 * i + 1]))) * 180 / Math.PI);
}

// The darkest and lightest red drawn where the latitude is beyond `beyond`, and
// how many pixels there are outside 105 to 150, the grey of a fine pattern.
export async function range({ picture, width, height, beyond }) {
  await load(picture);
  const pixels = await draw(width, height, exactly(width, height, matrix(IDENTITY), false));
  const lat = await latitudes(width, height, matrix(IDENTITY));
  const inside = lat.flatMap((l, i) => Math.abs(l) >= beyond ? [pixels[4 * i]] : []);
  return {
    count: inside.length,
    low: Math.min(...inside),
    high: Math.max(...inside),
    outside: inside.filter(red => red < 105 || red > 150).length,
  };
}

// On a white picture: the colour beyond the map's edges, and whether the plane
// repeats there as it should.
export async function beyond({ white, picture, width, height }) {
  await load(white);
  const half = { ...exactly(width, height, matrix(IDENTITY), false), origin: [-WIDTH, 1.5] };
  half.step = [3 * WIDTH / width, -2 / height];
  const around = await draw(width, height, half);
  const corner = [...around.slice(0, 3)];
  const centre = 4 * (Math.floor(height / 2) * width + Math.floor(width / 2));

  // The wide frame's own edges, 2 across and sqrt(3)/2 up: places just inside
  // and just beyond them.
  const view2 = { ...exactly(width, height, matrix(IDENTITY), false), slide: 0.8125,
    origin: [0, 1], step: [2.2 / width, -1 / height] };
  const drawn = await draw(width, height, view2);
  const at = (x, y) => {
    const i = 4 * (Math.floor((1 - y) * height) * width + Math.floor(x / 2.2 * width));
    return [...drawn.slice(i, i + 3)];
  };
  const edges = { inside: [at(1.9, 0.5), at(1, 0.85)], outside: [at(2.1, 0.5), at(1, 0.9)] };

  await load(picture);
  const view = exactly(width, height, matrix(IDENTITY), true);
  view.dim = 0;
  const here = await draw(width, height, view);
  // One period away both ways, (WIDTH, 1) and (0, 2).
  const there = await draw(width, height, { ...view, origin: [-WIDTH, 2] });
  const further = await draw(width, height, { ...view, origin: [WIDTH, 4] });
  return {
    edges,
    corner,
    centre: [...around.slice(centre, centre + 3)],
    left: compare(there, here, width),
    right: compare(further, here, width),
  };
}

// A map at twice the device pixels and twice the pixel ratio, halved, against
// the same map at once: the lines must keep their width on the screen.
export async function sharper({ picture, width, height }) {
  await load(picture);
  const once = await draw(width, height, exactly(width, height, matrix(IDENTITY), true));
  const twice = await draw(2 * width, 2 * height,
    exactly(2 * width, 2 * height, matrix(IDENTITY), true, 2));
  const halved = new Uint8Array(once.length);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      for (let c = 0; c < 3; c++) {
        const at = (dx, dy) => twice[4 * ((2 * y + dy) * 2 * width + 2 * x + dx) + c];
        halved[4 * (y * width + x) + c] = Math.round((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1)) / 4);
      }
    }
  }
  return compare(halved, once, width);
}

// --- The scorer ------------------------------------------------------------

const array = async name => parseNpy(await (await fetch(`/fixtures/${name}.npy`)).arrayBuffer());

// The Python's samples, laid out as Samples::packed lays them.
async function pythonsSamples() {
  const [border, interior, globe, excess, misscaled] = await Promise.all(
    ['border_vectors', 'interior_vectors', 'interior_globe', 'interior_excess',
      'interior_misscaled'].map(name => array(`solver/samples/${name}`)));
  const vectors = (from, w) => Float32Array.from({ length: from.shape[0] * 4 },
    (_, i) => (i % 4 < 3 ? from.data[3 * (i >> 2) + i % 4] : w(i >> 2)));
  return {
    border: vectors(border, () => 0),
    interior: vectors(interior, i => globe.data[i]),
    marks: Float32Array.from({ length: 2 * excess.shape[0] },
      (_, i) => (i % 2 ? misscaled.data[i >> 1] : excess.data[i >> 1])),
  };
}

const pixelsOf = async url => {
  const gpu = await renderer();
  const { canvas } = await readPicture(await (await fetch(url)).blob(), gpu.maxSide, null);
  const { data } = canvas.getContext('2d').getImageData(0, 0, canvas.width, canvas.height);
  return [data, canvas.width, canvas.height];
};

const WORLDS = ['vesper', 'earth-blue-marble', 'earth-natural-earth', 'synth-height',
  'synth-labelled', 'synth-parchment', 'synth-political'];

// The largest of the differences in each score: of `got`, four numbers to an
// orientation, from `want`, `each` to one.
function worst(got, want, each = 3) {
  const most = Array(each).fill(0);
  for (let i = 0; i < want.length; i++) {
    const off = Math.abs(got[4 * Math.floor(i / each) + i % each] - want[i]);
    most[i % each] = Math.max(most[i % each], Number.isNaN(off) ? 1e9 : off);
  }
  return most;
}

// What the worker's `start` takes for a search with these choices: either
// frame, the share's own default limit, and the two choices' numbers.
const chosen = (share = SCOPES[0], priority = PRIORITIES[0]) =>
  [0, LIMITS[share] / 100, SCOPES.indexOf(share), PRIORITIES.indexOf(priority)];

// Of the Rust's five scores to each orientation, the four that the shader gives:
// with the missized share of the land, or of the worst area.
const asShader = (five, mis) => Array.from({ length: five.length / 5 },
  (_, i) => [0, 1, mis, 3].map(column => five[5 * i + column])).flat();

// The shader's scores against the fixtures' on the Python's samples, and
// against the Rust's own on the samples the page solves with.
export async function scores() {
  const gpu = await renderer();
  const code = await (await fetch(new URL('../ondemand/score.wgsl', import.meta.url))).text();
  const worker = connect(new Worker(new URL('../ondemand/worker.js', import.meta.url),
    { type: 'module' }));
  try {
    await worker.call('init', new URL('../pkg/mapalicious_wasm.js', import.meta.url).href);
    await worker.call('detect', new Uint8ClampedArray([0, 0, 0, 255, 0, 0, 0, 255]), 2, 1);
    const samples = await pythonsSamples();
    const worlds = [...WORLDS.map(name => [name, `testworlds/${name}_land`, `solver-worlds/${name}`]),
      ['synthetic', 'worlds/synthetic_land', 'solver/synthetic']];
    const fixtures = {};
    for (const [name, mask, directory] of worlds) {
      await worker.call('upload', ...await pixelsOf(`/fixtures/${mask}.png`));
      // The Python's samples name no corners, so these are for the land alone.
      const world = await worker.call('start', 0, 1, ...chosen('global'));
      const [turns, want] = await Promise.all(
        ['metric_quaternions', 'metrics'].map(n => array(`${directory}/${n}`)));
      // Two jobs, the second not full.
      const scorer = await createScorer(gpu.device, code, { ...world, ...samples }, 64);
      fixtures[name] = worst(await scorer.score(Float32Array.from(turns.data)), want.data);
      scorer.destroy();
    }

    // The last world's mask, scored in the jobs the page makes, against the Rust.
    const world = await worker.call('start', 0, 1, ...chosen('global'));
    const turns = Float32Array.from({ length: 4 * 1100 }, (_, i) => Math.sin(1.3 * i * i + i));
    for (let i = 0; i < turns.length; i += 4) {
      const length = Math.hypot(...turns.subarray(i, i + 4));
      for (let c = 0; c < 4; c++) turns[i + c] /= length;
    }
    const scorer = await createScorer(gpu.device, code, world);
    const both = await scorer.score(turns);
    const exact = await worker.call('check', turns);
    const rust = worst(both, asShader(exact, 2), 4);
    // One frame's cut at a time: it is the same, and the other is not worked
    // out.
    const alone = [];
    for (const [wants, wanted, other] of [[1, 0, 3], [2, 3, 0]]) {
      const got = await scorer.score(turns, wants);
      alone.push(got.every((v, i) => (i % 4 === other ? v === 0
        : i % 4 === wanted || i % 4 === 1 || i % 4 === 2 ? v === both[i] : true)));
    }
    scorer.destroy();

    // The same with a limit on the worst area: its share in the missized
    // one's place.
    const cornered = await createScorer(gpu.device, code,
      await worker.call('start', 0, 1, ...chosen('local')));
    const worstCorner = await cornered.score(turns);
    const corner = worst(worstCorner, asShader(exact, 4), 4);
    cornered.destroy();
    // Or there was little to tell apart: the largest corner share, and the
    // largest difference from the share of the land.
    const shares = exact.filter((_, i) => i % 5 === 4);
    const largest = Math.max(...shares);
    const apart = Math.max(...shares.map((v, i) => Math.abs(v - exact[5 * i + 2])));

    // Nothing is land: nothing is cut, or distorted.
    const dry = { ...world, bits: new Uint32Array(world.bits.length) };
    const none = [];
    for (const perZone of [new Float32Array(4),
      await worker.call('start', 0, 1, ...chosen('local')).then(w => w.perZone)]) {
      const sea = await createScorer(gpu.device, code, { ...dry, perZone });
      none.push(...await sea.score(turns.slice(0, 16)));
      sea.destroy();
    }
    return {
      fixtures, rust, corner, largest, apart, alone,
      none: Math.max(...none.map(v => (Number.isNaN(v) ? 1e9 : Math.abs(v)))),
    };
  } finally {
    worker.close();
  }
}

// How two pictures of one size differ.
export async function differ({ got, want }) {
  const [a, b] = [await decoded(got), await decoded(want)];
  if (a.width !== b.width || a.height !== b.height) {
    return { size: [a.width, a.height, b.width, b.height] };
  }
  return compare(a.data, b.data, b.width);
}

// --- Saving a picture ------------------------------------------------------

// Draws `picture` in tiles, as it is saved, and says how that differs from
// `cli`, the command line's map of it, and from the same drawn all at once.
export async function exported({ picture, cli, orientation, graticule, side }) {
  const format = navigator.gpu.getPreferredCanvasFormat();
  const gpu = await createRenderer(format, () => {});
  const { canvas } = await readPicture(await (await fetch(picture)).blob(), gpu.maxSide);
  await gpu.setPicture(canvas);
  const want = await decoded(cli);
  const { width, height } = want;
  const { kind, box, rotation, slide } = await asked(gpu, orientation);
  const drawn = async side => {
    const pixels = new Uint8ClampedArray(4 * width * height);
    await drawTiles({
      renderer: gpu, format, width, height, box, side,
      view: { kind, rotation, graticule, dpr: 1, dim: 0.6, slide },
      put: (from, tile) => {
        for (let y = 0; y < tile.height; y++) {
          pixels.set(from.subarray(4 * y * tile.width, 4 * (y + 1) * tile.width),
            4 * ((tile.y + y) * width + tile.x));
        }
      },
    });
    return pixels;
  };
  const tiled = await drawn(side);
  const whole = await drawn(Math.max(width, height) + 1);
  gpu.device.destroy();
  return { against: compare(tiled, want.data, width), seams: compare(tiled, whole, width) };
}

// --- Quality ---------------------------------------------------------------

// Solves the mask in the picture at `mask` once for each seed, as the page does,
// and gives each answer's score on Samples::dense and how long it took.
export async function solves({ mask, seeds, priority, scope }) {
  const gpu = await renderer();
  const code = await (await fetch(new URL('../ondemand/score.wgsl', import.meta.url))).text();
  const worker = connect(new Worker(new URL('../ondemand/worker.js', import.meta.url),
    { type: 'module' }));
  try {
    await worker.call('init', new URL('../pkg/mapalicious_wasm.js', import.meta.url).href);
    await worker.call('detect', new Uint8ClampedArray([0, 0, 0, 255, 0, 0, 0, 255]), 2, 1);
    await worker.call('upload', ...await pixelsOf(mask));
    const found = [];
    for (const seed of seeds) {
      const times = { score: 0, waits: 0 };
      const start = performance.now();
      const world = await worker.call('start', seed, BATCH, ...chosen(scope, priority));
      const scorer = await createScorer(gpu.device, code, world);
      times.start = performance.now() - start;
      let searched = 0;
      const answer = await drive({
        call: async (op, ...args) => {
          if (op === 'finish') searched = performance.now();
          return worker.call(op, ...args);
        },
        score: async (turns, wants) => {
          const began = performance.now();
          const scores = await scorer.score(turns, wants);
          times.score += performance.now() - began;
          times.waits++;
          return scores;
        },
        batch: world.batch, wants: world.wants, progress: () => {}, cancelled: () => false,
      });
      scorer.destroy();
      times.finish = performance.now() - searched;
      times.all = performance.now() - start;
      found.push({ ...answer.score, wide: answer.slide !== null, times });
    }
    return found;
  } finally {
    worker.close();
  }
}

// --- The other projections -------------------------------------------------

const array_ = async path => parseNpy(await (await fetch(path)).arrayBuffer());

// The most a map's shader is off the Python's inverse, and where the two differ
// over what is on the map. `net` is the Dymaxion's.
export async function projected({ name, net, quaternion }) {
  const gpu = await renderer();
  const map = await projections.load(name, net, gpu);
  const stem = `/fixtures/points/${name}_rest`;
  const [points, vectors, valid, classes, manifest] = await Promise.all([
    ...['points', 'vectors', 'valid', 'class'].map(part => array_(`${stem}_${part}.npy`)),
    fetch('/fixtures/points/manifest.json').then(r => r.json()),
  ]);
  const rotation = matrix(quaternion);
  const got = await gpu.inverse(Float32Array.from(points.data), rotation, map.kind);
  const names = manifest[name].classes;
  const found = { count: points.shape[0], on: 0, worst: {}, differ: {}, edge: 0 };
  for (let i = 0; i < points.shape[0]; i++) {
    const kind = names[classes.data[i]], edge = got[4 * i + 3];
    const inside = edge >= 0;
    if (inside !== Boolean(valid.data[i])) {
      found.differ[kind] = (found.differ[kind] ?? 0) + 1;
      found.edge = Math.max(found.edge, Math.abs(edge));
    } else if (inside) {
      const v = [0, 1, 2].map(k => vectors.data[3 * i + k]);
      const want = rotation.map(row => row[0] * v[0] + row[1] * v[1] + row[2] * v[2]);
      found.on++;
      found.worst[kind] = Math.max(found.worst[kind] ?? 0, distance(got, 4 * i, want, 0));
    }
  }
  return found;
}

// The shader's vectors at, and beside, every side of a net, against the Rust's
// in nets.json; and whether there is a crack anywhere along its folds.
export async function sides() {
  const gpu = await renderer();
  const nets = await (await fetch(new URL('./nets.json', import.meta.url))).json();
  const found = [];
  for (const { name, tree_parent, angle, faces, cuts, points } of nets) {
    const map = await projections.load(name, tree_parent && { tree_parent, angle }, gpu);
    const got = await gpu.inverse(
      Float32Array.from(points.flatMap(p => [p[0], p[1]])), matrix(IDENTITY), map.kind);
    let worst = 0, wrong = 0;
    points.forEach(([, , , want], i) => {
      if ((got[4 * i + 3] >= 0) !== (want !== null)) wrong++;
      else if (want) worst = Math.max(worst, distance(got, 4 * i, want, 0));
    });
    // Each side that no cut runs along, thick with points: all are on the map.
    const corners = faces.map(({ origin, rows: [[a, b], [c, d]] }) => {
      const det = a * d - b * c;
      return [[origin[0] + d / det, origin[1] - c / det], [origin[0] - b / det, origin[1] + a / det],
        origin];
    });
    const near = (p, q) => Math.hypot(p[0] - q[0], p[1] - q[1]) < 1e-9;
    const along = [];
    for (const plane of corners) {
      for (const [i, j] of [[0, 1], [1, 2], [2, 0]]) {
        const [p, q] = [plane[i], plane[j]];
        if (cuts.some(([x0, y0, x1, y1]) =>
          (near(p, [x0, y0]) && near(q, [x1, y1])) || (near(p, [x1, y1]) && near(q, [x0, y0])))) {
          continue;
        }
        for (let k = 1; k < 4000; k++) along.push(...p.map((c, a) => c + (q[a] - c) * k / 4000));
      }
    }
    const folds = await gpu.inverse(Float32Array.from(along), matrix(IDENTITY), map.kind);
    let cracks = 0;
    for (let i = 3; i < folds.length; i += 4) cracks += !(folds[i] >= 0);
    found.push({ name, points: points.length, worst, wrong, folds: along.length / 2, cracks });
  }
  return found;
}

// How far the looking up that dragging does is from the shader's own answer.
export async function lookups({ name }) {
  const count = 20000;
  const gpu = await renderer();
  const map = await projections.load(name, null, gpu);
  const [x0, y0, across, up] = map.box;
  const points = new Float32Array(2 * count);
  for (let i = 0; i < count; i++) {
    points[2 * i] = x0 + ((i * 0.754877666) % 1) * across;
    points[2 * i + 1] = y0 + ((i * 0.569840296) % 1) * up;
  }
  const want = await gpu.inverse(points, matrix(IDENTITY), map.kind);
  const errors = [];
  let differ = 0;
  for (let i = 0; i < count; i++) {
    const got = map.rest(points[2 * i], points[2 * i + 1]);
    const inside = want[4 * i + 3] >= 0;
    if (Boolean(got) !== inside) differ++;
    else if (got) errors.push(distance(got, 0, want, 4 * i));
  }
  errors.sort((a, b) => a - b);
  return {
    on: errors.length,
    differ: differ / count,
    median: errors[errors.length >> 1],
    most: errors[Math.floor(errors.length * 0.999)],
    max: errors.at(-1),
  };
}

// What the map and the tint should look like where the command line, drawing
// the mask itself as the world, has plain land, plain sea, or no map. All in
// levels, the map under the tint being a picture that is 90 everywhere.
const LAND = [255, 120, 0], SEA = [0, 30, 110], COAST = [255, 0, 255];
const OUTLINE = [196, 204, 214], OUTLINE_ALPHA = 0.55, BACKGROUND = [13, 16, 21];
const mix = (a, b, share) => a.map((v, c) => v + (b[c] - v) * share);
// Half of the tint over the map, or `shows` of that half.
const under = (base, tint, shows = 1) => mix(base, tint, 0.5 * shows);

// Draws the tint of the mask picture at `mask` over the map `orientation` asks
// for, or over the tetrahedral map's repeat a period of the plane away, and
// measures it against `cli`, the command line's map of that mask.
export async function tinted({ grey, mask, cli, orientation, aside = false }) {
  await load(grey);
  const gpu = await renderer();
  const want = await decoded(cli);
  const { width, height } = want;
  const map = await asked(gpu, orientation);
  const view = whole(map, width, height, false);
  // (WIDTH, 1), which a tetrahedral map repeats by, or 2 across for its wide
  // frame.
  if (aside) {
    const up = map.slide === null ? map.box[3] : 0;
    view.origin = [view.origin[0] + map.box[2], view.origin[1] + up];
  }
  const [tints, tint] = await Promise.all(['tints', 'overlay'].map(async name =>
    (await fetch(new URL(`../ondemand/${name}.wgsl`, import.meta.url))).text()));
  const overlay = createOverlay(gpu.device, 'rgba8unorm', tints + tint);
  const land = await decoded(mask);
  overlay.set(Uint8Array.from({ length: land.width * land.height }, (_, i) => land.data[4 * i]),
    land.width, land.height);
  const parts = gpu.parts(view.kind);
  await overlay.use(parts);
  const bare = await draw(width, height, view);
  const got = await draw(width, height, view, target => overlay.draw(target, parts));
  overlay.destroy();

  const is = (data, i, colour, within) =>
    colour.every((v, c) => Math.abs(data[4 * i + c] - v) <= within);
  // 'land', 'sea' or 'off' for a plain pixel of the command line's.
  const kinds = Array.from({ length: width * height }, (_, i) =>
    is(want.data, i, [255, 255, 255], 0) ? 'land' : is(want.data, i, [0, 0, 0], 0) ? 'sea'
      : is(want.data, i, BACKGROUND, 0) ? 'off' : null);
  // Whether `test` holds of any or all pixels within `r` of (x, y).
  const near = (x, y, r, test) => {
    for (let dy = -r; dy <= r; dy++) {
      for (let dx = -r; dx <= r; dx++) {
        const i = (y + dy) * width + x + dx;
        if (x + dx >= 0 && x + dx < width && y + dy >= 0 && y + dy < height && test(i)) return true;
      }
    }
    return false;
  };
  const base = aside ? mix([90, 90, 90], BACKGROUND, 0.6) : [90, 90, 90];
  const shows = aside ? 0.4 : 1;
  const counts = {
    land: 0, sea: 0, off: 0, wrong: 0, coasts: 0, missed: 0, stray: 0, outline: 0, veil: 0,
    alone: 0,
  };
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const i = y * width + x, kind = kinds[i];
      const plain = kind !== null && !near(x, y, 2, j => kinds[j] !== kind);
      if (plain) {
        counts[kind]++;
        const expected = kind === 'off' ? BACKGROUND
          : under(base, kind === 'land' ? LAND : SEA, shows);
        if (!is(got, i, expected, kind === 'off' ? 0 : 3)) counts.wrong++;
        if (is(got, i, COAST, 40)) counts.stray++;
      }
      // Land with sea two pixels on, and none of no map by them: the coast is
      // drawn there or all but there. (The command line's edges are smoothed,
      // so its land and sea do not touch.)
      // Not on a repeat, where it is faded.
      if (!aside && kind === 'land' && x + 2 < width && kinds[i + 2] === 'sea'
          && !near(x, y, 3, j => kinds[j] === 'off')) {
        counts.coasts++;
        if (!near(x, y, 3, j => got[4 * j] > 150 && got[4 * j + 1] < 90 && got[4 * j + 2] > 150)) {
          counts.missed++;
        }
      }
      // Where the map drew much of its outline, which is lighter than the
      // picture: how much of the tint shows, from 0 to 1, by the red of it over
      // sea, whose tint has none.
      if (bare[4 * i] >= 105 && !aside && near(x, y, 2, j => kinds[j] === 'sea')
          && !near(x, y, 2, j => kinds[j] === 'land')) {
        counts.outline++;
        counts.veil += 2 * (1 - got[4 * i] / bare[4 * i]);
      }
    }
  }
  counts.veil /= counts.outline || 1;
  // A coast has land on one side and sea on the other: how many of its pixels
  // have only one of them about, or neither, by the tint's own colours.
  const coast = j => got[4 * j] > 150 && got[4 * j + 1] < 90 && got[4 * j + 2] > 150;
  const tintedAs = j => !coast(j) && !is(got, j, BACKGROUND, 2);
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      if (aside || !coast(y * width + x)) continue;
      if (!near(x, y, 4, j => tintedAs(j) && got[4 * j] > got[4 * j + 2])
          || !near(x, y, 4, j => tintedAs(j) && got[4 * j + 2] > got[4 * j] + 12)) {
        counts.alone++;
      }
    }
  }
  return counts;
}

// What the page's worker finds in each of the projections `names` for the land
// of the mask picture at `mask`, as the page asks it, and how long each took:
// in all, and the longest it was away for, which is how long cancelling waits.
export async function searched({ mask, names }) {
  const worker = connect(new Worker(new URL('../ondemand/worker.js', import.meta.url),
    { type: 'module' }));
  const module = name => new URL(`../pkg/${name}.js`, import.meta.url).href;
  const { data, width, height } = await decoded(mask);
  await worker.call('init', module('mapalicious_wasm'));
  await worker.call('detect', data, width, height);
  await worker.call('upload', data, width, height);
  const found = {};
  for (const name of names) {
    let longest = 0;
    const call = async (...args) => {
      const asked = performance.now();
      const value = await worker.call(...args);
      longest = Math.max(longest, performance.now() - asked);
      return value;
    };
    const start = performance.now();
    await worker.call('search', module('mapalicious_wasm_searches'), name, 0);
    const shares = [];
    const answer = await pieces(
      { call, progress: share => shares.push(share), cancelled: () => false });
    found[name] = { ...answer, shares, longest, ms: performance.now() - start };
  }
  worker.close();
  return found;
}
