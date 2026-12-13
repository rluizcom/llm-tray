// Aplica tema e destaque salvos antes da primeira pintura, para a janela não piscar na cor errada.
// Arquivo próprio (não inline) para passar no CSP script-src 'self'. A chave é a mesma de settings.js.
(function () {
  try {
    var c = JSON.parse(localStorage.getItem('app.config') || '{}');
    var r = document.documentElement;
    if (c.theme === 'dark' || c.theme === 'light') r.dataset.theme = c.theme;
    if (c.accent) r.style.setProperty('--accent-h', c.accent);
  } catch (e) { /* sem configuração salva */ }
})();
