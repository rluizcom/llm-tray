//! Popup da bandeja: abre encostado no ícone, do lado em que a barra de tarefas estiver, e se esconde
//! ao perder o foco. Escondido por mais de `DESTROI_APOS`, é destruído: o WebView2 não fica ocupando
//! memória com o app só na bandeja. É a exceção à barra de título nativa do guia (popup de bandeja).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, Rect, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub const LABEL: &str = "main";

/// Largura do popup, em pixels lógicos. A altura acompanha o conteúdo (`ajustar_popup`).
const LARGURA: f64 = 400.0;
const ALTURA_INICIAL: f64 = 600.0;
const ALTURA_MINIMA: f64 = 320.0;
/// Distância entre o popup e a barra de tarefas, em pixels lógicos.
const MARGEM: f64 = 12.0;
/// Clicar no ícone com o popup aberto tira o foco dele antes de o clique chegar: sem essa folga,
/// o popup se esconderia e reabriria na mesma hora.
const FOLGA_REABRIR: Duration = Duration::from_millis(300);
const DESTROI_APOS: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct Popup {
    escondido_em: Mutex<Option<Instant>>,
    /// O fundo do WebView já tem a cor da moldura (sem clarão) e a altura já acompanha o conteúdo.
    pintado: AtomicBool,
    ajustado: AtomicBool,
}

/// Retângulo em pixels físicos.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Area {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Onde o popup abre. O ícone fica fora da área útil do monitor, do lado em que a barra está.
pub fn posicao(icone: Area, tam: (f64, f64), util: Area, margem: f64) -> (f64, f64) {
    let (w, h) = tam;
    let (dir, base) = (util.x + util.w, util.y + util.h);
    let prende_x = |x: f64| x.clamp(util.x + margem, (dir - w - margem).max(util.x + margem));
    let prende_y = |y: f64| y.clamp(util.y + margem, (base - h - margem).max(util.y + margem));
    let centro_x = icone.x + icone.w / 2.0 - w / 2.0;
    let centro_y = icone.y + icone.h / 2.0 - h / 2.0;
    if icone.y >= base {
        (prende_x(centro_x), base - h - margem)
    } else if icone.y + icone.h <= util.y {
        (prende_x(centro_x), util.y + margem)
    } else if icone.x >= dir {
        (dir - w - margem, prende_y(centro_y))
    } else if icone.x + icone.w <= util.x {
        (util.x + margem, prende_y(centro_y))
    } else {
        // Ícone dentro da área útil (barra que se esconde, ícones ocultos): acima dele se couber
        let acima = icone.y - h - margem;
        (prende_x(centro_x), prende_y(if acima >= util.y { acima } else { icone.y + icone.h + margem }))
    }
}

/// O popup, se estiver à vista: dono dos avisos, para eles não abrirem atrás dele.
pub fn aberto(app: &AppHandle) -> Option<WebviewWindow> {
    app.get_webview_window(LABEL).filter(|w| w.is_visible().unwrap_or(false))
}

fn rect_bandeja(app: &AppHandle) -> Option<Rect> {
    app.tray_by_id(crate::bandeja::ID)?.rect().ok().flatten()
}

/// Encosta o popup no ícone da bandeja. Sem o ícone, centraliza no monitor principal.
fn posicionar(app: &AppHandle, w: &WebviewWindow) {
    let Ok(tam) = w.outer_size() else { return };
    let tam = (tam.width as f64, tam.height as f64);
    let escala = w.scale_factor().unwrap_or(1.0);
    let icone = rect_bandeja(app).map(|r| {
        let p = r.position.to_physical::<f64>(escala);
        let s = r.size.to_physical::<f64>(escala);
        Area { x: p.x, y: p.y, w: s.width, h: s.height }
    });
    let monitor = match icone {
        Some(i) => w.monitor_from_point(i.x + i.w / 2.0, i.y + i.h / 2.0).ok().flatten(),
        None => w.primary_monitor().ok().flatten(),
    };
    let Some(m) = monitor else { return };
    let wa = m.work_area();
    let util = Area { x: wa.position.x as f64, y: wa.position.y as f64, w: wa.size.width as f64, h: wa.size.height as f64 };
    let (x, y) = match icone {
        Some(i) => posicao(i, tam, util, MARGEM * m.scale_factor()),
        None => (util.x + (util.w - tam.0) / 2.0, util.y + (util.h - tam.1) / 2.0),
    };
    let _ = w.set_position(PhysicalPosition::new(x.round() as i32, y.round() as i32));
}

fn mostrar(app: &AppHandle, w: &WebviewWindow) {
    *app.state::<Popup>().escondido_em.lock().unwrap() = None;
    posicionar(app, w);
    let _ = w.show();
    let _ = w.set_focus();
}

/// Mostra na primeira vez só quando a cor e a altura estiverem prontas, para não abrir branco nem pular.
fn mostrar_se_pronto(app: &AppHandle, w: &WebviewWindow) {
    let p = app.state::<Popup>();
    let pronto = p.pintado.load(Ordering::SeqCst) && p.ajustado.load(Ordering::SeqCst);
    let escondido = p.escondido_em.lock().unwrap().is_some();
    if pronto && !escondido && !w.is_visible().unwrap_or(true) {
        mostrar(app, w);
    }
}

