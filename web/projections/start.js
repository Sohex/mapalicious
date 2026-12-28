// The projections besides the tetrahedral rectangle, switching between them, and
// the orientation file, loaded when first asked for. Every address is here, and
// none of it imports anything of the viewer's, which hands over what is needed
// as `app`: see main.js.

const at = name => new URL(name, import.meta.url).href;

const FILES = {
  file: at('./file.js'),
  generated: at('./generated.js'),
  net: at('./net.js'),
  lookup: at('./lookup.js'),
  frame: at('./frame.js'),
  switching: at('./switching.js'),
  constants: at('./generated.wgsl'),
  bounded: at('./bounded.wgsl'),
  // Each projection's shader, and what goes before it.
  shaders: {
    'equal-earth': [at('./equal-earth.wgsl')],
    lambert: [at('./lambert.wgsl'), 'const FRAMES = LAMBERT;\n'],
    'lambert-polar': [at('./lambert.wgsl'), 'const FRAMES = LAMBERT_POLAR;\n'],
    'winkel-tripel': [at('./winkel.wgsl')],
    butterfly: [at('./net.wgsl')],
    dymaxion: [at('./net.wgsl')],
  },
};

async function text(url) {
  const response = await fetch(url);
  if (!response.ok) throw new Error(`cannot fetch ${url}: ${response.status}`);
  return response.text();
}

export async function start(app) {
  const [{ switching }, made] = await Promise.all([import(FILES.switching), library(app.geometry)]);
  return switching(app, made);
}

// The maps themselves and what reads and writes their files, without the page.
export async function library(geometry) {
  const [file, data, nets, { bounded }, { wideFrame }] = await Promise.all(
    [FILES.file, FILES.generated, FILES.net, FILES.lookup, FILES.frame].map(url => import(url)));
  // What has been made on each renderer, by the projection's name.
  const made = new WeakMap();

  async function make(name, net, renderer) {
    const layout = name === 'dymaxion' ? nets.unfold(data, net ?? data.STANDARD)
      : name === 'butterfly' ? data.BUTTERFLY : null;
    const box = layout?.box ?? data.BOXES[name];
    const [url, before = ''] = FILES.shaders[name];
    const [constants, edges, shader] =
      await Promise.all([text(FILES.constants), text(FILES.bounded), text(url)]);
    const own = {};
    if (layout) {
      const bytes = nets.pack(layout, data.FACES.length);
      const buffer = renderer.device.createBuffer(
        { size: bytes.byteLength, usage: GPUBufferUsage.UNIFORM | GPUBufferUsage.COPY_DST });
      renderer.device.queue.writeBuffer(buffer, 0, bytes);
      own[9] = { buffer };
    }
    const kind = await renderer.make(
      `${renderer.shared}${constants}const MAP_WIDTH: f32 = ${box[2]};\n${before}${edges}${shader}`, own);
    return {
      name,
      box,
      kind,
      // Equal Earth's pole lines are where its latitude changes without limit.
      ...await bounded(box, points => renderer.inverse(
        points, geometry.matrix(geometry.IDENTITY), kind), name === 'equal-earth'),
      hash: q => file.formatHash(name, q, net),
    };
  }

  // Projection `name` on `renderer`, the Dymaxion unfolded as `net` says.
  function load(name, net, renderer) {
    let maps = made.get(renderer);
    if (!maps) made.set(renderer, maps = {});
    const key = JSON.stringify(net ?? null);
    if (maps[name]?.key !== key) {
      const entry = maps[name] = { key, map: make(name, net, renderer) };
      entry.map.catch(() => { if (maps[name] === entry) delete maps[name]; });
    }
    return maps[name].map;
  }

  return {
    load,
    wideFrame,
    parse: source => file.parseOrientation(source, data.FACES, geometry.rotationOf),
    format: file.formatOrientation,
    parseHash: hash => file.parseHash(hash, data.FACES, geometry.parseHash),
  };
}
