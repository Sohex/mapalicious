// Finding the best view, step by step: find the land, show it and let it be
// mended, solve, and turn the map to the answer.

const SEED = 0;

const percent = share => `${(100 * share).toFixed(share < 0.1 ? 1 : 0)}%`;
const hex = colour => `#${colour.map(c => c.toString(16).padStart(2, '0')).join('')}`;
const sentence = line => line.charAt(0).toUpperCase() + line.slice(1);

// `parts` is what start.js loads: the dialog, the worker, the scorer, the
// overlay and the search's driver.
export function createFlow(app, parts) {
  const {
    dialog, element, connect, spawn, createScorer, createOverlay, drive, turnTo, batch,
    format, pixels, read, save,
  } = parts;
  // 'closed', 'looking', 'land', 'solving', 'turning' or 'result'.
  let step = 'closed';
  let worker = null, land = null, overlay = null, overlayOn = null;
  let picture = null, tinted = true, busy = false, error = '', answer = null, progress = 0;
  // Counts what has been started, so that a cancelled job's answer is dropped.
  let job = 0;
  // Whether the box is showing something else for now.
  let hidden = false;

  async function overlayFor(renderer) {
    if (overlayOn === renderer.device) return overlay;
    const { code, table, uniform } = renderer.parts();
    const made = await createOverlay(renderer.device, format(), code, { table, uniform });
    if (land) made.set(land.grey, land.width, land.height);
    overlay?.destroy();
    overlay = made;
    overlayOn = renderer.device;
    return made;
  }

  // The tint is shown while the land is being looked at.
  function hook() {
    const looking = !hidden && step === 'land';
    app.hooks.tapped = looking ? vector => mend('flipRegion', vector) : null;
    app.hooks.drawn = !hidden && tinted && (step === 'land' || step === 'result') && overlay
      ? target => overlay.draw(target) : null;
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
    return element('label', {}, element('input', {
      id: 'tint', type: 'checkbox', checked: tinted,
      onchange: event => { tinted = event.target.checked; hook(); },
    }), 'Show the land tint');
  }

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
      element('div', { class: 'actions' },
        failure() || null,
        row(button('solve', land.confident ? 'Find the best view' : 'I have checked it: solve',
          solve, { class: 'primary' }), button('close', 'Close', close))),
    ], { flow: true, onEscape: close, marked: true });
  }

  function render() {
    if (hidden) return;
    if (step === 'looking') {
      dialog.show('Looking for land', [
        element('p', { role: 'status' }, 'Working out what is land and what is sea…'),
        element('progress', { 'aria-label': 'Looking for land' }),
        row(button('close', 'Cancel', close)),
      ], { flow: true, onEscape: close });
    } else if (step === 'land') {
      landBox();
    } else if (step === 'solving') {
      dialog.show('Finding the best view', [
        element('p', { role: 'status' }, 'Trying tens of thousands of ways to turn the globe…'),
        element('progress', { id: 'progress', max: '1', value: `${progress}`,
          'aria-label': 'Solving' }),
        row(button('cancel', 'Cancel', cancel)),
      ], { flow: true, onEscape: cancel });
    } else if (step === 'turning' || step === 'result') {
      dialog.show('The best view', [
        element('ul', { id: 'verdict' }, ...answer.verdict.map(line =>
          element('li', {}, sentence(line)))),
        row(tintToggle()),
        row(button('save-orientation', 'Save orientation', save),
          button('save-picture', 'Save picture', parts.savePicture)),
        row(button('back', 'Back to the land', () => go('land')),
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
    tinted = true;
    error = '';
    answer = null;
    land = null;
    go('looking');
    try {
      worker?.close();
      worker = connect(spawn());
      await worker.call('init', parts.wasm);
      const found = await worker.call('detect', ...pixelsOf(await pixels()));
      if (mine !== job) return;
      land = found;
      (await overlayFor(app.renderer())).set(land.grey, land.width, land.height);
      if (mine !== job) return;
      go('land');
    } catch (e) {
      if (mine !== job) return;
      close();
      app.say(`Cannot find the land: ${e.message}`);
    }
  }

  async function solve() {
    if (busy || step !== 'land') return;
    const mine = ++job;
    const cancelled = () => mine !== job;
    error = '';
    progress = 0;
    go('solving');
    let scorer = null;
    try {
      const world = await worker.call('start', SEED, batch);
      if (cancelled()) return;
      scorer = await createScorer(app.renderer().device, parts.score, world);
      const found = await drive({
        call: worker.call, score: scorer.score, batch: world.batch, cancelled,
        progress: share => {
          progress = share;
          const bar = document.getElementById('progress');
          if (bar) bar.value = share;
        },
      });
      if (!found) return;
      answer = found;
      // The answer is shown bare.
      tinted = false;
      go('turning');
      const still = matchMedia('(prefers-reduced-motion: reduce)').matches;
      let shown = app.state.q;
      const arrived = await turnTo({
        from: shown, to: found.quaternion, duration: still ? 0 : 1500,
        frame: requestAnimationFrame.bind(globalThis), now: () => performance.now(),
        show: q => {
          // Anyone who takes hold of the globe keeps it.
          if (cancelled() || app.state.q !== shown) return false;
          shown = q;
          app.turn(q);
          return true;
        },
      });
      if (cancelled()) return;
      if (arrived) app.state.score = found.score;
      // The address follows.
      app.settle();
      go('result');
    } catch (e) {
      if (cancelled()) return;
      error = `Cannot solve: ${e.message}`;
      go('land');
    } finally {
      scorer?.destroy();
    }
  }

  function cancel() {
    job++;
    go('land');
  }

  function close() {
    job++;
    step = 'closed';
    busy = false;
    worker?.close();
    worker = null;
    overlay?.destroy();
    overlay = overlayOn = null;
    land = answer = null;
    hook();
    if (!hidden) dialog.close();
  }

  // Another picture, or the same on a new graphics device.
  app.hooks.replaced = async () => {
    if (step === 'closed') return;
    if (app.state.picture !== picture) return close();
    // What was on the card went with it.
    if (step === 'solving') cancel();
    if (land) await overlayFor(app.renderer());
    hook();
  };

  return {
    get step() { return step; },
    // Starts, or comes back to where it was.
    open() {
      hidden = false;
      if (step === 'closed' || app.state.picture !== picture) look();
      else go(step);
    },
    // Another projection is shown, which has no land to show or globe to turn
    // to an answer. What was found is kept.
    leave() {
      hidden = true;
      if (step === 'solving') cancel();
      if (step === 'turning') {
        job++;
        step = 'result';
      }
      hook();
    },
    // Lets the box show something else.
    hide() {
      hidden = true;
      hook();
    },
    show() {
      hidden = false;
      if (step === 'closed') dialog.close();
      else go(step);
    },
  };
}
