// The viewer in a real browser: its shaders against the fixtures and the command
// line, and the page against what was asked of it. Skips without a WebGPU
// browser; see harness.mjs for the settings.
//
//   node --test web/tests/gpu.test.mjs

import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import { open, scratch } from './harness.mjs';
import { writePng } from './png.mjs';
import { caller, checks, prepare } from './suite.mjs';

let files, browser, made;

before(async () => {
  files = await scratch();
  browser = await open({ files });
  if (browser.skip) return;
  console.log(`adapter: ${browser.adapter || '(not named)'}`);
  made = await prepare(files);
}, { timeout: 900_000 });

after(async () => {
  await browser?.close?.();
  await rm(files, { recursive: true, force: true });
});

const gpuTest = (name, body) => test(name, { timeout: 300_000 }, async t => {
  if (browser.skip) return t.skip(browser.skip);
  await body(t);
});

gpuTest('the shaders match the fixtures and the command line', async t => {
  const call = caller(browser.page);
  for (const [name, check] of checks(made)) {
    await t.test(name, t => check(call, note => t.diagnostic(note)));
  }
});

// --- The page --------------------------------------------------------------

const map = () => document.getElementById('map');

// Waits in the page until `test`, a function there, is true of it.
async function until(page, test, args = []) {
  const ok = await page.run(async (source, args) => {
    const test = (0, eval)(source);
    const start = performance.now();
    while (!test(...args)) {
      if (performance.now() - start > 60_000) return false;
      await new Promise(done => setTimeout(done, 50));
    }
    return true;
  }, [String(test), args]);
  assert.ok(ok, `never true: ${test}`);
}

const pause = (page, ms) => page.run(ms => new Promise(done => setTimeout(done, ms)), [ms]);

async function viewer(page, hash = '') {
  await page.goto('/web/tests/blank.html');
  await page.goto(`/web/index.html${hash}`);
  await until(page, () => document.getElementById('map').dataset.ready !== undefined);
}

// Drops the file at `url` on the page, under `name`.
const drop = (page, url, name) => page.run(async (url, name) => {
  const data = new DataTransfer();
  const blob = await (await fetch(url)).blob();
  data.items.add(new File([blob], name, { type: blob.type }));
  dispatchEvent(new DragEvent('drop', { dataTransfer: data, cancelable: true }));
}, [url, name]);

const state = page => page.run(() => {
  const { dataset, width, height } = document.getElementById('map');
  return {
    frames: +dataset.frames, view: JSON.parse(dataset.view), width, height, hash: location.hash,
    message: document.getElementById('message').textContent,
    graticule: document.getElementById('graticule').checked,
  };
});

// The quaternion in the address, once it has settled.
async function quaternion(page) {
  await pause(page, 700);
  const { hash } = await state(page);
  return hash.slice(3).split(',').map(Number);
}

const press = (page, ...keys) => page.run(keys => {
  for (const key of keys) {
    document.getElementById('map').dispatchEvent(new KeyboardEvent('keydown', { key }));
  }
}, [keys]);

// A real pointer, moved by the browser.
const mouse = (page, ...steps) => page.act([{
  type: 'pointer', id: 'mouse', parameters: { pointerType: 'mouse' },
  actions: steps.map(([type, x, y]) => type === 'pointerMove'
    ? { type, x, y } : { type, button: 0 }),
}]);

// The point of the globe at CSS pixel (x, y) of the page, turned by q, worked
// out with the shader itself.
const globeAt = (page, q, x, y) => page.run(async (q, x, y) => {
  const { createRenderer } = await import('/web/renderer.js');
  const g = await import('/web/geometry.js');
  const canvas = document.getElementById('map');
  const view = JSON.parse(canvas.dataset.view);
  const ratio = devicePixelRatio;
  const point = g.toPlane(view, canvas.width, canvas.height, x * ratio, y * ratio);
  window.testRenderer ??= await createRenderer('rgba8unorm', () => {});
  const got = await window.testRenderer.inverse(Float32Array.from(point), g.matrix(q));
  return [got[0], got[1], got[2]];
}, [q, x, y]);

