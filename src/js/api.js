// Chamadas ao Rust. Fora do Tauri (página aberta no navegador), cada chamada falha sem quebrar a interface.

const core = window.__TAURI__?.core;
const call = (cmd, args) => (core ? core.invoke(cmd, args) : Promise.reject(new Error('fora do Tauri')));

export const api = {
  setTheme: (theme) => call('set_window_theme', { theme }),
  setTitleBar: (caption, text, border) => call('set_title_bar_colors', { caption, text, border }),
};
