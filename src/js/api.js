// Chamadas ao Rust. Fora do Tauri (página aberta no navegador), cada chamada falha sem quebrar a interface.

const core = window.__TAURI__?.core;
const call = (cmd, args) => (core ? core.invoke(cmd, args) : Promise.reject(new Error('fora do Tauri')));

export const api = {
  setTheme: (theme) => call('set_window_theme', { theme }),
  setTitleBar: (caption, text, border) => call('set_title_bar_colors', { caption, text, border }),
  ajustarPopup: (altura) => call('ajustar_popup', { altura }),
  esconderPopup: () => call('esconder_popup'),

  status: () => call('status'),
  modelos: () => call('modelos'),
  configLer: () => call('config_ler'),
  configSalvar: (cfg) => call('config_salvar', { cfg }),
  ligar: (modelo) => call('ligar', { modelo }),
  desligar: () => call('desligar'),
  limparErro: () => call('limpar_erro'),
  chat: () => call('chat'),
  abrirLog: () => call('abrir_log'),
  escolherPasta: (titulo, atual) => call('escolher_pasta', { titulo, atual }),
  autostartLer: () => call('autostart_ler'),
  autostartDefinir: (ligado) => call('autostart_definir', { ligado }),
  redeInfo: () => call('rede_info'),
  liberarFirewall: () => call('liberar_firewall'),
  versaoInfo: () => call('versao_info'),
  versaoConferir: () => call('versao_conferir'),
  versaoDispensar: () => call('versao_dispensar'),
  versaoAbrir: (baixar) => call('versao_abrir', { baixar }),
  versaoInstalar: () => call('versao_instalar'),
  vcBaixar: () => call('vc_baixar'),
  llamaInstalar: (pasta) => call('llama_instalar', { pasta }),
  versaoCancelar: () => call('versao_cancelar'),
  versaoFechar: () => call('versao_fechar'),
  hfBuscar: (termo) => call('hf_buscar', { termo }),
  hfArquivos: (repo) => call('hf_arquivos', { repo }),
  modeloBaixar: (repo, nome) => call('modelo_baixar', { repo, nome }),
  modeloCancelar: () => call('modelo_cancelar'),
  modeloFechar: () => call('modelo_fechar'),
  modeloApagar: (caminho) => call('modelo_apagar', { caminho }),
  abrirPastaModelos: () => call('abrir_pasta_modelos'),
  velocidadeLer: () => call('velocidade_ler'),
  velocidadeLimpar: () => call('velocidade_limpar'),
  perfilDefinir: (perfil) => call('perfil_definir', { perfil }),
  religar: () => call('religar'),
  versoesLlama: () => call('versoes_llama'),
  versaoFixar: (versao) => call('versao_fixar', { versao }),
  modeloOpcoes: (caminho, opcoes) => call('modelo_opcoes', { caminho, opcoes }),
  visaoBaixar: (caminho) => call('visao_baixar', { caminho }),

  // Avisos do Rust quando o estado do servidor muda
  aoMudar: (fn) => window.__TAURI__?.event?.listen('estado', fn),
};
