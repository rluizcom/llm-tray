// Configurações de aparência (tema e destaque), salvas no navegador do app, e a pintura da barra de título.

import { api } from './api.js';

const KEY = 'app.config'; // a mesma de boot.js

export const ACCENTS = [['Lavanda', 295], ['Índigo', 265], ['Azul', 240], ['Ciano', 200], ['Verde', 155], ['Âmbar', 80], ['Rosa', 350]];

const DEFAULTS = { theme: 'system', accent: 295, panelW: 320 };

export function loadConfig() {
  try {
    return { ...DEFAULTS, ...JSON.parse(localStorage.getItem(KEY) || '{}') };
  } catch {
    return { ...DEFAULTS };
  }
}

export function saveConfig(cfg) {
  try { localStorage.setItem(KEY, JSON.stringify(cfg)); } catch { /* sem armazenamento: vale só nesta sessão */ }
}

export function applyAppearance(cfg) {
  const root = document.documentElement;
  if (cfg.theme === 'system') delete root.dataset.theme;
  else root.dataset.theme = cfg.theme;
  root.style.setProperty('--accent-h', cfg.accent);
  api.setTheme(cfg.theme === 'system' ? null : cfg.theme).catch(() => {}).finally(paintTitleBar);
}

// Qualquer cor CSS (com transparência, oklch, sobre as anteriores) em "#rrggbb", pelo canvas
export function solid(...layers) {
  const g = document.createElement('canvas').getContext('2d', { willReadFrequently: true });
  for (const l of layers) { g.fillStyle = l; g.fillRect(0, 0, 1, 1); }
  return '#' + [...g.getImageData(0, 0, 1, 1).data.slice(0, 3)].map((x) => x.toString(16).padStart(2, '0')).join('');
}

// Foco da janela nativa, e não o focus/blur do DOM: o WebView2 não dispara o blur quando a janela
// inteira perde o foco para outro app, e o título não esmaecia (medido em 30/11/2026: 6 falhas em 6).
// A janela abre ativa (window.show() no Rust), então começa focada.
const janela = window.__TAURI__?.window?.getCurrentWindow?.();
let focada = janela ? true : document.hasFocus();

// Barra de título nativa com o fundo da moldura, para a interface continuar até o topo.
// Com a cor do texto fixada, o Windows não esmaece mais o título da janela inativa: o esmaecer vem daqui (--muted).
function paintTitleBar() {
  const cs = getComputedStyle(document.documentElement);
  const v = (name) => cs.getPropertyValue(name).trim();
  const text = focada ? v('--text') : v('--muted');
  api.setTitleBar(solid(v('--surface')), solid(text), solid(v('--surface'), v('--border'))).catch(() => {});
}

// No tema "sistema", a barra acompanha a troca de claro/escuro do Windows
window.matchMedia?.('(prefers-color-scheme: dark)').addEventListener?.('change', paintTitleBar);
if (janela) {
  janela.onFocusChanged(({ payload }) => { focada = payload; paintTitleBar(); });
} else {
  // Fora do Tauri (página aberta no navegador para teste): o foco do DOM basta
  window.addEventListener('focus', () => { focada = true; paintTitleBar(); });
  window.addEventListener('blur', () => { focada = false; paintTitleBar(); });
}

// Liga um bloco de controles de aparência (.seg [data-set="theme"] e .swatches [data-set="accent"]).
// Devolve a função que ressincroniza os botões, para quando a configuração muda por outro bloco.
export function bindAppearance(box, cfg, onChange) {
  const theme = box.querySelector('[data-set="theme"]');
  const accent = box.querySelector('[data-set="accent"]');
  accent.innerHTML = ACCENTS.map(([n, h]) => `<button type="button" class="swatch" style="--h:${h}" data-h="${h}" title="${n}" aria-label="${n}"></button>`).join('');

  const sync = () => {
    theme.querySelectorAll('button').forEach((b) => b.setAttribute('aria-pressed', String(b.dataset.v === cfg.theme)));
    accent.querySelectorAll('.swatch').forEach((b) => b.setAttribute('aria-pressed', String(Number(b.dataset.h) === Number(cfg.accent))));
  };
  theme.addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    cfg.theme = b.dataset.v;
    onChange('theme');
  });
  accent.addEventListener('click', (e) => {
    const b = e.target.closest('.swatch');
    if (!b) return;
    cfg.accent = Number(b.dataset.h);
    onChange('accent');
  });
  sync();
  return sync;
}

export function showVersion(el) {
  window.__TAURI__?.app?.getVersion?.()
    .then((v) => { el.textContent = `versão ${v}`; })
    .catch(() => {});
}
