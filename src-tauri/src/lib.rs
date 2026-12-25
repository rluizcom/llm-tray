mod atualizacao;
mod autostart;
mod bandeja;
mod config;
mod instalar;
mod janela;
mod memoria;
mod modelos;
mod rede;
mod servidor;
mod velocidade;
mod vigia;

use config::{Config, OpcoesModelo, Perfil};
use memoria::{Processo, Ram, Vram};
use serde::Serialize;
use servidor::{Estado, Modelo, Nucleo};
use tauri::{AppHandle, Emitter, Manager, RunEvent};
use tauri_plugin_dialog::{DialogExt, MessageDialogKind};

/// Argumento do "abrir com o Windows": abre só na bandeja.
pub const ARG_AUTOSTART: &str = "--autostart";

/// Comandos de linha, para atalhos e scripts (valem também com o app já aberto):
///   --ligar [arquivo.gguf]   liga o modelo dado ou o padrão
///   --chat                   abre o chat (com --ligar, quando o servidor ficar pronto)
///   --desligar               desliga o servidor
/// Devolve se havia algum comando: nesse caso a janela não abre.
fn comandos(app: &AppHandle, args: &[String]) -> bool {
    let tem = |a: &str| args.iter().any(|x| x == a);
    let chat = tem("--chat");
    if tem("--desligar") {
        servidor::desligar(app);
        return true;
    }
    if let Some(i) = args.iter().position(|a| a == "--ligar") {
        let modelo = args.get(i + 1).filter(|a| !a.starts_with("--")).cloned();
        servidor::ligar(app, modelo, chat);
        return true;
    }
    if chat {
        abrir_chat(app);
        return true;
    }
    false
}

/// Algo mudou no estado do servidor: avisa a janela e refaz a bandeja.
pub fn mudou(app: &AppHandle) {
    // VRAM e processos mudam junto com o servidor: sem isso, a janela mostraria os números de antes por até 5 s
    app.state::<Nucleo>().limpar_cache();
    let _ = app.emit("estado", ());
    let a = app.clone();
    let _ = app.run_on_main_thread(move || bandeja::atualizar(&a));
}

/// Caixa de mensagem sem bloquear quem chamou.
pub fn avisar(app: &AppHandle, texto: &str, atencao: bool) {
    let tipo = if atencao { MessageDialogKind::Warning } else { MessageDialogKind::Info };
    let mut d = app.dialog().message(texto).title("LLM Tray").kind(tipo);
    // Preso ao popup aberto, que fica sempre por cima: senão o aviso abriria atrás dele
    if let Some(w) = janela::aberto(app) {
        d = d.parent(&w);
    }
    d.show(|_| {});
}

pub fn abrir_url(alvo: &str) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let largo = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (verbo, alvo) = (largo("open"), largo(alvo));
    unsafe {
        ShellExecuteW(std::ptr::null_mut(), verbo.as_ptr(), alvo.as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL);
    }
}

pub fn abrir_chat(app: &AppHandle) {
    let porta = app.state::<Nucleo>().config().porta;
    abrir_url(&format!("http://127.0.0.1:{porta}"));
}

/// Sai do app. O servidor ligado pelo app sai junto (o servidor adotado fica, porque não é do app).
pub fn sair(app: &AppHandle) {
    let e = app.state::<Nucleo>().estado();
    if e.pid.is_some() && !e.adotado {
        servidor::desligar(app);
    }
    app.exit(0);
}

// ---------- Comandos da janela ----------

#[derive(Serialize)]
struct Status {
    estado: Estado,
    ram: Ram,
    vram: Option<Vram>,
    ram_servidor: Option<u64>,
    maiores: Vec<Processo>,
    /// Pasta do llama.cpp válida e a versão que o app usa para ligar (a fixada ou a mais nova).
    versao_llama: Option<String>,
    versao_fixada: bool,
    /// Versão do servidor ligado (a pasta do executável), para saber se a escolhida só entra ao religar.
    versao_servidor: Option<String>,
    erro_llama: Option<String>,
    /// Não há llama.cpp nenhum e dá para o app instalar: sem pasta escolhida, ou com ela vazia de versões.
    instalar_llama: bool,
    /// Falta o runtime do Visual C++, sem o qual o llama.cpp instalado pelo app não abre.
    falta_vc: bool,
    /// RAM livre + VRAM livre - margem: o que dá para carregar agora com folga.
    cabe_gib: f64,
    porta: u16,
    aviso_gib: f64,
    critico_gib: f64,
    /// Versão nova do llama.cpp para avisar, se houver.
    atualizacao: Option<atualizacao::Info>,
    /// Andamento da instalação da versão nova.
    instalacao: instalar::Progresso,
    /// Andamento do download de modelo.
    download: modelos::Progresso,
    /// Perfil de raciocínio escolhido (o do servidor ligado está em estado.perfil) e o limite do Equilibrado.
    perfil: Perfil,
    limite_raciocinio: i32,
    /// O que mudou desde que o servidor ligou e só vale ao religar (perfil, contexto, visão, versão).
    religar: Vec<String>,
}