/// Clique esquerdo no ícone: abre, ou fecha se estiver aberto.
pub fn alternar(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        if w.is_visible().unwrap_or(false) {
            esconder(app, &w);
            return;
        }
    }
    let recente = app.state::<Popup>().escondido_em.lock().unwrap().is_some_and(|t| t.elapsed() < FOLGA_REABRIR);
    if !recente {
        abrir(app);
    }
}

pub fn abrir(app: &AppHandle) {
    if let Some(w) = app.get_webview_window(LABEL) {
        mostrar(app, &w);
        return;
    }
    let p = app.state::<Popup>();
    p.pintado.store(false, Ordering::SeqCst);
    p.ajustado.store(false, Ordering::SeqCst);
    *p.escondido_em.lock().unwrap() = None;
    let criada = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::App("index.html".into()))
        .title("LLM Tray")
        .inner_size(LARGURA, ALTURA_INICIAL)
        .decorations(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        // Sombra e borda do DWM; no Windows 11, também os cantos arredondados
        .shadow(true)
        // Nasce oculto e aparece quando a página pintar o fundo e ajustar a altura: sem clarão
        .visible(false)
        .build();
    let Ok(w) = criada else { return };
    cantos_arredondados(&w);
    posicionar(app, &w);
    // Rede de segurança: se a página quebrar antes de ficar pronta, mostra mesmo assim
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(3));
        let escondido = app.state::<Popup>().escondido_em.lock().unwrap().is_some();
        if !escondido && !w.is_visible().unwrap_or(true) {
            mostrar(&app, &w);
        }
    });
}

fn esconder(app: &AppHandle, w: &WebviewWindow) {
    let _ = w.hide();
    let agora = Instant::now();
    *app.state::<Popup>().escondido_em.lock().unwrap() = Some(agora);
    let (app, w) = (app.clone(), w.clone());
    std::thread::spawn(move || {
        std::thread::sleep(DESTROI_APOS);
        let ainda = *app.state::<Popup>().escondido_em.lock().unwrap() == Some(agora);
        if ainda && !w.is_visible().unwrap_or(true) {
            let _ = w.destroy();
        }
    });
}

/// O foco saiu do popup. Se foi para outra janela deste processo (seletor de pasta, aviso), fica aberto.
pub fn perdeu_foco(janela: &tauri::Window) {
    if !janela.is_visible().unwrap_or(false) {
        return;
    }
    let app = janela.app_handle().clone();
    match primeiro_plano() {
        Some(true) => {}
        Some(false) => esconder_se_visivel(&app),
        // Ainda sem janela na frente: é a troca para um diálogo nosso sendo criado. Decide um instante depois.
        None => {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(150));
                if primeiro_plano() != Some(true) {
                    esconder_se_visivel(&app);
                }
            });
        }
    }
}

fn esconder_se_visivel(app: &AppHandle) {
    if let Some(w) = aberto(app) {
        esconder(app, &w);
    }
}

/// A janela da frente é deste processo? None quando ainda não há nenhuma (no meio de uma troca).
fn primeiro_plano() -> Option<bool> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0u32;
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    Some(pid == std::process::id())
}

fn cantos_arredondados(w: &WebviewWindow) {
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
    if let Ok(hwnd) = w.hwnd() {
        let pref = DWMWCP_ROUND;
        // Ignorado de propósito: o Windows 10 não tem o atributo
        unsafe { DwmSetWindowAttribute(hwnd.0 as _, DWMWA_WINDOW_CORNER_PREFERENCE as u32, (&pref as *const i32).cast(), 4) };
    }
}

/// A página pede a altura do conteúdo, em pixels lógicos. O popup nunca passa da área útil do
/// monitor (o resto rola por dentro) e continua encostado na barra.
#[tauri::command]
pub fn ajustar_popup(app: AppHandle, window: WebviewWindow, altura: f64) {
    let maxima = window
        .current_monitor()
        .ok()
        .flatten()
        .map(|m| m.work_area().size.height as f64 / m.scale_factor() - 2.0 * MARGEM)
        .unwrap_or(ALTURA_INICIAL);
    let altura = altura.clamp(ALTURA_MINIMA, maxima.max(ALTURA_MINIMA)).round();
    let escala = window.scale_factor().unwrap_or(1.0);
    let atual = window.inner_size().map(|s| s.to_logical::<f64>(escala).height).unwrap_or(0.0);
    if (atual - altura).abs() >= 1.0 {
        let _ = window.set_size(LogicalSize::new(LARGURA, altura));
        posicionar(&app, &window);
    }
    app.state::<Popup>().ajustado.store(true, Ordering::SeqCst);
    mostrar_se_pronto(&app, &window);
}

/// Esc na página.
#[tauri::command]
pub fn esconder_popup(app: AppHandle, window: WebviewWindow) {
    esconder(&app, &window);
}

