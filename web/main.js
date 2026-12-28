// The page: what is shown, and the pointer, keys and files that change it.

import { createRenderer } from './renderer.js';
import { readPicture, sampleWorld } from './picture.js';
import * as g from './geometry.js';

// How far the repeats beyond the map's edges fade into the background.
const DIM = 0.6;

const $ = id => document.getElementById(id);
const canvas = $('map');

// As projections/start.js makes the others.
const TETRA = {
  name: 'tetra-rect',
  // What state.frame has of these takes their place: see projections/frame.js.
  get box() { return state.frame?.box ?? g.TETRA; },
  rest: (x, y) => vectors && g.lookup(vectors, ...state.frame?.classic(x, y) ?? [x, y]),
  hash: q => state.frame?.hash(q) ?? g.formatHash(q),
};

const state = {
  q: g.parseHash(location.hash) ?? g.IDENTITY,
  net: null, // the Dymaxion's
  frame: null, // the tetrahedral map's wide one, if it is in that
  score: null, // of the orientation, if it came from a file and has not moved
  view: g.HOME,
  graticule: true,
  picture: null, // the file, to read again if the device is lost
};
// What is loaded on demand sets these: see Loaded on demand, below.
const hooks = {};
let renderer = null, context = null, vectors = null, pending = false;
let map = TETRA;

const say = message => { $('message').textContent = message; };

