//! Histórico de velocidade: uma linha JSON por resposta do servidor ligado pelo app, com os números
//! que o llama-server escreve no log. O texto da conversa não passa por aqui.

use crate::config::Perfil;
use crate::servidor::Modelo;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

/// Respostas guardadas; as mais antigas saem.
const MAXIMO: usize = 5000;
/// Folga antes de reescrever o arquivo, para não fazer isso a cada resposta.
const FOLGA: usize = 500;
/// Com o cache de prompt, o servidor lê 1 ou 2 tokens novos e a velocidade de leitura sai sem sentido
/// (~150 tok/s num modelo que lê a mais de 1.000, medido no b13368). Leitura menor que isto não conta.
pub const LEITURA_MINIMA: u64 = 100;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Resposta {
    /// Segundos desde 1970.
    pub em: u64,
    pub modelo: String,
    pub versao: String,
    pub contexto: u32,
    pub perfil: Perfil,
    pub visao: bool,
    pub lidos: u64,
    pub ms_lendo: f64,
    pub gerados: u64,
    pub ms_gerando: f64,
}

/// Uma linha de tempo do llama-server: "prompt eval time" (leitura) ou "eval time" (geração).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Tempo {
    pub leitura: bool,
    pub ms: f64,
    pub tokens: u64,
}

impl Tempo {
    /// "... print_timing: id 0 | task 0 | prompt eval time = 24.25 ms / 26 tokens (...)"
    pub fn ler(linha: &str) -> Option<Self> {
        if !linha.contains("print_timing") {
            return None;
        }
        let (antes, resto) = linha.split_once("eval time =")?;
        let (ms, resto) = resto.split_once("ms /")?;
        let tokens = resto.split_whitespace().next()?;
        Some(Self { leitura: antes.trim_end().ends_with("prompt"), ms: ms.trim().parse().ok()?, tokens: tokens.parse().ok()? })
    }

    pub fn por_segundo(&self) -> Option<f64> {
        por_segundo(if self.leitura { self.tokens } else { medidos(self.tokens) }, self.ms)
    }
}

/// O primeiro token gerado sai junto da leitura: o tempo da geração é o dos outros. É a conta do
/// llama-server, e numa resposta curta faz diferença (4 tokens: 152 tok/s, e não 203).
fn medidos(gerados: u64) -> u64 {
    gerados.saturating_sub(1)
}

fn por_segundo(tokens: u64, ms: f64) -> Option<f64> {
    (tokens > 0 && ms > 0.0).then(|| tokens as f64 * 1000.0 / ms)
}

pub fn agora() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub struct Historico {
    arquivo: PathBuf,
    /// Linhas no arquivo, contadas na primeira gravação.
    linhas: Mutex<Option<usize>>,
}

impl Historico {
    pub fn novo(arquivo: PathBuf) -> Self {
        Self { arquivo, linhas: Mutex::new(None) }
    }

    pub fn gravar(&self, r: &Resposta) -> std::io::Result<()> {
        let mut linhas = self.linhas.lock().unwrap();
        let antes = linhas.unwrap_or_else(|| ler_arquivo(&self.arquivo).lines().count());
        if let Some(pai) = self.arquivo.parent() {
            std::fs::create_dir_all(pai)?;
        }
        let mut texto = serde_json::to_string(r)?;
        texto.push('\n');
        std::fs::OpenOptions::new().create(true).append(true).open(&self.arquivo)?.write_all(texto.as_bytes())?;
        *linhas = Some(antes + 1);
        if antes + 1 > MAXIMO + FOLGA {
            *linhas = Some(self.aparar()?);
        }
        Ok(())
    }

    /// Reescreve o arquivo só com as mais novas, por um temporário.
    fn aparar(&self) -> std::io::Result<usize> {
        let texto = ler_arquivo(&self.arquivo);
        let todas: Vec<&str> = texto.lines().collect();
        let ficam = &todas[todas.len().saturating_sub(MAXIMO)..];
        let tmp = self.arquivo.with_extension("jsonl.tmp");
        std::fs::write(&tmp, ficam.join("\n") + "\n")?;
        std::fs::rename(&tmp, &self.arquivo)?;
        Ok(ficam.len())
    }

    /// As respostas guardadas. Linha pela metade (queda de luz) ou de outro formato é ignorada.
    pub fn ler(&self) -> Vec<Resposta> {
        let _trava = self.linhas.lock().unwrap();
        let mut v: Vec<Resposta> = ler_arquivo(&self.arquivo).lines().filter_map(|l| serde_json::from_str(l).ok()).collect();
        v.drain(..v.len().saturating_sub(MAXIMO));
        v
    }

