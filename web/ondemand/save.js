// The box for saving a picture of the map.

export function createSave(app, parts) {
  const { dialog, element, format, drawPng, widths, geometry, across, back } = parts;
  let width = widths[1], grid = true, busy = false, note = '';

  async function save() {
    busy = true;
    note = 'Drawing…';
    render();
    try {
      const renderer = app.renderer();
      const blob = await drawPng({
        renderer, format: format(), width, across,
        view: {
          rotation: geometry.matrix(app.state.q), dpr: 1, graticule: grid, dim: app.dim,
        },
      });
      app.download(blob, 'map.png');
      note = `Saved map.png, ${width} by ${Math.round(width / across)}.`;
    } catch (e) {
      note = `Cannot save the picture: ${e.message}`;
    }
    busy = false;
    render();
  }

  function render() {
    const select = element('select', {
      id: 'width', onchange: event => { width = +event.target.value; },
    }, ...widths.map(w => element('option', { value: `${w}`, selected: w === width },
      `${w} by ${Math.round(w / across)}`)));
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
        element('button', { id: 'done', type: 'button', onclick: back }, 'Done')),
    ], { onEscape: back });
  }

  return {
    open() {
      grid = app.state.graticule;
      note = '';
      render();
    },
  };
}