const apart = (a, b) => Math.hypot(...a.map((v, i) => v - b[i]));

gpuTest('a drag keeps the grabbed point under the cursor', async () => {
  const { page } = browser;
  await page.viewport(1000, 700);
  await viewer(page, '#q=1,0,0,0');
  const grabbed = await globeAt(page, [1, 0, 0, 0], 400, 300);
  await mouse(page, ['pointerMove', 400, 300], ['pointerDown'], ['pointerMove', 480, 320],
    ['pointerMove', 650, 420], ['pointerUp']);
  const q = await quaternion(page);
  assert.ok(Math.abs(q[0]) < 0.999, `the globe did not turn: ${q}`);
  const under = await globeAt(page, q, 650, 420);
  // A pixel here is about 5e-3 radians.
  assert.ok(apart(grabbed, under) < 1e-3, `${grabbed} is now ${under}`);
});

gpuTest('dragging holds when zoomed, and the wheel zooms about the cursor', async () => {
  const { page } = browser;
  await page.viewport(1000, 700);
  await viewer(page, '#q=1,0,0,0');
  const before = await globeAt(page, [1, 0, 0, 0], 430, 330);
  await page.act([{ type: 'wheel', id: 'wheel', actions: [
    { type: 'scroll', x: 430, y: 330, deltaX: 0, deltaY: -600 }] }]);
  await until(page, () => JSON.parse(document.getElementById('map').dataset.view).zoom > 2);
  const after = await globeAt(page, [1, 0, 0, 0], 430, 330);
  assert.ok(apart(before, after) < 1e-3, `${before} became ${after}`);
  await mouse(page, ['pointerMove', 430, 330], ['pointerDown'], ['pointerMove', 700, 200],
    ['pointerUp']);
  const under = await globeAt(page, await quaternion(page), 700, 200);
  assert.ok(apart(before, under) < 1e-3, `${before} is now ${under}`);
});

gpuTest('touch: one finger turns the globe and two zoom', async () => {
  const { page } = browser;
  await page.viewport(390, 760);
  await viewer(page, '#q=1,0,0,0');
  const finger = (id, ...steps) => ({
    type: 'pointer', id, parameters: { pointerType: 'touch' },
    actions: steps.map(([type, x, y]) => type === 'pointerMove'
      ? { type, x, y } : type === 'pause' ? { type } : { type, button: 0 }),
  });
  const grabbed = await globeAt(page, [1, 0, 0, 0], 150, 380);
  await page.act([finger('one', ['pointerMove', 150, 380], ['pointerDown'],
    ['pointerMove', 250, 400], ['pointerUp'])]);
  const under = await globeAt(page, await quaternion(page), 250, 400);
  assert.ok(apart(grabbed, under) < 2e-3, `${grabbed} is now ${under}`);
  await page.act([
    finger('a', ['pointerMove', 160, 380], ['pointerDown'], ['pointerMove', 100, 380], ['pointerUp']),
    finger('b', ['pointerMove', 230, 380], ['pointerDown'], ['pointerMove', 290, 380], ['pointerUp']),
  ]);
  await until(page, () => JSON.parse(document.getElementById('map').dataset.view).zoom > 2);
});

gpuTest('on a dense screen the map is drawn in device pixels', async () => {
  const dense = await open({ files, prefs: { 'layout.css.devPixelsPerPx': '3' } });
  try {
    await dense.page.viewport(390, 760);
    await viewer(dense.page, '#q=1,0,0,0');
    assert.equal((await state(dense.page)).width, 1170);
    assert.equal(await dense.page.run(() => devicePixelRatio), 3);
    const grabbed = await globeAt(dense.page, [1, 0, 0, 0], 150, 380);
    await mouse(dense.page, ['pointerMove', 150, 380], ['pointerDown'],
      ['pointerMove', 260, 410], ['pointerUp']);
    const under = await globeAt(dense.page, await quaternion(dense.page), 260, 410);
    assert.ok(apart(grabbed, under) < 2e-3, `${grabbed} is now ${under}`);
  } finally {
    await dense.close();
  }
});