    pub fn limpar(&self) -> Result<(), String> {
        let mut linhas = self.linhas.lock().unwrap();
        *linhas = None;
        match std::fs::remove_file(&self.arquivo) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("Não foi possível limpar o histórico: {e}")),
            _ => Ok(()),
        }
    }
}

fn ler_arquivo(arquivo: &Path) -> String {
    std::fs::read(arquivo).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default()
}

// ---------- Resumo ----------

#[derive(Debug, Serialize)]
pub struct PorVersao {
    pub versao: String,
    pub gerando: Option<f64>,
    /// Sem nenhuma leitura grande o bastante, fica vazio.
    pub lendo: Option<f64>,
    pub respostas: usize,
    pub ultima: u64,
}

#[derive(Debug, Serialize)]
pub struct PorModelo {
    pub nome: String,
    pub origem: String,
    /// Não está mais na pasta dos modelos.
    pub apagado: bool,
    pub versoes: Vec<PorVersao>,
}

/// Repositório e arquivo, sem o resto do caminho: mudar a pasta dos modelos de lugar, ou apagar e
/// baixar de novo, não separa o histórico.
fn chave(caminho: &str) -> String {
    let c = crate::config::chave_modelo(caminho);
    let mut partes: Vec<&str> = c.rsplit('\\').take(2).collect();
    partes.reverse();
    partes.join("\\")
}

fn build(versao: &str) -> u64 {
    versao.strip_prefix('b').and_then(|n| n.parse().ok()).unwrap_or(0)
}

