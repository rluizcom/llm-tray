// Janela "Velocidade": a média de cada modelo por versão do llama.cpp, do histórico de respostas.

import { api } from './api.js';

const $ = (sel, root = document) => root.querySelector(sel);
const num = (v, casas) => v.toLocaleString('pt-BR', { minimumFractionDigits: casas, maximumFractionDigits: casas });
// Abaixo disso, uma resposta só ainda muda muito a média
const POUCAS = 5;

function el(tag, classe, texto) {
  const e = document.createElement(tag);
  if (classe) e.className = classe;
  if (texto != null) e.textContent = texto;
  return e;
}

function tabela(m) {
  const t = el('table', 'tab-vel');
  t.setAttribute('aria-label', `Velocidade do ${m.nome}`);
  const cab = el('tr');
  for (const c of ['Versão', 'Gerando', 'Lendo', 'Respostas', 'Última']) {
    const th = el('th', null, c);
    th.scope = 'col';
    cab.append(th);
  }
  const corpo = el('tbody');
  for (const v of m.versoes) {
    const tr = el('tr');
    const versao = el('th', null, v.versao);
    versao.scope = 'row';
    const data = new Date(v.ultima * 1000);
    const ultima = el('td', null, data.toLocaleDateString('pt-BR', { day: '2-digit', month: '2-digit', year: '2-digit' }));
    ultima.title = data.toLocaleString('pt-BR');
    tr.append(
      versao,
      el('td', 'forte', v.gerando != null ? num(v.gerando, 1) : '–'),
      el('td', null, v.lendo != null ? num(v.lendo, 0) : '–'),
      el('td', null, v.respostas.toLocaleString('pt-BR')),
      ultima,
    );
    corpo.append(tr);
  }
  const topo = el('thead');
  topo.append(cab);
  t.append(topo, corpo);
  return t;
}

/** Devolve { abrir, atualizar }; atualizar() só lê o histórico com a janela aberta. */
export function iniciarVelocidade({ aoMudarAltura }) {
  const dialogo = $('#velocidade');
  const linhaLimpar = $('#vel-limpar');
  const confirma = $('#vel-confirma');
  const msg = $('#vel-msg');

  function confirmar(sim) {
    confirma.hidden = !sim;
    linhaLimpar.hidden = sim;
  }

  async function atualizar() {
    if (!dialogo.open) return;
    let modelos;
    try {
      modelos = await api.velocidadeLer();
    } catch (err) {
      msg.textContent = String(err);
      return;
    }
    $('#vel-vazio').hidden = modelos.length > 0;
    $('#vel-rodape').hidden = !modelos.length;
    $('#vel-lista').replaceChildren(...modelos.map((m) => {
      const li = el('li');
      const info = el('div', 'lm-info');
      if (m.apagado) {
        const tags = el('div', 'lm-tags');
        tags.append(el('span', 'tag', 'apagado'));
        info.append(tags);
      }
      info.append(el('b', null, m.nome), el('span', 'muted', m.origem));
      li.append(info, tabela(m));
      const poucas = m.versoes.filter((v) => v.respostas < POUCAS).map((v) => v.versao);
      if (poucas.length) li.append(el('p', 'muted dica', `Poucos dados na ${poucas.join(' e na ')}: a média ainda pode mudar bastante.`));
      return li;
    }));
  }

  $('#btn-vel-fechar').addEventListener('click', () => dialogo.close());
  $('#btn-vel-limpar').addEventListener('click', () => { confirmar(true); $('#btn-vel-cancelar').focus(); });
  $('#btn-vel-cancelar').addEventListener('click', () => { confirmar(false); $('#btn-vel-limpar').focus(); });
  $('#btn-vel-sim').addEventListener('click', async () => {
    try {
      await api.velocidadeLimpar();
      msg.textContent = '';
    } catch (err) {
      msg.textContent = String(err);
    }
    confirmar(false);
    await atualizar();
    $('#btn-vel-fechar').focus();
  });
  dialogo.addEventListener('close', () => { confirmar(false); msg.textContent = ''; aoMudarAltura(); });

  async function abrir() {
    dialogo.showModal();
    aoMudarAltura();
    await atualizar();
  }

  return { abrir, atualizar };
}
