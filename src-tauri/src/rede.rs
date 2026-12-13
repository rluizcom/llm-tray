//! Acesso de outros aparelhos: os endereços pelos quais o PC é alcançado (Wi-Fi/cabo e Tailscale)
//! e a regra do firewall que libera a porta só para a rede local e para o Tailscale.

use crate::memoria::SEM_JANELA;
use serde::Serialize;
use std::net::Ipv4Addr;
use std::os::windows::process::CommandExt;
use std::path::Path;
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

#[derive(Serialize, Debug, PartialEq, Default)]
pub struct Firewall {
    /// A regra do app existe para este llama-server.exe.
    pub regra: bool,
    /// Há regra de bloqueio para ele. O Windows cria uma quando a pergunta "Permitir acesso" é fechada
    /// sem resposta, e o bloqueio ganha da permissão.
    pub bloqueado: bool,
}

/// Situação do firewall para o llama-server.exe dado.
pub fn firewall(exe: &Path) -> Firewall {
    let Ok(saida) = Command::new("netsh")
        .args(["advfirewall", "firewall", "show", "rule", "name=all", "dir=in", "verbose"])
        .creation_flags(SEM_JANELA)
        .output()
    else {
        return Firewall::default();
    };
    ler_regras(&String::from_utf8_lossy(&saida.stdout), exe)
}

/// Lê a saída do netsh (português ou inglês) regra a regra, pelo caminho do programa.
fn ler_regras(texto: &str, exe: &Path) -> Firewall {
    let alvo = exe.to_string_lossy().to_lowercase();
    let mut f = Firewall::default();
    let mut regras: Vec<String> = Vec::new();
    for linha in texto.lines() {
        if linha.starts_with("Nome da Regra:") || linha.starts_with("Rule Name:") {
            regras.push(String::new());
        }
        if let Some(r) = regras.last_mut() {
            r.push_str(&linha.to_lowercase());
            r.push('\n');
        }
    }
    for r in regras.iter().filter(|r| r.contains(&alvo)) {
        let valor = |rotulos: &[&str]| {
            r.lines().find_map(|l| rotulos.iter().find_map(|p| l.strip_prefix(p)).map(|v| v.trim().to_string()))
        };
        let ativa = valor(&["habilitado:", "enabled:"]).is_some_and(|v| v == "sim" || v == "yes");
        // Pelo valor, e não pelo rótulo: sem console, o netsh responde na página OEM e o "Ação" chega quebrado
        let tem = |palavras: &[&str]| r.lines().any(|l| l.rsplit(':').next().is_some_and(|v| palavras.contains(&v.trim())));
        if !ativa {
            continue;
        }
        if tem(&["bloquear", "block"]) {
            f.bloqueado = true;
        } else if tem(&["permitir", "allow"]) && r.contains(&REGRA.to_lowercase()) {
            f.regra = true;
        }
    }
    f
}

/// Refaz a regra do app para este llama-server.exe: apaga as regras de entrada dele (inclusive o
/// bloqueio criado pelo Windows) e cria uma de permissão só para a porta, a sub-rede local e a faixa do
/// Tailscale. Presa ao programa, ela também evita que o Windows volte a perguntar. Pede permissão de
/// administrador; o resultado se confere com `firewall`.
pub fn liberar_firewall(porta: u16, exe: &Path) {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;
    let exe = exe.to_string_lossy();
    let params = format!(
        "/c netsh advfirewall firewall delete rule name=\"{REGRA}\" & netsh advfirewall firewall delete rule name=all dir=in program=\"{exe}\" & netsh advfirewall firewall add rule name=\"{REGRA}\" dir=in action=allow program=\"{exe}\" protocol=TCP localport={porta} remoteip=LocalSubnet,100.64.0.0/10 profile=any"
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
    fn acha_o_bloqueio_do_windows_e_a_regra_do_app() {
        let exe = Path::new(r"C:\Apps\llama.cpp\b12977\llama-server.exe");
        let t = "Nome da Regra:                        llama-server\n----\nHabilitado:                           Sim\n\
                 Programa:                             C:\\apps\\llama.cpp\\b12977\\llama-server.exe\nA\u{e7}\u{e3}o:                                 Bloquear\n\n\
                 Nome da Regra:                        LLM Tray (llama-server)\n----\nHabilitado:                           Sim\n\
                 Programa:                             C:\\Apps\\llama.cpp\\b12977\\llama-server.exe\nA\u{e7}\u{e3}o:                                 Permitir\n\n\
                 Nome da Regra:                        llama-server\n----\nHabilitado:                           Sim\n\
                 Programa:                             C:\\apps\\llama.cpp\\b11000\\llama-server.exe\nA\u{e7}\u{e3}o:                                 Bloquear\n";
        assert_eq!(ler_regras(t, exe), Firewall { regra: true, bloqueado: true });
        let so_app = t.split("\n\n").nth(1).unwrap();
        assert_eq!(ler_regras(so_app, exe), Firewall { regra: true, bloqueado: false });
    }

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
