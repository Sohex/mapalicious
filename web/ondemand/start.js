// What the page loads when first asked to find the best view or to save a
// picture. The addresses of everything loaded on demand are here and nowhere
// else, and none of it imports anything of the viewer's, which hands over what
// is needed as `app`: see main.js.

const at = name => new URL(name, import.meta.url).href;

const FILES = {
  dialog: at('./dialog.js'),
  save: at('./save.js'),
  export: at('./export.js'),
  flow: at('./flow.js'),
  choices: at('./generated.js'),
  calls: at('./calls.js'),
  search: at('./search.js'),
  frame: at('../projections/frame.js'),
  scorer: at('./scorer.js'),
  overlay: at('./overlay.js'),
  worker: at('./worker.js'),
  score: at('./score.wgsl'),
  tints: at('./tints.wgsl'),
  tint: at('./overlay.wgsl'),
  // Written by scripts/build-web.sh.
  wasm: at('../pkg/mapalicious_wasm.js'),
  searches: at('../pkg/mapalicious_wasm_searches.js'),
};

async function text(url) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`cannot fetch ${url}: ${response.status}`);
  return response.text();
}

// Land is looked for in no more of a picture's width than this: the library works
// on 2048 columns, and twice that keeps a big picture quick to hand over.
const LOOK = 4096;

export async function start(app) {
  const format = () => navigator.gpu.getPreferredCanvasFormat();
  // A picture file's canvas, no larger than the card takes, transparent parts
  // left so.
  const read = async file => (await app.readPicture(file, app.renderer().maxSide, null)).canvas;
  const { createDialog, element } = await import(FILES.dialog);
  const dialog = createDialog(app);
  let flow = null, save = null;

  async function loadFlow() {
    const [{ createFlow }, { connect }, search, { createScorer }, { createOverlay },
      { setFrame }, choices, ...texts] = await Promise.all([
      import(FILES.flow), import(FILES.calls), import(FILES.search), import(FILES.scorer),
      import(FILES.overlay), import(FILES.frame), import(FILES.choices), text(FILES.score),
      text(FILES.tints),
      text(FILES.tint),
    ]);
    const [score, tints, tint] = texts;
    return createFlow(app, {
      dialog, element, connect, score, format, read, wasm: FILES.wasm, searches: FILES.searches,
      // What is shown.
      pixels: async () => (app.state.picture
        ? (await app.readPicture(app.state.picture, Math.min(LOOK, app.renderer().maxSide), null)).canvas
        : app.sampleWorld()),
      save: () => document.getElementById('save').click(),
      spawn: () => new Worker(FILES.worker, { type: 'module' }),
      createScorer,
      createOverlay: (device, format) => createOverlay(device, format, tints + tint),
      drive: search.drive,
      pieces: search.pieces,
      turnTo: search.turnTo,
      slideBetween: search.slideBetween,
      setFrame,
      choices,
      batch: search.BATCH,
      savePicture: () => api.export(),
    });
  }

  async function loadSave() {
    const [{ createSave }, { drawPng, WIDTHS }] =
      await Promise.all([import(FILES.save), import(FILES.export)]);
    return createSave(app, {
      dialog, element, format, drawPng, widths: WIDTHS, geometry: app.geometry,
      back: () => (flow ? flow.show() : dialog.close()),
    });
  }

  // Another projection is about to be shown. The box of a picture being saved
  // goes. That of finding a view stays, with what was found of the land.
  app.hooks.leaving = () => {
    save?.leave();
    if (flow && flow.step !== 'closed') flow.leaving();
    else dialog.close();
  };
  // Another map is in place.
  app.hooks.switched = () => flow?.switched();

  const api = {
    async find() {
      if (!app.renderer()) return;
      flow ??= await loadFlow();
      flow.open();
    },
    async export() {
      if (!app.renderer()) return;
      if (flow?.step === 'solving') return app.say('Wait for the solve to finish, or cancel it.');
      save ??= await loadSave();
      flow?.hide();
      save.open();
    },
  };
  return api;
}