gpuTest('a browser without WebGPU is told why there is no map', async () => {
  const without = await open({ prefs: { 'dom.webgpu.enabled': false }, gpu: false });
  try {
    await without.page.goto('/web/index.html');
    await until(without.page,
      () => /needs WebGPU/.test(document.getElementById('message').textContent));
  } finally {
    await without.close();
  }
});

gpuTest('keys turn, zoom and hide the grid lines, and an idle page does not draw', async () => {
  const { page } = browser;
  await page.viewport(900, 600);
  await viewer(page);
  await pause(page, 300);
  const { frames } = await state(page);
  await pause(page, 1000);
  assert.equal((await state(page)).frames, frames);

  await press(page, 'g');
  await until(page, n => +document.getElementById('map').dataset.frames > n, [frames]);
  assert.equal((await state(page)).graticule, false);
  await press(page, '+', '+');
  await until(page, () => JSON.parse(document.getElementById('map').dataset.view).zoom > 1.5);
  await press(page, '0');
  await until(page, () => JSON.parse(document.getElementById('map').dataset.view).zoom === 1);
  await press(page, 'ArrowRight');
  const q = await quaternion(page);
  assert.ok(Math.abs(q[0]) < 0.9999, `${q}`);
  await press(page, ']');
  assert.notDeepEqual(await quaternion(page), q);
});

gpuTest('a resize keeps the view', async () => {
  const { page } = browser;
  await page.viewport(900, 600);
  await viewer(page);
  await press(page, '+', '+', '+');
  await until(page, () => JSON.parse(document.getElementById('map').dataset.view).zoom > 1.9);
  const before = (await state(page)).view;
  await page.viewport(1200, 800);
  await until(page, () => document.getElementById('map').width === 1200);
  await pause(page, 200);
  assert.deepEqual((await state(page)).view, before);
});

gpuTest('pictures and orientations are opened and saved', async () => {
  const { page } = browser;
  await page.viewport(900, 600);
  await viewer(page);
  await writePng(join(files, 'square.png'), 60, 60, () => [10, 200, 10]);
  await writePng(join(files, 'long.png'), 9000, 40, () => [10, 200, 10]);
  await writeFile(join(files, 'bad.png'), 'not a picture');
  const says = async (name, pattern) => {
    await drop(page, `/scratch/${name}`, name);
    await until(page, source => new RegExp(source)
      .test(document.getElementById('message').textContent), [pattern]);
  };
  await says('square.png', 'twice as wide');
  await says('long.png', 'more than the graphics card takes.*8192 by 36');
  await says('bad.png', 'Cannot open bad.png');
  await drop(page, '/scratch/waves.png', 'waves.png');
  await until(page, () => document.getElementById('message').textContent === '');

  const chosen = [0.5, -0.5, 0.5, -0.5];
  await writeFile(join(files, 'chosen.json'), JSON.stringify({ version: 1,
    projection: 'tetra-rect', mesh: 'n16-w0.5-smooth', quaternion: chosen, score: { cut: 0.25 } }));
  await drop(page, '/scratch/chosen.json', 'chosen.json');
  assert.deepEqual(await quaternion(page), chosen);
  await writeFile(join(files, 'other.json'), '{"version": 2}');
  await says('other.json', 'version 2 is not supported');

  // What Save gives, the command line reads.
  const saved = await page.run(async () => {
    const click = HTMLAnchorElement.prototype.click;
    // What writes it is loaded when first asked for.
    const link = new Promise(done => {
      HTMLAnchorElement.prototype.click = function () { done(this); };
    });
    const got = new Promise(done => {
      const make = URL.createObjectURL;
      URL.createObjectURL = blob => { blob.text().then(done); return make(blob); };
    });
    document.getElementById('save').click();
    const { download } = await link;
    HTMLAnchorElement.prototype.click = click;
    return { name: download, text: await got };
  });
  assert.equal(saved.name, 'orientation.json');
  assert.deepEqual(JSON.parse(saved.text).quaternion, chosen);
  assert.deepEqual(JSON.parse(saved.text).score, { cut: 0.25 });
  await writeFile(join(files, 'saved.json'), saved.text);
  execFileSync(made.binary, ['render', join(files, 'waves.png'), '--orientation',
    join(files, 'saved.json'), '--width', '100', '-o', join(files, 'saved.png')],
  { stdio: 'ignore' });
});

