import assert from 'node:assert/strict';
import { test } from 'node:test';
import { connect } from '../../ondemand/calls.js';
import { TILE, tiles, tileView } from '../../ondemand/export.js';
import { CHUNK } from '../../ondemand/scorer.js';
import { between, drive, pieces, slideBetween, turnTo } from '../../ondemand/search.js';

const near = (got, want, within = 1e-12) => {
  assert.equal(got.length, want.length);
  got.forEach((v, i) => assert.ok(Math.abs(v - want[i]) < within, `${got} is not ${want}`));
};
// A turn of `degrees` about y.
const about = degrees => {
  const half = degrees * Math.PI / 360;
  return [Math.cos(half), 0, Math.sin(half), 0];
};

test('a turn goes steadily, and the shorter way round', () => {
  const from = about(10), to = about(110);
  near(between(from, to, 0), from);
  near(between(from, to, 1), to);
  near(between(from, to, 0.25), about(35));
  // The same rotation with every sign changed turns no further.
  near(between(from, to.map(c => -c), 0.25), about(35));
  near(between(from, from, 0.5), from);
  near(between(from, from.map(c => -c), 0.5), from);
  near(between(about(0), about(1e-7), 0.5), about(5e-8));
});

test('the frame slides the shorter way to its place, round past 2', () => {
  near([slideBetween(0.25, 0.75, 0.5), slideBetween(0.75, 0.25, 0.5)], [0.5, 0.5]);
  near([slideBetween(1.75, 0.25, 0.25), slideBetween(0.25, 1.75, 0.75)], [1.875, 1.875]);
  near([slideBetween(1.75, 0.25, 0.75)], [0.125]);
  // It ends on the very number asked for.
  assert.equal(slideBetween(1.9, 0.1, 1), 0.1);
});

// A clock that moves on 100 ms at each frame.
function clock() {
  let time = 0;
  const waiting = [];
  return {
    now: () => time,
    frame: step => waiting.push(step),
    run() {
      while (waiting.length) {
        time += 100;
        waiting.shift()();
      }
    },
  };
}

test('the map turns to the answer over the time given, eased at both ends', async () => {
  const shown = [];
  const time = clock();
  const shares = [];
  const done = turnTo({ from: about(0), to: about(80), duration: 400, ...time,
    show: (q, share) => { shown.push(q); shares.push(share); return true; } });
  time.run();
  assert.equal(await done, true);
  assert.equal(shown.length, 5);
  // A quarter of the time is 0.15625 of the way, eased.
  [0, 0.15625, 0.5, 0.84375, 1].forEach((share, i) => near(shown[i], about(80 * share)));
  near(shares, [0, 0.15625, 0.5, 0.84375, 1]);
});

test('with no time it goes at once, and it stops when the globe is taken', async () => {
  const shown = [];
  const at = clock();
  assert.equal(await turnTo({ from: about(0), to: about(80), duration: 0, ...at,
    show: q => { shown.push(q); return true; } }), true);
  assert.deepEqual(shown, [about(80)]);

  const time = clock();
  let frames = 0;
  const done = turnTo({ from: about(0), to: about(80), duration: 1000, ...time,
    show: () => ++frames < 3 });
  time.run();
  assert.equal(await done, false);
  assert.equal(frames, 3);
});

// Each batch is scored for the frames the search says it wants.
test('each batch is scored for the frames wanted of it', async () => {
  const asked = [];
  const replies = [{ batch: 'b', wants: 1 }, { batch: 'c', wants: 2 }, { batch: null, wants: 2 }];
  await drive({
    call: async op => (op === 'step' ? replies.shift() : 'answer'),
    score: async (batch, wants) => asked.push([batch, wants]),
    batch: 'a', wants: 3, progress: () => {}, cancelled: () => false,
  });
  assert.deepEqual(asked, [['a', 3], ['b', 1], ['c', 2]]);
});

// A search of three batches, as the worker would run it.
function search() {
  const calls = [];
  const batches = ['second', 'third', null];
  return {
    calls,
    call: async (op, ...args) => {
      calls.push([op, ...args]);
      return op === 'step' ? { batch: batches.shift(), progress: 1 - batches.length / 4 } : 'answer';
    },
    score: async batch => `${batch} scored`,
  };
}