fn milhar(n: u32) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// Diferenças entre o servidor ligado e o que vale agora para o modelo dele.
fn motivos_religar(cfg: &Config, e: &Estado, versao: Option<&str>, versao_servidor: Option<&str>) -> Vec<String> {
    let mut m = Vec::new();
    if e.fase != servidor::Fase::Ligado || e.adotado {
        return m;
    }
    if let Some(modelo) = e.modelo.as_deref() {
        let ef = cfg.efetivo(modelo);
        if let Some(p) = e.perfil.filter(|p| *p != ef.perfil) {
            m.push(format!("no perfil {} (o {} entra ao religar)", p.nome(), ef.perfil.nome()));
        }
        if let Some(c) = e.contexto.filter(|c| *c != ef.contexto) {
            m.push(format!("com contexto de {} (o de {} entra ao religar)", milhar(c), milhar(ef.contexto)));
        }
        let visao_agora = ef.visao && servidor::mmproj_de(std::path::Path::new(modelo)).is_some();
        if let Some(v) = e.visao.filter(|v| *v != visao_agora) {
            m.push(if v { "com a visão (ela sai ao religar)".into() } else { "sem a visão (ela entra ao religar)".into() });
        }
    }
    if let (Some(s), Some(v)) = (versao_servidor, versao) {
        if s != v {
            m.push(format!("na {s} do llama.cpp (a {v} entra ao religar)"));
        }
    }
    m
}

#[tauri::command]
async fn status(app: AppHandle) -> Result<Status, String> {
    let n = app.state::<Nucleo>();
    let cfg = n.config();
    let estado = n.estado();
    let (versao_llama, versao_fixada, erro_llama) = match servidor::exe_em_uso(&cfg) {
        Ok((_, v, fixa)) => (Some(v), fixa, None),
        Err(e) => (None, false, Some(e)),
    };
    let instalar_llama = erro_llama.is_some() && (cfg.pasta_llama.is_empty() || std::path::Path::new(&cfg.pasta_llama).is_dir());
    let versao_servidor = estado
        .pid
        .and_then(memoria::caminho)
        .and_then(|c| std::path::Path::new(&c).parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().to_string()));
    let m = servidor::margem(&n, &cfg, 0, cfg.contexto);
    let religar = motivos_religar(&cfg, &estado, versao_llama.as_deref(), versao_servidor.as_deref());
    Ok(Status {
        ram_servidor: servidor::ram_servidor(&estado),
        estado,
        ram: memoria::ram(),
        vram: n.vram(),
        maiores: n.maiores(),
        versao_llama,
        versao_fixada,
        versao_servidor,
        erro_llama,
        instalar_llama,
        falta_vc: instalar_llama && instalar::falta_vc(),
        cabe_gib: m.cabe_gib,
        porta: cfg.porta,
        aviso_gib: cfg.aviso_gib,
        critico_gib: cfg.critico_gib,
        atualizacao: atualizacao::aviso(&app),
        instalacao: instalar::progresso(&app),
        download: modelos::progresso(&app),
        perfil: cfg.perfil,
        limite_raciocinio: cfg.orcamento_raciocinio,
        religar,
    })
}

#[tauri::command]
async fn modelos(app: AppHandle) -> Vec<Modelo> {
    servidor::listar_modelos(&app.state::<Nucleo>().config())
}

#[tauri::command]
async fn hf_buscar(termo: String) -> Result<Vec<modelos::Repo>, String> {
    modelos::buscar(&termo)
}

#[tauri::command]
async fn hf_arquivos(app: AppHandle, repo: String) -> Result<Vec<modelos::Arquivo>, String> {
    modelos::arquivos(&app, &repo)
}

#[tauri::command]
fn modelo_baixar(app: AppHandle, repo: String, nome: String) -> Result<(), String> {
    modelos::iniciar(&app, modelos::Alvo::Modelo { repo, nome })
}

/// Baixa o arquivo de visão do modelo (procura no repositório dele e no vizinho sem o "i1").
#[tauri::command]
fn visao_baixar(app: AppHandle, caminho: String) -> Result<(), String> {
    modelos::iniciar(&app, modelos::Alvo::Visao { caminho })
}

