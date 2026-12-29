// Runs the wasm, off the page's thread. It only carries calls across.

let wasm, land, solve;
// The other projections' searches, and the one under way.
let others = null, search = null;

// What the page shows of the land.
function describe() {
  return {
    width: land.width(),
    height: land.height(),
    grey: land.grey(),
    fraction: land.land_fraction(),
    source: land.source(),
    confident: land.confident(),
    report: land.report().split('\n').filter(Boolean),
    groups: Array.from(land.groups()),
    canUndo: land.can_undo(),
    ice: land.ice() ?? null,
  };
}

const OPS = {
  async init(url) {
    wasm = await import(url);
    await wasm.default();
  },
  detect(rgba, width, height) {
    land?.free();
    land = null;
    land = wasm.Land.detect(rgba, width, height);
    return describe();
  },
  upload(rgba, width, height) {
    land.upload(rgba, width, height);
    return describe();
  },
  flipGroup(group) {
    land.flip_group(group);
    return describe();
  },
  flipRegion([x, y, z]) {
    land.flip_region(x, y, z);
    return describe();
  },
  setIce(choice) {
    land.set_ice(choice);
    return describe();
  },
  invert() {
    land.invert();
    return describe();
  },
  undo() {
    land.undo();
    return describe();
  },
  // `frame` is 0 for either frame, 1 for the classic one and 2 for the wide.
  // `missized` is the most that may be missized, a share of what `of`
  // numbers in generated.js's SCOPES, and `priority` numbers its PRIORITIES.
  start(seed, batch, frame, missized, of, priority) {
    solve?.free();
    solve = null;
    solve = new wasm.Solve(land, seed, batch, frame, missized, of, priority);
    return {
      bits: land.bits(),
      width: land.width(),
      height: land.height(),
      border: solve.border(),
      interior: solve.interior(),
      marks: solve.marks(),
      sides: solve.sides(),
      banks: solve.banks(),
      each: solve.each(),
      longShare: solve.long_share(),
      perZone: solve.per_zone(),
      batch: solve.next_batch(),
      wants: solve.wants(),
    };
  },
  step(scores) {
    solve.supply(scores);
    return { batch: solve.next_batch(), wants: solve.wants(), progress: solve.progress() };
  },
  finish() {
    // It gives up its memory.
    const found = solve.finish();
    solve = null;
    const answer = {
      quaternion: Array.from(found.quaternion),
      slide: found.slide ?? null,
      score: {
        cut: found.cut, shape_excess: found.shape_excess, misscaled: found.misscaled,
        misscaled_local: found.misscaled_local, max_missized: found.max_missized,
        missized_scope: found.missized_scope, priority: found.priority,
      },
      verdict: found.verdict.split('\n'),
    };
    found.free();
    return answer;
  },
  // The search of a projection other than the tetrahedral rectangle. Their
  // module is fetched for the first of these.
  async search(url, projection, seed) {
    others ??= await import(url).then(async module => {
      await module.default();
      return module;
    });
    search?.free();
    search = null;
    search = new others.Search(projection, land.bits(), land.width(), land.height(), seed);
  },
  // Does the next piece of it, so that it can be left off between two.
  step_search() {
    if (search.step()) return { progress: search.progress() };
    // It gives up its memory.
    const found = search.finish();
    search = null;
    const { fill, tree_parent: tree, angle } = found;
    const answer = {
      quaternion: Array.from(found.quaternion),
      score: { cut: found.cut, ...fill !== undefined && { fill } },
      net: tree ? { tree_parent: Array.from(tree), angle } : null,
      verdict: [found.verdict],
    };
    found.free();
    return { answer };
  },
  // Scores on the CPU, to test the shader against.
  check: quaternions => solve.score_exactly(quaternions),
};

// One call at a time, so that none meets a half-made world.
let queue = Promise.resolve();
onmessage = ({ data: { id, op, args } }) => {
  queue = queue.then(async () => {
    try {
      postMessage({ id, value: await OPS[op](...args) });
      // While the card scores the first batch, work out what the end is judged by.
      if (op === 'start') solve.prepare();
    } catch (e) {
      postMessage({ id, error: e?.message ?? String(e) });
    }
  });
};
