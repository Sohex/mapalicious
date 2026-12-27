// The page: what is shown, and the pointer, keys and files that change it.

import { createRenderer } from './renderer.js';
import { readPicture, sampleWorld } from './picture.js';
import { parseOrientation, formatOrientation, parseHash, formatHash } from './orientation.js';
import * as g from './geometry.js';

// How far the repeats beyond the map's edges fade into the background.
const DIM = 0.6;

const $ = id => document.getElementById(id);
const canvas = $('map');

const state = {
  q: parseHash(location.hash) ?? g.IDENTITY,
  score: null, // of the orientation, if it came from a file and has not moved
  view: g.HOME,
  graticule: true,
  picture: null, // the file, to read again if the device is lost
};
// What is loaded on demand sets these: see Loaded on demand, below.
const hooks = {};
let renderer = null, context = null, vectors = null, pending = false;

const say = message => { $('message').textContent = message; };

function redraw() {
  if (pending || !renderer) return;
  pending = true;
  requestAnimationFrame(() => {
    pending = false;
    if (!renderer) return;
    const { width, height } = canvas;
    const step = 1 / g.scale(state.view, width, height);
    const target = context.getCurrentTexture().createView();
    renderer.draw(target, {
      rotation: g.matrix(state.q),
      origin: g.toPlane(state.view, width, height, 0, 0),
      step: [step, -step],
      dpr: devicePixelRatio,
      graticule: state.graticule,
      dim: DIM,
    });
    hooks.drawn?.(target);
    // For the tests: an idle page draws nothing.
    canvas.dataset.frames = +(canvas.dataset.frames ?? 0) + 1;
    canvas.dataset.view = JSON.stringify(state.view);
  });
}

function turn(q) {
  state.q = q;
  state.score = null;
  redraw();
}

function look(view) {
  state.view = view;
  redraw();
}

let settling = 0;
// The address follows the orientation once it has stopped moving.
function settle() {
  clearTimeout(settling);
  settling = setTimeout(() => history.replaceState(null, '', formatHash(state.q)), 300);
}

// --- Pointer ---------------------------------------------------------------

// A pointer event's place in the canvas's pixels.
function place(event) {
  const box = canvas.getBoundingClientRect();
  // Dragged outside, it stays at the edge rather than running round the repeats.
  const within = (v, size) => Math.min(Math.max(v, 0), size);
  return [
    within((event.clientX - box.left) * canvas.width / box.width, canvas.width),
    within((event.clientY - box.top) * canvas.height / box.height, canvas.height),
  ];
}

const restAt = ([px, py]) =>
  g.lookup(vectors, ...g.toPlane(state.view, canvas.width, canvas.height, px, py));

const pointers = new Map(); // id to place
let grabbed = null; // the point of the globe under the one pointer
let pressed = null; // where a press that may be only a tap started

function grab() {
  grabbed = vectors && pointers.size === 1
    ? g.rotate(state.q, restAt(pointers.values().next().value)) : null;
}

const pinch = () => {
  const [a, b] = pointers.values();
  return {
    middle: [(a[0] + b[0]) / 2, (a[1] + b[1]) / 2],
    span: Math.hypot(a[0] - b[0], a[1] - b[1]),
  };
};

canvas.addEventListener('pointerdown', event => {
  if (event.pointerType === 'mouse' && event.button !== 0) return;
  // Fails only for a made-up event.
  try { canvas.setPointerCapture(event.pointerId); } catch {}
  pointers.set(event.pointerId, place(event));
  pressed = pointers.size === 1 ? place(event) : null;
  grab();
});