function redraw() {
  if (pending || !renderer) return;
  pending = true;
  requestAnimationFrame(() => {
    pending = false;
    if (!renderer) return;
    const { width, height } = canvas;
    const step = 1 / g.scale(state.view, width, height, map.box);
    const target = context.getCurrentTexture().createView();
    renderer.draw(target, {
      rotation: g.matrix(state.q),
      kind: map.kind,
      origin: g.toPlane(state.view, width, height, 0, 0, map.box),
      step: [step, -step],
      dpr: devicePixelRatio,
      graticule: state.graticule,
      dim: DIM,
      slide: state.frame?.slide,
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
  settling = setTimeout(() => history.replaceState(null, '', map.hash(state.q)), 300);
}

// --- Projections -----------------------------------------------------------

let more = null;
const projections = () => more ??= import('./projections/start.js')
  .then(m => m.start(app))
  .catch(e => { more = null; throw e; });

const unloaded = e => say(`That needs files that could not be loaded: ${e.message}`);
const withProjections = act => projections().then(act).catch(unloaded);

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

const planeAt = ([px, py]) =>
  g.toPlane(state.view, canvas.width, canvas.height, px, py, map.box);
// Null off the map.
const restAt = at => map.rest(...planeAt(at));

const pointers = new Map(); // id to place
let grabbed = null; // the point of the globe under the one pointer
let pressed = null; // where a press that may be only a tap started

function grab() {
  const at = pointers.size === 1 && restAt(pointers.values().next().value);
  grabbed = at ? g.rotate(state.q, at) : null;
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
  const was = pointers.get(event.pointerId);
  pointers.set(event.pointerId, place(event));
  // A shaking finger or hand still taps.
  if (pressed && Math.hypot(...place(event).map((v, i) => v - pressed[i])) > 6 * devicePixelRatio) {
    pressed = null;
  }
  if (before) {
    const after = pinch();
    const { width, height } = canvas;
    let view = g.pan(state.view, width, height,
      after.middle[0] - before.middle[0], after.middle[1] - before.middle[1], map.box);
    if (before.span > 0) {
      view = g.zoomAt(view, width, height, ...after.middle, after.span / before.span, map.box);
    }
    look(view);
  } else if (pointers.size === 1) {
    const now = pointers.get(event.pointerId);
    const at = restAt(now);
    // Off the map or across a cut, take hold afresh.
    if (grabbed && at && (map.joined?.(planeAt(was), planeAt(now)) ?? true)) {
      turn(g.drag(state.q, grabbed, at));
    } else {
      grab();
    }
  }
});

for (const type of ['pointerup', 'pointercancel', 'lostpointercapture']) {
  canvas.addEventListener(type, event => {
    if (!pointers.delete(event.pointerId)) return;
    if (type === 'pointerup' && pressed) tap(pressed);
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
  look(g.zoomAt(state.view, canvas.width, canvas.height, ...place(event), factor, map.box));
  grab();
}, { passive: false });

function tap(place) {
  const at = restAt(place);
  if (at) hooks.tapped?.(g.rotate(state.q, at));
}

// --- Keys ------------------------------------------------------------------

const middle = () => [canvas.width / 2, canvas.height / 2];

// The rest vectors to drag between, for (dx, dy) CSS pixels at the middle.
function stroke(dx, dy) {
  const [x, y] = planeAt(middle());
  const s = g.scale(state.view, canvas.width, canvas.height, map.box) / devicePixelRatio;
  const to = [x + dx / s, y - dy / s];
  return map.stroke?.([x, y], to, 40 / s) ?? [map.rest(x, y), map.rest(...to)];
}

function nudge(dx, dy) {
  const [from, to] = stroke(dx, dy);
  if (!from || !to) return;
  turn(g.drag(state.q, g.rotate(state.q, from), to));
  settle();
}

function spin(radians) {
  const [at] = stroke(0, 0);
  if (!at) return;
  turn(g.compose(state.q, g.axisAngle(g.rotate(state.q, at), radians)));
  settle();
}

const zoomMiddle = factor =>
  look(g.zoomAt(state.view, canvas.width, canvas.height, ...middle(), factor, map.box));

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
    0: () => look(g.home(map.box)),
    g: () => toggle(),
    Enter: () => tap(middle()),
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
    await (await projections()).open(file);
    say('');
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

$('save').addEventListener('click', () => withProjections(p => p.save()));

$('graticule').addEventListener('change', event => toggle(event.target.checked));

$('projection').addEventListener('change', event =>
  withProjections(p => p.show(event.target.value)));

$('reset').addEventListener('click', () => {
  turn(g.IDENTITY);
  if (map === TETRA) state.frame = null;
  look(g.home(map.box));
  settle();
});

addEventListener('hashchange', () => {
  const q = g.parseHash(location.hash);
  // A change of frame is projections/'s to make.
  if (q && map === TETRA && !state.frame) turn(q);
  else if (q || location.hash.startsWith('#p=')) withProjections(p => p.follow());
});

// --- Loaded on demand ------------------------------------------------------

// Finding the land, solving and saving a picture are in ondemand/, fetched when
// first asked for. They import nothing of the viewer's: all they use of it is
// handed to them here.
const app = {
  canvas, state, hooks, say, redraw, turn, settle, download, readPicture, sampleWorld, projections,
  geometry: g, dim: DIM, renderer: () => renderer, map: () => map, tetra: TETRA,
  put(next) {
    map = next;
    state.view = g.clampView(state.view, canvas.width, canvas.height, map.box);
    grab();
    redraw();
    settle();
  },
};

let later = null;

for (const id of ['find', 'export']) {
  $(id).addEventListener('click', async () => {
    try {
      later ??= import('./ondemand/start.js').then(m => m.start(app))
        .catch(e => { later = null; throw e; });
      await (await later)[id]();
    } catch (e) {
      unloaded(e);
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
  state.view = g.clampView(state.view, canvas.width, canvas.height, map.box);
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
    if (map !== TETRA) await (await projections()).show(map.name, {}, made);
    renderer = made;
    redraw();
    // Dragging starts to work when this arrives.
    vectors ??= await made.inverse(g.gridPoints(), g.matrix(g.IDENTITY));
    if (map === TETRA && location.hash.startsWith('#p=')) await withProjections(p => p.follow());
    canvas.dataset.ready = '';
    $('find').disabled = false;
    $('export').disabled = false;
    hooks.replaced?.();
    // For the tests, to take the device away.
    canvas.loseDevice = () => made.device.destroy();
  } catch (e) {
    say(e.message);
  }
}

start();
