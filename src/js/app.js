// Janela do LLM Tray: estado do servidor, escolha do modelo, memória e configurações.

import { api } from './api.js';
import { applyAppearance, bindAppearance, loadConfig, saveConfig, showVersion } from './settings.js';

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => [...root.querySelectorAll(sel)];

const GIB = 2 ** 30;
const num = (v, casas = 1) => v.toLocaleString('pt-BR', { minimumFractionDigits: casas, maximumFractionDigits: casas });
const nomeArquivo = (c) => c.split(/[\\/]/).pop().replace(/\.gguf$/i, '');

// ---- Aparência (salva no navegador do app, como no modelo) ----

const aparencia = loadConfig();
applyAppearance(aparencia);
const syncAparencia = bindAppearance($('#config'), aparencia, () => {
  saveConfig(aparencia);
  applyAppearance(aparencia);
  syncAparencia();
});
showVersion($('#st-versao'));

// ---- Estado ----

let cfg = null;
let modelos = [];
let ultimo = null;

async function carregarModelos() {
  try {
    cfg = await api.configLer();
    modelos = await api.modelos();
  } catch {
    return;
  }
  preencherModelos();
}

function rotuloModelo(m) {
  return `${m.nome} · ${num(m.bytes / GIB)} GiB${m.caminho === cfg?.modelo_padrao ? ' (padrão)' : ''}`;
}

function preencherModelos() {
  const sel = $('#sel-modelo');
  const atual = sel.value || cfg?.modelo_padrao || '';
  if (!modelos.length) {
    sel.innerHTML = '<option value="">Nenhum modelo na pasta</option>';
  } else {
    sel.innerHTML = modelos.map((m) => `<option></option>`).join('');
    [...sel.options].forEach((o, i) => { o.value = modelos[i].caminho; o.textContent = rotuloModelo(modelos[i]); });
    sel.value = modelos.some((m) => m.caminho === atual) ? atual : modelos[0].caminho;
  }
  dicaModelo();
}

// Quanto o modelo escolhido precisa e quanto cabe agora, com a margem
function dicaModelo() {
  const dica = $('#dica-modelo');
  const m = modelos.find((x) => x.caminho === $('#sel-modelo').value);
  const parado = ['desligado', 'erro'].includes(ultimo?.estado.fase);
  // Com um modelo carregado, a conta de "quanto cabe" não vale para trocar de modelo
  if (!m || !ultimo || !parado) { dica.textContent = ''; return; }
  const cabe = Math.max(0, ultimo.cabe_gib);
  const folga = m.estimativa_gib <= ultimo.cabe_gib;
  dica.textContent = `Precisa de ~${num(m.estimativa_gib)} GiB; cabem ~${num(cabe)} GiB agora, já descontada a margem.`
    + (folga ? '' : ' Feche alguma coisa antes de ligar.');
  dica.classList.toggle('is-warn', !folga);
}

const FASES = {
  desligado: ['Desligado', ''],
  ligando: ['Ligando…', 'warn'],
  ligado: ['Ligado', 'accent'],
  erro: ['Erro', 'danger'],
};

