// Tela de demonstração: liga as configurações de aparência, a alça do painel e os componentes de exemplo.

import { ACCENTS, applyAppearance, bindAppearance, loadConfig, saveConfig, showVersion, solid } from './settings.js';
import { setupPanelResize } from './resize.js';

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];

const cfg = loadConfig();
const save = () => saveConfig(cfg);
const dark = window.matchMedia('(prefers-color-scheme: dark)');

applyAppearance(cfg);

const syncs = [bindAppearance($('#appearance-inline'), cfg, onAppearance), bindAppearance($('#settings'), cfg, onAppearance)];

function onAppearance() {
  save();
  applyAppearance(cfg);
  syncs.forEach((s) => s());
  refresh();
}

// ---- Leitura dos valores calculados ----

const TOKENS = ['--bg', '--surface', '--surface-2', '--surface-3', '--border', '--border-strong', '--text', '--muted', '--faint', '--accent', '--accent-soft', '--warn', '--danger'];

const luminance = (hex) => {
  const c = [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16) / 255).map((v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4));
  return 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
};
const contrast = (a, b) => {
  const [l1, l2] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return (l1 + 0.05) / (l2 + 0.05);
};

function refresh() {
  const cs = getComputedStyle(document.documentElement);
  const v = (name) => cs.getPropertyValue(name).trim();
  const hex = (name) => solid(v('--bg'), v(name));
  const theme = cfg.theme === 'system' ? `sistema (${dark.matches ? 'escuro' : 'claro'})` : cfg.theme === 'dark' ? 'escuro' : 'claro';
  const accent = ACCENTS.find(([, h]) => h === Number(cfg.accent))?.[0] ?? cfg.accent;

  const bar = [solid(v('--surface')), solid(v('--text')), solid(v('--surface'), v('--border'))];
  const pairs = [
    ['Botão primário (texto / destaque)', hex('--on-accent'), hex('--accent')],
    ['Destaque sobre --bg', hex('--accent'), hex('--bg')],
    ['Destaque sobre --surface', solid(v('--surface'), v('--accent')), solid(v('--surface'))],
    ['--muted sobre --bg', hex('--muted'), hex('--bg')],
    ['--text sobre --surface', hex('--text'), solid(v('--surface'))],
  ];
  const rows = [
    ['Tema', theme],
    ['Destaque', `${accent} (matiz ${cfg.accent}) · ${hex('--accent')}`],
    ['Barra de título', `fundo ${bar[0]} · título ${bar[1]} · borda ${bar[2]}`],
    ...pairs.map(([label, fg, bg]) => {
      const r = contrast(fg, bg);
      return [label, `${r.toFixed(2)}:1`, r < 4.5];
    }),
  ];
  $('#readout').innerHTML = rows.map(([k, val, low]) => `<dt>${k}</dt><dd${low ? ' class="is-low"' : ''}>${val}</dd>`).join('');

  $('#tokens').innerHTML = TOKENS.map((t) => `<div class="demo-token" data-token="${t}"><i></i><span>${t}</span><small>${hex(t)}</small></div>`).join('');
  $$('#tokens .demo-token').forEach((el) => $('i', el).style.setProperty('--c', `var(${el.dataset.token})`));

  $('#st-theme').textContent = `Tema ${theme} · ${accent}`;
}

dark.addEventListener('change', refresh);
refresh();

// ---- Moldura ----

setupPanelResize($('#panel-resizer'), $('#app'), cfg, save);
showVersion($('#st-version'));

$('#btn-settings').addEventListener('click', () => $('#settings').showModal());
$('#st-theme').addEventListener('click', () => $('#settings').showModal());

$('#wide-body').innerHTML = Array.from({ length: 14 }, (_, i) => `<p>Parágrafo ${i + 1} do conteúdo longo. O diálogo rola por inteiro; o cabeçalho e o rodapé continuam visíveis.</p>`).join('');
$('#btn-wide').addEventListener('click', () => $('#wide').showModal());

document.addEventListener('keydown', (e) => {
  if (e.ctrlKey && e.key.toLowerCase() === 'k') {
    e.preventDefault();
    $('#search').focus();
  }
});

// ---- Componentes de exemplo ----

$('#nav').addEventListener('click', (e) => {
  const item = e.target.closest('.list-item');
  if (!item) return;
  $$('#nav .list-item').forEach((li) => li.classList.toggle('is-active', li === item));
  document.getElementById(item.dataset.target)?.scrollIntoView({ behavior: 'smooth', block: 'start' });
});

$$('[data-toggle]').forEach((b) => b.addEventListener('click', () => b.classList.toggle('is-on')));

$('#demo-seg').addEventListener('click', (e) => {
  const b = e.target.closest('button');
  if (b) $$('#demo-seg button').forEach((x) => x.setAttribute('aria-pressed', String(x === b)));
});

const menuBtn = $('#menu-btn');
const menu = $('#demo-menu');
const setMenu = (open) => {
  menu.hidden = !open;
  menuBtn.setAttribute('aria-expanded', String(open));
};
menuBtn.addEventListener('click', () => setMenu(menu.hidden));
menu.addEventListener('click', () => setMenu(false));
document.addEventListener('click', (e) => { if (!e.target.closest('.menu-anchor')) setMenu(false); });
document.addEventListener('keydown', (e) => { if (e.key === 'Escape' && !menu.hidden) { setMenu(false); menuBtn.focus(); } });

$('.tools').addEventListener('click', (e) => {
  const b = e.target.closest('[data-scroll]');
  if (!b) return;
  const box = $('#main-scroll');
  box.scrollTo({ top: b.dataset.scroll === 'top' ? 0 : box.scrollHeight, behavior: 'smooth' });
});

// Gancho para os testes: aplica tema e destaque sem clicar
window.demo = {
  set(theme, accent) {
    if (theme) cfg.theme = theme;
    if (accent) cfg.accent = Number(accent);
    onAppearance();
    return $('#readout').innerText;
  },
};