gpuTest('a lost device is replaced, with the same picture and view', async () => {
  const { page } = browser;
  await page.viewport(900, 600);
  await viewer(page);
  await drop(page, '/scratch/white.png', 'white.png');
  await pause(page, 500);
  const before = await state(page);
  await page.run(() => document.getElementById('map').loseDevice());
  await until(page, n => +document.getElementById('map').dataset.frames > n
    && document.getElementById('map').dataset.ready !== undefined, [before.frames]);
  assert.deepEqual((await state(page)).view, before.view);
  // The picture is white, so the middle of what is drawn is near white.
  await pause(page, 300);
  await page.screenshot(join(files, 'after.png'));
  const middle = await page.run(async () => {
    const bitmap = await createImageBitmap(await (await fetch('/scratch/after.png')).blob());
    const canvas = new OffscreenCanvas(bitmap.width, bitmap.height);
    const paint = canvas.getContext('2d');
    paint.drawImage(bitmap, 0, 0);
    // Above the middle, clear of the controls; a grid line may cross it.
    const { data } = paint.getImageData(bitmap.width / 2 - 20, bitmap.height / 3, 40, 40);
    return Math.min(...data);
  });
  assert.ok(middle > 150, `${middle}`);
});

// --- The other projections -------------------------------------------------

const OTHERS = ['equal-earth', 'lambert', 'lambert-polar', 'winkel-tripel', 'butterfly',
  'dymaxion'];
// Two places of the map at rest in a window 1100 by 750, with the map between.
const PLACES = {
  'tetra-rect': [[400, 300], [650, 420]],
  'equal-earth': [[400, 300], [650, 420]],
  lambert: [[230, 340], [330, 430]],
  'lambert-polar': [[760, 340], [880, 420]],
  'winkel-tripel': [[400, 300], [650, 420]],
  butterfly: [[250, 330], [180, 420]],
  dymaxion: [[300, 340], [700, 410]],
};

const shown = (page, name) => until(page,
  name => document.getElementById('map').dataset.projection === name, [name]);

async function choose(page, name) {
  await page.run(name => {
    const select = document.getElementById('projection');
    select.value = name;
    select.dispatchEvent(new Event('change'));
  }, [name]);
  await shown(page, name);
}

