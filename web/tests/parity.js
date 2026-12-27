// Runs in the browser: draws and computes with the viewer's own renderer and
// shaders, and measures how far the results are from the fixtures and from the
// command line's pictures. The thresholds are in gpu.test.mjs.

import { createRenderer } from '../renderer.js';
import { readPicture } from '../picture.js';
import { parseOrientation } from '../orientation.js';
import { GRID, IDENTITY, gridPoints, lookup, matrix } from '../geometry.js';
import { WIDTH } from '../generated.js';
import { parseNpy } from './npy.js';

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

async function load(url) {
  const gpu = await renderer();
  const { canvas } = await readPicture(await (await fetch(url)).blob(), gpu.maxSide);
  await gpu.setPicture(canvas);
}

async function draw(width, height, view) {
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

// Draws `picture` as `cli`, the command line's map of it, was drawn, and says
// how they differ.
export async function against({ picture, cli, orientation, graticule }) {
  await load(picture);
  const want = await decoded(cli);
  const rotation = matrix(parseOrientation(orientation).quaternion);
  const got = await draw(want.width, want.height,
    exactly(want.width, want.height, rotation, graticule));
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

  await load(picture);
  const view = exactly(width, height, matrix(IDENTITY), true);
  view.dim = 0;
  const here = await draw(width, height, view);
  // One period away both ways, (WIDTH, 1) and (0, 2).
  const there = await draw(width, height, { ...view, origin: [-WIDTH, 2] });
  const further = await draw(width, height, { ...view, origin: [WIDTH, 4] });
  return {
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
