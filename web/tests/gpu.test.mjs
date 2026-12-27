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
    let link;
    const click = HTMLAnchorElement.prototype.click;
    HTMLAnchorElement.prototype.click = function () { link = this; };
    const got = new Promise(done => {
      const make = URL.createObjectURL;
      URL.createObjectURL = blob => { blob.text().then(done); return make(blob); };
    });
    document.getElementById('save').click();
    HTMLAnchorElement.prototype.click = click;
    return { name: link.download, text: await got };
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

gpuTest('the console is quiet', async () => {
  const errors = browser.page.log().filter(line => /^(error|warn)/.test(line));
  assert.deepEqual(errors, []);
});