/// Grava as opções próprias do modelo (contexto, raciocínio, visão).
#[tauri::command]
fn modelo_opcoes(app: AppHandle, caminho: String, opcoes: OpcoesModelo) -> Result<(), String> {
    let n = app.state::<Nucleo>();
    let mut cfg = n.config();
    cfg.definir_opcoes(&caminho, opcoes);
    cfg.salvar(&n.cfg_arquivo)?;
    *n.cfg.lock().unwrap() = cfg;
    mudou(&app);
    Ok(())
}

#[tauri::command]
fn modelo_cancelar(app: AppHandle) {
    modelos::cancelar(&app);
}

/// Fecha o aviso de concluído ou de erro do download.
#[tauri::command]
fn modelo_fechar(app: AppHandle) {
    modelos::fechar(&app);
}

#[tauri::command]
fn modelo_apagar(app: AppHandle, caminho: String) -> Result<String, String> {
    modelos::apagar(&app, &caminho)
}

#[tauri::command]
fn abrir_pasta_modelos(app: AppHandle) {
    if let Some(p) = app.state::<Nucleo>().config().modelos().filter(|p| p.is_dir()) {
        abrir_url(&p.to_string_lossy());
    }
}

/// Grava o perfil de raciocínio escolhido. Com o servidor ligado em outro perfil, a troca só vale
/// ao religar: quem chama decide se religa agora.
pub fn definir_perfil(app: &AppHandle, perfil: Perfil) -> Result<(), String> {
    let n = app.state::<Nucleo>();
    let mut cfg = n.config();
    cfg.perfil = perfil;
    cfg.salvar(&n.cfg_arquivo)?;
    *n.cfg.lock().unwrap() = cfg;
    mudou(app);
    Ok(())
}

#[tauri::command]
fn perfil_definir(app: AppHandle, perfil: Perfil) -> Result<(), String> {
    definir_perfil(&app, perfil)
}

/// Desliga e liga de novo com o mesmo modelo (para o perfil novo valer).
#[tauri::command]
fn religar(app: AppHandle) {
    servidor::religar(&app);
}

#[tauri::command]
fn config_ler(app: AppHandle) -> Config {
    app.state::<Nucleo>().config()
}

#[tauri::command]
fn config_salvar(app: AppHandle, cfg: Config) -> Result<Config, String> {
    let n = app.state::<Nucleo>();
    let mut cfg = cfg.normalizar();
    // Perfil e versão fixada têm comando próprio e podem ter mudado com o diálogo aberto (pela bandeja)
    let atual = n.config();
    cfg.perfil = atual.perfil;
    cfg.versao_fixa = atual.versao_fixa;
    cfg.modelos_opcoes = atual.modelos_opcoes;
    cfg.salvar(&n.cfg_arquivo)?;
    *n.cfg.lock().unwrap() = cfg.clone();
    mudou(&app);
    Ok(cfg)
}

#[derive(Serialize)]
struct RedeInfo {
    enderecos: Vec<rede::Endereco>,
    /// None sem o llama-server.exe (pasta não configurada).
    firewall: Option<rede::Firewall>,
}

/// Endereços para outro aparelho e a situação do firewall (lento: roda fora da thread principal).
#[tauri::command]
async fn rede_info(app: AppHandle) -> RedeInfo {
    let exe = servidor::exe_em_uso(&app.state::<Nucleo>().config()).ok();
    RedeInfo { enderecos: rede::enderecos(), firewall: exe.map(|(e, _, _)| rede::firewall(&e)) }
}

#[tauri::command]
fn liberar_firewall(app: AppHandle) -> Result<(), String> {
    let cfg = app.state::<Nucleo>().config();
    let (exe, _, _) = servidor::exe_em_uso(&cfg)?;
    rede::liberar_firewall(cfg.porta, &exe);
    Ok(())
}

#[derive(Serialize)]
struct Versoes {
    /// A que o app usa para ligar, se ela está fixada e as outras da pasta (da mais nova para a mais velha).
    em_uso: Option<String>,
    fixada: bool,
    mais_nova: Option<String>,
    todas: Vec<String>,
}

fn versoes_info(cfg: &Config) -> Versoes {
    let todas: Vec<String> = if cfg.pasta_llama.is_empty() {
        Vec::new()
    } else {
        servidor::versoes_llama(std::path::Path::new(&cfg.pasta_llama)).into_iter().map(|(n, _)| format!("b{n}")).collect()
    };
    let (em_uso, fixada) = servidor::exe_em_uso(cfg).map(|(_, v, f)| (Some(v), f)).unwrap_or((None, false));
    Versoes { em_uso, fixada, mais_nova: todas.first().cloned(), todas }
}

