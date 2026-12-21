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
mod vigia;

use config::{Config, Perfil};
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
    /// Pasta do llama.cpp válida e versão encontrada.
    versao_llama: Option<String>,
    erro_llama: Option<String>,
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
}

#[tauri::command]
async fn status(app: AppHandle) -> Result<Status, String> {
    let n = app.state::<Nucleo>();
    let cfg = n.config();
    let estado = n.estado();
    let (versao_llama, erro_llama) = match servidor::achar_exe(&cfg.pasta_llama) {
        Ok((_, v)) => (Some(v), None),
        Err(e) => (None, Some(e)),
    };
    let m = servidor::margem(&n, &cfg, 0);
    Ok(Status {
        ram_servidor: servidor::ram_servidor(&estado),
        estado,
        ram: memoria::ram(),
        vram: n.vram(),
        maiores: n.maiores(),
        versao_llama,
        erro_llama,
        cabe_gib: m.cabe_gib,
        porta: cfg.porta,
        aviso_gib: cfg.aviso_gib,
        critico_gib: cfg.critico_gib,
        atualizacao: atualizacao::aviso(&app),
        instalacao: instalar::progresso(&app),
        download: modelos::progresso(&app),
        perfil: cfg.perfil,
        limite_raciocinio: cfg.orcamento_raciocinio,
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
    modelos::iniciar(&app, repo, nome)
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
    let cfg = cfg.normalizar();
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
    let exe = servidor::achar_exe(&app.state::<Nucleo>().config().pasta_llama).ok();
    RedeInfo { enderecos: rede::enderecos(), firewall: exe.map(|(e, _)| rede::firewall(&e)) }
}

#[tauri::command]
fn liberar_firewall(app: AppHandle) -> Result<(), String> {
    let cfg = app.state::<Nucleo>().config();
    let (exe, _) = servidor::achar_exe(&cfg.pasta_llama)?;
    rede::liberar_firewall(cfg.porta, &exe);
    Ok(())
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
