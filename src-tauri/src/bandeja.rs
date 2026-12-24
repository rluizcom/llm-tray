//! Ícone na bandeja: o estado no ícone e na dica, e o menu (ligar, desligar, abrir o chat, modelos).
//! O menu é refeito a cada mudança de estado, para mostrar só o que dá para fazer naquele momento.

use crate::config::Perfil;
use crate::servidor::{self, Fase, Nucleo};
use std::path::Path;
use tauri::image::Image;
use tauri::menu::{CheckMenuItem, Menu, MenuItem, PredefinedMenuItem, Submenu};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, Wry};

pub const ID: &str = "bandeja";
const PREFIXO_MODELO: &str = "modelo:";
const PREFIXO_PERFIL: &str = "perfil:";
const PERFIS: [(Perfil, &str); 3] = [(Perfil::Rapido, "rapido"), (Perfil::Equilibrado, "equilibrado"), (Perfil::Pensar, "pensar")];

fn icone(fase: Fase, alerta: bool) -> Image<'static> {
    let bytes: &[u8] = match (fase, alerta) {
        (_, true) | (Fase::Erro, _) => include_bytes!("../icons/tray/alerta.png"),
        (Fase::Ligado, _) => include_bytes!("../icons/tray/ligado.png"),
        (Fase::Ligando, _) => include_bytes!("../icons/tray/ligando.png"),
        (Fase::Desligado, _) => include_bytes!("../icons/tray/desligado.png"),
    };
    Image::from_bytes(bytes).expect("ícone da bandeja embutido")
}

pub fn criar(app: &AppHandle) -> tauri::Result<()> {
    let menu = montar_menu(app)?;
    TrayIconBuilder::with_id(ID)
        .icon(icone(Fase::Desligado, false))
        .tooltip("LLM Tray: desligado")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, ev| acao(app, ev.id().as_ref()))
        .on_tray_icon_event(|tray, ev| {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev {
                crate::janela::alternar(tray.app_handle());
            }
        })
        .build(app)?;
    atualizar(app);
    Ok(())
}

fn acao(app: &AppHandle, id: &str) {
    match id {
        "ligar" => servidor::ligar(app, None, false),
        "desligar" => servidor::desligar(app),
        "chat" => crate::abrir_chat(app),
        // A versão nova é mostrada no popup, com os botões
        "janela" | "versao" => crate::janela::abrir(app),
        "sair" => crate::sair(app),
        outro => {
            if let Some(caminho) = outro.strip_prefix(PREFIXO_MODELO) {
                servidor::ligar(app, Some(caminho.to_string()), false);
            } else if let Some((perfil, _)) = outro.strip_prefix(PREFIXO_PERFIL).and_then(|id| PERFIS.iter().find(|p| p.1 == id)) {
                trocar_perfil(app, *perfil);
            }
        }
    }
}

/// Grava o perfil e, com o servidor ligado em outro, pergunta se religa agora.
fn trocar_perfil(app: &AppHandle, perfil: Perfil) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
    if crate::definir_perfil(app, perfil).is_err() {
        return;
    }
    let e = app.state::<Nucleo>().estado();
    if e.fase != Fase::Ligado || e.perfil == Some(perfil) {
        return;
    }
    let texto = format!(
        "O servidor está ligado com outro perfil de raciocínio. Religar agora com o {}? Ele fica fora do ar por uns 20 segundos.",
        perfil.nome()
    );
    let mut d = app
        .dialog()
        .message(texto)
        .title("LLM Tray")
        .kind(MessageDialogKind::Info)
        .buttons(MessageDialogButtons::OkCancelCustom("Religar agora".into(), "Depois".into()));
    if let Some(w) = crate::janela::aberto(app) {
        d = d.parent(&w);
    }
    let a = app.clone();
    d.show(move |sim| {
        if sim {
            servidor::religar(&a);
        }
    });
}

/// Ícone, dica e menu de acordo com o estado. Chamar na thread principal.
pub fn atualizar(app: &AppHandle) {
    let Some(tray) = app.tray_by_id(ID) else { return };
    let e = app.state::<Nucleo>().estado();
    let _ = tray.set_icon(Some(icone(e.fase, e.avisou)));
    let _ = tray.set_tooltip(Some(dica(&e)));
    if let Ok(menu) = montar_menu(app) {
        let _ = tray.set_menu(Some(menu));
    }
}

fn nome_curto(caminho: &str) -> String {
    let nome = Path::new(caminho).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    encurtar(&nome, 48)
}

/// Corta no meio: o começo diz o modelo e o fim diz a quantização (IQ3_M, Q4_K...), que é o que diferencia.
fn encurtar(nome: &str, max: usize) -> String {
    let letras: Vec<char> = nome.chars().collect();
    if letras.len() <= max {
        return nome.to_string();
    }
    let fim = max / 3;
    let inicio = max - fim - 1;
    format!("{}…{}", letras[..inicio].iter().collect::<String>(), letras[letras.len() - fim..].iter().collect::<String>())
}

