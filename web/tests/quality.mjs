// Is the browser's solver as good as the command line's? Ten seeds on each test
// world with its true mask, in both: the median of the browser's answers must be
// in as good a tier, with a shape no more than 0.0005 worse, both scored on
// Samples::dense. Sixty solves of each, so not part of the tests. Needs a
// graphics chip to be quick; settings as harness.mjs has them.
//
//   node web/tests/quality.mjs [WORLD...]

import { execFileSync } from 'node:child_process';
import { copyFile, readFile, rm } from 'node:fs/promises';
import { join } from 'node:path';
import { open, root, scratch } from './harness.mjs';
import { caller, prepare } from './suite.mjs';

// The two Earths share a mask.
const WORLDS = ['vesper', 'earth-blue-marble', 'synth-height', 'synth-labelled',
  'synth-parchment', 'synth-political'];
const SEEDS = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
// Tier::limits, the strictest first.
const TIERS = [[0.11, 0.03], [0.143, 0.06], [1, 1]];

const tier = s => 1 + TIERS.findIndex(([cut, wrong]) => s.cut <= cut && s.misscaled <= wrong);
const median = values => {
  const sorted = [...values].sort((a, b) => a - b);
  return (sorted[(sorted.length - 1) >> 1] + sorted[sorted.length >> 1]) / 2;
};
const medians = scores => ({
  tier: median(scores.map(tier)),
  ...Object.fromEntries(['cut', 'shape_excess', 'misscaled']
    .map(name => [name, median(scores.map(s => s[name]))])),
});
const shown = m => `tier ${m.tier} shape ${m.shape_excess.toFixed(5)} cut ${m.cut.toFixed(4)} `
  + `mis-scaled ${m.misscaled.toFixed(4)}`;

const chosen = process.argv.slice(2);
const files = await scratch();
const browser = await open({ files });
if (browser.skip) {
  console.log(`SKIP: ${browser.skip}`);
  await rm(files, { recursive: true, force: true });
  process.exit(0);
}
let behind = 0;
const times = [];
try {
  const { binary } = await prepare(files);
  await browser.page.goto('/web/tests/blank.html');
  const call = caller(browser.page);
  for (const world of chosen.length ? chosen : WORLDS) {
    const mask = join(files, `${world}.png`);
    await copyFile(join(root, `fixtures/testworlds/${world}_land.png`), mask);
    const native = [];
    for (const seed of SEEDS) {
      const out = join(files, 'orientation.json');
      execFileSync(binary, ['solve', mask, '--mask', mask, '--seed', `${seed}`, '-o', out],
        { stdio: 'ignore' });
      native.push(JSON.parse(await readFile(out, 'utf8')).score);
    }
    const here = [];
    // A few at a time, to stay within the time one call may take.
    for (const seed of SEEDS) here.push(...await call('solves',
      { mask: `/scratch/${world}.png`, seeds: [seed] }));
    times.push(...here.map(s => s.times));
    const [ours, theirs] = [medians(here), medians(native)];
    const short = ours.tier > theirs.tier
      || (ours.tier === theirs.tier && ours.shape_excess > theirs.shape_excess + 0.0005);
    behind += short;
    console.log(`${world}${short ? '  BEHIND' : ''}\n  browser ${shown(ours)}\n  native  ${shown(theirs)}`
      + `\n  worst seed: browser ${Math.max(...here.map(s => s.shape_excess)).toFixed(5)}, native `
      + `${Math.max(...native.map(s => s.shape_excess)).toFixed(5)}`);
  }
  const of = name => Math.round(median(times.map(t => t[name])));
  console.log(`median of ${times.length} solves: ${of('all')} ms, of which starting ${of('start')}, `
    + `scoring ${of('score')} in ${of('waits')} batches, finishing ${of('finish')}; slowest `
    + `${Math.round(Math.max(...times.map(t => t.all)))} ms`);
} finally {
  await browser.close();
  await rm(files, { recursive: true, force: true });
}
process.exit(behind ? 1 : 0);