// What the address holds, once it has settled.
async function address(page) {
  await pause(page, 700);
  const { hash } = await state(page);
  const q = /[#&]q=([^&]+)/.exec(hash)[1].split(',').map(Number);
  return { hash, q };
}

// The point of the globe at CSS pixel (x, y) of the page in projection `name`
// turned by q, worked out with its shader, and how far inside the border it is.
// The tetrahedral map is in the frame that the address says.
const pointAt = (page, name, q, x, y) => page.run(async (name, q, x, y) => {
  const { createRenderer } = await import('/web/renderer.js');
  const { library } = await import('/web/projections/start.js');
  const g = await import('/web/geometry.js');
  window.testRenderer ??= await createRenderer('rgba8unorm', () => {});
  const map = name === 'tetra-rect' ? null
    : await (window.testLibrary ??= await library(g)).load(name, null, window.testRenderer);
  const canvas = document.getElementById('map');
  const view = JSON.parse(canvas.dataset.view);
  const slide = map ? null : /slide=([^&]+)/.exec(location.hash)?.[1] ?? null;
  const box = slide === null ? map?.box
    : (await import('/web/projections/frame.js')).wideFrame(+slide, g).box;
  const point = g.toPlane(view, canvas.width, canvas.height,
    x * devicePixelRatio, y * devicePixelRatio, box);
  const got = await window.testRenderer.inverse(
    Float32Array.from(point), g.matrix(q), map?.kind, slide === null ? null : +slide);
  return [...got];
}, [name, q, x, y]);
const globe = async (...args) => (await pointAt(...args)).slice(0, 3);

// What is on the map's canvas, read in the frame that draws it: see
// flow.test.mjs.
const pixels = page => page.run(() => new Promise(done => {
  const canvas = document.getElementById('map');
  for (const key of 'gg') canvas.dispatchEvent(new KeyboardEvent('keydown', { key }));
  requestAnimationFrame(() => done(canvas.toDataURL()));
}));

const drag = (page, ...places) => mouse(page, ['pointerMove', ...places[0]], ['pointerDown'],
  ...places.slice(1).map(place => ['pointerMove', ...place]), ['pointerUp']);

gpuTest('the picker is worked by keyboard, and says what each map is', async () => {
  const { page } = browser;
  await page.viewport(1100, 750);
  await viewer(page);
  const options = await page.run(() =>
    [...document.getElementById('projection').options].map(o => [o.value, o.text]));
  assert.deepEqual(options.map(([name]) => name), ['tetra-rect', ...OTHERS]);
  const about = () => page.run(() => [document.getElementById('about').textContent,
    document.getElementById('find').disabled, document.getElementById('export').disabled,
    document.getElementById('projection').getAttribute('aria-label')]);
  const [first] = await about();
  assert.match(first, /inspired by the AuthaGraph/);
  await page.run(() => document.getElementById('projection').focus());
  for (const [name, title] of options.slice(1)) {
    await page.act([{ type: 'key', id: 'keys',
      actions: [{ type: 'keyDown', value: '\uE015' }, { type: 'keyUp', value: '\uE015' }] }]);
    await shown(page, name);
    const [line, find, save, label] = await about();
    assert.equal(line, `${title}.`);
    assert.deepEqual([find, save, label], [false, false, 'Projection']);
    assert.equal((await address(page)).hash, `#p=${name}&q=1,0,0,0`);
  }
  await choose(page, 'tetra-rect');
  assert.deepEqual(await about(), [first, false, false, 'Projection']);
});

for (const [name, frame = ''] of [['tetra-rect'], ['tetra-rect', '&slide=0.8125'],
  ...OTHERS.map(name => [name])]) {
  const label = frame ? `${name}, wide` : name;
  gpuTest(`${label}: a drag keeps the grabbed point under the cursor, and the keys work`, async () => {
    const { page } = browser;
    await page.viewport(1100, 750);
    await viewer(page, `#p=${name}&q=1,0,0,0${frame}`);
    const [from, to] = PLACES[name];
    const rest = [1, 0, 0, 0];
    for (const place of [from, to]) assert.ok((await pointAt(page, name, rest, ...place))[3] >= 0);
    const grabbed = await globe(page, name, rest, ...from);
    await drag(page, from, to.map((v, i) => (v + from[i]) / 2), to);
    const { q } = await address(page);
    assert.ok(Math.abs(q[0]) < 0.999, `the globe did not turn: ${q}`);
    const under = await globe(page, name, q, ...to);
    // A pixel here is about 6e-3 radians.
    assert.ok(apart(grabbed, under) < 2e-3, `${grabbed} is now ${under}`);

    // Zoomed about the cursor, and dragged there.
    await page.act([{ type: 'wheel', id: 'wheel', actions: [
      { type: 'scroll', x: from[0], y: from[1], deltaX: 0, deltaY: -500 }] }]);
    await until(page, () => JSON.parse(document.getElementById('map').dataset.view).zoom > 2);
    const zoomed = await globe(page, name, q, ...from);
    const near = from.map(v => v + 40);
    await drag(page, from, near);
    const turned = (await address(page)).q;
    const now = await globe(page, name, turned, ...near);
    assert.ok(apart(zoomed, now) < 2e-3, `${zoomed} is now ${now}`);

    await press(page, '0');
    await until(page, () => JSON.parse(document.getElementById('map').dataset.view).zoom === 1);
    let last = turned;
    for (const key of ['ArrowLeft', 'ArrowRight', 'ArrowUp', 'ArrowDown', '[', ']']) {
      await press(page, key);
      const next = (await address(page)).q;
      const turn = 2 * Math.acos(Math.min(1, Math.abs(next.reduce((s, v, i) => s + v * last[i], 0))));
      // 40 pixels of a map a few units wide, or five degrees.
      assert.ok(turn > 0.02 && turn < 0.6, `${key} turned ${turn}`);
      last = next;
    }
  });
}

gpuTest('a drag from outside, off the map or across a gap does not jump', async () => {
  const { page } = browser;
  await page.viewport(1100, 750);
  const [name, rest] = ['lambert', [1, 0, 0, 0]];
  const [a, near, b, c] = [[230, 340], [260, 360], [800, 420], [850, 360]];
  const outside = [550, 130];
  const after = async (...places) => {
    await viewer(page, `#p=${name}&q=1,0,0,0`);
    await drag(page, ...places);
    return address(page);
  };
  await viewer(page, `#p=${name}&q=1,0,0,0`);
  assert.ok((await pointAt(page, name, rest, ...outside))[3] < 0);
  // Outside all the way: nothing turns.
  assert.deepEqual((await after(outside, [550, 600], [20, 100])).q, rest);
  const once = await after(a, near);
  assert.notDeepEqual(once.q, rest);
  // Off the map and on again, far off: as if the pointer had stopped before.
  assert.equal((await after(a, near, outside, b)).hash, once.hash);
  // In one step from one disc to the other.
  assert.equal((await after(a, near, b)).hash, once.hash);
  // And from there on the globe is held again.
  const grabbed = await globe(page, name, once.q, ...b);
  const last = await after(a, near, outside, b, c);
  assert.ok(apart(grabbed, await globe(page, name, last.q, ...c)) < 2e-3);
  // Begun outside, it takes hold on coming in.
  const entered = await globe(page, name, rest, ...a);
  const came = await after(outside, a, near);
  assert.ok(apart(entered, await globe(page, name, came.q, ...near)) < 2e-3);
});

gpuTest('the wide frame comes by a link or a file, is kept, and gives way', async () => {
  const { page } = browser;
  await page.viewport(900, 600);
  const link = '#p=tetra-rect&q=0.5,-0.5,0.5,-0.5&slide=0.8125';
  // The middle of each frame, which a view shows the whole of at rest.
  const [classic, wide] = [[Math.sqrt(3) / 2, 0.5], [1, Math.sqrt(3) / 4]];
  const shows = async (hash, [x, y]) => {
    await until(page, (hash, x, y) => {
      const view = JSON.parse(document.getElementById('map').dataset.view ?? '{}');
      return location.hash === hash && view.zoom === 1
        && Math.abs(view.x - x) < 1e-9 && Math.abs(view.y - y) < 1e-9;
    }, [hash, x, y]);
  };
  const go = hash => page.run(hash => { location.hash = hash; }, [hash]);
  await viewer(page, link);
  await shows(link, wide);
  await choose(page, 'lambert');
  await choose(page, 'tetra-rect');
  await shows(link, wide);
  // A classic link, in each of its forms.
  await go('#q=1,0,0,0');
  await shows('#q=1,0,0,0', classic);
  await go('#p=tetra-rect&q=1,0,0,0&slide=0');
  await shows('#p=tetra-rect&q=1,0,0,0&slide=0', wide);
  await go('#p=tetra-rect&q=0,1,0,0');
  await shows('#q=0,1,0,0', classic);
  await go(link);
  await shows(link, wide);
  await page.run(() => document.getElementById('reset').click());
  await shows('#q=1,0,0,0', classic);
  // From another projection, a wide link brings the frame with it.
  await choose(page, 'lambert');
  await go(link);
  await shows(link, wide);

  // A file of the wide frame opens in it, and saves as it was.
  await go('#q=1,0,0,0');
  await shows('#q=1,0,0,0', classic);
  const file = { version: 1, projection: 'tetra-rect', mesh: 'n16-w0.5-smooth', frame: 'wide',
    slide: 1.703125, quaternion: [0.5, 0.5, -0.5, 0.5] };
  await writeFile(join(files, 'wide.json'), JSON.stringify(file));
  await drop(page, '/scratch/wide.json', 'wide.json');
  await shows('#p=tetra-rect&q=0.5,0.5,-0.5,0.5&slide=1.703125', wide);
  const saved = await page.run(async () => {
    const got = new Promise(done => {
      const make = URL.createObjectURL;
      URL.createObjectURL = blob => { blob.text().then(done); return make(blob); };
    });
    HTMLAnchorElement.prototype.click = () => {};
    document.getElementById('save').click();
    return got;
  });
  assert.deepEqual(JSON.parse(saved), file);
  // And a classic one's file has neither.
  await writeFile(join(files, 'classic.json'), JSON.stringify({ version: 1,
    projection: 'tetra-rect', mesh: 'n16-w0.5-smooth', quaternion: [1, 0, 0, 0] }));
  await drop(page, '/scratch/classic.json', 'classic.json');
  await shows('#q=1,0,0,0', classic);
});

gpuTest('each projection keeps its own turn and view', async () => {
  const { page } = browser;
  await page.viewport(900, 600);
  await viewer(page, '#q=0.5,-0.5,0.5,-0.5');
  await choose(page, 'winkel-tripel');
  assert.equal((await address(page)).hash, '#p=winkel-tripel&q=1,0,0,0');
  await press(page, '+', '+', 'ArrowRight');
  const turned = await address(page);
  const { view } = await state(page);
  assert.ok(view.zoom > 1.5);
  await choose(page, 'butterfly');
  assert.equal((await state(page)).view.zoom, 1);
  assert.deepEqual((await address(page)).q, [1, 0, 0, 0]);
  await choose(page, 'winkel-tripel');
  assert.equal((await address(page)).hash, turned.hash);
  assert.deepEqual((await state(page)).view, view);
  await choose(page, 'tetra-rect');
  assert.equal((await address(page)).hash, '#q=0.5,-0.5,0.5,-0.5');
  assert.equal((await state(page)).view.zoom, 1);

  // A resize keeps it, and Reset returns to rest.
  await choose(page, 'winkel-tripel');
  await page.viewport(1200, 800);
  await until(page, () => document.getElementById('map').width === 1200);
  await pause(page, 200);
  assert.deepEqual((await state(page)).view, view);
  await page.run(() => document.getElementById('reset').click());
  assert.equal((await address(page)).hash, '#p=winkel-tripel&q=1,0,0,0');
  assert.equal((await state(page)).view.zoom, 1);

  // A lost card gives it back.
  await press(page, 'ArrowUp', '+');
  const before = await address(page);
  const drawn = await pixels(page);
  const kept = await state(page);
  await page.run(() => document.getElementById('map').loseDevice());
  await until(page, n => +document.getElementById('map').dataset.frames > n
    && document.getElementById('map').dataset.ready !== undefined, [kept.frames]);
  await shown(page, 'winkel-tripel');
  assert.equal((await address(page)).hash, before.hash);
  assert.deepEqual((await state(page)).view, kept.view);
  assert.equal(await pixels(page), drawn);
});

gpuTest('the address carries the projection and the net', async () => {
  const { page } = browser;
  await page.viewport(900, 600);
  const tree = [-1, 0, 3, 4, 0, 0, 10, 11, 13, 4, 5, 16, 7, 18, 5, 10, 15, 16, 17, 15];
  const link = `#p=dymaxion&q=0.5,-0.5,0.5,-0.5&net=2.0943951023931953,${tree}`;
  await viewer(page, link);
  await shown(page, 'dymaxion');
  assert.equal((await address(page)).hash, link);
  await press(page, 'ArrowRight');
  const turned = await address(page);
  assert.ok(turned.hash.endsWith(`&net=2.0943951023931953,${tree}`), turned.hash);
  // The link shows the same again.
  await viewer(page, turned.hash);
  await shown(page, 'dymaxion');
  assert.equal((await address(page)).hash, turned.hash);
  // An old link is the tetrahedral rectangle's, whatever is shown.
  await page.run(() => { location.hash = '#q=0,0.6,0,0.8'; });
  await shown(page, 'tetra-rect');
  assert.equal((await address(page)).hash, '#q=0,0.6,0,0.8');
  await page.run(() => { location.hash = '#p=lambert-polar&q=0,1,0,0'; });
  await shown(page, 'lambert-polar');
  assert.equal((await address(page)).hash, '#p=lambert-polar&q=0,1,0,0');
  // Nonsense changes nothing.
  await page.run(() => { location.hash = '#p=mollweide&q=1,0,0,0'; });
  await pause(page, 300);
  assert.equal((await state(page)).hash, '#p=mollweide&q=1,0,0,0');
  assert.equal(await page.run(() => document.getElementById('map').dataset.projection),
    'lambert-polar');
});

// Presses Save and gives what would have been downloaded.
const saved = page => page.run(async () => {
  const click = HTMLAnchorElement.prototype.click;
  const link = new Promise(done => {
    HTMLAnchorElement.prototype.click = function () { done(this); };
  });
  const make = URL.createObjectURL;
  const got = new Promise(done => {
    URL.createObjectURL = blob => { blob.text().then(done); return make(blob); };
  });
  document.getElementById('save').click();
  const { download } = await link;
  HTMLAnchorElement.prototype.click = click;
  URL.createObjectURL = make;
  return { name: download, text: await got };
});

gpuTest('orientation files of every projection are opened, kept and saved', async () => {
  const { page } = browser;
  await page.viewport(900, 600);
  await viewer(page);
  const chosen = [0.5, -0.5, 0.5, -0.5];
  const net = { tree_parent: [-1, 0, 3, 4, 0, 0, 10, 11, 13, 4, 5, 16, 7, 18, 5, 10, 15, 16, 17, 15],
    angle: 1.25 };
  for (const name of [...OTHERS, 'tetra-rect']) {
    const file = { version: 1, projection: name, ...name === 'tetra-rect' && { mesh: 'n16-w0.5-smooth' },
      quaternion: chosen, ...name === 'dymaxion' && { net }, score: { cut: 0.25 } };
    await writeFile(join(files, `${name}.json`), JSON.stringify(file));
    await drop(page, `/scratch/${name}.json`, `${name}.json`);
    await shown(page, name);
    assert.equal(await page.run(() => document.getElementById('projection').value), name);
    const { name: called, text } = await saved(page);
    assert.equal(called, 'orientation.json');
    assert.deepEqual(JSON.parse(text), file);
    await writeFile(join(files, `saved-${name}.json`), text);
    execFileSync(made.binary, ['render', join(files, 'waves.png'), '--orientation',
      join(files, `saved-${name}.json`), '--width', '100', '-o', join(files, 'saved.png')],
    { stdio: 'ignore' });
  }
  // The Dymaxion's net is kept while another is shown, and a file without one
  // is drawn in the standard one.
  await choose(page, 'dymaxion');
  assert.deepEqual(JSON.parse((await saved(page)).text).net, net);
  assert.match((await address(page)).hash, /&net=1\.25,-1,0,3,/);
  await writeFile(join(files, 'plain.json'),
    JSON.stringify({ version: 1, projection: 'dymaxion', quaternion: chosen }));
  await drop(page, '/scratch/plain.json', 'plain.json');
  await until(page, () => !location.hash.includes('net='));
  assert.equal(JSON.parse((await saved(page)).text).net, undefined);
  // A bad net is refused, and what was shown stays.
  await writeFile(join(files, 'bad-net.json'), JSON.stringify({ version: 1, projection: 'dymaxion',
    quaternion: chosen, net: { ...net, tree_parent: net.tree_parent.map(() => -1) } }));
  await choose(page, 'lambert');
  await drop(page, '/scratch/bad-net.json', 'bad-net.json');
  await until(page, () => /Cannot open bad-net.json: "net": .*not 20/
    .test(document.getElementById('message').textContent));
  assert.equal(await page.run(() => document.getElementById('map').dataset.projection), 'lambert');
});

gpuTest('the console is quiet', async () => {
  const errors = browser.page.log().filter(line => /^(error|warn)/.test(line));
  assert.deepEqual(errors, []);
});
