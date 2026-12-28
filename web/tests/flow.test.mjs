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
import { prepare } from './suite.mjs';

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

async function picture(name) {
  const frames = await run(() => +document.getElementById('map').dataset.frames);
  await give(`/scratch/${name}`, name);
  await until(n => +document.getElementById('map').dataset.frames > n, frames);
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
  await step('The best view');
  const frames = await run(() => +document.getElementById('map').dataset.frames);
  await until(n => +document.getElementById('map').dataset.frames > n + 3, frames);
  await pause(2200);
  assert.notEqual(await orientation(), before);
  const verdict = await text('verdict');
  assert.match(verdict, /of the map's cut is land.*stretched by.*badly mis-sized.*Within the usual/s);

  // The orientation saved holds the score, and the command line gets the same.
  await click('save-orientation');
  // What writes it is loaded when first asked for.
  await until(() => window.saved.length > 0);
  assert.equal(await lastSaved('solved.json'), 'orientation.json');
  const solved = JSON.parse(await readFile(join(files, 'solved.json'), 'utf8'));
  assert.ok(solved.score.cut <= 0.11 && solved.score.misscaled <= 0.03, JSON.stringify(solved.score));
  const native = spawnSync(binary, ['solve', join(files, 'earth-blue-marble.jpg'),
    '-o', join(files, 'native.json')], { encoding: 'utf8' });
  assert.equal(native.status, 0, native.stderr);
  const cli = JSON.parse(await readFile(join(files, 'native.json'), 'utf8'));
  // Shape and cut together, as the search weighs them (search.rs).
  const [ours, theirs] = [solved, cli].map(o => o.score.shape_excess + 0.1 * o.score.cut);
  t.diagnostic(`shape ${solved.score.shape_excess.toFixed(5)} cut ${solved.score.cut.toFixed(4)}, `
    + `the command line's ${cli.score.shape_excess.toFixed(5)} and ${cli.score.cut.toFixed(4)}`);
  // A JPEG is not decoded alike by the two.
  assert.ok(ours < theirs + 0.002, verdict);

  // The picture saved is the command line's, and what is on screen.
  await click('save-picture');
  await step('Save a picture');
  await run(() => { document.getElementById('width').value = '2000';
    document.getElementById('width').dispatchEvent(new Event('change')); });
  const start = Date.now();
  await click('save-png');
  await until(() => /Saved map.png, 2000 by 1155/.test(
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

gpuTest('the answer is turned to at once for those who ask for less motion', async () => {
  await browser.page.viewport(900, 600);
  const drawn = async still => {
    await viewer();
    await run(still => {
      const real = matchMedia.bind(window);
      window.matchMedia = query => (/reduced-motion/.test(query) ? { matches: still } : real(query));
    }, still);
    await picture('synth-political.png');
    await click('find');
    await step('Check the land');
    const frames = await run(() => +document.getElementById('map').dataset.frames);
    await click('solve');
    await step('The best view');
    await pause(2000);
    return await run(() => +document.getElementById('map').dataset.frames) - frames;
  };
  const [still, moving] = [await drawn(true), await drawn(false)];
  assert.ok(still <= 6 && moving > still + 8, `${still} frames still, ${moving} moving`);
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

gpuTest('another projection can be chosen at any step, and finding waits', async () => {
  await browser.page.viewport(1100, 750);
  await viewer();
  await picture('earth-blue-marble.jpg');
  const [tinted, plain] = ['mapped.png', 'bare.png'];
  await click('find');
  await step('Check the land');
  await mend('invert');
  const inverted = await share();

  // While the land is shown: the box goes, and no tint is drawn over another.
  await choose('winkel-tripel');
  assert.equal(await title(), null);
  assert.equal(await run(() => document.getElementById('find').disabled), true);
  const drawn = await screenshot(tinted);
  await viewer('', '#p=winkel-tripel&q=1,0,0,0');
  await picture('earth-blue-marble.jpg');
  const bare = await differ(drawn, await screenshot(plain));
  assert.ok(bare.mean < 0.5, JSON.stringify(bare));

  // What was mended is there on coming back.
  await viewer();
  await picture('earth-blue-marble.jpg');
  await click('find');
  await step('Check the land');
  await mend('invert');
  await choose('dymaxion');
  await choose('tetra-rect');
  assert.equal(await title(), null);
  await click('find');
  await step('Check the land');
  assert.equal(await share(), inverted);
  await mend('invert');

  // While solving: the solve stops, and the other globe is not turned.
  const before = await orientation();
  await click('solve');
  await step('Finding the best view');
  await choose('butterfly');
  await pause(4000);
  assert.equal(await title(), null);
  assert.equal(await orientation(), '#p=butterfly&q=1,0,0,0');
  await choose('tetra-rect');
  assert.equal(await orientation(), before);
  await click('find');
  await step('Check the land');

  // While turning to the answer, and from the answer.
  await click('solve');
  await step('The best view');
  await choose('equal-earth');
  await pause(2000);
  assert.equal(await orientation(), '#p=equal-earth&q=1,0,0,0');
  await choose('tetra-rect');
  await click('find');
  await step('The best view');

  // While saving: the box goes, and the picture is of what was asked for.
  await click('save-picture');
  await step('Save a picture');
  await run(() => { window.saved = []; document.getElementById('save-png').click(); });
  await choose('lambert');
  await until(() => window.saved.length > 0);
  await pause(500);
  assert.equal(await title(), null);
  assert.deepEqual(await sizeSaved(), [4000, 2309]);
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
