// Going from one projection to another, each keeping its own orientation and
// view, and what brings one up: the picker, an orientation file, the address.

export function switching(app, { load, parse, format, parseHash, wideFrame }) {
  const { state, hooks, say, download, canvas, geometry: g, tetra } = app;
  const $ = id => document.getElementById(id);
  const described = $('about').textContent; // the tetrahedral rectangle's line
  const kept = {}; // each projection not shown, by name, as it was left
  let asked = 0; // so that only the last thing asked for is shown

  // Shows projection `name` as it was left, with whatever `set` holds put in.
  // `on` is the renderer to make it on. What has something under way for the map
  // shown is told before another takes its place, and after.
  async function show(name, set = {}, on = app.renderer()) {
    const mine = ++asked;
    const same = () => name === app.map().name;
    try {
      // With no card there is nothing to make a map on.
      if (!on && name !== tetra.name) throw new Error('there is no map to show it on');
      $('projection').value = name;
      const net = 'net' in set ? set.net : (same() ? state : kept[name])?.net;
      const next = name === tetra.name ? tetra : await load(name, net, on);
      if (mine !== asked) return;
      if (!same()) {
        hooks.leaving?.();
        const { q, view, score, net, frame } = state;
        kept[app.map().name] = { q, view, score, net, frame };
        Object.assign(state, kept[name]
          ?? { q: g.IDENTITY, view: g.home(next.box), score: null, net: null, frame: null });
      }
      const before = state.frame;
      Object.assign(state, set);
      // A change of frame shows the whole of the new one.
      if ((state.frame === null) !== (before === null)) state.view = g.home(next.box);
      $('about').textContent = next === tetra ? described
        : `${$('projection').selectedOptions[0].text}.`;
      canvas.dataset.projection = name;
      app.put(next);
      hooks.switched?.();
    } finally {
      if (mine === asked) $('projection').value = app.map().name;
    }
  }

  // The tetrahedral map's frame, from a slide or null.
  const framed = slide => (slide === null ? null : wideFrame(slide, g));

  return {
    show,
    // What the address asks for.
    async follow() {
      const q = g.parseHash(location.hash);
      if (q) return show(tetra.name, { q, frame: null, score: null });
      const found = parseHash(location.hash);
      if (found) {
        const { projection, quaternion, net, slide } = found;
        await show(projection, { q: quaternion, net, frame: framed(slide), score: null });
      }
    },
    // An orientation file.
    async open(file) {
      if (file.size > 1 << 20) throw new Error('too big to be an orientation file');
      const { projection, quaternion, score, net, slide } = parse(await file.text());
      await show(projection, { q: quaternion, score, net, frame: framed(slide) });
      // What was chosen for it, for the search of the next view to start from:
      // see ondemand/flow.js.
      if (projection === tetra.name && score) {
        app.asked = score;
        hooks.opened?.();
      }
    },
    save() {
      try {
        const text = format(
          app.map().name, state.q, state.score, state.net, state.frame?.slide ?? null);
        download(new Blob([text], { type: 'application/json' }), 'orientation.json');
      } catch (e) {
        say(`Cannot save the orientation: ${e.message}`);
      }
    },
  };
}
