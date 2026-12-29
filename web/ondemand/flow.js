// Finding the best view, step by step: find the land, show it and let it be
// mended, solve, and turn the map to the answer. One look at the land serves
// every projection: another can be chosen at any step.

const SEED = 0;
// The one whose search is scored on the card. The others' are in a module of
// their own, and run in the worker.
const TETRA = 'tetra-rect';
// The choice of its frames, numbered as the worker's `start` takes them.
const CHOICES = ['Automatic', 'Classic', 'Wide'];
// How long the map takes to go, and to come back, for a change of net or frame.
const FADE = 250;
// The ends of the slider of the most missized land allowed on the tetrahedral
// map, in percent, by what that is a share of.
const MISSIZED = {
  local: { min: 1, max: 13, step: 1 }, global: { min: 0.5, max: 6, step: 0.5 },
};
// The words beside it. The choices are worded by the names of generated.js.
const ALLOWED = 'Missized land allowed:';
const AS_SHARE = 'As a share of:';
const SCOPES = { local: 'The worst area', global: 'All land' };
const TRADE = 'Less missized land means more cuts or worse shapes.';
const PRIORITIES = { shapes: 'True shapes first', cuts: 'Fewest cuts first' };
// The keys that move a slider.
const SLIDING = /^(Arrow|Page|Home$|End$)/;

const percent = share => `${(100 * share).toFixed(share < 0.1 ? 1 : 0)}%`;
const hex = colour => `#${colour.map(c => c.toString(16).padStart(2, '0')).join('')}`;
const sentence = line => line.charAt(0).toUpperCase() + line.slice(1);

