//! Aviso de versão nova do llama.cpp. Segue só a versão estável: os builds diários (b12977, b12978...)
//! saem como prerelease várias vezes por dia. A estável (v1.2.0) não traz os binários, só um
//! nightly-tag.txt com o build que corresponde a ela, e é esse número que se compara com o instalado.

use crate::servidor::{self, Nucleo};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;

const API: &str = "https://api.github.com/repos/ggml-org/llama.cpp/releases/latest";
const SITE: &str = "https://github.com/ggml-org/llama.cpp/releases";
/// De quanto em quanto tempo o app consulta o GitHub sozinho.
const INTERVALO: u64 = 7 * 24 * 3600;
/// Espera depois de abrir, para não disputar a partida do Windows.
const ESPERA_INICIAL: Duration = Duration::from_secs(30);
/// De quanto em quanto tempo vê se já passou o intervalo (e tenta de novo, se a consulta falhou).
const RONDA: Duration = Duration::from_secs(3600);

/// O que se sabe da última consulta, guardado em disco para não repetir a consulta nem o aviso a cada abertura.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Registro {
    /// Segundos desde 1970; 0 = nunca.
    conferido_em: u64,
    versao: String,
    build: u64,
    /// Último build que gerou notificação: uma por versão.
    notificado: u64,
    /// Build que o usuário dispensou no popup.
    dispensado: u64,
}

pub struct Atualizacao {
    arquivo: PathBuf,
    reg: Mutex<Registro>,
    /// Build do aviso que está no menu da bandeja agora (None sem aviso).
    no_menu: Mutex<Option<String>>,
}

impl Atualizacao {
    pub fn nova(arquivo: PathBuf) -> Self {
        let reg = std::fs::read_to_string(&arquivo).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        Self { arquivo, reg: Mutex::new(reg), no_menu: Mutex::new(None) }
    }

    fn ler(&self) -> Registro {
        self.reg.lock().unwrap().clone()
    }

    fn mudar(&self, f: impl FnOnce(&mut Registro)) {
        let mut r = self.reg.lock().unwrap();
        f(&mut r);
        if let Ok(json) = serde_json::to_string_pretty(&*r) {
            if let Some(pai) = self.arquivo.parent() {
                let _ = std::fs::create_dir_all(pai);
            }
            let _ = std::fs::write(&self.arquivo, json);
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Info {
    /// Estável mais nova (v1.2.0) e o build dela (b13368).
    pub versao: String,
    pub build: String,
    /// Build em uso, se a pasta tiver o nome de um (b12977).
    pub instalado: Option<String>,
    /// A estável é mais nova que a instalada.
    pub nova: bool,
    pub conferido_em: u64,
}

fn numero_build(nome: &str) -> Option<u64> {
    let n = nome.trim().strip_prefix('b')?;
    n.bytes().all(|c| c.is_ascii_digit()).then(|| n.parse().ok()).flatten()
}

fn montar(r: &Registro, instalado: Option<&str>) -> Info {
    let atual = instalado.and_then(numero_build);
    Info {
        versao: r.versao.clone(),
        build: if r.build > 0 { format!("b{}", r.build) } else { String::new() },
        instalado: atual.map(|n| format!("b{n}")),
        nova: atual.is_some_and(|n| r.build > n),
        conferido_em: r.conferido_em,
    }
}

/// Situação pelo que já foi consultado, sem ir à rede.
pub fn info(app: &AppHandle) -> Info {
    let instalado = servidor::achar_exe(&app.state::<Nucleo>().config().pasta_llama).ok().map(|(_, v)| v);
    montar(&app.state::<Atualizacao>().ler(), instalado.as_deref())
}

/// O aviso que o popup e a bandeja mostram: só com versão nova, não dispensada e com os avisos ligados.
pub fn aviso(app: &AppHandle) -> Option<Info> {
    if !app.state::<Nucleo>().config().avisar_versao {
        return None;
    }
    let r = app.state::<Atualizacao>().ler();
    Some(info(app)).filter(|i| i.nova && r.dispensado != r.build)
}

/// O aviso para o menu da bandeja, anotando o que o menu passa a mostrar.
pub fn aviso_menu(app: &AppHandle) -> Option<Info> {
    let a = aviso(app);
    *app.state::<Atualizacao>().no_menu.lock().unwrap() = a.as_ref().map(|i| i.build.clone());
    a
}

/// O aviso mudou sem o servidor mudar (pasta da versão nova extraída ou removida, aviso desligado):
/// refaz o menu. A vigia chama a cada rodada; custa uma leitura da pasta do llama.cpp.
pub fn conferir_menu(app: &AppHandle) {
    let agora = aviso(app).map(|i| i.build);
    if *app.state::<Atualizacao>().no_menu.lock().unwrap() != agora {
        crate::mudou(app);
    }
}

/// Versão e build da estável mais nova, se já consultada.
pub fn alvo(app: &AppHandle) -> Option<(String, u64)> {
    let r = app.state::<Atualizacao>().ler();
    (r.build > 0 && tag_valida(&r.versao)).then_some((r.versao, r.build))
}

pub fn dispensar(app: &AppHandle) {
    app.state::<Atualizacao>().mudar(|r| r.dispensado = r.build);
    crate::mudou(app);
}

/// Consulta o GitHub agora. Demora o tempo da rede: chamar fora da thread principal.
pub fn conferir(app: &AppHandle) -> Result<Info, String> {
    let (versao, build) = consultar()?;
    app.state::<Atualizacao>().mudar(|r| {
        r.conferido_em = agora();
        r.versao = versao;
        r.build = build;
    });
    crate::mudou(app);
    Ok(info(app))
}

fn consultar() -> Result<(String, u64), String> {
    let v: serde_json::Value = serde_json::from_str(&baixar(API)?).map_err(|_| "O GitHub respondeu algo inesperado.".to_string())?;
    let tag = v["tag_name"].as_str().filter(|t| tag_valida(t)).ok_or("O GitHub não informou a versão estável.")?;
    // Se um dia a estável voltar a ser o próprio build, o número já está na tag
    let build = match numero_build(tag) {
        Some(n) => n,
        None => numero_build(&baixar(&format!("{SITE}/download/{tag}/nightly-tag.txt"))?)
            .ok_or_else(|| format!("A versão {tag} não informa o build."))?,
    };
    Ok((tag.to_string(), build))
}

/// A tag entra em URL que o app abre: só letras, números, ponto e hífen.
fn tag_valida(t: &str) -> bool {
    (1..=40).contains(&t.len()) && t.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'.' || c == b'-')
}

/// Cliente HTTP do app, só https, com o TLS do Windows (Schannel). Antes era o curl.exe do Windows,
/// mas um app que chama o curl.exe para baixar executáveis foi acusado pelo Windows Defender como
/// trojan (detecção por comportamento, 20/12/2026).
pub(crate) fn agente() -> ureq::Agent {
    use ureq::tls::{TlsConfig, TlsProvider};
    ureq::Agent::config_builder()
        .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).build())
        .https_only(true)
        .user_agent("llm-tray")
        .timeout_connect(Some(Duration::from_secs(15)))
        // Conexão presa sem receber nada: desiste e o download retoma de onde parou
        .timeout_per_read(Some(Duration::from_secs(60)))
        .build()
        .into()
}