canvas.addEventListener('pointermove', event => {
  if (!pointers.has(event.pointerId)) return;
  const before = pointers.size === 2 ? pinch() : null;
  pointers.set(event.pointerId, place(event));
  // A shaking finger or hand still taps.
  if (pressed && Math.hypot(...place(event).map((v, i) => v - pressed[i])) > 6 * devicePixelRatio) {
    pressed = null;
  }
  if (before) {
    const after = pinch();
    const { width, height } = canvas;
    let view = g.pan(state.view, width, height,
      after.middle[0] - before.middle[0], after.middle[1] - before.middle[1]);
    if (before.span > 0) {
      view = g.zoomAt(view, width, height, ...after.middle, after.span / before.span);
    }
    look(view);
  } else if (grabbed) {
    turn(g.drag(state.q, grabbed, restAt(pointers.get(event.pointerId))));
  }
});

for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) {
  canvas.addEventListener(type, event => {
    if (!pointers.delete(event.pointerId)) return;
    if (type === 'pointerup' && pressed && vectors) tap(pressed);
    pressed = null;
    grab();
    settle();
  });
}

canvas.addEventListener('wheel', event => {
  event.preventDefault();
  // In lines or pages from some mice; a trackpad's pinch comes with ctrlKey and
  // small steps.
  const unit = [1, 40, 800][event.deltaMode];
  const factor = Math.exp(-event.deltaY * unit * (event.ctrlKey ? 0.01 : 0.002));
  look(g.zoomAt(state.view, canvas.width, canvas.height, ...place(event), factor));
  grab();
}, { passive: false });

const tap = at => hooks.tapped?.(g.rotate(state.q, restAt(at)));

// --- Keys ------------------------------------------------------------------

const middle = () => [canvas.width / 2, canvas.height / 2];

// Drags the middle of the view by this many CSS pixels.
function nudge(dx, dy) {
  if (!vectors) return;
  const [x, y] = middle();
  const to = [x + dx * devicePixelRatio, y + dy * devicePixelRatio];
  turn(g.drag(state.q, g.rotate(state.q, restAt(middle())), restAt(to)));
  settle();
}

function spin(radians) {
  if (!vectors) return;
  turn(g.compose(state.q, g.axisAngle(g.rotate(state.q, restAt(middle())), radians)));
  settle();
}

const zoomMiddle = factor =>
  look(g.zoomAt(state.view, canvas.width, canvas.height, ...middle(), factor));

function toggle(on = !state.graticule) {
  state.graticule = $('graticule').checked = on;
  redraw();
}

canvas.addEventListener('keydown', event => {
  if (event.ctrlKey || event.metaKey || event.altKey) return;
  const step = event.shiftKey ? 8 : 40;
  const act = {
    ArrowLeft: () => nudge(-step, 0),
    ArrowRight: () => nudge(step, 0),
    ArrowUp: () => nudge(0, -step),
    ArrowDown: () => nudge(0, step),
    '[': () => spin(Math.PI / 36),
    ']': () => spin(-Math.PI / 36),
    '+': () => zoomMiddle(1.25),
    '=': () => zoomMiddle(1.25),
    '-': () => zoomMiddle(0.8),
    0: () => look(g.HOME),
    g: () => toggle(),
    Enter: () => { if (vectors) tap(middle()); },
  }[event.key];
  if (act) {
    event.preventDefault();
    act();
  }
});

// --- Files -----------------------------------------------------------------

async function openPicture(file) {
  if (!renderer) return;
  try {
    say('Opening the picture…');
    const { canvas: source, notes } = await readPicture(file, renderer.maxSide);
    await renderer.setPicture(source);
    state.picture = file;
    say(notes.join(' '));
    hooks.replaced?.();
    redraw();
  } catch (e) {
    say(`Cannot open ${file.name}: ${e.message}`);
  }
}

async function openOrientation(file) {
  try {
    if (file.size > 1 << 20) throw new Error('too big to be an orientation file');
    const { quaternion, score } = parseOrientation(await file.text());
    turn(quaternion);
    state.score = score;
    say('');
    settle();
  } catch (e) {
    say(`Cannot open ${file.name}: ${e.message}`);
  }
}

const open = file => (/\.json$/i.test(file.name) || file.type === 'application/json'
  ? openOrientation : openPicture)(file);