#[cfg(test)]
mod tests {
    #[test]
    fn encurta_no_meio_mantendo_a_quantizacao() {
        let n = "Huihui-gemma-4-26B-A4B-it-qat-q4_0-unquantized-abliterated.i1-IQ3_M";
        let c = super::encurtar(n, 48);
        assert_eq!(c.chars().count(), 48);
        assert!(c.starts_with("Huihui-gemma-4-26B"));
        assert!(c.ends_with("i1-IQ3_M"));
        assert_eq!(super::encurtar("curto", 48), "curto");
    }
}

/// Linha de estado, usada na dica e no topo do menu.
fn resumo(e: &servidor::Estado) -> String {
    match e.fase {
        Fase::Desligado => "Desligado".into(),
        Fase::Ligando => "Ligando…".into(),
        Fase::Erro => "Erro ao ligar".into(),
        Fase::Ligado => {
            let vel = e.tok_s.map(|v| format!(" · {} tok/s", crate::memoria::num(v))).unwrap_or_default();
            let fora = if e.adotado { " por fora" } else { "" };
            let perfil = e.perfil.map(|p| format!(" · {}", p.nome())).unwrap_or_default();
            format!("Ligado{fora}{vel}{perfil}")
        }
    }
}

fn dica(e: &servidor::Estado) -> String {
    let mut t = format!("LLM Tray: {}", resumo(e).to_lowercase());
    if let Some(m) = e.modelo.as_deref().filter(|_| e.fase != Fase::Desligado) {
        t.push('\n');
        t.push_str(&nome_curto(m));
    }
    if e.avisou {
        t.push_str("\nPouca RAM disponível");
    }
    // A dica da bandeja do Windows corta em 127 caracteres
    t.chars().take(127).collect()
}

fn montar_menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let n = app.state::<Nucleo>();
    let cfg = n.config();
    let e = n.estado();
    let parado = matches!(e.fase, Fase::Desligado | Fase::Erro);
    let ligado = e.fase == Fase::Ligado;

    let estado = MenuItem::with_id(app, "estado", resumo(&e), false, None::<&str>)?;
    let rotulo_ligar = if cfg.modelo_padrao.is_empty() {
        "Ligar (escolha o modelo padrão)".to_string()
    } else {
        format!("Ligar {}", nome_curto(&cfg.modelo_padrao))
    };
    let ligar = MenuItem::with_id(app, "ligar", rotulo_ligar, parado && !cfg.modelo_padrao.is_empty(), None::<&str>)?;

    let modelos = servidor::listar_modelos(&cfg);
    let outros = Submenu::with_id(app, "outros", "Ligar outro modelo", parado && !modelos.is_empty())?;
    for m in &modelos {
        let rotulo = format!("{}  ({} GiB)", nome_curto(&m.caminho), crate::memoria::num(m.bytes as f64 / crate::memoria::GIB));
        outros.append(&MenuItem::with_id(app, format!("{PREFIXO_MODELO}{}", m.caminho), rotulo, true, None::<&str>)?)?;
    }

    let raciocinio = Submenu::with_id(app, "raciocinio", format!("Raciocínio: {}", cfg.perfil.nome()), true)?;
    for (perfil, id) in PERFIS {
        let rotulo = match perfil {
            Perfil::Rapido => "Rápido (sem raciocínio)".to_string(),
            Perfil::Equilibrado => format!("Equilibrado (até {} tokens)", cfg.orcamento_raciocinio),
            Perfil::Pensar => "Pensar (sem limite)".to_string(),
        };
        raciocinio.append(&CheckMenuItem::with_id(app, format!("{PREFIXO_PERFIL}{id}"), rotulo, true, cfg.perfil == perfil, None::<&str>)?)?;
    }

    let desligar = MenuItem::with_id(app, "desligar", "Desligar", !parado, None::<&str>)?;
    let chat = MenuItem::with_id(app, "chat", "Abrir o chat", ligado, None::<&str>)?;
    let janela = MenuItem::with_id(app, "janela", "Abrir o LLM Tray", true, None::<&str>)?;
    let sair = MenuItem::with_id(app, "sair", "Sair", true, None::<&str>)?;
    let sep1 = PredefinedMenuItem::separator(app)?;
    let sep2 = PredefinedMenuItem::separator(app)?;
    let sep3 = PredefinedMenuItem::separator(app)?;

    let menu = Menu::with_items(app, &[&estado, &sep1, &ligar, &outros, &raciocinio, &desligar, &chat, &sep2, &janela, &sep3, &sair])?;
    if let Some(v) = crate::atualizacao::aviso_menu(app) {
        // Logo abaixo do "Abrir o LLM Tray"
        menu.insert(&MenuItem::with_id(app, "versao", format!("llama.cpp {} disponível", v.versao), true, None::<&str>)?, 9)?;
    }
    Ok(menu)
}
