// Is the browser's solver as good as the command line's? Ten seeds on each test
// world with its true mask, in both, at the default limit of 9% of the worst
// corner, each taking the better frame: no seed of the browser's may be in a
// worse tier than the worst of the native, and with shape and cut taken
// together, as the search weighs them, the median of its answers must be no
// more than 0.0005 worse, both scored on Samples::dense. Either alone may
// differ, where two answers are nearly as good. With --cuts, fewest cuts come
// first in both, and the cut counts for 5. With --global the limit is 3% of all
// the land. Sixty solves of each, so not part of
// the tests. Needs a graphics chip to be quick; settings as harness.mjs has
// them.
//
//   node web/tests/quality.mjs [--cuts] [--global] [WORLD...]

import { execFileSync } from 'node:child_process';
import { copyFile, readFile, rm } from 'node:fs/promises';
import { join } from 'node:path';
import { open, root, scratch } from './harness.mjs';
import { caller, prepare } from './suite.mjs';

// The two Earths share a mask.
const WORLDS = ['vesper', 'earth-blue-marble', 'synth-height', 'synth-labelled',
  'synth-parchment', 'synth-political'];
const SEEDS = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9];
const args = process.argv.slice(2);
const priority = args.includes('--cuts') ? 'cuts' : 'shapes';
const scope = args.includes('--global') ? 'global' : 'local';
const limit = scope === 'global' ? 0.03 : 0.09;
// Tier::limits, the strictest first.
const TIERS = [[0.11, limit], [0.143, 2 * limit], [1, 1]];
// search.rs's CUT_WEIGHT and CUTS_FIRST.
const together = s => s.shape_excess + (priority === 'cuts' ? 5 : 0.1) * s.cut;

const tier = s => 1 + TIERS.findIndex(
  ([cut, wrong]) => s.cut <= cut
    && (scope === 'global' ? s.misscaled : s.misscaled_local) <= wrong);
const SCORES = ['cut', 'shape_excess', 'misscaled', 'misscaled_local'];
const median = values => {
  const sorted = [...values].sort((a, b) => a - b);
  return (sorted[(sorted.length - 1) >> 1] + sorted[sorted.length >> 1]) / 2;
};
// The worst of each, which need not be of one seed.
const worstOf = scores => ({
  tier: Math.max(...scores.map(tier)),
  ...Object.fromEntries(SCORES.map(name => [name, Math.max(...scores.map(s => s[name]))])),
});
const medians = scores => ({
  tier: median(scores.map(tier)),
  ...Object.fromEntries(SCORES.map(name => [name, median(scores.map(s => s[name]))])),
});
const wide = scores => `${scores.filter(s => s.wide).length} of ${scores.length} wide`;
const shown = m => `tier ${m.tier} shape ${m.shape_excess.toFixed(5)} cut ${m.cut.toFixed(4)} `
  + `missized ${m.misscaled.toFixed(4)}, local ${m.misscaled_local.toFixed(4)}`;

const chosen = args.filter(arg => !arg.startsWith('--'));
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
      execFileSync(binary, ['solve', mask, '--mask', mask, '--seed', `${seed}`,
        '--priority', priority, '--missized-scope', scope, '-o', out], { stdio: 'ignore' });
      const { score, frame } = JSON.parse(await readFile(out, 'utf8'));
      native.push({ ...score, wide: frame === 'wide' });
    }
    const here = [];
    // A few at a time, to stay within the time one call may take.
    for (const seed of SEEDS) here.push(...await call('solves',
      { mask: `/scratch/${world}.png`, seeds: [seed], priority, scope }));
    times.push(...here.map(s => s.times));
    const [ours, theirs] = [medians(here), medians(native)];
    const worst = Math.max(...here.map(tier)) - Math.max(...native.map(tier));
    const [merit, against] = [here, native].map(scores => median(scores.map(together)));
    const short = worst > 0 || (ours.tier === theirs.tier && merit > against + 0.0005);
    behind += short;
    console.log(`${world}${short ? '  BEHIND' : ''}`
      + `\n  browser ${shown(ours)}, ${wide(here)}\n  native  ${shown(theirs)}, ${wide(native)}`
      + `\n  shape and cut: browser ${merit.toFixed(5)}, native ${against.toFixed(5)}`
      + `\n  worst seed: browser ${shown(worstOf(here))}\n              native  ${shown(worstOf(native))}`);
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