#[tauri::command]
fn versoes_llama(app: AppHandle) -> Versoes {
    versoes_info(&app.state::<Nucleo>().config())
}

/// Fixa uma versão do llama.cpp (voltar à anterior) ou, com None, volta a usar a mais nova. Com o acesso
/// pela rede ligado, a versão escolhida precisa da regra do firewall dela (o Windows pede permissão).
#[tauri::command]
async fn versao_fixar(app: AppHandle, versao: Option<String>) -> Result<Versoes, String> {
    let n = app.state::<Nucleo>();
    let mut cfg = n.config();
    let todas = versoes_info(&cfg).todas;
    let versao = versao.filter(|v| todas.first() != Some(v));
    if let Some(v) = &versao {
        if !todas.contains(v) {
            return Err(format!("A {v} não está mais na pasta do llama.cpp."));
        }
    }
    cfg.versao_fixa = versao.unwrap_or_default();
    cfg.salvar(&n.cfg_arquivo)?;
    *n.cfg.lock().unwrap() = cfg.clone();
    if cfg.acesso_rede {
        if let Ok((exe, _, _)) = servidor::exe_em_uso(&cfg) {
            let fw = rede::firewall(&exe);
            if !fw.regra || fw.bloqueado {
                rede::liberar_firewall(cfg.porta, &exe);
            }
        }
    }
    mudou(&app);
    Ok(versoes_info(&cfg))
}

#[tauri::command]
fn versao_info(app: AppHandle) -> atualizacao::Info {
    atualizacao::info(&app)
}

#[tauri::command]
async fn versao_conferir(app: AppHandle) -> Result<atualizacao::Info, String> {
    atualizacao::conferir(&app)
}

#[tauri::command]
fn versao_dispensar(app: AppHandle) {
    atualizacao::dispensar(&app);
}

/// Novidades da versão estável ou, com `baixar`, a página com os arquivos do build.
#[tauri::command]
fn versao_abrir(app: AppHandle, baixar: bool) {
    atualizacao::abrir(&app, baixar);
}

#[tauri::command]
fn versao_instalar(app: AppHandle) -> Result<(), String> {
    instalar::iniciar(&app)
}

/// Primeira instalação do llama.cpp. `pasta`: a que a pessoa escolheu no seletor; sem ela, a da configuração.
/// Se já houver um llama.cpp na escolhida, só passa a usar.
#[tauri::command]
fn llama_instalar(app: AppHandle, pasta: Option<String>) -> Result<(), String> {
    if let Some(p) = pasta {
        let destino = instalar::pasta_nova(std::path::Path::new(&p));
        std::fs::create_dir_all(&destino).map_err(|e| format!("Não foi possível criar a pasta {}: {e}", destino.display()))?;
        let n = app.state::<Nucleo>();
        let mut cfg = n.config();
        cfg.pasta_llama = destino.to_string_lossy().into_owned();
        cfg.salvar(&n.cfg_arquivo)?;
        *n.cfg.lock().unwrap() = cfg.clone();
        mudou(&app);
        if servidor::achar_exe(&cfg.pasta_llama).is_ok() {
            return Ok(());
        }
    }
    instalar::iniciar(&app)
}

/// Abre no navegador o download do runtime do Visual C++, no site da Microsoft.
#[tauri::command]
fn vc_baixar() {
    abrir_url(instalar::URL_VC);
}

#[tauri::command]
fn versao_cancelar(app: AppHandle) {
    instalar::cancelar(&app);
}

/// Fecha o aviso de concluído ou de erro da instalação.
#[tauri::command]
fn versao_fechar(app: AppHandle) {
    instalar::fechar(&app);
}

#[tauri::command]
fn ligar(app: AppHandle, modelo: Option<String>) {
    servidor::ligar(&app, modelo, false);
}

#[tauri::command]
fn desligar(app: AppHandle) {
    servidor::desligar(&app);
}

#[tauri::command]
fn limpar_erro(app: AppHandle) {
    servidor::limpar_erro(&app);
}

#[tauri::command]
fn chat(app: AppHandle) {
    abrir_chat(&app);
}

#[tauri::command]
fn abrir_log(app: AppHandle) {
    let log = app.state::<Nucleo>().log.clone();
    if log.is_file() {
        abrir_url(&log.to_string_lossy());
    } else if let Some(pasta) = log.parent() {
        abrir_url(&pasta.to_string_lossy());
    }
}