/// Tema da janela nativa (None = segue o Windows).
#[tauri::command]
pub fn set_window_theme(window: tauri::WebviewWindow, theme: Option<String>) -> Result<(), String> {
    let t = match theme.as_deref() {
        Some("dark") => Some(tauri::Theme::Dark),
        Some("light") => Some(tauri::Theme::Light),
        _ => None,
    };
    window.set_theme(t).map_err(|e| e.to_string())
}

/// Cores do DWM, em "#rrggbb": fundo e texto da barra (sem efeito no popup, que não tem barra) e a borda
/// da janela. None volta à cor padrão do Windows. Só o Windows 11 aceita.
#[tauri::command]
pub fn set_title_bar_colors(
    app: AppHandle,
    window: tauri::WebviewWindow,
    caption: Option<String>,
    text: Option<String>,
    border: Option<String>,
) -> Result<(), String> {
    let background = caption.as_deref().map(rgb).transpose()?;
    let colors = [caption, text, border].map(|c| c.as_deref().map(colorref).transpose());
    {
        use windows_sys::Win32::Graphics::Dwm::{
            DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR,
        };
        const DEFAULT: u32 = 0xFFFF_FFFF; // DWMWA_COLOR_DEFAULT
        let hwnd = window.hwnd().map_err(|e| e.to_string())?.0 as _;
        for (attr, color) in [DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_BORDER_COLOR].into_iter().zip(colors) {
            let c = color?.unwrap_or(DEFAULT);
            // O resultado é ignorado de propósito: no Windows 10 o atributo não existe
            unsafe { DwmSetWindowAttribute(hwnd, attr as u32, (&c as *const u32).cast(), 4) };
        }
    }
    // Fundo do WebView na cor da moldura: é o que aparece antes da primeira pintura da página
    if let Some((r, g, b)) = background {
        let _ = window.set_background_color(Some(tauri::window::Color(r, g, b, 255)));
    }
    app.state::<Popup>().pintado.store(true, Ordering::SeqCst);
    mostrar_se_pronto(&app, &window);
    Ok(())
}

/// "#rrggbb" em (r, g, b).
fn rgb(hex: &str) -> Result<(u8, u8, u8), String> {
    let v = hex
        .strip_prefix('#')
        .filter(|h| h.len() == 6)
        .and_then(|h| u32::from_str_radix(h, 16).ok())
        .ok_or_else(|| format!("cor inválida: {hex}"))?;
    Ok(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// "#rrggbb" para o COLORREF do Windows (0x00BBGGRR).
fn colorref(hex: &str) -> Result<u32, String> {
    let (r, g, b) = rgb(hex)?;
    Ok(((b as u32) << 16) | ((g as u32) << 8) | r as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colorref_inverte_para_bgr() {
        assert_eq!(colorref("#1d1d20"), Ok(0x0020_1d1d));
        assert_eq!(colorref("#ff0080"), Ok(0x0080_00ff));
        assert!(colorref("1d1d20").is_err());
        assert!(colorref("#fff").is_err());
        assert!(colorref("#gggggg").is_err());
    }

    // Monitor 1920×1080 com a barra embaixo (48 px)
    const UTIL: Area = Area { x: 0.0, y: 0.0, w: 1920.0, h: 1032.0 };
    const TAM: (f64, f64) = (400.0, 600.0);

    #[test]
    fn barra_embaixo_abre_acima_do_icone() {
        let icone = Area { x: 1500.0, y: 1040.0, w: 24.0, h: 32.0 };
        assert_eq!(posicao(icone, TAM, UTIL, 12.0), (1312.0, 420.0));
    }

    #[test]
    fn nao_passa_da_borda_direita() {
        let icone = Area { x: 1890.0, y: 1040.0, w: 24.0, h: 32.0 };
        assert_eq!(posicao(icone, TAM, UTIL, 12.0).0, 1920.0 - 400.0 - 12.0);
    }

    #[test]
    fn barra_em_cima_e_na_direita() {
        let util = Area { x: 0.0, y: 48.0, w: 1920.0, h: 1032.0 };
        let icone = Area { x: 1700.0, y: 8.0, w: 24.0, h: 32.0 };
        assert_eq!(posicao(icone, TAM, util, 12.0).1, 60.0);
        let util = Area { x: 0.0, y: 0.0, w: 1860.0, h: 1080.0 };
        let icone = Area { x: 1878.0, y: 1000.0, w: 24.0, h: 24.0 };
        assert_eq!(posicao(icone, TAM, util, 12.0), (1860.0 - 400.0 - 12.0, 1080.0 - 600.0 - 12.0));
    }

    #[test]
    fn monitor_a_esquerda_do_principal() {
        let util = Area { x: -1920.0, y: 0.0, w: 1920.0, h: 1032.0 };
        let icone = Area { x: -300.0, y: 1040.0, w: 24.0, h: 32.0 };
        assert_eq!(posicao(icone, TAM, util, 12.0), (-488.0, 420.0));
    }
}
