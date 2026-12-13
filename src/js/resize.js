// Alça entre o cartão principal e o painel da direita: arrastar muda a largura, que fica salva nas configurações.

export const PANEL_DEFAULT = 320;
const PANEL_MIN = 260;
const MAIN_MIN = 360;
const STEP = 16;

const clamp = (v, min, max) => Math.min(max, Math.max(min, v));

export function setupPanelResize(handle, app, cfg, save) {
  const side = app.querySelector('.side');
  const max = () => Math.max(PANEL_MIN, window.innerWidth - side.getBoundingClientRect().width - MAIN_MIN);
  let width = 0;

  const set = (w) => {
    width = Math.round(clamp(w, PANEL_MIN, max()));
    app.style.setProperty('--panel-w', `${width}px`);
    handle.setAttribute('aria-valuenow', String(width));
    handle.setAttribute('aria-valuemax', String(Math.round(max())));
  };
  const commit = () => { cfg.panelW = width; save(); };

  handle.setAttribute('aria-valuemin', String(PANEL_MIN));
  set(cfg.panelW || PANEL_DEFAULT);

  handle.addEventListener('pointerdown', (e) => {
    if (e.button !== 0) return;
    e.preventDefault();
    handle.setPointerCapture(e.pointerId);
    handle.classList.add('is-drag');
    document.body.classList.add('is-resizing');
  });
  handle.addEventListener('pointermove', (e) => {
    if (handle.hasPointerCapture(e.pointerId)) set(app.getBoundingClientRect().right - e.clientX);
  });
  const end = (e) => {
    if (!handle.hasPointerCapture(e.pointerId)) return;
    handle.releasePointerCapture(e.pointerId);
    handle.classList.remove('is-drag');
    document.body.classList.remove('is-resizing');
    commit();
  };
  handle.addEventListener('pointerup', end);
  handle.addEventListener('pointercancel', end);
  handle.addEventListener('dblclick', () => { set(PANEL_DEFAULT); commit(); });
  handle.addEventListener('keydown', (e) => {
    const d = { ArrowLeft: STEP, ArrowRight: -STEP }[e.key];
    if (!d) return;
    e.preventDefault();
    set(width + d);
    commit();
  });

  // Janela menor: aperta o painel sem perder a largura escolhida
  window.addEventListener('resize', () => set(cfg.panelW || PANEL_DEFAULT));
}
