// Going from one projection to another, each keeping its own orientation and
// view, and what brings one up: the picker, an orientation file, the address.

export function switching(app, { load, parse, format, parseHash }) {
  const { state, hooks, say, download, canvas, geometry: g, tetra } = app;
  const $ = id => document.getElementById(id);
  const described = $('about').textContent; // the tetrahedral rectangle's line
  const kept = {}; // each projection not shown, by name, as it was left
  let asked = 0; // so that only the last thing asked for is shown

  // Shows projection `name` as it was left, with whatever `set` holds put in.
  // `on` is the renderer to make it on.
  async function show(name, set = {}, on = app.renderer()) {
    const mine = ++asked;
    const same = () => name === app.map().name;
    if (!same()) hooks.switched?.();
    try {
      // With no card there is nothing to make a map on.
      if (!on && name !== tetra.name) throw new Error('there is no map to show it on');
      $('projection').value = name;
      const net = 'net' in set ? set.net : (same() ? state : kept[name])?.net;
      const next = name === tetra.name ? tetra : await load(name, net, on);
      if (mine !== asked) return;
      if (!same()) {
        const { q, view, score, net } = state;
        kept[app.map().name] = { q, view, score, net };
        Object.assign(state, kept[name]
          ?? { q: g.IDENTITY, view: g.home(next.box), score: null, net: null });
      }
      Object.assign(state, set);
      $('about').textContent = next === tetra ? described : `${$('projection').selectedOptions[0].text}. `
        + 'Finding the best view works only for the tetrahedral rectangle so far.';
      canvas.dataset.projection = name;
      app.put(next);
    } finally {
      if (mine === asked) {
        $('projection').value = app.map().name;
        // Not before the viewer has started, which enables it.
        if (canvas.dataset.ready !== undefined) $('find').disabled = app.map() !== tetra;
      }
    }
  }

  return {
    show,
    // What the address asks for.
    async follow() {
      const q = g.parseHash(location.hash);
      if (q) return show(tetra.name, { q, score: null });
      const found = parseHash(location.hash);
      if (found) await show(found.projection, { q: found.quaternion, net: found.net, score: null });
    },
    // An orientation file.
    async open(file) {
      if (file.size > 1 << 20) throw new Error('too big to be an orientation file');
      const { projection, quaternion, score, net } = parse(await file.text());
      await show(projection, { q: quaternion, score, net });
    },
    save() {
      try {
        const text = format(app.map().name, state.q, state.score, state.net);
        download(new Blob([text], { type: 'application/json' }), 'orientation.json');
      } catch (e) {
        say(`Cannot save the orientation: ${e.message}`);
      }
    },
  };
}
