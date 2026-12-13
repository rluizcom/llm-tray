use tauri::Manager;
use tauri_plugin_window_state::StateFlags;

/// Tema da janela nativa (None = segue o Windows). Define a cor dos botões da barra de título.
#[tauri::command]
fn set_window_theme(window: tauri::WebviewWindow, theme: Option<String>) -> Result<(), String> {
    let t = match theme.as_deref() {
        Some("dark") => Some(tauri::Theme::Dark),
        Some("light") => Some(tauri::Theme::Light),
        _ => None,
    };
    window.set_theme(t).map_err(|e| e.to_string())
}

/// Cores da barra de título nativa, em "#rrggbb": fundo, texto do título e borda da janela.
/// None volta à cor padrão do Windows. Só o Windows 11 aceita; no 10 a barra fica como está.
#[tauri::command]
fn set_title_bar_colors(
    window: tauri::WebviewWindow,
    caption: Option<String>,
    text: Option<String>,
    border: Option<String>,
) -> Result<(), String> {
    let background = caption.as_deref().map(rgb).transpose()?;
    let colors = [caption, text, border].map(|c| c.as_deref().map(colorref).transpose());
    #[cfg(windows)]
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
    #[cfg(not(windows))]
    let _ = colors;
    // Fundo do WebView na cor da moldura: é o que aparece antes da primeira pintura da página
    // e nas bordas expostas ao redimensionar, que senão ficariam brancos
    if let Some((r, g, b)) = background {
        let _ = window.set_background_color(Some(tauri::window::Color(r, g, b, 255)));
    }
    // A janela nasce oculta (tauri.conf.json) e aparece na primeira pintura da barra: sem barra na cor errada
    if !window.is_visible().unwrap_or(true) {
        window.show().map_err(|e| e.to_string())?;
    }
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

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Reabre com o tamanho, a posição e o maximizado de quando foi fechado
        .plugin(
            tauri_plugin_window_state::Builder::new()
                .with_state_flags(StateFlags::SIZE | StateFlags::POSITION | StateFlags::MAXIMIZED)
                .build(),
        )
        // Rede de segurança: se o JS não pintar a barra (erro na página), mostra a janela mesmo assim
        .setup(|app| {
            if let Some(w) = app.get_webview_window("main") {
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    if !w.is_visible().unwrap_or(true) {
                        let _ = w.show();
                    }
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![set_window_theme, set_title_bar_colors])
        .run(tauri::generate_context!())
        .expect("erro ao iniciar o app");
}

#[cfg(test)]
mod tests {
    #[test]
    fn colorref_inverte_para_bgr() {
        assert_eq!(super::colorref("#1d1d20"), Ok(0x0020_1d1d));
        assert_eq!(super::colorref("#ff0080"), Ok(0x0080_00ff));
        assert!(super::colorref("1d1d20").is_err());
        assert!(super::colorref("#fff").is_err());
        assert!(super::colorref("#gggggg").is_err());
    }
}