test('batches are scored and handed back until there are none, then finished', async () => {
  const { calls, call, score } = search();
  const progress = [];
  const got = await drive({ call, score, batch: 'first', progress: p => progress.push(p),
    cancelled: () => false });
  assert.equal(got, 'answer');
  assert.deepEqual(calls, [['step', 'first scored'], ['step', 'second scored'],
    ['step', 'third scored'], ['finish']]);
  assert.deepEqual(progress, [0.5, 0.75, 1]);
});

test('a cancelled search gives nothing and asks for no more', async () => {
  // Cancelled at each of the places it looks: the looks of three batches and the end.
  for (let at = 1; at <= 7; at++) {
    const { calls, call, score } = search();
    let looks = 0;
    const got = await drive({ call, score, batch: 'first', progress: () => {},
      cancelled: () => ++looks >= at });
    assert.equal(got, null, `at look ${at}`);
    // Two looks to a batch, and the last after finishing.
    assert.equal(calls.length, at < 7 ? Math.floor(at / 2) : 4, `at look ${at}`);
  }
});

test('a search taken in pieces is stepped to its answer, or dropped', async () => {
  const replies = [{ progress: 0.25 }, { progress: 0.5 }, { answer: 'found' }];
  const run = cancelled => {
    const left = [...replies];
    const calls = [];
    const shares = [];
    const done = pieces({
      call: async op => (calls.push(op), left.shift()),
      progress: share => shares.push(share),
      cancelled: () => cancelled(calls.length),
    });
    return done.then(answer => ({ answer, calls, shares }));
  };
  assert.deepEqual(await run(() => false), { answer: 'found',
    calls: ['step_search', 'step_search', 'step_search'], shares: [0.25, 0.5] });
  // Cancelled during the second: nothing of it is shown and no more is asked.
  assert.deepEqual(await run(asked => asked === 2), { answer: null,
    calls: ['step_search', 'step_search'], shares: [0.25] });
});

test('tiles cover the picture once, and start where pairs of pixels do', () => {
  assert.equal(TILE % 2, 0);
  const made = tiles(2500, 1443, 1024);
  assert.deepEqual(made.map(t => [t.x, t.y, t.width, t.height]), [
    [0, 0, 1024, 1024], [1024, 0, 1024, 1024], [2048, 0, 452, 1024],
    [0, 1024, 1024, 419], [1024, 1024, 1024, 419], [2048, 1024, 452, 419],
  ]);
  assert.deepEqual(tiles(8, 4, 8), [{ x: 0, y: 0, width: 8, height: 4 }]);
});

test('a tile is drawn from its own corner of the map', () => {
  const view = tileView({ x: 100, y: 50 }, 400, 200, [0, 0, 3, 1]);
  near(view.origin, [0.75, 0.75]);
  near(view.step, [0.0075, -0.005]);
  // A box of another height, about the origin.
  const about = tileView({ x: 100, y: 50 }, 400, 200, [-3, -1, 6, 2]);
  near(about.origin, [-1.5, 0.5]);
  near(about.step, [0.015, -0.01]);
});

test('jobs for the card start where a part of a buffer may', () => {
  // 16 bytes to an orientation, and offsets in multiples of 256.
  assert.equal((16 * CHUNK) % 256, 0);
});

// A worker that keeps what it is sent, for the test to answer.
function fake() {
  const sent = [];
  return { sent, terminated: false, postMessage: m => sent.push(m),
    terminate() { this.terminated = true; } };
}

test('each call of the worker gets its own answer or error', async () => {
  const worker = fake();
  const { call } = connect(worker);
  const first = call('a', 1), second = call('b', 2, 3);
  assert.deepEqual(worker.sent.map(({ op, args }) => [op, args]), [['a', [1]], ['b', [2, 3]]]);
  const [one, two] = worker.sent.map(m => m.id);
  worker.onmessage({ data: { id: two, error: 'no' } });
  worker.onmessage({ data: { id: one, value: 7 } });
  assert.equal(await first, 7);
  await assert.rejects(second, /no/);
});

test('a worker that fails or is closed answers nothing more', async () => {
  for (const end of [
    (worker) => worker.onerror({ message: 'broken' }),
    (worker, close) => close(),
  ]) {
    const worker = fake();
    const { call, close } = connect(worker);
    const waiting = call('a');
    end(worker, close);
    await assert.rejects(waiting, /broken|stopped/);
    await assert.rejects(call('b'), /broken|stopped/);
    assert.equal(worker.sent.length, 1);
  }
});
