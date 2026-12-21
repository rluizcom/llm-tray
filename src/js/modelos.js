// Gerência dos modelos: a lista da pasta (com apagar), a busca no Hugging Face e o andamento do download.

import { api } from './api.js';

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];
const GIB = 2 ** 30;
const num = (v, casas = 1) => v.toLocaleString('pt-BR', { minimumFractionDigits: casas, maximumFractionDigits: casas });
const gib = (b) => (b < GIB ? `${num(b / 2 ** 20, 0)} MiB` : `${num(b / GIB)} GiB`);
// Link do Hugging Face ou "publicador/repo": vai direto para os arquivos; o resto é busca
const PARECE_REPO = /^\s*((https?:\/\/)?(www\.)?(huggingface\.co|hf\.co)\/|[\w.-]+\/[\w.-]+\s*$)/i;

function el(tag, classe, texto) {
  const e = document.createElement(tag);
  if (classe) e.className = classe;
  if (texto != null) e.textContent = texto;
  return e;
}

function botao(texto, classe, aoClicar) {
  const b = el('button', `btn ${classe ?? ''}`.trim(), texto);
  b.type = 'button';
  b.addEventListener('click', aoClicar);
  return b;
}

/**
 * estado(): { modelos, cfg, ultimo } atuais da janela; recarregar(): relê a lista de modelos.
 * Devolve { abrir, renderDownload, atualizarLista }.
 */
