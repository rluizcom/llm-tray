// Janela do LLM Tray: estado do servidor, escolha do modelo, memória e configurações.

import { api } from './api.js';
import { iniciarModelos } from './modelos.js';
import { iniciarVelocidade } from './velocidade.js';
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
  mostrarOpcoes();
}

function rotuloModelo(m) {
  const tam = m.bytes < GIB ? `${num(m.bytes / 2 ** 20, 0)} MiB` : `${num(m.bytes / GIB)} GiB`;
  return `${m.nome} · ${tam}${m.caminho === cfg?.modelo_padrao ? ' (padrão)' : ''}`;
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

// ---- Opções deste modelo (contexto, raciocínio, visão) ----

const modeloEscolhido = () => modelos.find((x) => x.caminho === $('#sel-modelo').value);
const MIB = 2 ** 20;
const tamanho = (b) => (b < GIB ? `${num(b / MIB, 0)} MiB` : `${num(b / GIB)} GiB`);

function mostrarOpcoes() {
  const m = modeloEscolhido();
  const bloco = $('#opcoes-modelo');
  bloco.hidden = !m;
  if (!m || !cfg) return;
  const o = m.opcoes;
  const proprias = [];
  if (o.contexto) proprias.push(`contexto ${o.contexto.toLocaleString('pt-BR')}`);
  if (o.perfil) proprias.push(PERFIS[o.perfil]);
  if (o.visao) proprias.push('visão');
  $('#opcoes-resumo').textContent = proprias.length ? `Opções deste modelo: ${proprias.join(', ')}` : 'Opções deste modelo';
  // Campo em foco: não reescreve o que a pessoa está digitando
  const ctx = $('#om-contexto');
  if (document.activeElement !== ctx) ctx.value = o.contexto ?? '';
  ctx.placeholder = `Padrão (${cfg.contexto.toLocaleString('pt-BR')})`;
  $('#om-perfil-padrao').textContent = `Padrão (${PERFIS[ultimo?.perfil ?? cfg.perfil]})`;
  $('#om-perfil').value = o.perfil ?? '';
  const visao = $('#om-visao');
  visao.checked = o.visao && !!m.mmproj;
  visao.disabled = !m.mmproj;
  const dica = $('#om-visao-dica');
  if (m.mmproj) {
    const arq = m.mmproj.split(/[\\/]/).pop();
    dica.textContent = `Usa o ${arq} (${tamanho(m.mmproj_bytes)}), somado na conta de memória quando ligada.`;
  } else {
    dica.textContent = 'Não há arquivo de visão (mmproj) na pasta deste modelo.';
  }
  const baixar = $('#btn-visao-baixar');
  baixar.hidden = !!m.mmproj;
  baixar.disabled = ultimo?.download?.fase === 'baixando';
}

async function salvarOpcoes() {
  const m = modeloEscolhido();
  if (!m) return;
  const ctx = Number($('#om-contexto').value);
  const opcoes = {
    contexto: ctx >= 512 ? ctx : null,
    perfil: $('#om-perfil').value || null,
    visao: $('#om-visao').checked,
  };
  try {
    await api.modeloOpcoes(m.caminho, opcoes);
  } catch {
    return;
  }
  await carregarModelos();
  atualizar();
}

$('#om-contexto').addEventListener('change', salvarOpcoes);
$('#om-perfil').addEventListener('change', salvarOpcoes);
$('#om-visao').addEventListener('change', salvarOpcoes);
$('#btn-visao-baixar').addEventListener('click', () => {
  const m = modeloEscolhido();
  if (!m) return;
  $('#btn-visao-baixar').disabled = true;
  api.visaoBaixar(m.caminho).catch(() => {}).finally(() => setTimeout(atualizar, 200));
});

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

// Aviso de versão nova e andamento da instalação. v: o aviso (ou null); ins: { fase, ... }
const MB = 1024 * 1024;
const ETAPAS = { conferindo: 'Conferindo o arquivo (SHA-256)…', extraindo: 'Extraindo…', testando: 'Testando o build novo…' };
function notaVersao(v, ins) {
  const f = ins?.fase ?? 'parado';
  const andando = ['baixando', 'conferindo', 'extraindo', 'testando'].includes(f);
  $('#nota-versao').hidden = !v && f === 'parado';
  const botoes = { instalar: false, novidades: false, dispensar: false, cancelar: andando, pagina: false, fechar: false };
  const barra = $('#versao-barra');
  barra.hidden = !andando;
  barra.classList.toggle('is-continua', andando && f !== 'baixando');
  let titulo = '';
  let texto = '';
  if (andando) {
    titulo = `Instalando o llama.cpp${v ? ` ${v.versao}` : ''}`;
    if (f === 'baixando') {
      texto = `Baixando ${ins.arquivo}: ${num(ins.feito / MB, 0)} de ${num(ins.total / MB, 0)} MB`;
      barra.querySelector('i').style.width = `${(100 * ins.feito) / (ins.total || 1)}%`;
    } else {
      texto = ETAPAS[f];
      barra.querySelector('i').style.width = '';
    }
  } else if (f === 'concluido') {
    titulo = 'llama.cpp instalado';
    texto = ins.mensagem;
    botoes.fechar = true;
  } else if (f === 'erro') {
    titulo = 'Não deu para instalar';
    texto = ins.mensagem;
    Object.assign(botoes, { instalar: !!v, pagina: !!v, fechar: true });
  } else if (v) {
    titulo = `Versão nova do llama.cpp: ${v.versao}`;
    texto = `É o build ${v.build}; você usa o ${v.instalado}. Instalar baixa e instala sozinho, e a versão atual fica guardada para voltar.`
      + (cfg?.acesso_rede ? ' O Windows vai pedir permissão para liberar o firewall da versão nova.' : '');
    Object.assign(botoes, { instalar: true, novidades: true, dispensar: true });
  }
  $('#nota-versao-titulo').textContent = titulo;
  $('#nota-versao-texto').textContent = texto;
  $('#btn-versao-instalar').textContent = f === 'erro' ? 'Tentar de novo' : 'Instalar';
  for (const [nome, ver] of Object.entries(botoes)) $(`#btn-versao-${nome}`).hidden = !ver;
}

// Perfil de raciocínio: o escolhido, o que ele faz e, com o servidor ligado em outro, o religar
const PERFIS = { rapido: 'Rápido', equilibrado: 'Equilibrado', pensar: 'Pensar' };
function mostrarPerfil(s) {
  for (const b of $$('#seg-perfil button')) b.setAttribute('aria-pressed', String(b.dataset.perfil === s.perfil));
  const limite = s.limite_raciocinio.toLocaleString('pt-BR');
  $('#dica-perfil').textContent = {
    rapido: 'Responde direto, sem pensar antes. Para perguntas simples e textos curtos.',
    equilibrado: `Pensa até ${limite} tokens e então responde.`,
    pensar: 'Pensa o quanto precisar. Para problemas difíceis; pode levar minutos.',
  }[s.perfil] + ' No chat, cada conversa ainda pode mudar isso.';
  const proprio = modeloEscolhido()?.opcoes.perfil;
  if (proprio && proprio !== s.perfil) $('#dica-perfil').textContent += ` Este modelo usa o ${PERFIS[proprio]} (opção dele).`;
  mostrarReligar(s);
}

// Perfil, opções do modelo ou versão do llama.cpp mudados com o servidor ligado: só entram ao religar.
// Os motivos vêm prontos do Rust (status.religar).
function mostrarReligar(s) {
  const d = s.religar ?? [];
  $('#nota-religar').hidden = !d.length;
  if (d.length) {
    $('#nota-religar-texto').textContent = `O servidor está ${d.join(' e ')}. Ao religar, ele fica fora do ar por uns 20 segundos.`;
  }
  if ($('#config').open) mostrarUsoReligar(s);
}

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

  // Sem llama.cpp: oferece instalar. Com ele e sem modelo: leva ao download de um
  const instalando = ['baixando', 'conferindo', 'extraindo', 'testando'].includes(s.instalacao?.fase);
  const falta = s.falta_vc
    ? 'Falta o Visual C++ Redistributable, um componente gratuito da Microsoft que o llama.cpp usa. Baixe, instale e volte aqui: este aviso muda sozinho.'
    : s.instalar_llama
    ? 'O llama.cpp ainda não está neste PC. O app baixa a versão certa para a sua placa de vídeo e confere o arquivo.'
    : s.erro_llama || (!modelos.length && cfg ? 'Nenhum modelo .gguf na pasta de modelos.' : '');
  $('#nota-config').hidden = !falta || instalando;
  $('#btn-vc-baixar').hidden = !s.falta_vc;
  $('#btn-llama-instalar').hidden = !s.instalar_llama || s.falta_vc;
  $('#btn-baixar-modelo').hidden = !!s.erro_llama;
  $('#btn-configurar').textContent = s.instalar_llama && !s.falta_vc ? 'Já tenho' : 'Configurar';
  $('#btn-configurar').classList.toggle('btn-ghost', s.instalar_llama || !s.erro_llama);
  $('#nota-config-texto').textContent = falta || '';

  const notaRam = $('#nota-ram');
  notaRam.hidden = !e.avisou;
  if (e.avisou) {
    notaRam.textContent = `Pouca RAM disponível: ${num(s.ram.disponivel / GIB)} GiB. Feche algum programa; abaixo de ${num(s.critico_gib)} GiB o LLM é desligado.`;
  }

  notaVersao(s.atualizacao, s.instalacao);
  mostrarPerfil(s);
  gerencia.renderDownload(s.download);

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

  $('#st-llama').textContent = s.versao_llama ? `llama.cpp ${s.versao_llama}${s.versao_fixada ? ' (fixada)' : ''}` : 'llama.cpp não encontrado';
  $('#st-porta').textContent = `porta ${s.porta}${e.na_rede ? ' · na rede' : ''}`;
  $('#st-porta').title = e.na_rede ? 'Aceitando conexões da rede local e do Tailscale, com a chave de API' : '';

  dicaModelo();
  gerencia.atualizarLista();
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

$('#sel-modelo').addEventListener('change', () => { dicaModelo(); mostrarOpcoes(); if (ultimo) mostrarPerfil(ultimo); });

$('#btn-ligar').addEventListener('click', () => {
  const fase = ultimo?.estado.fase;
  if (fase === 'desligado' || fase === 'erro') api.ligar($('#sel-modelo').value).catch(() => {});
  else api.desligar().catch(() => {});
  setTimeout(atualizar, 150);
});
$('#btn-chat').addEventListener('click', () => api.chat().catch(() => {}));
$('#btn-log').addEventListener('click', () => api.abrirLog().catch(() => {}));
$('#btn-limpar').addEventListener('click', () => api.limparErro().then(atualizar).catch(() => {}));
$('#btn-versao-instalar').addEventListener('click', () => api.versaoInstalar().catch((err) => {
  $('#nota-versao-texto').textContent = String(err);
}).then(() => setTimeout(atualizar, 150)));
$('#btn-versao-cancelar').addEventListener('click', () => api.versaoCancelar().catch(() => {}));
$('#btn-versao-pagina').addEventListener('click', () => api.versaoAbrir(true).catch(() => {}));
$('#btn-versao-fechar').addEventListener('click', () => api.versaoFechar().then(atualizar).catch(() => {}));
$('#btn-versao-novidades').addEventListener('click', () => api.versaoAbrir(false).catch(() => {}));
$('#btn-versao-dispensar').addEventListener('click', () => api.versaoDispensar().then(atualizar).catch(() => {}));
$('#btn-configurar').addEventListener('click', abrirConfig);
$('#btn-llama-instalar').addEventListener('click', async () => {
  // Sem pasta na configuração, pergunta onde pôr; o app cria uma subpasta se ela já tiver outros arquivos
  const pasta = cfg?.pasta_llama ? null : await api.escolherPasta('Onde guardar o llama.cpp e os modelos', null).catch(() => null);
  if (!pasta && !cfg?.pasta_llama) return;
  try {
    await api.llamaInstalar(pasta);
  } catch (err) {
    $('#nota-config-texto').textContent = String(err);
    return;
  }
  await carregarModelos();
  atualizar();
});
$('#btn-vc-baixar').addEventListener('click', () => api.vcBaixar().catch(() => {}));
$('#btn-baixar-modelo').addEventListener('click', () => gerencia.abrir());
for (const b of $$('#seg-perfil button')) {
  b.addEventListener('click', () => api.perfilDefinir(b.dataset.perfil).then(atualizar).catch(() => {}));
}
$('#btn-religar').addEventListener('click', () => {
  $('#btn-religar').disabled = true;
  api.religar().catch(() => {}).finally(() => setTimeout(() => { $('#btn-religar').disabled = false; atualizar(); }, 400));
});
$('#btn-modelos').addEventListener('click', () => gerencia.abrir());
$('#btn-config').addEventListener('click', abrirConfig);

// ---- Gerência dos modelos ----

const gerencia = iniciarModelos({
  estado: () => ({ modelos, cfg, ultimo }),
  recarregar: carregarModelos,
  aoMudarAltura: () => ajustarAltura(),
});

// ---- Histórico de velocidade ----

const velocidade = iniciarVelocidade({ aoMudarAltura: () => ajustarAltura() });
$('#btn-velocidade').addEventListener('click', () => velocidade.abrir());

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
  for (const el of campos()) {
    if (el.type === 'checkbox') el.checked = !!cfg[el.dataset.cfg];
    else el.value = cfg[el.dataset.cfg] ?? '';
  }
  $('#cfg-chave_api').type = 'password';
  $('#btn-chave-ver').textContent = 'Mostrar';
  mostrarRede();
  api.versaoInfo().then(mostrarVersao).catch(() => {});
  api.versoesLlama().then(mostrarUso).catch(() => {});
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

// ---- Versão do llama.cpp ----

// Versão em uso e o botão de voltar à anterior (fixar) ou de usar a mais nova. v: { em_uso, fixada, mais_nova, todas }
let versoes = null;
function mostrarUso(v) {
  versoes = v;
  $('#linha-uso').hidden = !v.em_uso || v.todas.length < 2;
  $('#uso-txt').textContent = `Versão em uso: ${v.em_uso}${v.fixada ? ', fixada' : ', a mais nova'}`;
  $('#btn-uso').textContent = v.fixada ? `Usar a mais nova (${v.mais_nova})` : `Voltar para a ${v.todas[1] ?? ''}`;
  if (ultimo) mostrarUsoReligar(ultimo);
}

function mostrarUsoReligar(s) {
  const d = s.religar ?? [];
  $('#linha-uso-religar').hidden = !d.length;
  $('#uso-religar-txt').textContent = d.length ? `O servidor ligado está ${d.join(' e ')}.` : '';
}

$('#btn-uso').addEventListener('click', async (ev) => {
  const b = ev.currentTarget;
  if (!versoes) return;
  b.disabled = true;
  try {
    mostrarUso(await api.versaoFixar(versoes.fixada ? null : versoes.todas[1]));
    await atualizar();
  } catch (err) {
    $('#uso-txt').textContent = String(err);
  }
  b.disabled = false;
});
$('#btn-uso-religar').addEventListener('click', () => {
  $('#btn-uso-religar').disabled = true;
  api.religar().catch(() => {}).finally(() => setTimeout(() => { $('#btn-uso-religar').disabled = false; atualizar(); }, 400));
});

function mostrarVersao(v) {
  const t = $('#versao-txt');
  t.classList.remove('is-warn');
  if (!v.conferido_em) t.textContent = 'Ainda não conferido';
  else if (!v.instalado) t.textContent = `Estável: ${v.versao} (${v.build})`;
  else if (v.nova) t.textContent = `Saiu a ${v.versao} (${v.build})`;
  else t.textContent = `Em dia com a ${v.versao}`;
  t.title = v.conferido_em ? `Conferido em ${new Date(v.conferido_em * 1000).toLocaleString('pt-BR')}` : '';
}

$('#btn-versao-conferir').addEventListener('click', async (ev) => {
  const b = ev.currentTarget;
  b.disabled = true;
  $('#versao-txt').textContent = 'Conferindo…';
  try {
    mostrarVersao(await api.versaoConferir());
  } catch (err) {
    $('#versao-txt').textContent = String(err);
    $('#versao-txt').classList.add('is-warn');
  }
  b.disabled = false;
});

// ---- Acesso de outros aparelhos ----

function gerarChave() {
  const b = crypto.getRandomValues(new Uint8Array(24));
  return [...b].map((x) => x.toString(16).padStart(2, '0')).join('');
}

// Copia e marca o botão por um instante (o título do botão, ou a borda nos endereços)
function copiar(texto, botao) {
  navigator.clipboard.writeText(texto).then(() => {
    botao.classList.add('is-copiado');
    const rotulo = botao.closest('.enderecos') ? null : botao.textContent;
    if (rotulo) botao.textContent = 'Copiado';
    setTimeout(() => {
      botao.classList.remove('is-copiado');
      if (rotulo) botao.textContent = rotulo;
    }, 1500);
  }).catch(() => {});
}

async function mostrarRede() {
  const ligado = $('#cfg-acesso_rede').checked;
  $('#rede-detalhes').hidden = !ligado;
  if (!ligado) return;
  if ($('#cfg-chave_api').value.length < 16) $('#cfg-chave_api').value = gerarChave();
  const info = await api.redeInfo().catch(() => null);
  const porta = $('[data-cfg="porta"]').value || 8089;
  const lista = $('#enderecos');
  const itens = (info?.enderecos ?? []).map((e) => {
    const li = document.createElement('li');
    const b = document.createElement('button');
    b.type = 'button';
    const url = `http://${e.ip}:${porta}`;
    const tipo = document.createElement('b');
    tipo.textContent = e.tipo === 'tailscale' ? 'Tailscale' : 'Rede local';
    const code = document.createElement('code');
    code.textContent = url;
    b.append(tipo, code);
    b.title = 'Copiar';
    b.addEventListener('click', () => copiar(url, b));
    li.append(b);
    return li;
  });
  if (!itens.length) {
    const li = document.createElement('li');
    li.className = 'vazio';
    li.textContent = 'Nenhum endereço de rede local ou do Tailscale encontrado.';
    itens.push(li);
  }
  lista.replaceChildren(...itens);
  marcarFirewall(info?.firewall);
}

// fw: { regra, bloqueado } do llama-server.exe atual, ou null sem ele
function marcarFirewall(fw) {
  const ok = !!fw?.regra && !fw?.bloqueado;
  const t = $('#firewall-txt');
  t.textContent = !fw ? 'Firewall: não deu para conferir'
    : fw.bloqueado ? 'Firewall: o Windows bloqueia o llama-server'
    : fw.regra ? 'Firewall: liberado' : 'Firewall: porta fechada';
  t.className = ok ? 'is-ok' : 'is-warn';
  $('#btn-firewall').textContent = ok ? 'Refazer a regra' : 'Liberar no firewall';
}

$('#cfg-acesso_rede').addEventListener('change', mostrarRede);
$('#btn-chave-copiar').addEventListener('click', (ev) => copiar($('#cfg-chave_api').value, ev.currentTarget));
$('#btn-chave-ver').addEventListener('click', (ev) => {
  const campo = $('#cfg-chave_api');
  campo.type = campo.type === 'password' ? 'text' : 'password';
  ev.currentTarget.textContent = campo.type === 'password' ? 'Mostrar' : 'Esconder';
});
$('#btn-chave-gerar').addEventListener('click', () => { $('#cfg-chave_api').value = gerarChave(); });
$('#btn-firewall').addEventListener('click', async () => {
  await api.liberarFirewall().catch(() => {});
  // A regra nasce depois da permissão de administrador: confere algumas vezes
  for (const espera of [3000, 5000, 10000]) {
    await new Promise((r) => setTimeout(r, espera));
    const info = await api.redeInfo().catch(() => null);
    marcarFirewall(info?.firewall);
    if (info?.firewall?.regra && !info.firewall.bloqueado) break;
  }
});

$('#form-config').addEventListener('submit', async (ev) => {
  if (ev.submitter?.value !== 'ok') return;
  ev.preventDefault();
  const novo = { ...cfg };
  for (const el of campos()) {
    novo[el.dataset.cfg] = el.type === 'checkbox' ? el.checked : el.type === 'number' ? Number(el.value) : el.value.trim();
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
api.aoMudar?.(() => { atualizar(); velocidade.atualizar(); });

// Popup: a altura acompanha o conteúdo, e as configurações abertas pedem espaço para o diálogo.
// O Rust só mostra o popup depois do primeiro ajuste, já com o conteúdo carregado.
const ALTURA_CONFIG = 720;
function ajustarAltura() {
  const main = $('.main');
  // A borda do cartão (só no alto contraste) também conta, senão sobra rolagem de 2 px
  const borda = main.offsetHeight - main.clientHeight;
  const conteudo = $('.topo').offsetHeight + $('.painel').offsetHeight + borda + $('.statusbar').offsetHeight;
  const dialogo = $('dialog[open]');
  api.ajustarPopup(dialogo ? Math.max(conteudo, ALTURA_CONFIG) : conteudo).catch(() => {});
}
new ResizeObserver(ajustarAltura).observe($('.painel'));
$('#config').addEventListener('close', ajustarAltura);
document.addEventListener('keydown', (ev) => {
  if (ev.key === 'Escape' && !$('dialog[open]')) api.esconderPopup().catch(() => {});
});

setInterval(() => { if (!document.hidden) atualizar(); }, 1500);
// Modelos baixados ou apagados enquanto a janela está aberta
window.addEventListener('focus', carregarModelos);