for (const kind of ['picture', 'orientation']) {
  const input = $(`${kind}-file`);
  $(`open-${kind}`).addEventListener('click', () => input.click());
  input.addEventListener('change', () => {
    if (input.files[0]) open(input.files[0]);
    input.value = ''; // so that the same file can be opened again
  });
}

addEventListener('dragover', event => event.preventDefault());
addEventListener('drop', event => {
  event.preventDefault();
  for (const file of event.dataTransfer.files) open(file);
});

function download(blob, name) {
  const link = document.createElement('a');
  link.href = URL.createObjectURL(blob);
  link.download = name;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 1000);
}

$('save').addEventListener('click', () => download(
  new Blob([formatOrientation(state.q, state.score)], { type: 'application/json' }),
  'orientation.json'));

$('graticule').addEventListener('change', event => toggle(event.target.checked));

$('reset').addEventListener('click', () => {
  turn(g.IDENTITY);
  look(g.HOME);
  settle();
});

addEventListener('hashchange', () => {
  const q = parseHash(location.hash);
  if (q) turn(q);
});

// --- Loaded on demand ------------------------------------------------------

// Finding the land, solving and saving a picture are in ondemand/, fetched when
// first asked for. They import nothing of the viewer's: all they use of it is
// handed to them here.
const app = {
  canvas, state, hooks, say, redraw, turn, settle, download, readPicture, sampleWorld,
  geometry: g, dim: DIM, renderer: () => renderer,
};

let later = null;

for (const id of ['find', 'export']) {
  $(id).addEventListener('click', async () => {
    try {
      later ??= import('./ondemand/start.js').then(m => m.start(app))
        .catch(e => { later = null; throw e; });
      await (await later)[id]();
    } catch (e) {
      say(`That needs files that could not be loaded: ${e.message}`);
    }
  });
}

// --- Start -----------------------------------------------------------------

const resized = new ResizeObserver(([entry]) => {
  const [box] = entry.devicePixelContentBoxSize ?? [];
  const largest = renderer?.maxSide ?? 8192;
  const pixels = box ? [box.inlineSize, box.blockSize]
    : [entry.contentRect.width, entry.contentRect.height].map(v => v * devicePixelRatio);
  [canvas.width, canvas.height] = pixels.map(v => Math.min(Math.max(1, Math.round(v)), largest));
  state.view = g.clampView(state.view, canvas.width, canvas.height);
  redraw();
});
// Watching device pixels also tells of a move to a screen of another density.
try {
  resized.observe(canvas, { box: 'device-pixel-content-box' });
} catch {
  resized.observe(canvas);
}

let losses = 0;

async function start() {
  if (!navigator.gpu) {
    say('This map needs WebGPU, which this browser does not offer. Try a current version '
      + 'of Chrome, Edge, Firefox or Safari, over https.');
    return;
  }
  try {
    const format = navigator.gpu.getPreferredCanvasFormat();
    delete canvas.dataset.ready;
    const made = await createRenderer(format, lost => {
      renderer = null;
      // A few times, so that a driver that keeps failing is not asked for ever.
      if (++losses > 3) say(`The graphics card stopped: ${lost.message}. Reload to try again.`);
      else start();
    });
    context = canvas.getContext('webgpu');
    context.configure({ device: made.device, format, alphaMode: 'opaque' });
    const source = state.picture
      ? (await readPicture(state.picture, made.maxSide)).canvas : sampleWorld();
    await made.setPicture(source);
    renderer = made;
    redraw();
    // Dragging starts to work when this arrives.
    vectors ??= await made.inverse(g.gridPoints(), g.matrix(g.IDENTITY));
    canvas.dataset.ready = '';
    $('find').disabled = $('export').disabled = false;
    hooks.replaced?.();
    // For the tests, to take the device away.
    canvas.loseDevice = () => made.device.destroy();
  } catch (e) {
    say(e.message);
  }
}

start();