function render(s) {
  const e = s.estado;
  const parado = e.fase === 'desligado' || e.fase === 'erro';

  const [texto, tom] = FASES[e.fase];
  const fase = $('#fase');
  fase.textContent = e.adotado ? (e.fase === 'ligado' ? 'Ligado por fora' : `${texto} (por fora)`) : texto;
  fase.title = e.adotado ? 'Servidor ligado fora do app (pelos scripts): o app vigia a memória, mas não lê a velocidade.' : '';
  if (tom) fase.dataset.tone = tom; else delete fase.dataset.tone;

  const ativo = parado ? null : e.modelo;
  $('#titulo-modelo').textContent = ativo ? nomeArquivo(ativo) : 'Nenhum modelo ligado';
  $('#modelo-origem').textContent = ativo ? (modelos.find((m) => m.caminho === ativo)?.origem ?? '') : '';

  $('#nota-erro').hidden = e.fase !== 'erro';
  $('#nota-erro-texto').textContent = e.erro ?? '';

  const falta = s.erro_llama || (!modelos.length && cfg ? 'Nenhum modelo .gguf na pasta de modelos.' : '');
  $('#nota-config').hidden = !falta;
  $('#nota-config-texto').textContent = falta || '';

  const notaRam = $('#nota-ram');
  notaRam.hidden = !e.avisou;
  if (e.avisou) {
    notaRam.textContent = `Pouca RAM disponível: ${num(s.ram.disponivel / GIB)} GiB. Feche algum programa; abaixo de ${num(s.critico_gib)} GiB o LLM é desligado.`;
  }

  const sel = $('#sel-modelo');
  sel.disabled = !parado || !modelos.length;
  const ligar = $('#btn-ligar');
  ligar.textContent = e.fase === 'ligando' ? 'Cancelar' : parado ? 'Ligar' : 'Desligar';
  ligar.classList.toggle('btn-primary', parado);
  ligar.disabled = parado && (!!s.erro_llama || !sel.value);
  $('#btn-chat').disabled = e.fase !== 'ligado';

  $('#st-gen').textContent = e.tok_s != null ? num(e.tok_s) : '–';
  $('#st-prompt').textContent = e.prompt_tok_s != null ? num(e.prompt_tok_s, 0) : '–';
  $('#st-srv').textContent = s.ram_servidor != null ? `${num(s.ram_servidor / GIB)} GiB` : '–';

  // RAM: a barra é o que está em uso; as marcas, onde a vigia avisa e onde desliga
  const total = s.ram.total || 1;
  const livre = s.ram.disponivel;
  const barra = $('#ram-barra');
  barra.querySelector('i').style.width = `${(100 * (total - livre)) / total}%`;
  barra.querySelector('.marca-aviso').style.left = `${(100 * (total - s.aviso_gib * GIB)) / total}%`;
  barra.querySelector('.marca-critico').style.left = `${(100 * (total - s.critico_gib * GIB)) / total}%`;
  barra.dataset.nivel = livre < s.critico_gib * GIB ? 'critico' : livre < s.aviso_gib * GIB ? 'aviso' : '';
  $('#ram-txt').textContent = `${num(livre / GIB)} GiB livres de ${num(total / GIB, 0)}`;

  $('#vram-bloco').hidden = !s.vram;
  if (s.vram) {
    const { total_mib: t, usada_mib: u } = s.vram;
    $('#vram-barra i').style.width = `${(100 * u) / (t || 1)}%`;
    $('#vram-txt').textContent = `${num((t - u) / 1024)} GiB livres de ${num(t / 1024, 0)}`;
  }

  const lista = $('#maiores');
  lista.replaceChildren(...s.maiores.map((p) => {
    const li = document.createElement('li');
    const nome = document.createElement('span');
    nome.textContent = p.quantos > 1 ? `${p.nome} (${p.quantos})` : p.nome;
    const tam = document.createElement('span');
    tam.textContent = `${num(p.bytes / GIB)} GiB`;
    li.append(nome, tam);
    return li;
  }));

  $('#st-llama').textContent = s.versao_llama ? `llama.cpp ${s.versao_llama}` : 'llama.cpp não encontrado';
  $('#st-porta').textContent = `porta ${s.porta}`;

  dicaModelo();
}

async function atualizar() {
  try {
    ultimo = await api.status();
  } catch {
    return;
  }
  render(ultimo);
}

// ---- Ações ----

$('#sel-modelo').addEventListener('change', dicaModelo);

$('#btn-ligar').addEventListener('click', () => {
  const fase = ultimo?.estado.fase;
  if (fase === 'desligado' || fase === 'erro') api.ligar($('#sel-modelo').value).catch(() => {});
  else api.desligar().catch(() => {});
  setTimeout(atualizar, 150);
});
$('#btn-chat').addEventListener('click', () => api.chat().catch(() => {}));
$('#btn-log').addEventListener('click', () => api.abrirLog().catch(() => {}));
$('#btn-limpar').addEventListener('click', () => api.limparErro().then(atualizar).catch(() => {}));
$('#btn-configurar').addEventListener('click', abrirConfig);
$('#btn-config').addEventListener('click', abrirConfig);

