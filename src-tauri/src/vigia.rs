//! Vigia de memória: olha a RAM disponível do PC inteiro a cada 3 s enquanto o servidor está ligado.
//! Abaixo do aviso, mostra quem ocupa a RAM, para dar a chance de fechar outra coisa; abaixo do
//! crítico, desliga o servidor antes de o PC travar. Com o servidor desligado, procura um servidor
//! ligado por fora para adotar.

use crate::memoria::{num, GIB};
use crate::servidor::{self, Fase, Nucleo};
use std::time::Duration;
use tauri::{AppHandle, Manager};

const INTERVALO: Duration = Duration::from_secs(3);
/// Quanto a RAM tem de subir acima do aviso para a vigia poder avisar de novo.
const FOLGA_GIB: f64 = 1.0;

pub fn iniciar(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || loop {
        rodada(&app);
        std::thread::sleep(INTERVALO);
    });
}

fn rodada(app: &AppHandle) {
    crate::atualizacao::conferir_menu(app);
    let n = app.state::<Nucleo>();
    let cfg = n.config();
    let e = n.estado();

    match e.fase {
        Fase::Desligado => {
            servidor::adotar_existente(app);
            return;
        }
        Fase::Erro => return,
        Fase::Ligando | Fase::Ligado => {}
    }

    // Servidor adotado não tem thread esperando o processo: confere aqui se ele ainda existe
    if e.adotado {
        if let Some(pid) = e.pid {
            if !crate::memoria::vivo(pid) {
                *n.estado.lock().unwrap() = Default::default();
                crate::mudou(app);
                return;
            }
        }
        servidor::sondar_adotado(app);
    }

    let disponivel = servidor::ram_agora().disponivel as f64 / GIB;

    if disponivel < cfg.critico_gib {
        // A lista sai antes de desligar: mostra a memória como estava na hora da queda
        let lista = lista_maiores();
        servidor::desligar(app);
        let texto = format!(
            "A RAM disponível caiu para {} GiB e o LLM foi desligado para o PC não travar.\n\nQuem mais ocupava memória:\n{lista}",
            num(disponivel)
        );
        crate::avisar(app, &texto, true);
        return;
    }

    if disponivel < cfg.aviso_gib && !e.avisou {
        n.estado.lock().unwrap().avisou = true;
        crate::mudou(app);
        let texto = format!(
            "RAM disponível em {} GiB. Abaixo de {} GiB o LLM será desligado.\n\nQuem mais ocupa memória:\n{}",
            num(disponivel),
            num(cfg.critico_gib),
            lista_maiores()
        );
        crate::avisar(app, &texto, true);
    } else if disponivel > cfg.aviso_gib + FOLGA_GIB && e.avisou {
        n.estado.lock().unwrap().avisou = false;
        crate::mudou(app);
    }
}

fn lista_maiores() -> String {
    crate::memoria::maiores_processos(5)
        .iter()
        .map(|p| {
            let qtd = if p.quantos > 1 { format!(" ({} processos)", p.quantos) } else { String::new() };
            format!("  {}: {} GiB{qtd}", p.nome, num(p.bytes as f64 / GIB))
        })
        .collect::<Vec<_>>()
        .join("\n")
}