export function iniciarModelos({ estado, recarregar, aoMudarAltura }) {
  const dialogo = $('#modelos');
  let confirmando = null;
  let resultados = null;
  let repoAberto = null;
  let faseAntes = 'parado';
  // O que está sendo baixado (o Rust põe "visão de <modelo>" no nome), para o título do fim
  let eraVisao = false;

  const ligado = () => !['desligado', 'erro'].includes(estado().ultimo?.estado.fase);
  const baixando = () => estado().ultimo?.download?.fase === 'baixando';

  // ---- Na pasta ----

  function atualizarLista() {
    if (!dialogo.open) return;
    const { modelos, cfg, ultimo } = estado();
    const ativo = ligado() ? ultimo?.estado.modelo : null;
    const lista = $('#lista-modelos');
    if (!modelos.length) {
      lista.replaceChildren(el('li', 'vazio', 'Nenhum modelo na pasta. Baixe um abaixo.'));
      return;
    }
    lista.replaceChildren(...modelos.map((m) => {
      const li = el('li');
      const info = el('div', 'lm-info');
      const nome = el('b', null, m.nome);
      const linha = el('span', 'muted');
      const partes = [m.origem, gib(m.bytes)].filter(Boolean);
      if (!ligado() && ultimo) partes.push(m.estimativa_gib <= ultimo.cabe_gib ? 'cabe' : 'não cabe agora');
      linha.textContent = partes.join(' · ');
      info.append(nome, linha);
      const tags = el('div', 'lm-tags');
      if (m.caminho === ativo) tags.append(el('span', 'tag', 'ligado'));
      if (m.caminho === cfg?.modelo_padrao) tags.append(el('span', 'tag', 'padrão'));
      if (tags.childElementCount) info.prepend(tags);
      li.append(info);

      if (confirmando === m.caminho) {
        li.classList.add('is-confirmando');
        const conf = el('div', 'lm-confirma');
        conf.append(
          el('span', null, `Apagar de vez ${gib(m.bytes)}? Não dá para desfazer.`),
          botao('Apagar de vez', 'btn-danger btn-primary', () => apagar(m)),
          botao('Cancelar', 'btn-ghost', () => { confirmando = null; atualizarLista(); }),
        );
        li.append(conf);
      } else {
        const b = botao('Apagar', 'btn-ghost btn-danger', () => { confirmando = m.caminho; atualizarLista(); });
        b.disabled = m.caminho === ativo;
        b.title = b.disabled ? 'Desligue o servidor antes de apagar este modelo' : '';
        li.append(b);
      }
      return li;
    }));
  }

  async function apagar(m) {
    const msg = $('#modelos-msg');
    try {
      msg.textContent = await api.modeloApagar(m.caminho);
      msg.classList.remove('is-warn');
    } catch (err) {
      msg.textContent = String(err);
      msg.classList.add('is-warn');
    }
    confirmando = null;
    await recarregar();
    atualizarLista();
    if (repoAberto) abrirRepo(repoAberto);
  }

  // ---- Hugging Face ----

  function mensagemHf(texto, aviso = false) {
    const m = $('#hf-msg');
    m.textContent = texto;
    m.classList.toggle('is-warn', aviso);
  }

  function mostrarResultados() {
    repoAberto = null;
    $('#hf-repo-linha').hidden = true;
    const lista = $('#hf-lista');
    if (!resultados?.length) {
      lista.replaceChildren();
      if (resultados) mensagemHf('Nenhum repositório GGUF com esse nome.');
      return;
    }
    mensagemHf('Os mais baixados primeiro. Escolha um para ver as quantizações.');
    lista.replaceChildren(...resultados.map((r) => {
      const li = el('li');
      const b = el('button', 'lm-repo');
      b.type = 'button';
      b.append(el('b', null, r.id), el('span', 'muted', `${r.downloads.toLocaleString('pt-BR')} downloads`));
      b.addEventListener('click', () => abrirRepo(r.id));
      li.append(b);
      return li;
    }));
  }

  async function buscar(texto) {
    if (!texto.trim()) return;
    if (PARECE_REPO.test(texto)) {
      resultados = null;
      abrirRepo(texto.trim());
      return;
    }
    $('#btn-hf-buscar').disabled = true;
    mensagemHf('Buscando…');
    $('#hf-lista').replaceChildren();
    $('#hf-repo-linha').hidden = true;
    try {
      resultados = await api.hfBuscar(texto);
      mostrarResultados();
    } catch (err) {
      resultados = null;
      mensagemHf(String(err), true);
    }
    $('#btn-hf-buscar').disabled = false;
  }

  async function abrirRepo(repo) {
    repoAberto = repo;
    $('#hf-repo-linha').hidden = false;
    $('#btn-hf-voltar').hidden = !resultados?.length;
    $('#hf-repo').textContent = repo.replace(/^\s*(https?:\/\/)?(www\.)?(huggingface\.co|hf\.co)\//i, '').split(/[/?#]/).slice(0, 2).join('/');
    mensagemHf('Lendo os arquivos do repositório…');
    $('#hf-lista').replaceChildren();
    let arquivos;
    try {
      arquivos = await api.hfArquivos(repo);
    } catch (err) {
      if (repoAberto === repo) mensagemHf(String(err), true);
      return;
    }
    if (repoAberto !== repo) return;
    // A maior quantização que cabe: em geral a melhor escolha para este PC
    const sugerido = [...arquivos].reverse().find((a) => a.cabe && !a.baixado);
    mensagemHf(arquivos.some((a) => a.cabe != null)
      ? 'Da menor para a maior. Arquivo maior costuma responder melhor, mas ocupa mais memória.'
      : 'Da menor para a maior. Com o servidor ligado, a memória dele está em uso: desligue para ver o que cabe.');
    $('#hf-lista').replaceChildren(...arquivos.map((a) => {
      const li = el('li');
      if (a === sugerido) li.classList.add('is-sugerido');
      const info = el('div', 'lm-info');
      const partes = [gib(a.bytes)];
      if (a.partes.length > 1) partes.push(`${a.partes.length} partes`);
      if (a.cabe != null) partes.push(a.cabe ? 'cabe' : `não cabe (precisa de ~${num(a.estimativa_gib)} GiB)`);
      info.append(el('b', null, a.nome), el('span', 'muted', partes.join(' · ')));
      if (a === sugerido) {
        const tags = el('div', 'lm-tags');
        tags.append(el('span', 'tag', 'a maior que cabe'));
        info.prepend(tags);
      }
      li.append(info);
      const b = botao(a.baixado ? 'Na pasta' : 'Baixar', a === sugerido ? 'btn-primary' : '', async () => {
        b.disabled = true;
        try {
          await api.modeloBaixar(repo, a.nome);
        } catch (err) {
          mensagemHf(String(err), true);
          b.disabled = false;
        }
      });
      b.disabled = a.baixado;
      b.dataset.baixar = a.baixado ? '' : '1';
      li.append(b);
      return li;
    }));
    marcarBotoes();
  }

  // Com um download em andamento, os outros "Baixar" ficam travados
  function marcarBotoes() {
    for (const b of $$('#hf-lista [data-baixar="1"]')) b.disabled = baixando();
  }

  // ---- Andamento do download (no popup e no diálogo) ----

  function renderDownload(d) {
    const f = d?.fase ?? 'parado';
    for (const nota of $$('.nota-dl')) {
      nota.hidden = f === 'parado';
      nota.classList.toggle('is-danger', f === 'erro');
      const barra = $('.dl-barra', nota);
      barra.hidden = f !== 'baixando';
      $('[data-dl="cancelar"]', nota).hidden = f !== 'baixando';
      $('[data-dl="fechar"]', nota).hidden = f === 'baixando' || f === 'parado';
      let titulo = '';
      let texto = '';
      if (f === 'baixando') {
        eraVisao = d.modelo.startsWith('visão');
        titulo = `Baixando ${d.modelo}`;
        texto = `${gib(d.feito)} de ${gib(d.total)}`;
        barra.querySelector('i').style.width = `${(100 * d.feito) / (d.total || 1)}%`;
      } else if (f === 'concluido') {
        titulo = eraVisao ? 'Visão baixada' : 'Modelo baixado';
        texto = d.mensagem;
      } else if (f === 'erro') {
        titulo = eraVisao ? 'Não deu para baixar a visão' : 'Não deu para baixar o modelo';
        texto = d.mensagem;
      }
      $('.dl-titulo', nota).textContent = titulo;
      $('.dl-texto', nota).textContent = texto;
    }
    if (f !== faseAntes) {
      const terminou = faseAntes === 'baixando';
      faseAntes = f;
      marcarBotoes();
      if (terminou) {
        recarregar().then(() => {
          atualizarLista();
          if (repoAberto) abrirRepo(repoAberto);
        });
      }
    }
  }

  // ---- Eventos ----

  $('#form-hf').addEventListener('submit', (ev) => {
    ev.preventDefault();
    buscar($('#hf-busca').value);
  });
  $('#btn-hf-voltar').addEventListener('click', mostrarResultados);
  $('#btn-abrir-pasta').addEventListener('click', () => api.abrirPastaModelos().catch(() => {}));
  $('#btn-modelos-fechar').addEventListener('click', () => dialogo.close());
  dialogo.addEventListener('close', () => { confirmando = null; $('#modelos-msg').textContent = ''; aoMudarAltura(); });
  for (const b of $$('[data-dl="cancelar"]')) b.addEventListener('click', () => api.modeloCancelar().catch(() => {}));
  for (const b of $$('[data-dl="fechar"]')) b.addEventListener('click', () => api.modeloFechar().catch(() => {}));

  async function abrir() {
    await recarregar();
    dialogo.showModal();
    atualizarLista();
    aoMudarAltura();
    $('#hf-busca').focus();
  }

  return { abrir, renderDownload, atualizarLista };
}