pub(crate) fn erro_http(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(_) => "O GitHub recusou a consulta. Tente mais tarde.".into(),
        _ => "Sem conexão com o GitHub.".into(),
    }
}

/// GET de texto (a API do GitHub e o nightly-tag.txt).
pub(crate) fn baixar(url: &str) -> Result<String, String> {
    let mut r = agente().get(url).config().timeout_global(Some(Duration::from_secs(20))).build().call().map_err(erro_http)?;
    r.body_mut().read_to_string().map_err(erro_http)
}

/// Abre no navegador as novidades da estável ou a página do build, onde ficam os arquivos para baixar.
pub fn abrir(app: &AppHandle, baixar: bool) {
    let r = app.state::<Atualizacao>().ler();
    if r.build == 0 || !tag_valida(&r.versao) {
        return;
    }
    let tag = if baixar { format!("b{}", r.build) } else { r.versao };
    crate::abrir_url(&format!("{SITE}/tag/{tag}"));
}

fn agora() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Passou o intervalo? Relógio que voltou no tempo conta como passado, para não ficar sem conferir.
fn venceu(conferido_em: u64, agora: u64) -> bool {
    conferido_em > agora || agora - conferido_em >= INTERVALO
}

pub fn iniciar(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(ESPERA_INICIAL);
        let pasta = app.state::<Nucleo>().config().pasta_llama;
        if !pasta.is_empty() {
            crate::instalar::limpar_restos(Path::new(&pasta));
        }
        loop {
            ronda(&app);
            std::thread::sleep(RONDA);
        }
    });
}

fn ronda(app: &AppHandle) {
    let cfg = app.state::<Nucleo>().config();
    if !cfg.avisar_versao || cfg.pasta_llama.is_empty() {
        return;
    }
    if venceu(app.state::<Atualizacao>().ler().conferido_em, agora()) && conferir(app).is_err() {
        return;
    }
    let Some(i) = aviso(app) else { return };
    let at = app.state::<Atualizacao>();
    let r = at.ler();
    if r.notificado == r.build {
        return;
    }
    at.mudar(|r| r.notificado = r.build);
    let texto = format!(
        "Saiu a {} ({}). Você usa a {}. Clique no ícone do LLM Tray na bandeja para ver.",
        i.versao,
        i.build,
        i.instalado.unwrap_or_default()
    );
    let _ = app.notification().builder().title("Versão nova do llama.cpp").body(texto).show();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn so_avisa_de_build_mais_novo() {
        let r = Registro { versao: "v1.2.0".into(), build: 13368, ..Registro::default() };
        assert!(montar(&r, Some("b12977")).nova);
        assert!(!montar(&r, Some("b13368")).nova);
        // Quem usa um build diário à frente da estável não é avisado para voltar
        assert!(!montar(&r, Some("b13550")).nova);
        // Pasta sem nome de build: não dá para comparar
        assert!(!montar(&r, Some("llama")).nova);
        assert!(!montar(&Registro::default(), Some("b12977")).nova);
    }

    #[test]
    fn le_o_build_do_nightly_tag() {
        assert_eq!(numero_build("b13368\n"), Some(13368));
        assert_eq!(numero_build("v1.2.0"), None);
        assert_eq!(numero_build("b"), None);
        assert_eq!(numero_build("b12x"), None);
    }

    #[test]
    fn tag_com_caractere_de_url_e_recusada() {
        assert!(tag_valida("v1.2.0"));
        assert!(tag_valida("v1.3.0-rc1"));
        assert!(!tag_valida("v1/../../x"));
        assert!(!tag_valida("v1?x=1"));
        assert!(!tag_valida(""));
    }

    #[test]
    fn confere_de_novo_depois_do_intervalo() {
        assert!(venceu(0, 1_800_000_000));
        assert!(!venceu(1_800_000_000, 1_800_000_000 + INTERVALO - 1));
        assert!(venceu(1_800_000_000, 1_800_000_000 + INTERVALO));
        assert!(venceu(1_800_000_100, 1_800_000_000));
    }
}
