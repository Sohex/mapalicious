// Finding the best view and saving a picture, driven through the real page: the
// land shown and mended, the solve and its cancelling, the files saved. It needs
// what the page loads built (scripts/build-web.sh, which this runs). Skips
// without a WebGPU browser; see harness.mjs for the settings.
//
//   node --test web/tests/flow.test.mjs

import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import { copyFile, readFile, rm, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import { open, root, scratch } from './harness.mjs';
import { writePng } from './png.mjs';
import { caller, prepare } from './suite.mjs';

let files, browser, binary;

// Nothing to fetch the wasm from, to show what the page does without it.
const WITHOUT_WASM = {
  file: 'ondemand/start.js', name: 'no wasm',
  from: '../pkg/mapalicious_wasm.js', to: '../pkg/missing.js',
};

const WITHOUT_PROJECTIONS = {
  file: 'main.js', name: 'no projections',
  from: './projections/start.js', to: './projections/missing.js',
};

before(async () => {
  files = await scratch();
  browser = await open({ files, breakages: [WITHOUT_WASM, WITHOUT_PROJECTIONS] });
  if (browser.skip) return;
  // Builds the command line and what the page loads.
  ({ binary } = await prepare(files));
  for (const name of ['earth-blue-marble.jpg', 'earth-natural-earth.jpg',
    'earth-natural-earth_land.png', 'synth-political.png']) {
    await copyFile(join(root, 'fixtures/testworlds', name), join(files, name));
  }
}, { timeout: 900_000 });

after(async () => {
  await browser?.close?.();
  await rm(files, { recursive: true, force: true });
});

const gpuTest = (name, body) => test(name, { timeout: 300_000 }, async t => {
  if (browser.skip) return t.skip(browser.skip);
  await body(t);
});

// Waits in the page until `test`, a function there, is true of `args`.
async function until(test, ...args) {
  const ok = await browser.page.run(async (source, args) => {
    const test = (0, eval)(source);
    const start = performance.now();
    while (!test(...args)) {
      if (performance.now() - start > 90_000) return false;
      await new Promise(done => setTimeout(done, 30));
    }
    return true;
  }, [String(test), args], 100_000);
  assert.ok(ok, `never true: ${test} of ${args}`);
}

const run = (fn, ...args) => browser.page.run(fn, args);
const pause = ms => run(ms => new Promise(done => setTimeout(done, ms)), ms);

async function viewer(prefix = '', hash = '#q=1,0,0,0') {
  await browser.page.goto('/web/tests/blank.html');
  await browser.page.goto(`${prefix}/web/index.html${hash}`);
  await until(() => document.getElementById('map').dataset.ready !== undefined);
  // What is saved is kept rather than downloaded.
  await run(() => {
    window.saved = [];
    const make = URL.createObjectURL.bind(URL);
    let last;
    URL.createObjectURL = blob => { last = blob; return make(blob); };
    HTMLAnchorElement.prototype.click = function () {
      window.saved.push({ name: this.download, blob: last });
    };
  });
}

// Gives the file at `url` to the page as if dropped, or to the input `id`.
const give = (url, name, id) => run(async (url, name, id) => {
  const data = new DataTransfer();
  const blob = await (await fetch(url)).blob();
  data.items.add(new File([blob], name, { type: blob.type || 'image/png' }));
  if (!id) {
    dispatchEvent(new DragEvent('drop', { dataTransfer: data, cancelable: true }));
  } else {
    const input = document.getElementById(id);
    input.files = data.files;
    input.dispatchEvent(new Event('change'));
  }
}, url, name, id ?? null);

// Opens a picture and waits until it is the one drawn. A frame alone does not
// tell: one asked for earlier may come late.
async function picture(name) {
  const frames = await run(() => +document.getElementById('map').dataset.frames);
  await give(`/scratch/${name}`, name);
  await until(n => +document.getElementById('map').dataset.frames > n
    && !document.getElementById('message').textContent.startsWith('Opening'), frames);
}

const click = id => run(id => document.getElementById(id).click(), id);
const text = id => run(id => document.getElementById(id)?.textContent ?? null, id);
const panel = () => run(() => document.getElementById('panel')?.textContent ?? '');
const title = () => run(() => document.querySelector('#panel h2')?.textContent ?? null);

// Waits for the step of this title, with nothing under way.
const step = name => until(name => document.querySelector('#panel h2')?.textContent === name
  && !document.querySelector('#panel button:disabled:not(#undo)'), name);

// Presses a button of the land step and waits for what is shown to have changed.
async function mend(id) {
  const before = await panel();
  await click(id);
  await until(before => document.getElementById('panel').textContent !== before
    && !document.querySelector('#invert:disabled'), before);
}

const share = async () => +/([\d.]+)% of the globe is land/.exec(await text('land-summary'))[1];

const orientation = async () => {
  await pause(700);
  return run(() => location.hash);
};

// What is on the map's canvas, as the page draws it, saved as `name`. It is
// read in the frame that draws it, which the grid lines going off and on asks
// for. (A headless Firefox's screenshot shows a WebGPU canvas that has been
// left alone as black.)
const screenshot = async name => {
  const encoded = await run(() => new Promise(done => {
    const canvas = document.getElementById('map');
    for (const key of 'gg') canvas.dispatchEvent(new KeyboardEvent('keydown', { key }));
    requestAnimationFrame(() => done(canvas.toDataURL().split(',')[1]));
  }));
  await writeFile(join(files, name), Buffer.from(encoded, 'base64'));
  return `/scratch/${name}`;
};

const differ = (got, want) => run(async (got, want) =>
  (await import('/web/tests/parity.js')).differ({ got, want }), got, want);

// The last thing saved, written into the scratch directory as `name`.
async function lastSaved(name) {
  const [label, encoded] = await run(async () => {
    const { name, blob } = window.saved.at(-1);
    const bytes = new Uint8Array(await blob.arrayBuffer());
    let binary = '';
    for (let i = 0; i < bytes.length; i += 0x8000) {
      binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
    }
    return [name, btoa(binary)];
  });
  await writeFile(join(files, name), Buffer.from(encoded, 'base64'));
  return label;
}

// The globe's point at the middle of the map at rest, which Enter and a click
// there flip, asked of the shader.
const middle = () => run(async () => {
  const { createRenderer } = await import('/web/renderer.js');
  const g = await import('/web/geometry.js');
  const gpu = await createRenderer('rgba8unorm', () => {});
  const got = await gpu.inverse(Float32Array.of(g.HOME.x, g.HOME.y), g.matrix(g.IDENTITY));
  gpu.device.destroy();
  return [got[0], got[1], got[2]];
});

// Three round islands in a blue sea, the first about `at`. Their radii in
// degrees; each covers (1 - cos r) / 2 of the globe.
const CAPS = [25, 40, 30];
const cap = r => (1 - Math.cos(r * Math.PI / 180)) / 2 * 100;

async function islands(at) {
  const [x, y, z] = at;
  // Far from the first and from one another.
  const centres = [at, [-x, -y, -z], [z, x, y]];
  const colours = [[80, 140, 60], [170, 140, 90], [120, 110, 70]];
  await writePng(join(files, 'islands.png'), 1024, 512, (col, row) => {
    const lon = (col + 0.5) / 1024 * 2 * Math.PI - Math.PI;
    const lat = Math.PI / 2 - (row + 0.5) / 512 * Math.PI;
    const v = [Math.cos(lat) * Math.sin(lon), Math.sin(lat), Math.cos(lat) * Math.cos(lon)];
    const found = centres.findIndex((c, i) =>
      v[0] * c[0] + v[1] * c[1] + v[2] * c[2] > Math.cos(CAPS[i] * Math.PI / 180));
    return found < 0 ? [30, 70, 150] : colours[found];
  });
}

gpuTest('the land is found, shown, and mended by colour, by place and whole', async t => {
  await browser.page.viewport(1100, 750);
  await viewer();
  const at = await middle();
  const [x, y, z] = at;
  const apart = (a, b) => Math.acos(a[0] * b[0] + a[1] * b[1] + a[2] * b[2]) * 180 / Math.PI;
  // The test needs the islands clear of one another.
  assert.ok(apart(at, [z, x, y]) > 55 && apart([-x, -y, -z], [z, x, y]) > 70, `${at}`);
  await islands(at);
  await picture('islands.png');
  await click('find');
  await step('Check the land');
  // There is no ice to choose about.
  assert.equal(await text('ice-0'), null);
  // One button of each name: the page's gives way to the box's.
  assert.equal(await run(() => document.getElementById('find').offsetParent), null);
  // The mark of the place Enter flips is set at the middle of the map, to show
  // when the map has the keyboard. (A headless Firefox never counts the page as
  // focused, so whether it then shows is not seen here.)
  const [ready, off] = await run(() => {
    const mark = document.getElementById('mark');
    const { width, height } = document.getElementById('map').getBoundingClientRect();
    return [mark.classList.contains('shown'),
      [parseFloat(mark.style.left) - width / 2, parseFloat(mark.style.top) - height / 2]];
  });
  assert.ok(ready && Math.hypot(...off) <= 1, `${ready} ${off}`);
  const all = cap(25) + cap(40) + cap(30);
  assert.ok(Math.abs(await share() - all) <= 0.6, `${await share()} is not ${all}`);
  assert.match(await panel(), /from the look of the picture.*Confidence (fair|high)/s);
  // Nothing is solved until asked.
  await pause(1000);
  assert.equal(await title(), 'Check the land');
  assert.equal(await text('solve'), 'Find the best view');

  // The tint shows, and goes away when not wanted.
  await click('tint');
  const untinted = await screenshot('untinted.png');
  await click('tint');
  const again = await screenshot('again.png');
  const shown = await differ(again, untinted);
  t.diagnostic(`tint: mean ${shown.mean.toFixed(1)} levels`);
  assert.ok(shown.mean > 8, JSON.stringify(shown));


  // A click on the map flips the island under it, and no other.
  const box = await run(() => {
    const { width, height } = document.getElementById('map').getBoundingClientRect();
    return [Math.round(width / 2), Math.round(height / 2)];
  });
  const before = await panel();
  await browser.page.act([{ type: 'pointer', id: 'mouse', parameters: { pointerType: 'mouse' },
    actions: [{ type: 'pointerMove', x: box[0], y: box[1] }, { type: 'pointerDown', button: 0 },
      { type: 'pointerUp', button: 0 }] }]);
  await until(before => document.getElementById('panel').textContent !== before, before);
  assert.ok(Math.abs(await share() - (all - cap(25))) <= 0.6, `${await share()}`);
  // A drag turns the globe and flips nothing.
  const flipped = await panel();
  const turned = await orientation();
  await browser.page.act([{ type: 'pointer', id: 'mouse', parameters: { pointerType: 'mouse' },
    actions: [{ type: 'pointerMove', x: box[0], y: box[1] }, { type: 'pointerDown', button: 0 },
      { type: 'pointerMove', x: box[0] + 90, y: box[1] + 40 }, { type: 'pointerUp', button: 0 }] }]);
  assert.notEqual(await orientation(), turned);
  assert.equal(await panel(), flipped);

  await mend('undo');
  assert.ok(Math.abs(await share() - all) <= 0.6, `${await share()}`);
  // By keyboard, the place in the middle of the view.
  await click('reset');
  const reset = await panel();
  await run(() => document.getElementById('map').dispatchEvent(
    new KeyboardEvent('keydown', { key: 'Enter' })));
  await until(before => document.getElementById('panel').textContent !== before, reset);
  assert.ok(Math.abs(await share() - (all - cap(25))) <= 0.6, `${await share()}`);
  await mend('undo');

  await mend('invert');
  assert.ok(Math.abs(await share() - (100 - all)) <= 0.6, `${await share()}`);
  await mend('invert');

  // The first group is the sea, the largest: flipping it makes all the land.
  assert.equal(await run(() => document.getElementById('group-0').getAttribute('aria-pressed')), 'false');
  await mend('group-0');
  assert.equal(await share(), 100);
  assert.equal(await run(() => document.getElementById('group-0').getAttribute('aria-pressed')), 'true');
  await mend('group-0');
  assert.ok(Math.abs(await share() - all) <= 0.6);
  // Focus stays on what was pressed.
  await run(() => document.getElementById('group-0').focus());
  await mend('group-0');
  assert.equal(await run(() => document.activeElement.id), 'group-0');

  // With everything land there is nothing to solve, which is said.
  await click('solve');
  await until(() => /Cannot solve: there is nothing to solve for/.test(
    document.querySelector('#panel [role=alert]')?.textContent));
  await click('close');
  assert.equal(await title(), null);
  assert.equal(await run(() => document.getElementById('map').clientWidth), 1100);
  assert.notEqual(await run(() => document.getElementById('find').offsetParent), null);
});

// A green island, a disc of ice with a hard edge and another, of sea ice, that
// fades out from 14 degrees to 26, all clear of one another in a blue sea.
async function iceFloes() {
  const [island, hard, soft] = [[1, 0, 0], [0, 0, 1], [-1, 0, 0]];
  const sea = [30, 70, 150], white = [242, 244, 246];
  await writePng(join(files, 'ice.png'), 1024, 512, (col, row) => {
    const lon = (col + 0.5) / 1024 * 2 * Math.PI - Math.PI;
    const lat = Math.PI / 2 - (row + 0.5) / 512 * Math.PI;
    const v = [Math.cos(lat) * Math.sin(lon), Math.sin(lat), Math.cos(lat) * Math.cos(lon)];
    const from = c => Math.acos(Math.min(1, v[0] * c[0] + v[1] * c[1] + v[2] * c[2]))
      * 180 / Math.PI;
    if (from(island) < 35) return [80, 140, 60];
    if (from(hard) < 25) return white;
    const fade = Math.min(1, Math.max(0, (26 - from(soft)) / 12));
    return sea.map((c, i) => Math.round(c + (white[i] - c) * fade));
  });
}

gpuTest('ice is taken for land or sea as chosen, by keyboard too, and undone', async t => {
  await browser.page.viewport(1100, 750);
  await viewer();
  await iceFloes();
  await picture('ice.png');
  await click('find');
  await step('Check the land');
  const checked = () => run(() => [0, 1, 2].findIndex(
    i => document.getElementById(`ice-${i}`).checked));
  assert.equal(await checked(), 0);
  // As found, the hard ice is land and the sea ice sea.
  const found = cap(35) + cap(25);
  assert.ok(Math.abs(await share() - found) <= 0.6, `${await share()} is not ${found}`);

  await mend('ice-2');
  assert.equal(await checked(), 2);
  assert.ok(Math.abs(await share() - cap(35)) <= 0.6, `${await share()}`);
  await mend('ice-1');
  // All the pale of both: more than as found, by no more than the sea ice has.
  const all = await share();
  t.diagnostic(`ice as land: ${all}%, as found ${found.toFixed(1)}%`);
  assert.ok(all > found + 0.5 && all < found + cap(26), `${all}`);

  // Another mend stays when the ice changes, and each is undone by itself.
  const near = async want => assert.ok(Math.abs(await share() - want) <= 1,
    `${await share()} is not ${want}`);
  // Turned about, what was taken for land is sea, and the choice says so.
  await mend('invert');
  assert.equal(await checked(), 2);
  await near(100 - all);
  await mend('ice-1');
  await near(100 - cap(35));
  await mend('invert');
  assert.equal(await checked(), 2);
  await near(cap(35));
  for (const [choice, want] of [[1, 100 - cap(35)], [2, 100 - all], [1, all], [2, cap(35)],
    [0, found]]) {
    // Not every step back changes what is shown.
    await click('undo');
    await pause(1000);
    await until(() => !document.querySelector('#invert:disabled'));
    assert.equal(await checked(), choice);
    await near(want);
  }
  assert.equal(await run(() => document.getElementById('undo').disabled), true);

  // The arrow keys move between the three, and focus goes with them.
  await run(() => document.getElementById('ice-0').focus());
  const press = async key => {
    const before = await panel();
    await browser.page.act([{ type: 'key', id: 'keys',
      actions: [{ type: 'keyDown', value: key }, { type: 'keyUp', value: key }] }]);
    await until(before => document.getElementById('panel').textContent !== before
      && !document.querySelector('#invert:disabled'), before);
  };
  const [down, up] = ['\uE015', '\uE013'];
  await press(down);
  assert.equal(await checked(), 1);
  await press(down);
  assert.equal(await checked(), 2);
  assert.equal(await run(() => document.activeElement.id), 'ice-2');
  await press(up);
  assert.equal(await checked(), 1);
  assert.equal(await run(() => document.activeElement.id), 'ice-1');
});

gpuTest('solving, cancelling, and saving the orientation and the picture', async t => {
  await browser.page.viewport(2000, 1155);
  await viewer();
  await picture('earth-blue-marble.jpg');
  await click('find');
  await step('Check the land');

  const before = await orientation();
  await click('solve');
  await step('Finding the best view');
  await click('cancel');
  await step('Check the land');
  await pause(3000);
  assert.equal(await title(), 'Check the land');
  assert.equal(await orientation(), before);

  await click('solve');
  await arrived();
  assert.notEqual(await orientation(), before);
  const verdict = await text('verdict');
  assert.match(verdict, /of the map's cut is land.*stretched by.*Missized land: .*Within the limits/s);

  // The orientation saved holds the score, and the command line gets the same.
  await click('save-orientation');
  // What writes it is loaded when first asked for.
  await until(() => window.saved.length > 0);
  assert.equal(await lastSaved('solved.json'), 'orientation.json');
  const solved = JSON.parse(await readFile(join(files, 'solved.json'), 'utf8'));
  assert.ok(solved.score.cut <= 0.11 && solved.score.misscaled_local <= 0.09,
    JSON.stringify(solved.score));
  assert.deepEqual([solved.score.max_missized, solved.score.missized_scope, solved.score.priority],
    [0.09, 'local', 'shapes']);
  const native = spawnSync(binary, ['solve', join(files, 'earth-blue-marble.jpg'),
    '-o', join(files, 'native.json')], { encoding: 'utf8' });
  assert.equal(native.status, 0, native.stderr);
  const cli = JSON.parse(await readFile(join(files, 'native.json'), 'utf8'));
  assert.equal(solved.frame, cli.frame);
  // A file of the page's holds what one of the command line's does.
  const fields = file => [Object.keys(file).sort(), Object.keys(file.score).sort()];
  assert.deepEqual(fields(solved), fields(cli));
  // Shape and cut together, as the search weighs them (search.rs).
  const [ours, theirs] = [solved, cli].map(o => o.score.shape_excess + 0.1 * o.score.cut);
  t.diagnostic(`shape ${solved.score.shape_excess.toFixed(5)} cut ${solved.score.cut.toFixed(4)}, `
    + `the command line's ${cli.score.shape_excess.toFixed(5)} and ${cli.score.cut.toFixed(4)}`);
  // A JPEG is not decoded alike by the two.
  assert.ok(ours < theirs + 0.002, verdict);

  // Held to the wide frame, for a picture of a map that is slid. The frame is
  // named without its slide, which the file has.
  await click('back');
  await step('Check the land');
  await hold(2);
  await click('solve');
  await arrived();
  assert.match(await text('verdict'), /^The wide frame\d/);
  await run(() => { window.saved = []; });
  await click('save-orientation');
  await until(() => window.saved.length > 0);
  await lastSaved('solved.json');
  assert.equal(JSON.parse(await readFile(join(files, 'solved.json'), 'utf8')).frame, 'wide');

  // The picture saved is the command line's, and what is on screen.
  await click('save-picture');
  await step('Save a picture');
  await run(() => { document.getElementById('width').value = '2000';
    document.getElementById('width').dispatchEvent(new Event('change')); });
  const start = Date.now();
  await click('save-png');
  await until(() => /Saved map.png, 2000 by 866/.test(
    document.getElementById('save-status').textContent));
  t.diagnostic(`saved 2000 wide in ${Date.now() - start} ms`);
  assert.equal(await lastSaved('map.png'), 'map.png');
  execFileSync(binary, ['render', join(files, 'earth-blue-marble.jpg'), '--orientation',
    join(files, 'solved.json'), '--width', '2000', '-o', join(files, 'cli.png')], { stdio: 'ignore' });
  const against = await differ('/scratch/map.png', '/scratch/cli.png');
  t.diagnostic(`against the command line: mean ${against.mean.toFixed(3)}, over 8 levels `
    + `${(100 * against.over).toFixed(3)}%`);
  assert.ok(against.mean < 0.6 && against.over < 0.01, JSON.stringify(against));

  // Back to the answer, and then the map alone on the screen.
  await click('done');
  await step('The best view');
  await click('close');
  await run(() => { document.querySelector('footer').style.display = 'none'; });
  await browser.page.viewport(2000, 866);
  const screen = await differ(await screenshot('screen.png'), '/scratch/map.png');
  t.diagnostic(`against the screen: mean ${screen.mean.toFixed(3)}, over 8 levels `
    + `${(100 * screen.over).toFixed(3)}%`);
  assert.ok(screen.mean < 0.6 && screen.over < 0.01, JSON.stringify(screen));
});

gpuTest('land that is in doubt is not solved on without a person saying so', async () => {
  await browser.page.viewport(390, 760);
  await viewer();
  await picture('earth-natural-earth.jpg');
  const before = await orientation();
  await click('find');
  await step('Check the land');
  assert.match(await panel(), /Confidence low.*Not sure enough what is land/s);
  assert.equal(await text('solve'), 'I have checked it: solve');
  // It waits.
  await pause(3000);
  assert.equal(await title(), 'Check the land');
  assert.equal(await orientation(), before);
  // The button is in sight on a phone without scrolling, under the map.
  const [button, map] = await run(() => ['solve', 'map'].map(id => {
    const { top, bottom } = document.getElementById(id).getBoundingClientRect();
    return [top, bottom];
  }));
  assert.ok(button[1] <= 760 && button[0] >= map[1], `${button} ${map}`);

  // A mask of one's own takes its place; a picture that is no mask is refused.
  await give('/scratch/synth-political.png', 'colour.png', 'mask-file');
  await until(() => /Not a mask: it has colour/.test(
    document.querySelector('#panel [role=alert]')?.textContent));
  await give('/scratch/earth-natural-earth_land.png', 'land.png', 'mask-file');
  await until(() => /from the mask you gave/.test(document.getElementById('land-summary')?.textContent));
  assert.equal(await text('solve'), 'Find the best view');
  await mend('undo');
  assert.equal(await text('solve'), 'I have checked it: solve');

  await click('solve');
  await step('The best view');
});

// Chooses a frame to solve for, by its radio button.
const hold = async i => {
  await click(`frame-${i}`);
  await until(i => document.getElementById(`frame-${i}`)?.checked, i);
};

gpuTest('the answer is turned to at once for those who ask for less motion', async () => {
  await browser.page.viewport(900, 600);
  // Held to a frame, the map is in it from the start, and turns, sliding along
  // in the wide one.
  const drawn = async (still, frame) => {
    await viewer();
    await run(still => {
      const real = matchMedia.bind(window);
      window.matchMedia = query => (/reduced-motion/.test(query) ? { matches: still } : real(query));
    }, still);
    await picture('synth-political.png');
    await click('find');
    await step('Check the land');
    await hold(frame);
    await pause(500);
    const frames = await run(() => +document.getElementById('map').dataset.frames);
    await click('solve');
    await step('The best view');
    await pause(2000);
    return await run(() => +document.getElementById('map').dataset.frames) - frames;
  };
  for (const frame of [1, 2]) {
    const [still, moving] = [await drawn(true, frame), await drawn(false, frame)];
    assert.ok(still <= 6 && moving > still + 8, `${frame}: ${still} frames still, ${moving} moving`);
  }
});

gpuTest('the frame is chosen, shown, solved for, saved, linked and reopened', async t => {
  await browser.page.viewport(1100, 750);
  await viewer();
  await picture('earth-blue-marble.jpg');
  await click('find');
  await step('Check the land');
  // Three radio buttons, one of them taken, under a name that says what of.
  const radios = () => run(() => [...document.querySelectorAll('#panel input[name=frame]')]
    .map(input => [input.type, input.parentElement.textContent, input.checked,
      input.closest('fieldset').querySelector('legend').textContent]));
  const legend = 'Frame of the map to solve for:';
  assert.deepEqual(await radios(), [['radio', 'Automatic', true, legend],
    ['radio', 'Classic', false, legend], ['radio', 'Wide', false, legend]]);
  const view = () => run(() => JSON.parse(document.getElementById('map').dataset.view).x);
  const [classicX, wideX] = [Math.sqrt(3) / 2, 1];
  const atX = x => until(x => Math.abs(
    JSON.parse(document.getElementById('map').dataset.view).x - x) < 1e-9, x);
  // Holding to a frame shows it, and by itself solves nothing.
  await hold(2);
  await atX(wideX);
  assert.match(await orientation(), /&slide=0$/);
  await hold(1);
  await atX(classicX);
  assert.equal(await orientation(), '#q=1,0,0,0');
  await hold(0);
  assert.equal(await view(), classicX);
  assert.equal(await title(), 'Check the land');
  // The arrow keys move between them, and focus goes too.
  await run(() => document.getElementById('frame-0').focus());
  await browser.page.act([{ type: 'key', id: 'keys',
    actions: [{ type: 'keyDown', value: '\uE015' }, { type: 'keyUp', value: '\uE015' }] }]);
  await atX(classicX);
  assert.deepEqual(await run(() => [document.activeElement.id,
    document.getElementById('frame-1').checked]), ['frame-1', true]);

  // Each choice gets the command line's frame and as good an answer.
  const results = {};
  for (const [i, frame] of [['1', 'classic'], ['2', 'wide'], ['0', 'auto']]) {
    await hold(+i);
    await click('solve');
    await arrived();
    const [first] = await verdictLines();
    const ours = await saved(`page-${frame}.json`);
    const out = join(files, `native-${frame}.json`);
    const native = spawnSync(binary, ['solve', join(files, 'earth-blue-marble.jpg'),
      '--frame', frame, '-o', out], { encoding: 'utf8' });
    assert.equal(native.status, 0, native.stderr);
    const cli = JSON.parse(await readFile(out, 'utf8'));
    assert.equal(ours.frame, cli.frame, frame);
    assert.equal('slide' in ours, ours.frame === 'wide');
    assert.equal(first, ours.frame === 'wide' ? 'The wide frame' : 'The classic frame');
    const [merit, theirs] = [ours, cli].map(o => o.score.shape_excess + 0.1 * o.score.cut);
    t.diagnostic(`${frame}: ${ours.frame ?? 'classic'} shape ${ours.score.shape_excess.toFixed(5)} `
      + `cut ${ours.score.cut.toFixed(4)}, the command line's `
      + `${cli.score.shape_excess.toFixed(5)} and ${cli.score.cut.toFixed(4)}`);
    assert.ok(merit < theirs + 0.002, `${frame}: ${merit} ${theirs}`);
    await atX(ours.frame === 'wide' ? wideX : classicX);
    results[frame] = { ours, hash: await orientation() };
    await click('back');
    await step('Check the land');
  }
  assert.equal(results.classic.ours.frame, undefined);
  assert.match(results.wide.hash, /^#p=tetra-rect&q=[^&]+&slide=/);

  // The answer is there on coming back from another projection, and gone to
  // at once by one chosen on the way there.
  await click('solve');
  await arrived();
  await choose('lambert');
  await choose('tetra-rect');
  await arrived();
  assert.equal(await orientation(), results.auto.hash);
  await click('back');
  await hold(1);
  await click('solve');
  await step('The best view');
  await choose('lambert');
  await choose('tetra-rect');
  await arrived();
  assert.equal(await orientation(), results.classic.hash);
  assert.equal((await verdictLines())[0], 'The classic frame');
  await click('close');

  // The wide file opens again, and its link, as it was saved.
  await click('reset');
  await give('/scratch/page-wide.json', 'page-wide.json');
  await until(hash => location.hash === hash, results.wide.hash);
  // With the box closed it is the page's own button that saves.
  await run(() => { window.saved = []; });
  await click('save');
  await until(() => window.saved.length > 0);
  await lastSaved('again.json');
  assert.deepEqual(JSON.parse(await readFile(join(files, 'again.json'), 'utf8')),
    results.wide.ours);
  // At this size the wide frame fills the window.
  await browser.page.viewport(2000, 866);
  await viewer('', results.wide.hash);
  await picture('earth-blue-marble.jpg');
  await atX(wideX);
  await run(() => { document.querySelector('footer').style.display = 'none'; });
  const linked = await screenshot('linked.png');
  execFileSync(binary, ['render', join(files, 'earth-blue-marble.jpg'), '--orientation',
    join(files, 'page-wide.json'), '--width', '2000', '-o', join(files, 'cli-wide.png')],
  { stdio: 'ignore' });
  const against = await differ(linked, '/scratch/cli-wide.png');
  t.diagnostic(`a wide link against the command line: mean ${against.mean.toFixed(3)}, over 8 `
    + `levels ${(100 * against.over).toFixed(3)}%`);
  assert.ok(against.mean < 0.6 && against.over < 0.01, JSON.stringify(against));
});

// The slider of the most land that may be missized, as it stands: its
// value, what a screen reader is told, its name and what is said of it.
const slider = () => run(() => {
  const input = document.getElementById('missized');
  return input && [input.value, input.getAttribute('aria-valuetext'),
    input.labels[0].parentElement.textContent,
    document.getElementById(input.getAttribute('aria-describedby')).textContent];
});

// What searches have been started with: the limit, as a share, and the numbers
// of what it is a share of and of what comes first. `started` gives the limits.
const choicesStarted = () => run(() => window.starts);
const started = async () => (await choicesStarted()).map(args => args[0]);
const counting = () => run(() => {
  window.starts = [];
  const post = Worker.prototype.postMessage;
  Worker.prototype.postMessage = function (message, ...rest) {
    if (message.op === 'start') window.starts.push(message.args.slice(3));
    return post.call(this, message, ...rest);
  };
});

const keys = (...actions) => browser.page.act([{ type: 'key', id: 'keys',
  actions: actions.map(([type, value]) => ({ type, value })) }]);
const [LEFT, RIGHT] = ['\uE012', '\uE014'];

// The mouse on the slider, a share `at` of the way along it.
const mouse = async (at, ...types) => {
  const [x, y] = await run(at => {
    const box = document.getElementById('missized').getBoundingClientRect();
    return [Math.round(box.left + 2 + at * (box.width - 4)),
      Math.round(box.top + box.height / 2)];
  }, at);
  await browser.page.act([{ type: 'pointer', id: 'mouse', parameters: { pointerType: 'mouse' },
    actions: types.map(type => (type === 'pointerMove'
      ? { type, x, y } : { type, button: 0 })) }]);
};

// An answer for the limit, a number of percent, with the box done with it.
const answered = async (percent, what = 'in the worst area') => {
  await until(share => document.getElementById('verdict')?.textContent.includes(share)
    && !document.getElementById('progress'), `${percent}% missized land ${what}`);
  await arrived();
};
const OF_LAND = 'overall';

gpuTest('the limit on missized land is set by a slider that solves when let go of', async t => {
  await browser.page.viewport(1100, 750);
  await viewer();
  await picture('earth-blue-marble.jpg');
  await counting();
  await click('find');
  await step('Check the land');
  // Not before there is an answer.
  assert.equal(await slider(), null);
  await click('solve');
  await arrived();
  const trade = 'Less missized land means more cuts or worse shapes.';
  const at_ = percent => [`${percent}`, `${percent} percent`,
    `Missized land allowed: ${percent}%`, trade];
  assert.deepEqual(await slider(), at_(9));
  assert.match(await text('verdict'), /Within the limits: at most .* 9% missized land in the worst/);
  const usual = await saved('usual.json');
  assert.equal(usual.score.max_missized, 0.09);

  // A key held down moves it, and starts nothing until it is let go of.
  await run(() => document.getElementById('missized').focus());
  const before = await text('verdict');
  await keys(['keyDown', LEFT], ['keyDown', LEFT], ['keyDown', LEFT], ['keyDown', LEFT]);
  await pause(800);
  assert.deepEqual(await slider(), at_(5));
  assert.deepEqual(await started(), [0.09]);
  assert.equal(await text('verdict'), before);
  assert.equal(await text('progress'), null);
  await keys(['keyUp', LEFT]);
  // Under the same heading, with the old answer marked as busy, and the slider
  // still with the keyboard.
  await until(() => document.getElementById('progress'));
  assert.deepEqual(await run(() => [document.querySelector('#panel h2').textContent,
    document.getElementById('verdict').getAttribute('aria-busy'),
    document.getElementById('verdict').textContent, document.activeElement.id]),
  ['The best view', 'true', before, 'missized']);
  await answered(5);
  assert.deepEqual(await started(), [0.09, 0.05]);
  assert.match(await text('verdict'), /Within the limits: at most .* 5% missized land in the worst area/s);
  assert.equal(await run(() => document.activeElement.id), 'missized');
  const tight = await saved('tight.json');
  assert.equal(tight.score.max_missized, 0.05);
  assert.ok(tight.score.misscaled_local <= 0.05, JSON.stringify(tight.score));
  const out = join(files, 'native-tight.json');
  const native = spawnSync(binary, ['solve', join(files, 'earth-blue-marble.jpg'),
    '--max-missized', '5', '-o', out], { encoding: 'utf8' });
  assert.equal(native.status, 0, native.stderr);
  const cli = JSON.parse(await readFile(out, 'utf8'));
  const [ours, theirs] = [tight, cli].map(o => o.score.shape_excess + 0.1 * o.score.cut);
  t.diagnostic(`at 5%: ${ours.toFixed(5)}, the command line's ${theirs.toFixed(5)}; `
    + `at 9%: ${(usual.score.shape_excess + 0.1 * usual.score.cut).toFixed(5)}`);
  assert.ok(ours < theirs + 0.002, `${ours} ${theirs}`);

  // One press there and back again is one search each.
  await run(() => document.getElementById('missized').focus());
  await keys(['keyDown', RIGHT], ['keyUp', RIGHT]);
  // Pressed again while solving: that one is dropped for this one.
  await until(() => document.getElementById('progress'));
  await keys(['keyDown', RIGHT], ['keyUp', RIGHT]);
  await answered(7);
  assert.deepEqual(await started(), [0.09, 0.05, 0.06, 0.07]);
  assert.equal((await saved('two.json')).score.max_missized, 0.07);

  // Cancelled, the answer before is still there, and the slider says its limit.
  const two = await text('verdict');
  const at = await orientation();
  await run(() => document.getElementById('missized').focus());
  await keys(['keyDown', RIGHT], ['keyUp', RIGHT]);
  await until(() => document.getElementById('cancel'));
  await click('cancel');
  await until(() => !document.getElementById('progress'));
  await pause(3000);
  assert.equal(await text('verdict'), two);
  assert.equal(await orientation(), at);
  assert.equal((await slider())[0], '7');
  // Escape, on the slider, does the same.
  await run(() => document.getElementById('missized').focus());
  await keys(['keyDown', RIGHT], ['keyUp', RIGHT]);
  await until(() => document.getElementById('progress'));
  await keys(['keyDown', '\uE00C'], ['keyUp', '\uE00C']);
  await until(() => !document.getElementById('progress'));
  assert.equal(await title(), 'The best view');
  assert.equal((await slider())[0], '7');

  // It keeps its value for a later solve.
  await click('back');
  await step('Check the land');
  await click('solve');
  await answered(7);
  assert.equal((await started()).at(-1), 0.07);

  // Another projection has no such limit, and coming back finds it as it was.
  await choose('lambert');
  await step('Check the land');
  await click('solve');
  await arrived();
  assert.equal(await slider(), null);
  await choose('tetra-rect');
  await arrived();
  assert.equal((await slider())[0], '7');
});

gpuTest('the slider can be let go of while a search is under way', async () => {
  await browser.page.viewport(1100, 750);
  await viewer();
  await picture('earth-blue-marble.jpg');
  await counting();
  await click('find');
  await step('Check the land');
  await click('solve');
  await arrived();

  // Held while its search ends: the box waits, or the drag would be lost.
  await run(() => document.getElementById('missized').focus());
  await keys(['keyDown', RIGHT], ['keyUp', RIGHT]);
  await until(() => document.getElementById('progress'));
  await mouse(0.9, 'pointerMove', 'pointerDown');
  await run(() => { window.held = document.getElementById('missized'); });
  const value = (await slider())[0];
  assert.ok(+value >= 11, value);
  // The map arrives, though the box still shows the search.
  await until(() => window.starts.length === 2
    && document.getElementById('progress')?.value > 0);
  await pause(8000);
  assert.ok(await run(() => window.held === document.getElementById('missized')
    && document.getElementById('progress') !== null));
  assert.equal((await slider())[0], value);
  assert.deepEqual(await started(), [0.09, 0.1]);
  await mouse(0.9, 'pointerUp');
  await answered(value);
  assert.deepEqual(await started(), [0.09, 0.1, value / 100]);
  assert.equal((await saved('dragged.json')).score.max_missized, value / 100);

  // Dragged and let go of in the middle of a search, which gives way.
  await mouse(0.5, 'pointerMove', 'pointerDown', 'pointerUp');
  await until(() => document.getElementById('progress')?.value > 0);
  const first = (await started()).at(-1);
  await mouse(0, 'pointerMove', 'pointerDown');
  assert.equal((await started()).at(-1), first);
  await mouse(0, 'pointerUp');
  await answered(1);
  assert.deepEqual((await started()).slice(-2), [first, 0.01]);
  assert.equal((await saved('least.json')).score.max_missized, 0.01);

  // Held and let go of where it was: no search, and the box is as it should be.
  await mouse(0, 'pointerMove', 'pointerDown', 'pointerUp');
  await pause(1000);
  assert.equal(await text('progress'), null);
  assert.equal((await started()).length, 5);

  // Closing stops a search, and the next look starts at the slider's value.
  await mouse(1, 'pointerMove', 'pointerDown', 'pointerUp');
  await until(() => document.getElementById('progress'));
  await run(() => document.getElementById('cancel').click());
  await click('close');
  await click('find');
  await step('Check the land');
  await click('solve');
  await arrived();
  assert.equal((await started()).at(-1), 0.01);
});

// The radio buttons beside the slider that are taken, and all that is said of
// them.
const taken = () => run(() => ['scope', 'priority'].map(name =>
  document.querySelector(`#panel input[name=${name}]:checked`)?.id ?? null));

// The mouse on the words of a choice.
const press = async id => {
  const [x, y] = await run(id => {
    const label = document.getElementById(id).parentElement;
    label.scrollIntoView({ block: 'nearest' });
    const { left, top, width, height } = label.getBoundingClientRect();
    return [Math.round(left + width / 2), Math.round(top + height / 2)];
  }, id);
  await browser.page.act([{ type: 'pointer', id: 'mouse', parameters: { pointerType: 'mouse' },
    actions: [{ type: 'pointerMove', x, y }, { type: 'pointerDown', button: 0 },
      { type: 'pointerUp', button: 0 }] }]);
};

// The command line's answer for Earth with these flags.
async function native(name, ...flags) {
  const out = join(files, name);
  const got = spawnSync(binary, ['solve', join(files, 'earth-blue-marble.jpg'), ...flags,
    '-o', out], { encoding: 'utf8' });
  assert.equal(got.status, 0, got.stderr);
  return JSON.parse(await readFile(out, 'utf8'));
}

const [DOWN, UP] = ['\uE015', '\uE013'];
const key = value => keys(['keyDown', value], ['keyUp', value]);

gpuTest('what the limit is a share of and what comes first are chosen beside the slider', async t => {
  await browser.page.viewport(1100, 750);
  await viewer();
  await picture('earth-blue-marble.jpg');
  await counting();
  await click('find');
  await step('Check the land');
  // Not before there is an answer.
  assert.deepEqual(await taken(), [null, null]);
  await click('solve');
  await arrived();
  // Two sets of radio buttons, each under a name that says what it chooses.
  assert.deepEqual(await run(() => [...document.querySelectorAll('#panel fieldset')].map(set =>
    [set.querySelector('legend').textContent, ...[...set.querySelectorAll('input')].map(input =>
      `${input.type} ${input.id} ${input.checked} ${input.parentElement.textContent}`)])), [
    ['As a share of:', 'radio scope-local true The worst area',
      'radio scope-global false All land'],
    ['What comes first:', 'radio priority-shapes true True shapes first',
      'radio priority-cuts false Fewest cuts first'],
  ]);
  assert.equal(await text('order'), 'Your choices above come first. Then come the limits: yours, '
    + 'and at most 11% of the cut on land. If no view is within them, they are loosened, and then '
    + 'dropped. Among the views within them, what you put first decides. A wide view is then slid '
    + 'to have little land near its ends. Last, each view is turned so that north is up.');
  assert.doesNotMatch(await panel(), /prefer cuts/i);
  const usual = await saved('choice-usual.json');

  // By mouse: the fewest cuts, solved for as letting go of the slider does.
  const before = await text('verdict');
  await press('priority-cuts');
  await until(() => document.getElementById('progress'));
  assert.deepEqual(await run(() => [document.querySelector('#panel h2').textContent,
    document.getElementById('verdict').getAttribute('aria-busy'),
    document.getElementById('verdict').textContent]), ['The best view', 'true', before]);
  await until(() => document.getElementById('verdict')?.textContent.includes('Fewest cuts first')
    && !document.getElementById('progress'));
  await arrived();
  assert.deepEqual(await taken(), ['scope-local', 'priority-cuts']);
  assert.deepEqual(await choicesStarted(), [[0.09, 0, 0], [0.09, 0, 1]]);
  const cuts = await saved('choice-cuts.json');
  assert.equal(cuts.score.priority, 'cuts');
  assert.ok(cuts.score.misscaled_local <= 0.09, JSON.stringify(cuts.score));
  const cliCuts = await native('native-cuts.json', '--priority', 'cuts');
  const agree = (ours, theirs, label) => {
    t.diagnostic(`${label}: shape ${ours.score.shape_excess.toFixed(5)} cut `
      + `${ours.score.cut.toFixed(4)} local ${ours.score.misscaled_local.toFixed(4)}, the command `
      + `line's ${theirs.score.shape_excess.toFixed(5)}, ${theirs.score.cut.toFixed(4)} and `
      + `${theirs.score.misscaled_local.toFixed(4)}`);
    assert.equal(ours.frame, theirs.frame, label);
    for (const [name, within] of [['cut', 0.0015], ['shape_excess', 0.002]]) {
      assert.ok(ours.score[name] < theirs.score[name] + within,
        `${label} ${name}: ${ours.score[name]} ${theirs.score[name]}`);
    }
  };
  agree(cuts, cliCuts, '9% local, fewest cuts');
  // Or the choice made no difference to tell by.
  assert.ok(cuts.score.cut < usual.score.cut - 0.002, `${cuts.score.cut} ${usual.score.cut}`);

  // By keyboard: the arrows take the next of a set, which keeps the keyboard.
  await run(() => document.getElementById('scope-local').focus());
  await key(DOWN);
  await answered(3, OF_LAND);
  assert.deepEqual(await taken(), ['scope-global', 'priority-cuts']);
  assert.equal(await run(() => document.activeElement.id), 'scope-global');
  assert.deepEqual((await choicesStarted()).at(-1), [0.03, 1, 1]);
  assert.deepEqual((await slider()).slice(0, 3),
    ['3', '3 percent', 'Missized land allowed: 3%']);
  await run(() => document.getElementById('priority-cuts').focus());
  await key(UP);
  await until(() => document.getElementById('verdict')?.textContent.includes('True shapes first')
    && !document.getElementById('progress'));
  await arrived();
  assert.equal(await run(() => document.activeElement.id), 'priority-shapes');
  assert.deepEqual((await choicesStarted()).at(-1), [0.03, 1, 0]);
  const land = await saved('choice-land.json');
  assert.deepEqual([land.score.max_missized, land.score.missized_scope, land.score.priority],
    [0.03, 'global', 'shapes']);
  assert.ok(land.score.misscaled <= 0.03, JSON.stringify(land.score));
  const cliLand = await native('native-land.json', '--missized-scope', 'global');
  agree(land, cliLand, '3% global, true shapes');

  // Each share keeps its own number.
  await run(() => document.getElementById('missized').focus());
  await keys(['keyDown', LEFT], ['keyDown', LEFT], ['keyUp', LEFT]);
  await answered(2, OF_LAND);
  await press('scope-local');
  await answered(9);
  assert.equal((await slider())[0], '9');
  await press('scope-global');
  await answered(2, OF_LAND);
  assert.equal((await slider())[0], '2');
  assert.deepEqual((await started()).slice(-3), [0.02, 0.09, 0.02]);

  // Cancelled, the choices are those of the answer still shown.
  const shown = await text('verdict');
  await press('priority-cuts');
  await until(() => document.getElementById('cancel'));
  await click('cancel');
  await until(() => !document.getElementById('progress'));
  assert.deepEqual(await taken(), ['scope-global', 'priority-shapes']);
  assert.equal(await text('verdict'), shown);
  // Changed again while a search runs: that one gives way to the last choices.
  const count = (await choicesStarted()).length;
  await press('priority-cuts');
  await until(() => document.getElementById('progress'));
  await press('scope-local');
  await until(n => window.starts.length === n, count + 2);
  await answered(9);
  assert.match(await text('verdict'), /Fewest cuts first/);
  assert.deepEqual((await choicesStarted()).slice(-2), [[0.02, 1, 1], [0.09, 0, 1]]);
  assert.deepEqual(await taken(), ['scope-local', 'priority-cuts']);

  // Another projection has no such choices, and coming back finds them as they
  // were.
  await choose('lambert');
  await step('Check the land');
  await click('solve');
  await arrived();
  assert.deepEqual(await taken(), [null, null]);
  assert.equal(await run(() => document.querySelector('#panel fieldset')), null);
  await choose('tetra-rect');
  await arrived();
  assert.deepEqual(await taken(), ['scope-local', 'priority-cuts']);

  // Opening a file takes its choices, from the page's or the command line's.
  const open = async (name, file) => {
    await writeFile(join(files, name), JSON.stringify(file));
    await give(`/scratch/${name}`, name);
  };
  const chose = async (share, priority, percent) => {
    await until((share, priority) => document.getElementById(share).checked
      && document.getElementById(priority).checked, share, priority);
    assert.equal((await slider())[0], `${percent}`);
  };
  await open('land.json', land);
  await chose('scope-global', 'priority-shapes', 3);
  await open('cuts.json', cliCuts);
  await chose('scope-local', 'priority-cuts', 9);
  // Each share's slider has its own ends.
  await open('high.json', { ...cliCuts, score: { ...cliCuts.score, max_missized: 0.5 } });
  await chose('scope-local', 'priority-cuts', 13);
  // A limit past the slider's end is brought to it, and nonsense changes nothing.
  const off = { ...land, score: { ...land.score, max_missized: 0.015 } };
  await open('near.json', off);
  await chose('scope-global', 'priority-shapes', 1.5);
  await open('far.json', { ...off, score: { ...off.score, max_missized: 0.2, priority: 'cuts' } });
  await chose('scope-global', 'priority-cuts', 6);
  const whole = { max_missized: 0.01, missized_scope: 'local', priority: 'shapes' };
  for (const score of [{ cut: 0 }, { ...whole, max_missized: 'much' },
    { ...whole, missized_scope: 'sea' }, { ...whole, priority: 'speed' },
    { ...whole, priority: undefined }, { ...whole, missized_scope: undefined }]) {
    await open('odd.json', { ...off, score });
    await pause(500);
    await chose('scope-global', 'priority-cuts', 6);
  }

  // Opened while a search runs, a file is shown and the search is dropped.
  await press('priority-shapes');
  await until(() => document.getElementById('progress'));
  await open('cuts.json', cliCuts);
  await until(() => !document.getElementById('progress'));
  await chose('scope-local', 'priority-cuts', 9);
  const at = await orientation();
  await pause(5000);
  assert.equal(await orientation(), at);
  assert.equal(await title(), 'The best view');
});

gpuTest('a file opened before finding a view sets what is searched for', async () => {
  await browser.page.viewport(1100, 750);
  await viewer();
  await picture('earth-blue-marble.jpg');
  await counting();
  await writeFile(join(files, 'chosen.json'), JSON.stringify({ version: 1,
    projection: 'tetra-rect', mesh: 'n16-w0.5-smooth', quaternion: [1, 0, 0, 0],
    score: { cut: 0, max_missized: 0.02, missized_scope: 'global', priority: 'cuts' } }));
  await give('/scratch/chosen.json', 'chosen.json');
  await pause(500);
  await click('find');
  await step('Check the land');
  await click('solve');
  await answered(2, OF_LAND);
  assert.deepEqual(await choicesStarted(), [[0.02, 1, 1]]);
  assert.deepEqual(await taken(), ['scope-global', 'priority-cuts']);
});

gpuTest('another picture closes the box, and a lost card keeps the land', async () => {
  await browser.page.viewport(900, 600);
  await viewer();
  await picture('synth-political.png');
  await click('find');
  await step('Check the land');
  const before = await share();
  await mend('invert');
  const frames = await run(() => +document.getElementById('map').dataset.frames);
  await run(() => document.getElementById('map').loseDevice());
  await until(n => +document.getElementById('map').dataset.frames > n
    && document.getElementById('map').dataset.ready !== undefined, frames);
  await pause(500);
  const tinted = await screenshot('lost.png');
  await click('tint');
  const shown = await differ(await screenshot('plain.png'), tinted);
  assert.ok(shown.mean > 8, JSON.stringify(shown));
  assert.ok(Math.abs(await share() - (100 - before)) <= 1);
  await click('solve');
  await step('The best view');

  await picture('earth-blue-marble.jpg');
  await until(() => !document.querySelector('#panel h2'));
});

const choose = async name => {
  await run(name => {
    const select = document.getElementById('projection');
    select.value = name;
    select.dispatchEvent(new Event('change'));
  }, name);
  await until(name => document.getElementById('map').dataset.projection === name, name);
};

gpuTest('each projection saves its picture, as the command line draws it', async t => {
  await browser.page.viewport(1100, 750);
  await viewer();
  await picture('earth-blue-marble.jpg');
  for (const name of ['equal-earth', 'lambert', 'lambert-polar', 'winkel-tripel', 'butterfly',
    'dymaxion']) {
    await choose(name);
    await click('export');
    await step('Save a picture');
    await run(() => { document.getElementById('width').value = '2000';
      document.getElementById('width').dispatchEvent(new Event('change')); });
    const offered = await run(() => document.getElementById('width').selectedOptions[0].text);
    await run(() => { window.saved = []; });
    await click('save-png');
    await until(() => window.saved.length > 0);
    await lastSaved(`${name}.png`.replace(name, 'map'));
    await copyFile(join(files, 'map.png'), join(files, `page-${name}.png`));
    await writeFile(join(files, `${name}.json`),
      JSON.stringify({ version: 1, projection: name, quaternion: [1, 0, 0, 0] }));
    execFileSync(binary, ['render', join(files, 'earth-blue-marble.jpg'), '--orientation',
      join(files, `${name}.json`), '--width', '2000', '-o', join(files, `cli-${name}.png`)],
    { stdio: 'ignore' });
    const against = await differ(`/scratch/page-${name}.png`, `/scratch/cli-${name}.png`);
    t.diagnostic(`${offered}: mean ${against.mean?.toFixed(3)}, over 8 levels `
      + `${(100 * against.over).toFixed(3)}%`);
    assert.ok(against.mean < 0.6 && against.over < 0.01, `${name} ${JSON.stringify(against)}`);
    await click('done');
    assert.equal(await title(), null);
  }
});

// The size of the last thing saved, a PNG.
const sizeSaved = () => run(async () => {
  const bitmap = await createImageBitmap(window.saved.at(-1).blob);
  return [bitmap.width, bitmap.height];
});

// The globe turned so that no projection shows it at rest.
const OTHERS = ['equal-earth', 'lambert', 'lambert-polar', 'winkel-tripel', 'butterfly',
  'dymaxion'];
const ALL = ['tetra-rect', ...OTHERS];

// What the command line writes and says for the land of `mask` in `name`.
async function solved(mask, name) {
  const out = join(files, `solve-${name}.json`);
  const run = spawnSync(binary, ['solve', mask, '--mask', mask, '--projection', name, '-o', out],
    { encoding: 'utf8' });
  assert.equal(run.status, 0, run.stderr);
  const [, said] = new RegExp(`^mapalicious: ${name}: (.*)$`, 'm').exec(run.stdout + run.stderr);
  return { file: JSON.parse(await readFile(out, 'utf8')), said };
}

// Two numbers, or lists or records of them, the same to a float's precision.
function same(got, want, at) {
  if (typeof want === 'number') {
    assert.ok(Math.abs(got - want) <= 1e-12, `${at}: ${got} is not ${want}`);
  } else if (typeof want === 'object' && want !== null) {
    assert.deepEqual(Object.keys(got).sort(), Object.keys(want).sort(), at);
    for (const key of Object.keys(want)) same(got[key], want[key], `${at}.${key}`);
  } else {
    assert.equal(got, want, at);
  }
}

gpuTest('the other searches give the command line\'s answers, for the same mask', async t => {
  const worlds = ['vesper', 'earth-blue-marble', 'synth-height', 'synth-labelled',
    'synth-parchment', 'synth-political'].map(w => `fixtures/testworlds/${w}_land.png`)
    .concat('fixtures/worlds/synthetic_land.png');
  await browser.page.goto('/web/tests/blank.html');
  const call = caller(browser.page);
  for (const world of worlds) {
    const got = await call('searched', { mask: `/${world}`, names: OTHERS });
    for (const name of OTHERS) {
      const { file, said } = await solved(join(root, world), name);
      const found = got[name];
      const at = `${world} ${name}`;
      same(found.quaternion, file.quaternion, at);
      same(found.score, file.score, at);
      same(found.net ?? null, file.net ?? null, at);
      assert.deepEqual(found.verdict, [said], at);
    }
    const { ms, longest, shares } = got.dymaxion;
    t.diagnostic(`${world.split('/').pop()}: dymaxion ${ms.toFixed(0)} ms in ${shares.length + 1} `
      + `pieces, the longest ${longest.toFixed(0)} ms; butterfly ${got.butterfly.ms.toFixed(0)} ms`);
    // Progress goes up evenly to the end, and cancelling waits for no long piece.
    assert.deepEqual(shares, Array.from({ length: 33 }, (_, i) => (i + 1) / 33));
    assert.ok(longest < 1500, `${longest}`);
  }
});

// A picture and its true mask, taken for the land, in the viewer.
async function looked(hash) {
  await copyFile(join(root, 'fixtures/testworlds/synth-political_land.png'),
    join(files, 'truth.png'));
  await viewer('', hash);
  await picture('synth-political.png');
  await click('find');
  await step('Check the land');
  await give('/scratch/truth.png', 'truth.png', 'mask-file');
  await until(() => /from the mask you gave/.test(document.getElementById('land-summary')
    ?.textContent) && !document.querySelector('#invert:disabled'));
}

const projection = () => run(() => document.getElementById('map').dataset.projection);
const saved = async name => {
  await run(() => { window.saved = []; });
  await click('save-orientation');
  await until(() => window.saved.length > 0);
  assert.equal(await lastSaved(name), 'orientation.json');
  return JSON.parse(await readFile(join(files, name), 'utf8'));
};

// Waits for the map to be at its answer, which the box is headed as while it is
// still on its way, and for a new net to have faded in.
async function arrived() {
  await step('The best view');
  await until(() => {
    const map = document.getElementById('map');
    return !document.querySelector('#verdict[aria-busy]') && !map.style.opacity
      && getComputedStyle(map).opacity === '1';
  });
  await orientation();
}

// What the answer box says, one line to an item.
const verdictLines = () => run(() =>
  [...document.querySelectorAll('#verdict li')].map(li => li.textContent));
const sentence = line => line.charAt(0).toUpperCase() + line.slice(1);

gpuTest('one look at the land finds the best view in every projection, and it saves', async t => {
  await browser.page.viewport(1100, 750);
  await looked();
  const land = await share();
  for (const name of OTHERS) {
    await choose(name);
    // Back to the land, or still on it: the answer of another is not this one's.
    await step('Check the land');
    assert.equal(await share(), land, name);
    await click('solve');
    await arrived();
    const { file, said } = await solved(join(files, 'truth.png'), name);
    assert.deepEqual(await verdictLines(), [sentence(said)], name);
    const ours = await saved(`page-${name}.json`);
    same(ours, file, name);
    // The address holds it too.
    await pause(500);
    assert.match(await run(() => location.hash), new RegExp(`^#p=${name}&q=`));
    // The command line takes the page's file, and draws with it what it draws with its own.
    for (const [from, to] of [[`page-${name}.json`, 'ours.png'], [`solve-${name}.json`, 'theirs.png']]) {
      execFileSync(binary, ['render', join(files, 'synth-political.png'), '--orientation',
        join(files, from), '--width', '600', '-o', join(files, to)], { stdio: 'ignore' });
    }
    const against = await differ('/scratch/ours.png', '/scratch/theirs.png');
    assert.equal(against.max, 0, `${name} ${JSON.stringify(against)}`);
  }
  // Each keeps its own answer, and coming back shows it again.
  for (const name of [...OTHERS].reverse()) {
    const before = await run(() => location.hash);
    await choose(name);
    await arrived();
    assert.deepEqual(await verdictLines(),
      [sentence((await solved(join(files, 'truth.png'), name)).said)], `${name} ${before}`);
  }
  // A mend is of the land for all of them, and their answers are of the old.
  await click('back');
  await step('Check the land');
  await mend('invert');
  await choose('lambert');
  await step('Check the land');
  assert.ok(Math.abs(await share() - (100 - land)) <= 1, `${await share()}`);
  // Nor is an old answer shown once a new one has been asked for.
  await click('solve');
  await arrived();
  await choose('winkel-tripel');
  await step('Check the land');
  t.diagnostic(`land ${land}%`);
});

// A point of the plane, on the canvas in CSS pixels, and back.
const onCanvas = `async () => {
  const g = await import('/web/geometry.js');
  const { BOXES } = await import('/web/projections/generated.js');
  const { unfold } = await import('/web/projections/net.js');
  const data = await import('/web/projections/generated.js');
  const canvas = document.getElementById('map');
  const name = canvas.dataset.projection ?? 'tetra-rect';
  const box = name === 'tetra-rect' ? g.TETRA
    : name === 'dymaxion' ? unfold(data, data.STANDARD).box : BOXES[name] ?? data.BUTTERFLY.box;
  return { g, box, canvas, view: JSON.parse(canvas.dataset.view) };
}`;

// The unit vector of the rest position at a point of the canvas, in CSS pixels
// from its corner, by the map's own shader, and how far inside the map it is.
const shownAt = (x, y) => run(async (source, x, y) => {
  const { g, box, canvas, view } = await (0, eval)(source)();
  const { createRenderer } = await import('/web/renderer.js');
  const { library } = await import('/web/projections/start.js');
  const css = canvas.width / canvas.clientWidth;
  const at = g.toPlane(view, canvas.width, canvas.height, x * css, y * css, box);
  const gpu = await createRenderer('rgba8unorm', () => {});
  const name = canvas.dataset.projection ?? 'tetra-rect';
  const kind = name === 'tetra-rect' ? undefined
    : (await (await library(g)).load(name, null, gpu)).kind;
  const got = await gpu.inverse(Float32Array.from(at), g.matrix(g.IDENTITY), kind);
  gpu.device.destroy();
  return { vector: [got[0], got[1], got[2]], inside: got[3] };
}, onCanvas, x, y);

const tapAt = async (x, y) => {
  const [left, top] = await run(() => {
    const { left, top } = document.getElementById('map').getBoundingClientRect();
    return [left, top];
  });
  await browser.page.act([{ type: 'pointer', id: 'mouse', parameters: { pointerType: 'mouse' },
    actions: [{ type: 'pointerMove', x: Math.round(left + x), y: Math.round(top + y) },
      { type: 'pointerDown', button: 0 }, { type: 'pointerUp', button: 0 }] }]);
};

const enter = () => run(() => document.getElementById('map').dispatchEvent(
  new KeyboardEvent('keydown', { key: 'Enter' })));

gpuTest('in every projection a tap flips the stretch under it, and off the map nothing', async t => {
  await browser.page.viewport(1100, 750);
  await viewer();
  const centres = [[0, 0, 1], [0, 0, -1], [0, 1, 0]];
  const radii = [25, 40, 30];
  const all = radii.reduce((sum, r) => sum + cap(r), 0);
  await writePng(join(files, 'tapped.png'), 1024, 512, (col, row) => {
    const lon = (col + 0.5) / 1024 * 2 * Math.PI - Math.PI;
    const lat = Math.PI / 2 - (row + 0.5) / 512 * Math.PI;
    const v = [Math.cos(lat) * Math.sin(lon), Math.sin(lat), Math.cos(lat) * Math.cos(lon)];
    const on = centres.some((c, i) =>
      v[0] * c[0] + v[1] * c[1] + v[2] * c[2] > Math.cos(radii[i] * Math.PI / 180));
    return on ? [80, 140, 60] : [30, 70, 150];
  });
  await picture('tapped.png');
  await click('find');
  await step('Check the land');
  // What the share becomes when the stretch with `v` in it is flipped.
  const flipped = v => {
    const island = centres.findIndex((c, i) =>
      v[0] * c[0] + v[1] * c[1] + v[2] * c[2] > Math.cos(radii[i] * Math.PI / 180));
    return island < 0 ? 100 : all - cap(radii[island]);
  };
  const changed = async act => {
    const before = await panel();
    await act();
    await until(before => document.getElementById('panel').textContent !== before
      && !document.querySelector('#invert:disabled'), before);
  };
  let offMiddle = 0;
  for (const name of ALL) {
    if (name !== await projection()) await choose(name);
    await step('Check the land');
    const [width, height] = await run(() => {
      const { clientWidth, clientHeight } = document.getElementById('map');
      return [clientWidth, clientHeight];
    });
    // Somewhere on the map, away from its middle.
    let place = null;
    for (const [a, b] of [[0.3, 0.45], [0.35, 0.6], [0.7, 0.4], [0.25, 0.5]]) {
      const [x, y] = [Math.round(a * width), Math.round(b * height)];
      const got = await shownAt(x, y);
      if (got.inside >= 0 || name === 'tetra-rect') { place = { x, y, ...got }; break; }
    }
    assert.ok(place, name);
    await changed(() => tapAt(place.x, place.y));
    assert.ok(Math.abs(await share() - flipped(place.vector)) <= 0.7,
      `${name}: ${await share()} is not ${flipped(place.vector)}`);
    await mend('undo');

    // The corner of the canvas is off every map but the one that repeats.
    if (name !== 'tetra-rect') {
      assert.ok((await shownAt(3, height - 3)).inside < 0, name);
      const before = await panel();
      await tapAt(3, height - 3);
      await pause(600);
      assert.equal(await panel(), before, name);
    }

    // Enter flips at the middle, or where that is off the map at the place on
    // it nearest, which the mark shows.
    const mark = await run(() => {
      const { left, top } = document.getElementById('mark').style;
      return [parseFloat(left), parseFloat(top)];
    });
    const marked = await shownAt(...mark);
    const middle = await shownAt(width / 2, height / 2);
    if (middle.inside >= 0 || name === 'tetra-rect') {
      assert.ok(Math.hypot(mark[0] - width / 2, mark[1] - height / 2) <= 1, `${name} ${mark}`);
    } else {
      offMiddle++;
      assert.ok(marked.inside >= -0.002, `${name}: the mark is off the map`);
      assert.ok(Math.hypot(mark[0] - width / 2, mark[1] - height / 2) < 0.2 * height, `${name} ${mark}`);
    }
    await changed(enter);
    assert.ok(Math.abs(await share() - flipped(marked.vector)) <= 0.7,
      `${name}: ${await share()} is not ${flipped(marked.vector)}`);
    await mend('undo');
  }
  // The gap between Lambert's two discs, both ways up.
  t.diagnostic(`the middle is off the map in ${offMiddle}`);
  assert.ok(offMiddle >= 2, `${offMiddle}`);
});

// Waits for a bar past nought: a search under way.
const underWay = () => until(() => +document.getElementById('progress')?.value > 0);

gpuTest('the Dymaxion\'s search shows how far it is, and can be cancelled or left', async t => {
  await browser.page.viewport(1100, 750);
  await looked();
  await choose('dymaxion');
  await step('Check the land');
  const before = await orientation();

  await click('solve');
  assert.equal(await title(), 'Finding the best view');
  assert.match(await panel(), /unfold/);
  await underWay();
  const asked = Date.now();
  await click('cancel');
  await step('Check the land');
  t.diagnostic(`cancelled in ${Date.now() - asked} ms`);
  assert.ok(Date.now() - asked < 3000);
  await pause(4000);
  assert.equal(await title(), 'Check the land');
  assert.equal(await orientation(), before);

  // Left for another: that one is not turned, and this one is not solved.
  await click('solve');
  await underWay();
  await choose('equal-earth');
  await step('Check the land');
  await pause(4000);
  assert.equal(await title(), 'Check the land');
  assert.equal(await orientation(), '#p=equal-earth&q=1,0,0,0');
  await choose('dymaxion');
  await step('Check the land');
  assert.equal(await orientation(), before);

  // By Escape, and then to its end, with the same worker and land.
  await click('solve');
  await underWay();
  await run(() => document.getElementById('cancel').dispatchEvent(
    new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })));
  await step('Check the land');
  await click('solve');
  await arrived();
  assert.match(await run(() => location.hash), /^#p=dymaxion&q=.*&net=/);
  // Closing stops it too.
  await click('back');
  await click('solve');
  await underWay();
  const solvedAt = await orientation();
  await click('cancel');
  await click('solve');
  await underWay();
  // The box's Close is the land's: the search has Cancel and Escape, and
  // another projection leaves it. Choosing one with the box closed finds nothing.
  await click('cancel');
  await click('close');
  await pause(4000);
  assert.equal(await title(), null);
  assert.equal(await orientation(), solvedAt);
});

// The opacities the canvas is given while the best view is found.
async function faded(still) {
  await looked();
  await choose('dymaxion');
  await step('Check the land');
  await run(still => {
    const real = matchMedia.bind(window);
    window.matchMedia = query => (/reduced-motion/.test(query) ? { matches: still } : real(query));
    window.opacities = [];
    const map = document.getElementById('map');
    new MutationObserver(() => window.opacities.push(map.style.opacity))
      .observe(map, { attributes: true, attributeFilter: ['style'] });
  }, still);
  await click('solve');
  await arrived();
  return run(() => [window.opacities.includes('0'), document.getElementById('map').style.opacity,
    getComputedStyle(document.getElementById('map')).opacity]);
}

gpuTest('a new net fades in, or for less motion is there at once', async () => {
  await browser.page.viewport(900, 600);
  assert.deepEqual(await faded(false), [true, '', '1']);
  const moved = await orientation();
  assert.deepEqual(await faded(true), [false, '', '1']);
  assert.equal(await orientation(), moved);
});

gpuTest('another projection can be chosen while looking, turning, and saving', async () => {
  await browser.page.viewport(1100, 750);
  await viewer();
  await picture('earth-blue-marble.jpg');
  // While looking: the look goes on, and the tint is over what is now shown.
  await click('find');
  await until(() => document.querySelector('#panel h2'));
  assert.equal(await title(), 'Looking for land');
  await choose('winkel-tripel');
  await step('Check the land');
  const tinted = await screenshot('tinted.png');
  await click('tint');
  const plain = await differ(tinted, await screenshot('plain.png'));
  assert.ok(plain.mean > 8, JSON.stringify(plain));
  await click('tint');
  await choose('tetra-rect');
  await step('Check the land');

  // While turning to the answer: the turn is taken as made.
  await click('solve');
  await arrived();
  const there = await orientation();
  await click('close');
  await click('reset');
  await click('find');
  await step('Check the land');
  await click('solve');
  await until(() => document.querySelector('#panel h2')?.textContent === 'The best view');
  await choose('equal-earth');
  await step('Check the land');
  await pause(2000);
  assert.equal(await orientation(), '#p=equal-earth&q=1,0,0,0');
  // Back on the land, the tint is shown again.
  assert.equal(await run(() => document.getElementById('tint').checked), true);
  await choose('tetra-rect');
  await arrived();
  assert.equal(await orientation(), there);
  const answered = await verdictLines();
  await choose('lambert');
  await step('Check the land');
  await choose('tetra-rect');
  await arrived();
  assert.deepEqual(await verdictLines(), answered);

  // While saving: the picture is of what was asked for, and the box of the
  // view is back in place of that of the picture.
  await click('save-picture');
  await step('Save a picture');
  await run(() => { window.saved = []; document.getElementById('save-png').click(); });
  await choose('lambert');
  await until(() => window.saved.length > 0);
  await step('Check the land');
  // Earth's answer is in the classic frame, sqrt(3) by 1.
  assert.deepEqual(await sizeSaved(), [4000, Math.round(4000 / Math.sqrt(3))]);

  // Closed, the land is gone, whatever is shown.
  await click('close');
  await choose('butterfly');
  assert.equal(await title(), null);
  await click('find');
  await step('Check the land');
});

gpuTest('a lost card at a new step keeps the land, the search and the answer', async () => {
  await browser.page.viewport(900, 600);
  await looked();
  const land = await share();
  const lose = async () => {
    const frames = await run(() => +document.getElementById('map').dataset.frames);
    await run(() => document.getElementById('map').loseDevice());
    await until(n => +document.getElementById('map').dataset.frames > n
      && document.getElementById('map').dataset.ready !== undefined, frames);
  };
  const tintShown = async () => {
    await pause(500);
    const tinted = await screenshot('lost.png');
    await click('tint');
    const shown = await differ(await screenshot('plain.png'), tinted);
    await click('tint');
    assert.ok(shown.mean > 8, JSON.stringify(shown));
  };
  // On the land of another projection.
  await choose('butterfly');
  await step('Check the land');
  await lose();
  await tintShown();
  assert.equal(await share(), land);

  // While searching, and while the new net is on its way. The device is taken
  // at once, for the search not to be over first.
  await choose('dymaxion');
  await step('Check the land');
  await run(() => {
    window.lost = 0;
    const map = document.getElementById('map');
    document.getElementById('solve').click();
    map.loseDevice();
  });
  await arrived();
  const want = (await solved(join(files, 'truth.png'), 'dymaxion')).file;
  same(await saved('lost.json'), want, 'searching');
  await click('back');
  await step('Check the land');
  await run(() => {
    const map = document.getElementById('map');
    new MutationObserver((_, watch) => {
      if (map.style.opacity !== '0') return;
      watch.disconnect();
      map.loseDevice();
    }).observe(map, { attributes: true, attributeFilter: ['style'] });
  });
  await click('solve');
  await arrived();
  same(await saved('lost.json'), want, 'fading');
  assert.equal(await run(() => document.getElementById('map').style.opacity), '');

  // While turning about the poles. The page gives up after three losses, so
  // this is a page of its own.
  await looked();
  await choose('winkel-tripel');
  await step('Check the land');
  await run(() => {
    document.getElementById('solve').click();
  });
  await until(() => document.querySelector('#panel h2')?.textContent === 'The best view');
  await lose();
  await arrived();
  same(await saved('lost.json'), (await solved(join(files, 'truth.png'), 'winkel-tripel')).file,
    'turning');
});

gpuTest('the console is quiet', async () => {
  const errors = browser.page.log().filter(line => /^(error|warn)/.test(line));
  assert.deepEqual(errors, []);
});

gpuTest('without the wasm the viewer still works, and says what cannot be had', async () => {
  await browser.page.viewport(900, 600);
  await viewer('/broken/0');
  await click('find');
  await until(() => /Cannot find the land/.test(document.getElementById('message').textContent));
  assert.equal(await title(), null);
  const before = await orientation();
  await run(() => document.getElementById('map').dispatchEvent(
    new KeyboardEvent('keydown', { key: 'ArrowRight' })));
  assert.notEqual(await orientation(), before);
  // Saving a picture needs no wasm.
  await click('export');
  await step('Save a picture');
  await click('save-png');
  await until(() => /Saved map.png/.test(document.getElementById('save-status').textContent));
});

gpuTest('without the other projections the viewer still works, and says what cannot be had', async () => {
  await browser.page.viewport(900, 600);
  await viewer('/broken/1');
  await run(() => {
    const select = document.getElementById('projection');
    select.value = 'lambert';
    select.dispatchEvent(new Event('change'));
  });
  await until(() => /could not be loaded/.test(document.getElementById('message').textContent));
  const before = await orientation();
  await run(() => document.getElementById('map').dispatchEvent(
    new KeyboardEvent('keydown', { key: 'ArrowRight' })));
  assert.notEqual(await orientation(), before);
});