/// Médias por modelo e versão do llama.cpp, do histórico de respostas.
#[tauri::command]
async fn velocidade_ler(app: AppHandle) -> Vec<velocidade::PorModelo> {
    let respostas = app.state::<velocidade::Historico>().ler();
    velocidade::resumir(&respostas, &servidor::listar_modelos(&app.state::<Nucleo>().config()))
}

#[tauri::command]
async fn velocidade_limpar(app: AppHandle) -> Result<(), String> {
    app.state::<velocidade::Historico>().limpar()
}

#[tauri::command]
async fn escolher_pasta(window: tauri::WebviewWindow, titulo: String, atual: Option<String>) -> Option<String> {
    // Com a janela como dona, o seletor abre sobre o app, e não no canto da tela
    let mut d = window.dialog().file().set_title(titulo).set_parent(&window);
    if let Some(a) = atual.filter(|a| std::path::Path::new(a).is_dir()) {
        d = d.set_directory(a);
    }
    d.blocking_pick_folder().and_then(|p| p.into_path().ok()).map(|p| p.to_string_lossy().to_string())
}

#[tauri::command]
fn autostart_ler() -> bool {
    autostart::ligado()
}

#[tauri::command]
fn autostart_definir(ligado: bool) -> Result<bool, String> {
    autostart::definir(ligado)?;
    Ok(autostart::ligado())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app = tauri::Builder::default()
        // Primeiro plugin: uma segunda abertura só traz a janela da instância que já roda
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if !comandos(app, &args) {
                janela::abrir(app);
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let caminhos = app.path();
            let cfg_arquivo = caminhos.app_config_dir()?.join("config.json");
            let log = caminhos.app_log_dir()?.join("llama-server.log");
            app.manage(atualizacao::Atualizacao::nova(cfg_arquivo.with_file_name("atualizacao.json")));
            app.manage(velocidade::Historico::novo(cfg_arquivo.with_file_name("velocidade.jsonl")));
            app.manage(Nucleo::novo(cfg_arquivo, log));
            app.manage(janela::Popup::default());
            app.manage(instalar::Instalacao::default());
            app.manage(modelos::Downloads::default());

            let h = app.handle();
            autostart::corrigir_caminho();
            bandeja::criar(h)?;
            vigia::iniciar(h);
            atualizacao::iniciar(h);
            let h2 = h.clone();
            std::thread::spawn(move || modelos::limpar_restos(&h2));

            // Aberto à mão, ou sem configuração: mostra a janela. Pelo "abrir com o Windows" ou com um
            // comando de linha: só a bandeja.
            let configurado = !h.state::<Nucleo>().config().pasta_llama.is_empty();
            let args: Vec<String> = std::env::args().collect();
            let pelo_windows = args.iter().any(|a| a == ARG_AUTOSTART);
            let comando = configurado && comandos(h, &args);
            if !configurado || !(pelo_windows || comando) {
                janela::abrir(h);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            janela::set_window_theme,
            janela::set_title_bar_colors,
            janela::ajustar_popup,
            janela::esconder_popup,
            status,
            modelos,
            config_ler,
            config_salvar,
            ligar,
            desligar,
            limpar_erro,
            chat,
            abrir_log,
            escolher_pasta,
            autostart_ler,
            autostart_definir,
            rede_info,
            liberar_firewall,
            versao_info,
            versao_conferir,
            versao_dispensar,
            versao_abrir,
            versao_instalar,
            llama_instalar,
            vc_baixar,
            versao_cancelar,
            versao_fechar,
            hf_buscar,
            hf_arquivos,
            modelo_baixar,
            modelo_cancelar,
            modelo_fechar,
            modelo_apagar,
            abrir_pasta_modelos,
            perfil_definir,
            religar,
            versoes_llama,
            versao_fixar,
            visao_baixar,
            modelo_opcoes,
            velocidade_ler,
            velocidade_limpar,
        ])
        // Popup de bandeja: clicar fora esconde
        .on_window_event(|w, ev| {
            if w.label() == janela::LABEL {
                if let tauri::WindowEvent::Focused(false) = ev {
                    janela::perdeu_foco(w);
                }
            }
        })
        .build(tauri::generate_context!())
        .expect("erro ao iniciar o app");

    app.run(|_app, ev| {
        // Fechar a janela não fecha o app: ele continua na bandeja. Só o "Sair" (exit com código) fecha.
        if let RunEvent::ExitRequested { code: None, api, .. } = ev {
            api.prevent_exit();
        }
    });
}