/// Médias por modelo e versão do llama.cpp: total de tokens pelo total de tempo, para uma resposta
/// curta pesar pouco. O modelo usado por último vem primeiro, e a versão mais nova também.
pub fn resumir(respostas: &[Resposta], na_pasta: &[Modelo]) -> Vec<PorModelo> {
    let existem: HashSet<String> = na_pasta.iter().map(|m| chave(&m.caminho)).collect();
    let mut grupos: Vec<(String, Vec<&Resposta>)> = Vec::new();
    // Da mais nova para a mais velha: a ordem dos grupos já sai pela última resposta
    for r in respostas.iter().rev() {
        let c = chave(&r.modelo);
        match grupos.iter_mut().find(|g| g.0 == c) {
            Some(g) => g.1.push(r),
            None => grupos.push((c, vec![r])),
        }
    }
    grupos
        .into_iter()
        .map(|(c, rs)| {
            let caminho = Path::new(&rs[0].modelo);
            let base = caminho.file_stem().unwrap_or_default().to_string_lossy().to_string();
            let mut versoes: Vec<PorVersao> = Vec::new();
            for r in &rs {
                if versoes.iter().any(|v| v.versao == r.versao) {
                    continue;
                }
                let desta: Vec<&&Resposta> = rs.iter().filter(|x| x.versao == r.versao).collect();
                let leituras = desta.iter().filter(|x| x.lidos >= LEITURA_MINIMA);
                let (lidos, ms_lendo) = leituras.fold((0, 0.0), |s, x| (s.0 + x.lidos, s.1 + x.ms_lendo));
                versoes.push(PorVersao {
                    versao: r.versao.clone(),
                    gerando: por_segundo(desta.iter().map(|x| medidos(x.gerados)).sum(), desta.iter().map(|x| x.ms_gerando).sum()),
                    lendo: por_segundo(lidos, ms_lendo),
                    respostas: desta.len(),
                    ultima: r.em,
                });
            }
            versoes.sort_by_key(|v| std::cmp::Reverse(build(&v.versao)));
            PorModelo {
                nome: crate::modelos::parte_de(&base).map_or(base.as_str(), |(n, _, _)| n).to_string(),
                origem: caminho.parent().and_then(Path::file_name).map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
                apagado: !existem.contains(&c),
                versoes,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resposta(modelo: &str, versao: &str, em: u64, lidos: u64, ms_lendo: f64, gerados: u64, ms_gerando: f64) -> Resposta {
        Resposta {
            em,
            modelo: modelo.into(),
            versao: versao.into(),
            contexto: 16384,
            perfil: Perfil::Rapido,
            visao: false,
            lidos,
            ms_lendo,
            gerados,
            ms_gerando,
        }
    }

    fn historico(nome: &str) -> Historico {
        let dir = std::env::temp_dir().join(format!("llm-tray-vel-{nome}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        Historico::novo(dir.join("velocidade.jsonl"))
    }

    #[test]
    fn le_as_linhas_de_tempo_das_duas_versoes() {
        let ger = "0.24.210.698 I slot print_timing: id  0 | task 0 |        eval time =    5318.55 ms /   110 tokens (   48.79 ms per token,    20.49 tokens per second)";
        let lei = "0.08.641.743 I slot print_timing: id  0 | task 0 | prompt eval time =      24.25 ms /    26 tokens (    0.93 ms per token,  1072.08 tokens per second)";
        let t = Tempo::ler(ger).unwrap();
        assert_eq!(t, Tempo { leitura: false, ms: 5318.55, tokens: 110 });
        // Dá o que o próprio servidor imprime
        assert!((t.por_segundo().unwrap() - 20.49).abs() < 0.01);
        assert!((Tempo { leitura: false, ms: 19.65, tokens: 4 }.por_segundo().unwrap() - 152.69).abs() < 0.05);
        assert!((Tempo::ler(lei).unwrap().por_segundo().unwrap() - 1072.08).abs() < 0.2);
        assert_eq!(Tempo::ler(lei), Some(Tempo { leitura: true, ms: 24.25, tokens: 26 }));
        assert_eq!(Tempo::ler("I slot print_timing: id  0 | task 0 |       total time =    1395.36 ms /   251 tokens"), None);
        assert_eq!(Tempo::ler("I srv listening on http://127.0.0.1:8089"), None);
        assert_eq!(Tempo { leitura: false, ms: 0.0, tokens: 1 }.por_segundo(), None);
    }

    #[test]
    fn a_media_pesa_pelos_tokens_e_ignora_leitura_do_cache() {
        let m = r"D:\modelos\pub\repo\Modelo-Q4.gguf";
        let rs = [
            resposta(m, "b13368", 10, 1000, 2000.0, 300, 10_000.0),
            // Conversa em andamento: 1 token lido, resposta curta e rápida demais
            resposta(m, "b13368", 20, 1, 6.6, 4, 20.0),
        ];
        let r = resumir(&rs, &[]);
        let v = &r[0].versoes[0];
        assert_eq!(v.respostas, 2);
        assert_eq!(v.ultima, 20);
        assert!((v.gerando.unwrap() - 302.0 * 1000.0 / 10_020.0).abs() < 0.001);
        assert_eq!(v.lendo, Some(500.0));
        // Só leituras do cache: sem número, em vez de um número errado
        assert_eq!(resumir(&rs[1..], &[])[0].versoes[0].lendo, None);
    }

    #[test]
    fn separa_por_versao_e_junta_o_mesmo_modelo_de_outra_pasta() {
        let rs = [
            resposta(r"D:\a\repo\M-00001-of-00002.gguf", "b9999", 1, 0, 0.0, 10, 100.0),
            resposta(r"E:\b\Repo\m-00001-of-00002.gguf", "b13368", 2, 0, 0.0, 10, 100.0),
            resposta(r"D:\a\outro\X.gguf", "b13368", 3, 0, 0.0, 10, 100.0),
        ];
        let r = resumir(&rs, &[]);
        assert_eq!(r.iter().map(|g| g.nome.as_str()).collect::<Vec<_>>(), ["X", "m"]);
        assert!(r[0].apagado);
        assert_eq!(r[1].versoes.iter().map(|v| v.versao.as_str()).collect::<Vec<_>>(), ["b13368", "b9999"]);
    }

    #[test]
    fn grava_ignora_linha_quebrada_e_limpa() {
        let h = historico("grava");
        let r = resposta(r"D:\m\r\a.gguf", "b1", 5, 200, 100.0, 50, 1000.0);
        h.gravar(&r).unwrap();
        std::fs::OpenOptions::new().append(true).open(&h.arquivo).unwrap().write_all(b"{\"em\": 6, \"mod\n\xff\xfe\n").unwrap();
        h.gravar(&r).unwrap();
        assert_eq!(h.ler(), [r.clone(), r]);
        h.limpar().unwrap();
        assert!(h.ler().is_empty());
        h.limpar().unwrap();
        let _ = std::fs::remove_dir_all(h.arquivo.parent().unwrap());
    }

    #[test]
    fn apara_as_mais_antigas() {
        let h = historico("apara");
        let linha = |em| serde_json::to_string(&resposta("a.gguf", "b1", em, 0, 0.0, 1, 1.0)).unwrap() + "\n";
        std::fs::create_dir_all(h.arquivo.parent().unwrap()).unwrap();
        let cheio: String = (0..(MAXIMO + FOLGA) as u64).map(linha).collect();
        std::fs::write(&h.arquivo, cheio).unwrap();
        // Passou do máximo, mas não da folga: o arquivo fica, a leitura já corta
        assert_eq!(h.ler().len(), MAXIMO);
        h.gravar(&resposta("a.gguf", "b1", 999_999, 0, 0.0, 1, 1.0)).unwrap();
        assert_eq!(ler_arquivo(&h.arquivo).lines().count(), MAXIMO);
        let v = h.ler();
        assert_eq!((v[0].em, v[MAXIMO - 1].em), ((FOLGA + 1) as u64, 999_999));
        let _ = std::fs::remove_dir_all(h.arquivo.parent().unwrap());
    }
}