// ---- Configurações ----

const campos = () => $$('[data-cfg]', $('#form-config'));
let autostartAntes = false;

async function abrirConfig() {
  try {
    cfg = await api.configLer();
  } catch {
    return;
  }
  const padrao = $('#cfg-modelo_padrao');
  padrao.innerHTML = '<option value="">Nenhum</option>' + modelos.map(() => '<option></option>').join('');
  [...padrao.options].slice(1).forEach((o, i) => { o.value = modelos[i].caminho; o.textContent = rotuloModelo(modelos[i]); });
  // Padrão que não está na lista (pasta trocada): continua aparecendo
  if (cfg.modelo_padrao && !modelos.some((m) => m.caminho === cfg.modelo_padrao)) {
    padrao.add(new Option(nomeArquivo(cfg.modelo_padrao), cfg.modelo_padrao));
  }
  for (const el of campos()) el.value = cfg[el.dataset.cfg] ?? '';
  autostartAntes = await api.autostartLer().catch(() => false);
  $('#cfg-autostart').checked = autostartAntes;
  $('#config-msg').textContent = '';
  $('#config-msg').classList.remove('is-erro');
  $('#config').showModal();
  ajustarAltura();
}

$$('[data-procurar]').forEach((b) => b.addEventListener('click', async () => {
  const campo = $(`#cfg-${b.dataset.procurar}`);
  const llama = b.dataset.procurar === 'pasta_llama';
  const titulo = llama ? 'Pasta do llama.cpp' : 'Pasta dos modelos';
  // Pasta dos modelos vazia: começa onde o app procura por padrão (models dentro da pasta do llama.cpp)
  const base = $('#cfg-pasta_llama').value.trim();
  const inicio = campo.value || (!llama && base ? `${base}\\models` : null);
  const pasta = await api.escolherPasta(titulo, inicio).catch(() => null);
  if (pasta) campo.value = pasta;
}));

$('#form-config').addEventListener('submit', async (ev) => {
  if (ev.submitter?.value !== 'ok') return;
  ev.preventDefault();
  const novo = { ...cfg };
  for (const el of campos()) {
    novo[el.dataset.cfg] = el.type === 'number' ? Number(el.value) : el.value.trim();
  }
  try {
    cfg = await api.configSalvar(novo);
    const auto = $('#cfg-autostart').checked;
    if (auto !== autostartAntes) await api.autostartDefinir(auto);
  } catch (err) {
    $('#config-msg').textContent = `Não foi possível salvar: ${err}`;
    $('#config-msg').classList.add('is-erro');
    return;
  }
  $('#config').close();
  await carregarModelos();
  atualizar();
});

// ---- Início ----

await carregarModelos();
await atualizar();
api.aoMudar?.(atualizar);

// Popup: a altura acompanha o conteúdo, e as configurações abertas pedem espaço para o diálogo.
// O Rust só mostra o popup depois do primeiro ajuste, já com o conteúdo carregado.
const ALTURA_CONFIG = 720;
function ajustarAltura() {
  const main = $('.main');
  // A borda do cartão (só no alto contraste) também conta, senão sobra rolagem de 2 px
  const borda = main.offsetHeight - main.clientHeight;
  const conteudo = $('.topo').offsetHeight + $('.painel').offsetHeight + borda + $('.statusbar').offsetHeight;
  api.ajustarPopup($('#config').open ? Math.max(conteudo, ALTURA_CONFIG) : conteudo).catch(() => {});
}
new ResizeObserver(ajustarAltura).observe($('.painel'));
$('#config').addEventListener('close', ajustarAltura);
document.addEventListener('keydown', (ev) => {
  if (ev.key === 'Escape' && !$('#config').open) api.esconderPopup().catch(() => {});
});

setInterval(() => { if (!document.hidden) atualizar(); }, 1500);
// Modelos baixados ou apagados enquanto a janela está aberta
window.addEventListener('focus', carregarModelos);
