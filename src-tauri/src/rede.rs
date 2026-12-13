//! Acesso de outros aparelhos: os endereços pelos quais o PC é alcançado (Wi-Fi/cabo e Tailscale)
//! e a regra do firewall que libera a porta só para a rede local e para o Tailscale.

use crate::memoria::SEM_JANELA;
use serde::Serialize;
use std::net::Ipv4Addr;
use std::os::windows::process::CommandExt;
use std::process::Command;

pub const REGRA: &str = "LLM Tray (llama-server)";

#[derive(Serialize, Debug, PartialEq)]
pub struct Endereco {
    pub ip: String,
    /// "local" ou "tailscale"
    pub tipo: &'static str,
}

/// Endereços IPv4 úteis para outro aparelho. Ficam de fora o link-local (169.254) e os adaptadores
/// virtuais do Hyper-V e do WSL, que têm IP privado mas não são alcançados pelo celular.
pub fn enderecos() -> Vec<Endereco> {
    let Ok(saida) = Command::new("ipconfig").creation_flags(SEM_JANELA).output() else { return Vec::new() };
    ler_ipconfig(&String::from_utf8_lossy(&saida.stdout))
}

fn ler_ipconfig(texto: &str) -> Vec<Endereco> {
    let mut lista = Vec::new();
    let mut virtual_ = false;
    for linha in texto.lines() {
        // Cabeçalho de adaptador: começa sem recuo e termina em ":"
        if !linha.starts_with(' ') && linha.trim_end().ends_with(':') {
            let nome = linha.to_lowercase();
            virtual_ = nome.contains("vethernet") || nome.contains("wsl");
            continue;
        }
        if virtual_ || !linha.contains("IPv4") {
            continue;
        }
        let Some((_, valor)) = linha.split_once(": ") else { continue };
        let ip: String = valor.trim().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
        let Ok(ip) = ip.parse::<Ipv4Addr>() else { continue };
        let o = ip.octets();
        let tipo = if o[0] == 100 && (64..128).contains(&o[1]) {
            "tailscale"
        } else if ip.is_private() {
            "local"
        } else {
            continue;
        };
        lista.push(Endereco { ip: ip.to_string(), tipo });
    }
    // Rede local primeiro
    lista.sort_by_key(|e| e.tipo != "local");
    lista
}

/// A regra do app já existe no firewall?
pub fn firewall_liberado() -> bool {
    Command::new("netsh")
        .args(["advfirewall", "firewall", "show", "rule", &format!("name={REGRA}")])
        .creation_flags(SEM_JANELA)
        .output()
        .is_ok_and(|s| s.status.success())
}

/// Cria (ou refaz, se a porta mudou) a regra de entrada da porta, só para a sub-rede local e a faixa
/// do Tailscale. Pede permissão de administrador ao Windows; o resultado se confere com `firewall_liberado`.
pub fn liberar_firewall(porta: u16) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;
    let params = format!(
        "/c netsh advfirewall firewall delete rule name=\"{REGRA}\" & netsh advfirewall firewall add rule name=\"{REGRA}\" dir=in action=allow protocol=TCP localport={porta} remoteip=LocalSubnet,100.64.0.0/10 profile=any"
    );
    let largo = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let (verbo, arq, params) = (largo("runas"), largo("cmd.exe"), largo(&params));
    unsafe {
        ShellExecuteW(std::ptr::null_mut(), verbo.as_ptr(), arq.as_ptr(), params.as_ptr(), std::ptr::null(), SW_HIDE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn le_ipconfig_em_portugues_sem_os_virtuais() {
        let t = "Adaptador desconhecido Tailscale:\n\n   Endere\u{fffd}o IPv4. . . . . : 100.64.10.20\n\
                 Adaptador Ethernet ZeroTier One:\n\n   Endere\u{fffd}o IPv4 de Configura\u{fffd}\u{fffd}o Autom\u{fffd}tica. . : 169.254.10.20\n\
                 Adaptador de Rede sem Fio Wi-Fi:\n\n   Endere\u{fffd}o IPv4. . . . . : 192.168.0.10(Preferencial)\n\
                 Adaptador Ethernet vEthernet (WSLCore):\n\n   Endere\u{fffd}o IPv4. . . . . : 172.30.0.1\n";
        assert_eq!(
            ler_ipconfig(t),
            vec![
                Endereco { ip: "192.168.0.10".into(), tipo: "local" },
                Endereco { ip: "100.64.10.20".into(), tipo: "tailscale" },
            ]
        );
    }
}
