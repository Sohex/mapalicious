// Driving the searches, and the turn to their answers. A search is Rust, in the
// worker: this passes the tetrahedral rectangle's batches to the scorer and the
// scores back, and takes the others a piece at a time.

// Orientations asked for at once. Few large batches, since a browser may take
// 100 ms to say that the card has finished one: see Search::next_batch.
export const BATCH = 20000;

// Runs the search that `call('start')` began, whose first batch is `batch`, to
// be scored for the frames `wants` says, and gives the answer, or null once
// `cancelled()`.
export async function drive({ call, score, batch, wants, progress, cancelled }) {
  while (batch) {
    const scores = await score(batch, wants);
    if (cancelled()) return null;
    const next = await call('step', scores);
    if (cancelled()) return null;
    ({ batch, wants } = next);
    progress(next.progress);
  }
  const answer = await call('finish');
  return cancelled() ? null : answer;
}

// Runs the search that `call('search')` began to its end, a piece at a time,
// and gives the answer, or null once `cancelled()`.
export async function pieces({ call, progress, cancelled }) {
  for (;;) {
    const next = await call('step_search');
    if (cancelled()) return null;
    if (next.answer) return next.answer;
    progress(next.progress);
  }
}

// The rotation a share `t` of the way from `from` to `to`, turning steadily the
// shorter way round. Quaternions are [w, x, y, z].
export function between(from, to, t) {
  let cos = from.reduce((sum, a, i) => sum + a * to[i], 0);
  const sign = cos < 0 ? -1 : 1;
  cos = Math.min(Math.abs(cos), 1);
  const angle = Math.acos(cos);
  // Nearly the same: a straight line serves, and the sine is nearly nothing.
  const [a, b] = angle < 1e-6 ? [1 - t, t]
    : [Math.sin((1 - t) * angle) / Math.sin(angle), Math.sin(t * angle) / Math.sin(angle)];
  const mixed = from.map((v, i) => a * v + sign * b * to[i]);
  const length = Math.hypot(...mixed);
  return mixed.map(v => v / length);
}

// The wide frame's slide a share `t` of the way from `from` to `to`, going the
// shorter way: the map repeats after a slide of 2.
export function slideBetween(from, to, t) {
  if (t === 1) return to;
  const way = ((to - from + 3) % 2) - 1;
  return (from + way * t + 2) % 2;
}

// Turns from `from` to `to` over `duration` ms, calling `show` with the
// rotation and the eased share of the way at each frame drawn, and gives
// whether it got there: it stops if `show` says the globe has been
// taken hold of. With no duration it goes at once.
export function turnTo({ from, to, duration, show, frame, now }) {
  return new Promise(done => {
    const start = now();
    const step = () => {
      const t = duration > 0 ? Math.min((now() - start) / duration, 1) : 1;
      // Eased at both ends.
      const share = t * t * (3 - 2 * t);
      const q = t === 1 ? to : between(from, to, share);
      if (!show(q, share)) return done(false);
      if (t === 1) return done(true);
      frame(step);
    };
    step();
  });
}
