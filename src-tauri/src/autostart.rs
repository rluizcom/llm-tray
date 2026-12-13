//! "Abrir com o Windows" pela chave Run do usuário (HKCU), sempre. O plugin de autostart grava no HKLM
//! quando o app roda elevado, o que vale para todos os usuários e pede administrador para desfazer.

use windows_sys::Win32::Foundation::ERROR_SUCCESS;
use windows_sys::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};

const CHAVE: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const NOME: &str = "LLM Tray";

fn largo(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Linha de comando gravada: o exe atual com o argumento que abre só na bandeja.
fn comando() -> Option<String> {
    let exe = std::env::current_exe().ok()?;
    Some(format!("\"{}\" {}", exe.display(), crate::ARG_AUTOSTART))
}

/// Valor gravado hoje, se houver.
fn valor() -> Option<String> {
    let (chave, nome) = (largo(CHAVE), largo(NOME));
    let mut buf = [0u16; 1024];
    let mut tam = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            chave.as_ptr(),
            nome.as_ptr(),
            RRF_RT_REG_SZ,
            std::ptr::null_mut(),
            buf.as_mut_ptr().cast(),
            &mut tam,
        )
    };
    if r != ERROR_SUCCESS {
        return None;
    }
    let n = (tam as usize / 2).saturating_sub(1);
    Some(String::from_utf16_lossy(&buf[..n]))
}

pub fn ligado() -> bool {
    valor().is_some()
}

pub fn definir(ligar: bool) -> Result<(), String> {
    let (chave, nome) = (largo(CHAVE), largo(NOME));
    let r = if ligar {
        let cmd = largo(&comando().ok_or("Não achei o caminho do app.")?);
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                chave.as_ptr(),
                nome.as_ptr(),
                REG_SZ,
                cmd.as_ptr().cast(),
                (cmd.len() * 2) as u32,
            )
        }
    } else {
        if !ligado() {
            return Ok(());
        }
        unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, chave.as_ptr(), nome.as_ptr()) }
    };
    if r == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(format!("O Windows recusou a mudança na chave Run (erro {r})."))
    }
}

/// Ligado, mas apontando para outro exe (o app foi reinstalado em outro lugar): aponta para o atual.
pub fn corrigir_caminho() {
    if let (Some(atual), Some(certo)) = (valor(), comando()) {
        if atual != certo {
            let _ = definir(true);
        }
    }
}
