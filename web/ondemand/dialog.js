// The box beside the map (under it on a narrow screen) that the steps of
// finding a view, and saving a picture, are shown in. The map is drawn in what
// is left, so that the box never covers it.

const STYLE = `
  #panel {
    position: fixed; box-sizing: border-box; overflow: hidden auto; margin: 0;
    background: var(--panel); border: 1px solid var(--rule); border-radius: 10px;
    padding: 10px 12px; right: 8px; top: 8px; width: 19rem; max-height: calc(100% - 16px);
    z-index: 1;
  }
  #panel[hidden] { display: none; }
  /* Two buttons of one name would do different things. */
  body.with-flow #find { display: none; }
  #panel h2 { font-size: 15px; margin: 0 0 6px; }
  #panel h2:focus { outline: none; }
  /* The page's labels are buttons; one naming a list is not. */
  #panel label[for] { display: inline-flex; border: 0; padding: 0; cursor: default; }
  #panel p, #panel ul {
    display: block; background: none; border: 0; padding: 0; margin: 0 0 8px;
  }
  #panel ul { padding-left: 18px; }
  #panel fieldset { border: 0; padding: 0; margin: 0; }
  #panel legend { padding: 0; margin: 0 0 4px; }
  /* So that two or three short choices fit side by side. */
  #panel fieldset label { padding: 5px 8px; gap: 4px; }
  #panel fieldset .row { margin-bottom: 6px; }
  #panel .warning { border-left: 3px solid #e8a33d; padding-left: 8px; }
  #panel .row { display: flex; flex-wrap: wrap; gap: 6px; margin: 0 0 8px; }
  #panel button.primary { background: #2f6fb5; border-color: #2f6fb5; color: #fff; }
  #panel button:disabled { opacity: 0.5; cursor: default; }
  #panel button[aria-pressed] { display: flex; align-items: center; gap: 6px; }
  #panel i {
    display: inline-block; width: 14px; height: 14px; border-radius: 3px;
    border: 1px solid var(--rule);
  }
  #panel select {
    font: inherit; color: inherit; background: Canvas; border: 1px solid var(--rule);
    border-radius: 6px; min-height: 32px; padding: 0 6px;
  }
  #panel progress { width: 100%; }
  /* A finger on it slides it, and does not scroll the box. */
  #panel input[type=range] { display: block; width: 100%; margin: 4px 0; touch-action: none; }
  /* What goes on from here stays in sight, however far the rest is scrolled. */
  #panel .actions {
    position: sticky; bottom: -10px; margin: 0 -12px -10px; padding: 8px 12px 10px;
    /* Opaque, or what scrolls under it shows through: the box's own colour over
       the page's, which is what the box is seen against. */
    background: linear-gradient(var(--panel), var(--panel)) rgb(13 16 21);
    border-top: 1px solid var(--rule);
  }
  #panel .actions .row, #panel .actions p { margin-bottom: 0; }
  #panel .actions p + .row { margin-top: 8px; }
  #mark {
    position: fixed; width: 14px; height: 14px; margin: -9px 0 0 -9px; pointer-events: none;
    border: 2px solid #fff; border-radius: 50%; box-shadow: 0 0 0 2px #000; display: none;
  }
  canvas:focus-visible ~ #mark.shown { display: block; }
  @media (min-width: 720px) {
    body.with-panel footer { right: 19rem; }
  }
  @media (max-width: 719px) {
    #panel { left: 8px; right: 8px; top: auto; bottom: 8px; width: auto; max-height: 52%; }
    body.with-panel footer > :not(#message) { display: none; }
    body.with-panel footer { bottom: auto; top: 0; }
  }
`;

// An element with these attributes and children. `on...` attributes listen.
export function element(tag, attributes = {}, ...children) {
  const made = document.createElement(tag);
  for (const [name, value] of Object.entries(attributes)) {
    if (name.startsWith('on')) made.addEventListener(name.slice(2), value);
    else if (value !== false) made.setAttribute(name, value === true ? '' : value);
  }
  made.append(...children.filter(child => child !== null && child !== false));
  return made;
}

export function createDialog(app) {
  document.head.append(element('style', {}, STYLE));
  const box = element('section', { id: 'panel', 'aria-labelledby': 'panel-title', hidden: true });
  const mark = element('span', { id: 'mark', 'aria-hidden': 'true' });
  // After the map, so that its focus can show the mark.
  app.canvas.after(box, mark);
  let escape = null, aim = null;
  box.addEventListener('keydown', event => { if (event.key === 'Escape') escape?.(); });

  // The map takes the room the box leaves.
  function layout() {
    const style = app.canvas.style;
    const open = !box.hidden;
    const narrow = matchMedia('(max-width: 719px)').matches;
    style.width = open && !narrow ? `calc(100% - ${box.offsetWidth + 16}px)` : '';
    style.height = open && narrow ? `calc(100% - ${box.offsetHeight + 16}px)` : '';
    const [x, y] = aim?.() ?? [app.canvas.clientWidth / 2, app.canvas.clientHeight / 2];
    mark.style.left = `${x}px`;
    mark.style.top = `${y}px`;
  }
  const watch = new ResizeObserver(layout);
  watch.observe(box);
  watch.observe(document.body);

  return {
    // Where the mark goes: what `at` gives, in the canvas's CSS pixels, or the
    // middle. Asked again at each call of this, as the map is drawn.
    aim(at) {
      aim = at;
      layout();
    },
    // Shows `children` under `title`. Focus goes to the title when the box
    // opens or changes what it is for, and otherwise stays with the control
    // that had it, found again by its id.
    show(title, children, { onEscape = null, marked = false, flow = false } = {}) {
      escape = onEscape;
      const was = box.hidden ? null : box.querySelector('h2')?.textContent;
      const focused = box.contains(document.activeElement) ? document.activeElement.id : null;
      const heading = element('h2', { id: 'panel-title', tabindex: '-1' }, title);
      box.replaceChildren(heading, ...children.filter(Boolean));
      box.hidden = false;
      document.body.classList.add('with-panel');
      document.body.classList.toggle('with-flow', flow);
      mark.classList.toggle('shown', marked);
      layout();
      if (was !== title) heading.focus();
      // What had the keyboard may be gone.
      else if (focused) (document.getElementById(focused) ?? heading).focus();
    },
    close() {
      escape = null;
      const had = box.contains(document.activeElement);
      box.hidden = true;
      box.replaceChildren();
      document.body.classList.remove('with-panel', 'with-flow');
      mark.classList.remove('shown');
      layout();
      if (had) app.canvas.focus();
    },
  };
}
