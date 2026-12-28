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
  calls: at('./calls.js'),
  search: at('./search.js'),
  scorer: at('./scorer.js'),
  overlay: at('./overlay.js'),
  worker: at('./worker.js'),
  score: at('./score.wgsl'),
  tints: at('./tints.wgsl'),
  tint: at('./overlay.wgsl'),
  // Written by scripts/build-web.sh.
  wasm: at('../pkg/mapalicious_wasm.js'),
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
    const [{ createFlow }, { connect }, search, { createScorer }, { createOverlay }, ...texts]
      = await Promise.all([
        import(FILES.flow), import(FILES.calls), import(FILES.search), import(FILES.scorer),
        import(FILES.overlay), text(FILES.score), text(FILES.tints), text(FILES.tint),
      ]);
    const [score, tints, tint] = texts;
    return createFlow(app, {
      dialog, element, connect, score, format, read, wasm: FILES.wasm,
      // What is shown.
      pixels: async () => (app.state.picture
        ? (await app.readPicture(app.state.picture, Math.min(LOOK, app.renderer().maxSide), null)).canvas
        : app.sampleWorld()),
      save: () => document.getElementById('save').click(),
      spawn: () => new Worker(FILES.worker, { type: 'module' }),
      createScorer,
      createOverlay: (device, format, code, parts) =>
        createOverlay(device, format, code + tints + tint, parts),
      drive: search.drive,
      turnTo: search.turnTo,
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

  // Another projection is shown: the box goes, and finding waits where it was.
  app.hooks.switched = () => {
    flow?.leave();
    save?.leave();
    dialog.close();
  };

  // Finding the best view is for the one projection, so far.
  const tetra = () => app.map().name === 'tetra-rect';

  const api = {
    async find() {
      if (!app.renderer() || !tetra()) return;
      flow ??= await loadFlow();
      if (tetra()) flow.open();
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
