// The box for saving a picture of the map.

export function createSave(app, parts) {
  const { dialog, element, format, drawPng, widths, geometry, back } = parts;
  let width = widths[1], grid = true, busy = false, note = '', shown = false;
  const heightOf = (w, box) => Math.round(w * box[3] / box[2]);

  async function save() {
    busy = true;
    note = 'Drawing…';
    render();
    // As it is now, whatever is shown by the end.
    const { box, kind } = app.map();
    const wide = width;
    try {
      const renderer = app.renderer();
      const blob = await drawPng({
        renderer, format: format(), width: wide, box,
        view: {
          kind, rotation: geometry.matrix(app.state.q), dpr: 1, graticule: grid, dim: app.dim,
          slide: app.state.frame?.slide,
        },
      });
      app.download(blob, 'map.png');
      note = `Saved map.png, ${wide} by ${heightOf(wide, box)}.`;
    } catch (e) {
      note = `Cannot save the picture: ${e.message}`;
    }
    busy = false;
    render();
  }

  function render() {
    if (!shown) return;
    const { box } = app.map();
    const select = element('select', {
      id: 'width', onchange: event => { width = +event.target.value; },
    }, ...widths.map(w => element('option', { value: `${w}`, selected: w === width },
      `${w} by ${heightOf(w, box)}`)));
    dialog.show('Save a picture', [
      element('p', {}, element('label', { for: 'width' }, 'Size ', select)),
      element('p', {}, element('label', {}, element('input', {
        id: 'export-grid', type: 'checkbox', checked: grid,
        onchange: event => { grid = event.target.checked; },
      }), 'Grid lines')),
      element('p', {}, element('small', {}, 'For bigger maps, save the orientation and use the '
        + 'mapalicious command, which needs no graphics card.')),
      element('p', { id: 'save-status', role: 'status' }, note),
      element('div', { class: 'row' },
        element('button', { id: 'save-png', type: 'button', class: 'primary', disabled: busy,
          onclick: save }, 'Save PNG'),
        element('button', { id: 'done', type: 'button', onclick: done }, 'Done')),
    ], { onEscape: done });
  }

  function done() {
    shown = false;
    back();
  }

  return {
    // The box is wanted for something else.
    leave() {
      shown = false;
    },
    open() {
      shown = true;
      grid = app.state.graticule;
      note = '';
      render();
    },
  };
}