// `parts` is what start.js loads: the dialog, the worker, the scorer, the
// overlay and the search's driver.
export function createFlow(app, parts) {
  const {
    dialog, element, connect, spawn, createScorer, createOverlay, drive, turnTo, batch,
    format, pixels, read, save, pieces, slideBetween, setFrame, choices: offered,
  } = parts;
  // 'closed', 'looking', 'land', 'solving', 'turning' or 'result'.
  let step = 'closed';
  let worker = null, land = null, overlay = null, overlayOn = null;
  let picture = null, busy = false, error = '', answer = null, progress = 0;
  // Whether the tint is shown over the land, and over an answer.
  let tinted = { land: true, result: false };
  // What has been found for each projection of the land as it stands, and
  // whether an answer is what was last looked at.
  let answers = {}, viewing = false;
  // The projection being solved for, and the orientation the turn to its
  // answer last set.
  let solving = null, turning = null;
  // The frames of the tetrahedral map that may be solved for, as an index of
  // CHOICES, and the wide frame's slide when it was last left.
  let choice = 0, slid = 0;
  // What the limit on missized land is a share of, what comes first, each
  // share's own limit, in percent, and the answer that a solve with other
  // choices set out from, to go back to if it is cancelled.
  let [scope] = offered.SCOPES, [first] = offered.PRIORITIES, from = null;
  const limits = { ...offered.LIMITS };
  // Whether the slider is held by a pointer, or moved by a key that is down,
  // and whether the box is waiting for it to be let go of.
  let held = false, keyed = false, stale = false;
  // Counts what has been started, so that a cancelled job's answer is dropped.
  let job = 0;
  // Whether the box is showing something else for now.
  let hidden = false;

  function overlayFor(renderer) {
    if (overlayOn === renderer.device) return overlay;
    const made = createOverlay(renderer.device, format());
    if (land) made.set(land.grey, land.width, land.height);
    overlay?.destroy();
    overlay = made;
    overlayOn = renderer.device;
    return made;
  }

  // Makes the tint ready for the map now shown, and shows it.
  async function tintMap() {
    const renderer = app.renderer();
    if (!renderer || !land) return;
    await overlayFor(renderer).use(renderer.parts(app.map().kind));
    hook();
  }

  // The place on the plane that Enter flips: the middle of the view, or if that
  // is off the map, as it is between two hemispheres, the nearest place on it.
  // With it, where that is on the canvas, in its CSS pixels.
  function aim() {
    const { canvas, state, geometry: g } = app;
    const map = app.map(), { width, height } = canvas;
    const middle = g.toPlane(state.view, width, height, width / 2, height / 2, map.box);
    const scale = g.scale(state.view, width, height, map.box);
    const off = map.near && !map.rest(...middle);
    const at = (off && map.near(...middle, 8 * devicePixelRatio / scale)) || middle;
    const css = canvas.clientWidth / width;
    return {
      off: at !== middle,
      at,
      mark: [(width / 2 + (at[0] - middle[0]) * scale) * css,
        (height / 2 - (at[1] - middle[1]) * scale) * css],
    };
  }

  const looking = () => !hidden && step === 'land';

  // Heard before the page's own, which can only flip the middle.
  app.canvas.addEventListener('keydown', event => {
    if (event.key !== 'Enter' || event.ctrlKey || event.metaKey || event.altKey || !looking()) return;
    const { off, at } = aim();
    if (!off) return;
    event.preventDefault();
    event.stopImmediatePropagation();
    mend('flipRegion', app.geometry.rotate(app.state.q, app.map().rest(...at)));
  }, true);

  // The tint is shown while the land is being looked at.
  function hook() {
    app.hooks.tapped = looking() ? vector => mend('flipRegion', vector) : null;
    const tint = !hidden && tinted[step] && overlay;
    dialog.aim(looking() ? () => aim().mark : null);
    app.hooks.drawn = tint || looking() ? target => {
      if (tint) overlay.draw(target, app.renderer().parts(app.map().kind));
      // The mark stays with its place as the view moves.
      if (looking()) dialog.aim(() => aim().mark);
    } : null;
    app.redraw();
  }

  function go(next) {
    step = next;
    hook();
    render();
  }

  const button = (id, label, onclick, extra = {}) =>
    element('button', { id, type: 'button', disabled: busy, onclick, ...extra }, label);
  const row = (...children) => element('div', { class: 'row' }, ...children);
  const failure = () => error && element('p', { role: 'alert', class: 'warning' }, error);

  function tintToggle() {
    const over = step === 'land' ? 'land' : 'result';
    return element('label', {}, element('input', {
      id: 'tint', type: 'checkbox', checked: tinted[over],
      onchange: event => { tinted[over] = event.target.checked; hook(); },
    }), 'Show the land tint');
  }

  // Holding the solver to a frame also shows it.
  function choose(i) {
    choice = i;
    const { frame } = app.state;
    if (CHOICES[i] === 'Classic' && frame) {
      slid = frame.slide;
      reframe(null);
    } else if (CHOICES[i] === 'Wide' && !frame) {
      reframe(slid);
    }
    render();
  }

  // The score was for the frame that was.
  function reframe(slide) {
    setFrame(app, slide);
    app.state.score = null;
    app.settle();
  }

  // Which frame to solve for, offered for the tetrahedral map.
  function frames() {
    if (app.map().name !== TETRA) return false;
    const choices = CHOICES.map((name, i) => element('label', {}, element('input', {
      id: `frame-${i}`, type: 'radio', name: 'frame', checked: choice === i,
      onchange: () => choose(i),
    }), name));
    return element('fieldset', {},
      element('legend', {}, 'Frame of the map to solve for:'), row(...choices));
  }

  // The frame of an answer for the tetrahedral map, as the command line says it.
  const framed = slide => slide !== undefined && element('li', {},
    slide === null ? 'The classic frame' : 'The wide frame');

  // Whether there is an answer on show, or on its way, for a new choice to
  // solve again.
  const answered = () => ['solving', 'turning', 'result'].includes(step);

  // Solves again if the slider was left somewhere new.
  function commit() {
    if (keyed || held) return;
    const value = +slider.value;
    if (value !== limits[scope] && answered()) {
      limits[scope] = value;
      solve(true);
    } else if (stale) {
      render();
    }
  }

  function release() {
    removeEventListener('pointerup', release, true);
    removeEventListener('pointercancel', release, true);
    held = false;
    commit();
  }

  const shown = element('output', { for: 'missized' });
  const slider = element('input', {
    id: 'missized', type: 'range', 'aria-describedby': 'missized-trade',
    oninput: () => say(+slider.value),
    // While a key is down or the pointer holds it, it is still on its way.
    onchange: () => commit(),
    onkeydown: event => { if (SLIDING.test(event.key)) keyed = true; },
    onkeyup: event => {
      if (!SLIDING.test(event.key)) return;
      keyed = false;
      commit();
    },
    onblur: () => { keyed = false; commit(); },
    onpointerdown: () => {
      held = true;
      addEventListener('pointerup', release, true);
      addEventListener('pointercancel', release, true);
    },
  });

  function say(percentage) {
    shown.textContent = `${percentage}%`;
    slider.setAttribute('aria-valuetext', `${percentage} percent`);
  }

  // Radio buttons for the values named, under `legend`, and `chosen` with the
  // one taken.
  function radios(name, legend, words, values, chosen) {
    const inputs = values.map(value => element('input', {
      id: `${name}-${value}`, type: 'radio', name, value,
      onchange: () => { chosen(value); solve(true); },
    }));
    const set = element('fieldset', {}, element('legend', {}, legend), row(...inputs.map(
      input => element('label', {}, input, words[input.value]))));
    return { set, check: value => inputs.forEach(i => { i.checked = i.value === value; }) };
  }

  const scopes = radios('scope', AS_SHARE, SCOPES, offered.SCOPES,
    value => { scope = value; });
  const priorities = radios('priority', 'What comes first:', PRIORITIES, offered.PRIORITIES,
    value => { first = value; });

  const limiting = element('div', {},
    element('p', {}, element('label', { for: 'missized' }, ALLOWED), ' ', shown, slider),
    scopes.set,
    element('p', {}, element('small', { id: 'missized-trade' }, TRADE)),
    priorities.set,
    element('p', {}, element('small', { id: 'order' },
      'Your choices above come first. Then come the limits: yours, and at most '
      + `${offered.MOST_CUT}% of the cut on land. If no view is within them, they are loosened, `
      + 'and then dropped. Among the views within them, what you put first decides. A wide view '
      + 'is then slid to have little land near its ends. Last, each view is turned so that north '
      + 'is up.')));

  // Offered for an answer in the tetrahedral rectangle. The same elements each
  // time: moved before the box takes note, they would lose the keyboard.
  function missized() {
    if (app.map().name !== TETRA) return false;
    Object.assign(slider, MISSIZED[scope]);
    slider.value = `${limits[scope]}`;
    say(limits[scope]);
    scopes.check(scope);
    priorities.check(first);
    return limiting;
  }

  // Sets the choices to those of a score: an answer's, or an orientation
  // file's, which may hold anything.
  function adopt({ max_missized: most, missized_scope: share, priority }) {
    if (!offered.SCOPES.includes(share) || !offered.PRIORITIES.includes(priority)
        || typeof most !== 'number' || !(most > 0)) return;
    [scope, first] = [share, priority];
    // As near as the slider goes.
    const { min, max, step } = MISSIZED[scope];
    const near = Math.round(100 * most / step) * step;
    limits[scope] = Math.min(Math.max(near, min), max);
  }

  // An orientation file has been opened: its choices are taken, and a search
  // under way, for others, is dropped.
  function opened() {
    if (!app.asked) return;
    if (step === 'solving') {
      stop();
      step = from ? 'result' : 'land';
    }
    adopt(app.asked);
    app.asked = null;
    if (step !== 'closed') go(step);
  }

  // What the search of the projection being solved for does.
  const trying = () => (solving === TETRA ? 'Trying tens of thousands of ways to turn the globe…'
    : solving === 'dymaxion' ? 'Trying ways to turn the globe and unfold it…'
      : 'Turning the globe about its axis to find the best way round…');

  function groups() {
    const all = [];
    for (let i = 0; 5 * i < land.groups.length; i++) {
      const [r, g, b, area, isLand] = land.groups.slice(5 * i, 5 * i + 5);
      const colour = hex([r, g, b]);
      const is = isLand ? 'land' : 'sea';
      all.push(button(`group-${i}`, `${percent(area)} ${is}`, () => mend('flipGroup', i), {
        'aria-pressed': isLand ? 'true' : 'false',
        'aria-label': `Colour ${colour}, ${percent(area)} of the globe, ${is}. Press to flip it.`,
      }));
      all.at(-1).prepend(element('i', { style: `background: ${colour}`, 'aria-hidden': 'true' }));
    }
    return all.length > 0 && [
      element('p', {}, 'Colours. Press one to flip all of it between land and sea:'),
      row(...all),
    ];
  }

  // What to take ice for, offered where there is ice.
  function ice() {
    if (land.ice === null) return false;
    const choices = ['Automatic', 'Ice is land', 'Ice is sea'].map((name, i) =>
      element('label', {}, element('input', {
        id: `ice-${i}`, type: 'radio', name: 'ice', checked: land.ice === i,
        onchange: () => mend('setIce', i),
      }), name));
    return element('fieldset', {},
      element('legend', {}, 'Ice and snow by the sea:'), row(...choices));
  }

  function landBox() {
    const upload = element('input', {
      id: 'mask-file', type: 'file', accept: 'image/png,image/jpeg', hidden: true,
      onchange: event => {
        const [file] = event.target.files;
        if (file) takeMask(file);
      },
    });
    dialog.show('Check the land', [
      element('p', { id: 'land-summary', role: 'status' },
        `${percent(land.fraction)} of the globe is land, from ${land.source}.`),
      land.report.length > 0 && element('ul', { id: 'land-report' },
        ...land.report.map(line => element('li', {}, sentence(line)))),
      !land.confident && element('p', { id: 'doubt', class: 'warning' },
        'Not sure enough what is land. Check the tint against the map and mend what is wrong '
        + 'before solving.'),
      element('p', {}, 'Orange is land and blue is sea: if they are the wrong way round, press '
        + 'Invert. Click or tap the map (or focus it and press Enter) to flip one stretch.'),
      row(tintToggle()),
      ice(),
      ...groups() || [],
      row(button('invert', 'Invert', () => mend('invert')),
        button('undo', 'Undo', () => mend('undo'), { disabled: busy || !land.canUndo }),
        button('upload', 'Upload a mask', () => upload.click())),
      upload,
      frames(),
      element('div', { class: 'actions' },
        failure() || null,
        row(button('solve', land.confident ? 'Find the best view' : 'I have checked it: solve',
          () => solve(), { class: 'primary' }), button('close', 'Close', close))),
    ], { flow: true, onEscape: close, marked: true });
  }

  const verdict = busy => element('ul', { id: 'verdict', 'aria-busy': busy ? 'true' : false },
    framed(answer.slide),
    ...answer.verdict.map(line => element('li', {}, sentence(line))));
  const searching = () => [
    element('p', { role: 'status' }, trying()),
    element('progress', { id: 'progress', max: '1', value: `${progress}`,
      'aria-label': 'Solving' }),
    row(button('cancel', 'Cancel', cancel)),
  ];

  function render() {
    if (hidden) return;
    // Drawing the box afresh would end a drag of the slider, or put it back
    // while a key is moving it.
    stale = held || keyed;
    if (stale) return;
    if (step === 'looking') {
      dialog.show('Looking for land', [
        element('p', { role: 'status' }, 'Working out what is land and what is sea…'),
        element('progress', { 'aria-label': 'Looking for land' }),
        row(button('close', 'Cancel', close)),
      ], { flow: true, onEscape: close });
    } else if (step === 'land') {
      landBox();
    } else if (step === 'solving' && from) {
      // Under the same title, so that the slider keeps the keyboard.
      dialog.show('The best view', [verdict(true), missized(), ...searching()],
        { flow: true, onEscape: cancel });
    } else if (step === 'solving') {
      dialog.show('Finding the best view', searching(), { flow: true, onEscape: cancel });
    } else if (step === 'turning' || step === 'result') {
      dialog.show('The best view', [
        // Busy while the map is on its way there.
        verdict(step === 'turning'),
        missized(),
        row(tintToggle()),
        row(button('save-orientation', 'Save orientation', save),
          button('save-picture', 'Save picture', parts.savePicture)),
        row(button('back', 'Back to the land', () => { viewing = false; go('land'); }),
          button('close', 'Close', close)),
      ], { flow: true, onEscape: close });
    }
  }

  // Runs one of the worker's mends of the land, one at a time.
  async function mend(op, ...args) {
    if (busy || step !== 'land') return;
    busy = true;
    error = '';
    const mine = job;
    try {
      const made = await worker.call(op, ...args);
      if (mine !== job) return;
      land = made;
      // What was found was for the land as it was.
      answers = {};
      viewing = false;
      overlay.set(land.grey, land.width, land.height);
    } catch (e) {
      if (mine !== job) return;
      error = sentence(e.message);
    } finally {
      busy = false;
    }
    hook();
    render();
  }

  const pixelsOf = canvas => {
    const { width, height } = canvas;
    const { data } = canvas.getContext('2d').getImageData(0, 0, width, height);
    return [data, width, height];
  };

  async function takeMask(file) {
    try {
      await mend('upload', ...pixelsOf(await read(file)));
    } catch (e) {
      error = `Cannot open ${file.name}: ${e.message}`;
      render();
    }
  }

  async function look() {
    const mine = ++job;
    picture = app.state.picture;
    tinted = { land: true, result: false };
    error = '';
    answer = null;
    answers = {};
    viewing = false;
    land = null;
    go('looking');
    try {
      worker?.close();
      worker = connect(spawn());
      await worker.call('init', parts.wasm);
      const found = await worker.call('detect', ...pixelsOf(await pixels()));
      if (mine !== job) return;
      land = found;
      if (app.renderer()) overlayFor(app.renderer()).set(land.grey, land.width, land.height);
      await tintMap();
      if (mine !== job) return;
      go('land');
    } catch (e) {
      if (mine !== job) return;
      close();
      app.say(`Cannot find the land: ${e.message}`);
    }
  }

  const reducedMotion = () => matchMedia('(prefers-reduced-motion: reduce)').matches;
  const wait = ms => new Promise(done => setTimeout(done, ms));

  const showProgress = share => {
    progress = share;
    const bar = document.getElementById('progress');
    if (bar) bar.value = share;
  };

  // The tetrahedral rectangle's search, its batches scored on the card.
  async function scored(cancelled) {
    const world = await worker.call('start', SEED, batch, choice, limits[scope] / 100,
      offered.SCOPES.indexOf(scope), offered.PRIORITIES.indexOf(first));
    if (cancelled()) return null;
    const scorer = await createScorer(app.renderer().device, parts.score, world);
    try {
      return await drive({
        call: worker.call, score: scorer.score, batch: world.batch, wants: world.wants,
        cancelled, progress: showProgress,
      });
    } finally {
      scorer.destroy();
    }
  }

  // Another projection's.
  async function searched(name, cancelled) {
    await worker.call('search', parts.searches, name, SEED);
    if (cancelled()) return null;
    return pieces({ call: worker.call, cancelled, progress: showProgress });
  }

  // Turns the globe to the answer, sliding the wide frame along if it is shown
  // and wanted, and gives whether it got there. Anyone who takes hold of it on
  // the way keeps it.
  function turnGlobe(found, cancelled) {
    const from = app.state.frame?.slide ?? null, to = found.slide ?? null;
    return turnTo({
      from: app.state.q, to: found.quaternion, duration: reducedMotion() ? 0 : 1500,
      frame: requestAnimationFrame.bind(globalThis), now: () => performance.now(),
      show: (q, share) => {
        if (cancelled() || app.state.q !== turning) return false;
        turning = q;
        if (from !== null && to !== null) setFrame(app, slideBetween(from, to, share));
        app.turn(q);
        return true;
      },
    });
  }

  // Does `change` with the map gone, and brings it back: for what cannot be
  // turned to. It changes at once for those who ask for less motion.
  async function faded(change) {
    const { style } = app.canvas;
    if (!reducedMotion()) {
      style.transition = `opacity ${FADE}ms`;
      style.opacity = '0';
      await wait(FADE);
    }
    try {
      return await change();
    } finally {
      style.opacity = '';
    }
  }

  // A new net cannot be turned to from the old.
  function unfold(name, found, cancelled) {
    const { state, geometry: g } = app;
    const same = JSON.stringify(state.net) === JSON.stringify(found.net);
    return faded(async () => {
      const projections = await app.projections();
      const select = document.getElementById('projection');
      while (!cancelled() && state.q === turning) {
        // Not without a card, nor over another projection that is on its way.
        if (app.renderer() && select.value === name) {
          await projections.show(name, { q: found.quaternion, net: found.net, score: found.score });
          if (state.net === found.net) {
            if (!same) {
              state.view = g.home(app.map().box);
              app.redraw();
            }
            return true;
          }
        }
        await wait(50);
      }
      return false;
    });
  }

  // Nor can the other frame.
  function reframed(found, cancelled) {
    return faded(() => {
      if (cancelled() || app.state.q !== turning) return false;
      setFrame(app, found.slide);
      app.turn(found.quaternion);
      turning = found.quaternion;
      return true;
    });
  }

  // How the map goes to an answer.
  function goTo(name, found, cancelled) {
    if (found.net) return unfold(name, found, cancelled);
    const other = name === TETRA && (found.slide === null) !== (app.state.frame === null);
    return other ? reframed(found, cancelled) : turnGlobe(found, cancelled);
  }

  // Turns the map to an answer and shows what there is to say of it.
  async function arrive(name, found, cancelled) {
    turning = app.state.q;
    go('turning');
    const arrived = await goTo(name, found, cancelled);
    if (cancelled()) return;
    if (arrived) app.state.score = found.score;
    // The address follows.
    app.settle();
    go('result');
  }

  // From the land, or `again` from an answer, with other choices: what was
  // under way is dropped.
  async function solve(again = false) {
    if (!again && (busy || step !== 'land')) return;
    // An answer that the map had not reached is turned to if this is cancelled.
    const unreached = step === 'turning' || (step === 'solving' && from?.unreached);
    from = again ? { answer, unreached } : null;
    const mine = ++job;
    const cancelled = () => mine !== job;
    const name = app.map().name;
    solving = name;
    error = '';
    progress = 0;
    go('solving');
    try {
      const found = await (name === TETRA ? scored(cancelled) : searched(name, cancelled));
      if (!found || cancelled()) return;
      answer = answers[name] = found;
      viewing = true;
      // The answer is shown bare.
      tinted.result = false;
      await arrive(name, found, cancelled);
    } catch (e) {
      if (cancelled()) return;
      error = `Cannot solve: ${e.message}`;
      go('land');
    }
  }

  // Stops the search. The choices go back to what the answer shown was for.
  function stop() {
    job++;
    if (from) adopt(from.answer.score);
  }

  function cancel() {
    stop();
    if (!from) return go('land');
    if (!from.unreached) return go('result');
    const mine = job;
    arrive(TETRA, from.answer, () => mine !== job);
  }

  function close() {
    job++;
    step = 'closed';
    busy = false;
    held = keyed = stale = false;
    worker?.close();
    worker = null;
    overlay?.destroy();
    overlay = overlayOn = null;
    land = answer = null;
    answers = {};
    hook();
    if (!hidden) dialog.close();
  }

  app.hooks.opened = opened;
  // One opened before there was anything here to tell.
  opened();

  // Another picture, or the same on a new graphics device.
  app.hooks.replaced = async () => {
    if (step === 'closed') return;
    if (app.state.picture !== picture) return close();
    // What was on the card went with it.
    if (step === 'solving' && solving === TETRA) cancel();
    await tintMap();
    hook();
  };

  // Puts the map at an answer at once, unless it has been taken hold of.
  function take({ quaternion: q, net, score, slide }) {
    if (app.state.q !== turning) return;
    Object.assign(app.state, { q, score }, net && { net });
    if (slide !== undefined) setFrame(app, slide);
  }

  return {
    get step() { return step; },
    // Starts, or comes back to where it was.
    open() {
      hidden = false;
      if (step === 'closed' || app.state.picture !== picture) look();
      else {
        go(step);
        tintMap();
      }
    },
    // Another projection is about to take the place of the one shown. A search
    // for this one stops. A turn to its answer is taken as made, so that the
    // answer is there on coming back.
    leaving() {
      hidden = false;
      if (step === 'solving') {
        stop();
        if (from?.unreached) take(from.answer);
        step = 'land';
      } else if (step === 'turning') {
        job++;
        take(answer);
        app.canvas.style.opacity = '';
        step = 'result';
      }
      hook();
    },
    // Another map is in place: its answer if it has one and answers were being
    // looked at, and otherwise the land.
    switched() {
      if (step === 'closed') return;
      if (step === 'land' || step === 'result') {
        answer = answers[app.map().name] ?? null;
        step = viewing && answer ? 'result' : 'land';
        error = '';
      }
      // While turning it is the same projection, with a new net.
      if (step !== 'turning') go(step);
      tintMap();
    },
    // Lets the box show something else.
    hide() {
      hidden = true;
      hook();
    },
    show() {
      hidden = false;
      if (step === 'closed') dialog.close();
      else {
        go(step);
        tintMap();
      }
    },
  };
}
