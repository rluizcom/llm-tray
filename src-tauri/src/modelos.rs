//! Gerência dos modelos: busca no Hugging Face, lista as quantizações de um repositório, baixa com
//! retomada e conferência do SHA-256, e apaga de vez. O download vai para um arquivo provisório
//! (que a lista ignora) e só ganha o nome .gguf depois de conferido: um modelo pela metade nunca
//! aparece para ligar. Modelo em várias partes (-00001-of-00003) é baixado e apagado inteiro.

use crate::servidor::{self, Nucleo};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Manager};
use tauri_plugin_notification::NotificationExt;

const HF: &str = "https://huggingface.co";
/// Sufixo do download em andamento: não termina em .gguf, então a lista não o mostra.
pub const PARCIAL: &str = ".llm-tray-parcial";
const GIB: f64 = (1u64 << 30) as f64;

/// Tamanho para mensagem: "84 MiB" ou "12,4 GiB".
fn tamanho_txt(bytes: u64) -> String {
    if (bytes as f64) < GIB {
        format!("{:.0} MiB", bytes as f64 / (1u64 << 20) as f64)
    } else {
        format!("{:.1} GiB", bytes as f64 / GIB).replace('.', ",")
    }
}

/// Apaga as pastas que ficaram vazias, de `dir` para cima, sem passar da pasta dos modelos.
fn remover_vazias(raiz: &Path, dir: Option<&Path>) {
    let mut pasta = dir.map(Path::to_path_buf);
    while let Some(p) = pasta.filter(|p| p.starts_with(raiz) && p != raiz) {
        if std::fs::remove_dir(&p).is_err() {
            break;
        }
        pasta = p.parent().map(Path::to_path_buf);
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(tag = "fase", rename_all = "lowercase")]
pub enum Progresso {
    #[default]
    Parado,
    Baixando { modelo: String, feito: u64, total: u64 },
    Concluido { mensagem: String },
    Erro { mensagem: String },
}

#[derive(Default)]
pub struct Downloads {
    progresso: Mutex<Progresso>,
    rodando: AtomicBool,
    cancelar: AtomicBool,
}

pub fn progresso(app: &AppHandle) -> Progresso {
    app.state::<Downloads>().progresso.lock().unwrap().clone()
}

fn fase(app: &AppHandle, p: Progresso) {
    *app.state::<Downloads>().progresso.lock().unwrap() = p;
    crate::mudou(app);
}

pub fn fechar(app: &AppHandle) {
    let d = app.state::<Downloads>();
    if !d.rodando.load(Ordering::SeqCst) {
        *d.progresso.lock().unwrap() = Progresso::Parado;
        crate::mudou(app);
    }
}

pub fn cancelar(app: &AppHandle) {
    app.state::<Downloads>().cancelar.store(true, Ordering::SeqCst);
}

// ---------- Hugging Face ----------

fn erro_hf(e: ureq::Error) -> String {
    match e {
        ureq::Error::StatusCode(401 | 403) => {
            "Esse repositório pede login no Hugging Face (modelo com acesso restrito). O app ainda não baixa esses.".into()
        }
        ureq::Error::StatusCode(404) => "Repositório não encontrado no Hugging Face.".into(),
        ureq::Error::StatusCode(c) => format!("O Hugging Face recusou a consulta (código {c}). Tente mais tarde."),
        _ => "Sem conexão com o Hugging Face.".into(),
    }
}

fn consultar(url: &str) -> Result<serde_json::Value, String> {
    let mut r = crate::atualizacao::agente()
        .get(url)
        .config()
        .timeout_global(Some(Duration::from_secs(20)))
        .build()
        .call()
        .map_err(erro_hf)?;
    let texto = r.body_mut().read_to_string().map_err(erro_hf)?;
    serde_json::from_str(&texto).map_err(|_| "O Hugging Face respondeu algo inesperado.".to_string())
}

/// Nome de repositório (publicador/repo) válido: só letras, números, ponto, hífen e sublinhado.
fn parte_valida(s: &str) -> bool {
    !s.is_empty() && s.len() <= 96 && s != "." && s != ".." && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

/// O repositório de um link do Hugging Face ou de "publicador/repo". Qualquer outra coisa é busca.
pub fn repo_de(entrada: &str) -> Option<String> {
    let e = entrada.trim();
    let resto = e
        .strip_prefix("https://")
        .or_else(|| e.strip_prefix("http://"))
        .unwrap_or(e);
    let resto = resto.strip_prefix("www.").unwrap_or(resto);
    let (resto, link) = match resto.strip_prefix("huggingface.co/").or_else(|| resto.strip_prefix("hf.co/")) {
        Some(r) => (r, true),
        None => (resto, false),
    };
    let mut partes = resto.split(['/', '?', '#']);
    let (dono, nome) = (partes.next()?, partes.next()?);
    // Sem ser link, "a/b/c" não é repositório
    if !link && partes.next().is_some() {
        return None;
    }
    (parte_valida(dono) && parte_valida(nome)).then(|| format!("{dono}/{nome}"))
}

fn codificar(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[derive(Clone, Debug, Serialize)]
pub struct Repo {
    pub id: String,
    pub downloads: u64,
    pub likes: u64,
}

/// Repositórios GGUF pelo nome, os mais baixados primeiro. Fica de fora o que não é modelo de texto
/// (voz, embeddings): o llama-server não conversa com eles.
pub fn buscar(termo: &str) -> Result<Vec<Repo>, String> {
    let termo = termo.trim();
    if termo.len() < 2 {
        return Err("Digite pelo menos 2 letras para buscar.".into());
    }
    let url = format!("{HF}/api/models?search={}&filter=gguf&sort=downloads&limit=30", codificar(termo));
    let v = consultar(&url)?;
    let lista = v.as_array().ok_or("O Hugging Face respondeu algo inesperado.")?;
    Ok(lista
        .iter()
        .filter(|m| matches!(m["pipeline_tag"].as_str(), None | Some("text-generation" | "image-text-to-text")))
        .filter_map(|m| {
            let id = m["id"].as_str()?;
            repo_de(id)?;
            Some(Repo { id: id.to_string(), downloads: m["downloads"].as_u64().unwrap_or(0), likes: m["likes"].as_u64().unwrap_or(0) })
        })
        .take(20)
        .collect())
}

#[derive(Clone, Debug, Serialize)]
pub struct Parte {
    /// Caminho dentro do repositório (pode ter subpasta).
    pub caminho: String,
    pub tamanho: u64,
    pub sha256: String,
}

#[derive(Clone, Debug, Serialize)]
pub struct Arquivo {
    /// Nome do modelo, sem .gguf e sem o -00001-of-0000N.
    pub nome: String,
    pub partes: Vec<Parte>,
    pub bytes: u64,
    pub estimativa_gib: f64,
    /// None com o servidor ligado: a memória dele está em uso, a conta não vale.
    pub cabe: Option<bool>,
    pub baixado: bool,
}

/// "x-00002-of-00003" -> ("x", 2, 3).
pub fn parte_de(base: &str) -> Option<(&str, u32, u32)> {
    let (antes, total) = base.rsplit_once("-of-")?;
    let (nome, n) = antes.rsplit_once('-')?;
    if n.len() != 5 || total.len() != 5 {
        return None;
    }
    Some((nome, n.parse().ok()?, total.parse().ok()?))
}

/// Arquivo que acompanha um modelo, mas não é um modelo para ligar: visão (mmproj) e as cabeças de
/// previsão de vários tokens (mtp).
pub fn acessorio(nome: &str) -> bool {
    let n = nome.to_lowercase();
    n.contains("mmproj") || n.starts_with("mtp-")
}

fn nome_arquivo(caminho: &str) -> &str {
    caminho.rsplit('/').next().unwrap_or(caminho)
}

/// Junta a lista do repositório em modelos: um por arquivo, ou um por grupo de partes completo.
pub fn agrupar(itens: Vec<Parte>) -> Vec<(String, Vec<Parte>)> {
    let mut grupos: Vec<(String, u32, Vec<Parte>)> = Vec::new();
    for p in itens {
        let arquivo = nome_arquivo(&p.caminho);
        let Some(base) = arquivo.strip_suffix(".gguf") else { continue };
        if acessorio(base) {
            continue;
        }
        let pasta = p.caminho[..p.caminho.len() - arquivo.len()].to_string();
        match parte_de(base) {
            Some((nome, _, total)) => {
                let chave = format!("{pasta}{nome}");
                match grupos.iter_mut().find(|g| g.0 == chave && g.1 == total) {
                    Some(g) => g.2.push(p),
                    None => grupos.push((chave, total, vec![p])),
                }
            }
            None => grupos.push((format!("{pasta}{base}"), 1, vec![p])),
        }
    }
    let mut lista: Vec<(String, Vec<Parte>)> = grupos
        .into_iter()
        .filter(|g| g.2.len() == g.1 as usize)
        .map(|(chave, _, mut partes)| {
            partes.sort_by(|a, b| a.caminho.cmp(&b.caminho));
            (nome_arquivo(&chave).to_string(), partes)
        })
        .collect();
    lista.sort_by_key(|g| g.1.iter().map(|p| p.tamanho).sum::<u64>());
    lista
}

fn listar_repo(repo: &str) -> Result<Vec<(String, Vec<Parte>)>, String> {
    Ok(agrupar(arvore(repo)?))
}

/// Todos os arquivos do repositório, com tamanho e SHA-256.
fn arvore(repo: &str) -> Result<Vec<Parte>, String> {
    let v = consultar(&format!("{HF}/api/models/{repo}/tree/main?recursive=true"))?;
    let lista = v.as_array().ok_or("O Hugging Face respondeu algo inesperado.")?;
    let itens = lista
        .iter()
        .filter(|x| x["type"] == "file")
        .filter_map(|x| {
            let caminho = x["path"].as_str()?;
            // Cada pedaço do caminho tem de ser um nome comum: nada de .. nem barra invertida
            caminho.split('/').all(parte_valida).then_some(())?;
            Some(Parte {
                caminho: caminho.to_string(),
                tamanho: x["lfs"]["size"].as_u64().or(x["size"].as_u64())?,
                sha256: x["lfs"]["oid"].as_str()?.to_lowercase(),
            })
        })
        .collect();
    Ok(itens)
}

/// Onde procurar a visão de um modelo: o repositório dele e, nos do mradermacher, o vizinho sem o
/// "i1" (as quantizações i1 ficam num repositório e o mmproj no outro).
pub fn repos_da_visao(repo: &str) -> Vec<String> {
    let mut v = vec![repo.to_string()];
    let min = repo.to_lowercase();
    if let Some(i) = min.find("-i1-gguf") {
        v.push(format!("{}{}", &repo[..i], &repo[i + 3..]));
    }
    v
}

/// O arquivo de visão do repositório: o Q8_0 se houver (menor e quase igual ao f16), senão o menor.
pub fn escolher_mmproj(itens: &[Parte]) -> Option<Parte> {
    let mut mm: Vec<&Parte> = itens
        .iter()
        .filter(|p| {
            let n = nome_arquivo(&p.caminho).to_lowercase();
            n.contains("mmproj") && n.ends_with(".gguf")
        })
        .collect();
    mm.sort_by_key(|p| (!nome_arquivo(&p.caminho).to_lowercase().contains("q8_0"), p.tamanho));
    mm.first().map(|p| (*p).clone())
}

fn destino(app: &AppHandle, repo: &str) -> Result<PathBuf, String> {
    let raiz = app.state::<Nucleo>().config().modelos().ok_or("Escolha a pasta do llama.cpp ou a dos modelos nas configurações.")?;
    Ok(repo.split('/').fold(raiz, |p, s| p.join(s)))
}

/// As quantizações do repositório, da menor para a maior, com o que cabe agora.
pub fn arquivos(app: &AppHandle, repo: &str) -> Result<Vec<Arquivo>, String> {
    let repo = repo_de(repo).ok_or("Nome de repositório inválido.")?;
    let grupos = listar_repo(&repo)?;
    if grupos.is_empty() {
        return Err("Esse repositório não tem nenhum modelo GGUF.".into());
    }
    let n = app.state::<Nucleo>();
    let cfg = n.config();
    let ligado = !matches!(n.estado().fase, servidor::Fase::Desligado | servidor::Fase::Erro);
    let cabe_gib = servidor::margem(&n, &cfg, 0, cfg.contexto).cabe_gib;
    let pasta = destino(app, &repo).ok();
    Ok(grupos
        .into_iter()
        .map(|(nome, partes)| {
            let bytes = partes.iter().map(|p| p.tamanho).sum();
            let est = servidor::estimativa_gib(bytes, cfg.contexto);
            let baixado = pasta.as_ref().is_some_and(|d| partes.iter().all(|p| d.join(nome_arquivo(&p.caminho)).is_file()));
            Arquivo { nome, partes, bytes, estimativa_gib: est, cabe: (!ligado).then_some(est <= cabe_gib), baixado }
        })
        .collect())
}

// ---------- Baixar ----------

/// O que baixar: um modelo de um repositório ou a visão de um modelo que já está na pasta.
pub enum Alvo {
    Modelo { repo: String, nome: String },
    Visao { caminho: String },
}

/// Download decidido: de onde, quais arquivos e para qual pasta.
struct Plano {
    titulo: String,
    repo: String,
    partes: Vec<Parte>,
    pasta: PathBuf,
    /// Modelo da visão (para ligar a visão nas opções dele no fim).
    visao_de: Option<String>,
}

fn plano_modelo(app: &AppHandle, repo: &str, nome: &str) -> Result<Plano, String> {
    let repo = repo_de(repo).ok_or("Nome de repositório inválido.")?;
    let (_, partes) = listar_repo(&repo)?
        .into_iter()
        .find(|g| g.0 == nome)
        .ok_or("Esse arquivo não está mais no repositório.")?;
    let pasta = destino(app, &repo)?;
    Ok(Plano { titulo: nome.to_string(), repo, partes, pasta, visao_de: None })
}

fn plano_visao(app: &AppHandle, caminho: &str) -> Result<Plano, String> {
    let raiz = app.state::<Nucleo>().config().modelos().ok_or("Pasta dos modelos não encontrada.")?;
    let modelo = Path::new(caminho);
    let pasta = modelo.parent().ok_or("Modelo inválido.")?.to_path_buf();
    let rel: Vec<String> = pasta
        .strip_prefix(&raiz)
        .map(|r| r.components().map(|c| c.as_os_str().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    let repo = (rel.len() == 2).then(|| repo_de(&rel.join("/"))).flatten().ok_or(
        "Este modelo não está numa pasta publicador\\repositório, então o app não sabe de onde ele veio. Baixe o mmproj pela página do Hugging Face e ponha na pasta do modelo.",
    )?;
    let nome = modelo.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let nome = parte_de(&nome).map_or(nome.clone(), |(n, _, _)| n.to_string());
    for r in repos_da_visao(&repo) {
        // O vizinho pode não existir: só o repositório do próprio modelo é obrigatório
        let itens = match arvore(&r) {
            Ok(i) => i,
            Err(e) if r == repo => return Err(e),
            Err(_) => continue,
        };
        if let Some(p) = escolher_mmproj(&itens) {
            return Ok(Plano { titulo: format!("visão de {nome}"), repo: r, partes: vec![p], pasta, visao_de: Some(caminho.to_string()) });
        }
    }
    Err(format!("Não há arquivo de visão (mmproj) para {nome} no Hugging Face: o modelo pode não ler imagens."))
}

pub fn iniciar(app: &AppHandle, alvo: Alvo) -> Result<(), String> {
    let d = app.state::<Downloads>();
    if d.rodando.swap(true, Ordering::SeqCst) {
        return Err("Já há um download em andamento.".into());
    }
    d.cancelar.store(false, Ordering::SeqCst);
    let app = app.clone();
    let visao = matches!(alvo, Alvo::Visao { .. });
    let espera = match &alvo {
        Alvo::Modelo { nome, .. } => nome.clone(),
        Alvo::Visao { .. } => "visão do modelo".into(),
    };
    *d.progresso.lock().unwrap() = Progresso::Baixando { modelo: espera, feito: 0, total: 0 };
    crate::mudou(&app);
    std::thread::spawn(move || {
        let mut provisorios = Vec::new();
        let plano = match &alvo {
            Alvo::Modelo { repo, nome } => plano_modelo(&app, repo, nome),
            Alvo::Visao { caminho } => plano_visao(&app, caminho),
        };
        let titulo = plano.as_ref().map(|p| p.titulo.clone()).unwrap_or_default();
        let fim = match plano.as_ref().map_err(|e| e.clone()).and_then(|p| executar(&app, p, &mut provisorios)) {
            Ok(m) => Progresso::Concluido { mensagem: m },
            // Cancelado pelo usuário: nada a avisar
            Err(m) if m == CANCELADO => Progresso::Parado,
            Err(m) => Progresso::Erro { mensagem: m },
        };
        for p in &provisorios {
            let _ = std::fs::remove_file(p);
        }
        // A pasta do repositório criada para um download que não terminou
        if let (Some(raiz), Ok(p)) = (app.state::<Nucleo>().config().modelos(), &plano) {
            remover_vazias(&raiz, Some(&p.pasta));
        }
        app.state::<Downloads>().rodando.store(false, Ordering::SeqCst);
        let aviso = match &fim {
            Progresso::Concluido { .. } if visao => Some(("Visão baixada", titulo.clone())),
            Progresso::Concluido { .. } => Some(("Modelo baixado", titulo.clone())),
            Progresso::Erro { mensagem } if visao => Some(("Não deu para baixar a visão", mensagem.clone())),
            Progresso::Erro { mensagem } => Some(("Não deu para baixar o modelo", mensagem.clone())),
            _ => None,
        };
        fase(&app, fim);
        // Download longo: o popup provavelmente já fechou
        if let Some((titulo, texto)) = aviso {
            if crate::janela::aberto(&app).is_none() {
                let _ = app.notification().builder().title(titulo).body(texto).show();
            }
        }
    });
    Ok(())
}

fn executar(app: &AppHandle, plano: &Plano, provisorios: &mut Vec<PathBuf>) -> Result<String, String> {
    let (repo, partes, pasta, nome) = (&plano.repo, &plano.partes, &plano.pasta, plano.titulo.as_str());
    let finais: Vec<PathBuf> = partes.iter().map(|p| pasta.join(nome_arquivo(&p.caminho))).collect();
    if finais.iter().all(|f| f.is_file()) {
        return Err(if plano.visao_de.is_some() { "A visão já está na pasta do modelo." } else { "Esse modelo já está na pasta." }.into());
    }
    let total: u64 = partes.iter().map(|p| p.tamanho).sum();
    std::fs::create_dir_all(pasta).map_err(|e| format!("Não foi possível criar a pasta do modelo: {e}"))?;
    if let Some(livre) = crate::instalar::livre_em(pasta) {
        let precisa = total + (1u64 << 30);
        if livre < precisa {
            return Err(format!(
                "Pouco espaço em disco: o modelo precisa de ~{} livres na pasta dos modelos, e há {}.",
                tamanho_txt(precisa),
                tamanho_txt(livre)
            ));
        }
    }

    let agente = crate::atualizacao::agente();
    let mut antes = 0u64;
    for (p, fim) in partes.iter().zip(&finais) {
        if fim.is_file() {
            antes += p.tamanho;
            continue;
        }
        let prov = fim.with_file_name(format!("{}{PARCIAL}", nome_arquivo(&p.caminho)));
        provisorios.push(prov.clone());
        let url = format!("{HF}/{repo}/resolve/main/{}", p.caminho);
        let cancelou = || app.state::<Downloads>().cancelar.load(Ordering::SeqCst);
        let andou = |feito: u64| {
            *app.state::<Downloads>().progresso.lock().unwrap() =
                Progresso::Baixando { modelo: nome.to_string(), feito: (antes + feito).min(total), total };
        };
        baixar(&agente, &url, p, &prov, &Controle { cancelou: &cancelou, andou: &andou })?;
        antes += p.tamanho;
    }
    // Tudo conferido: só agora os arquivos ganham o nome .gguf
    for (p, fim) in partes.iter().zip(&finais) {
        let prov = fim.with_file_name(format!("{}{PARCIAL}", nome_arquivo(&p.caminho)));
        if prov.is_file() {
            std::fs::rename(&prov, fim).map_err(|e| format!("Não foi possível dar o nome final ao modelo: {e}"))?;
        }
    }
    if let Some(modelo) = &plano.visao_de {
        // Quem pediu a visão quer usá-la: já fica ligada nas opções do modelo
        let n = app.state::<Nucleo>();
        let mut cfg = n.config();
        let mut o = cfg.opcoes(modelo);
        o.visao = true;
        cfg.definir_opcoes(modelo, o);
        cfg.salvar(&n.cfg_arquivo)?;
        *n.cfg.lock().unwrap() = cfg;
        return Ok(format!(
            "Visão baixada ({}) e conferida pelo SHA-256, e já ligada nas opções do modelo. Ela entra na próxima vez que ele ligar.",
            tamanho_txt(total)
        ));
    }
    let partes_txt = if partes.len() > 1 { format!(", em {} partes", partes.len()) } else { String::new() };
    Ok(format!("{nome} baixado ({}{partes_txt}) e conferido pelo SHA-256. Já aparece na lista de modelos.", tamanho_txt(total)))
}

/// Quem baixa diz se o usuário cancelou e recebe quanto da parte já chegou.
pub struct Controle<'a> {
    pub cancelou: &'a dyn Fn() -> bool,
    pub andou: &'a dyn Fn(u64),
}

const CANCELADO: &str = "Download cancelado.";

/// Baixa uma parte e confere o SHA-256 enquanto grava. Continua um provisório que já exista, e
/// retoma de onde parou quando a conexão cai.
pub fn baixar(agente: &ureq::Agent, url: &str, p: &Parte, prov: &Path, ctl: &Controle) -> Result<(), String> {
    let mut hash = Sha256::new();
    let mut feito = 0u64;
    if let Ok(mut f) = std::fs::File::open(prov) {
        let mut buf = vec![0u8; 1 << 20];
        while let Ok(n) = f.read(&mut buf) {
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            feito += n as u64;
        }
    }
    let mut falhas = 0;
    while feito < p.tamanho {
        if (ctl.cancelou)() {
            return Err(CANCELADO.into());
        }
        let erro = match baixar_parte(agente, url, prov, &mut hash, &mut feito, ctl) {
            Ok(()) if feito < p.tamanho => "a conexão fechou antes do fim".to_string(),
            Ok(()) => break,
            Err(e) if e == CANCELADO => return Err(e),
            Err(e) => e,
        };
        falhas += 1;
        if falhas >= 8 {
            return Err(format!("O download não terminou ({erro}). Confira a conexão e tente de novo."));
        }
        std::thread::sleep(Duration::from_secs(3));
    }
    let arquivo = nome_arquivo(&p.caminho);
    if feito != p.tamanho {
        return Err(format!("{arquivo} chegou com tamanho diferente do informado pelo Hugging Face."));
    }
    let sha: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if sha != p.sha256 {
        return Err(format!("{arquivo} chegou diferente do que o Hugging Face informa (SHA-256). O arquivo foi descartado."));
    }
    Ok(())
}

/// Uma tentativa: pede o que falta (Range) e grava até acabar, cair ou o usuário cancelar.
fn baixar_parte(agente: &ureq::Agent, url: &str, prov: &Path, hash: &mut Sha256, feito: &mut u64, ctl: &Controle) -> Result<(), String> {
    let mut req = agente.get(url);
    if *feito > 0 {
        req = req.header("Range", format!("bytes={feito}-"));
    }
    let resp = req.call().map_err(erro_hf)?;
    // 206: continua; 200: o servidor mandou tudo de novo, recomeça a conta
    let continua = resp.status().as_u16() == 206;
    if !continua {
        *feito = 0;
        *hash = Sha256::new();
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(continua)
        .truncate(!continua)
        .open(prov)
        .map_err(|e| e.to_string())?;
    let mut leitor = resp.into_body().into_reader();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if (ctl.cancelou)() {
            return Err(CANCELADO.into());
        }
        let n = leitor.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(());
        }
        f.write_all(&buf[..n]).map_err(|e| format!("Não foi possível gravar no disco: {e}"))?;
        hash.update(&buf[..n]);
        *feito += n as u64;
        (ctl.andou)(*feito);
    }
}

/// Downloads interrompidos (app fechado no meio, PC desligado).
pub fn limpar_restos(app: &AppHandle) {
    fn varrer(dir: &Path, nivel: u32) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() {
                if nivel < 4 {
                    varrer(&p, nivel + 1);
                }
            } else if e.file_name().to_string_lossy().ends_with(PARCIAL) {
                let _ = std::fs::remove_file(&p);
            }
        }
    }
    if app.state::<Downloads>().rodando.load(Ordering::SeqCst) {
        return;
    }
    if let Some(raiz) = app.state::<Nucleo>().config().modelos() {
        varrer(&raiz, 0);
    }
}

// ---------- Apagar ----------

/// Os arquivos do modelo: ele mesmo ou, se for a parte 1 de um modelo dividido, todas as partes.
pub fn arquivos_do_modelo(caminho: &Path) -> Vec<PathBuf> {
    let base = caminho.file_name().unwrap_or_default().to_string_lossy();
    let Some((nome, 1, total)) = base.strip_suffix(".gguf").and_then(parte_de) else {
        return vec![caminho.to_path_buf()];
    };
    (1..=total).map(|i| caminho.with_file_name(format!("{nome}-{i:05}-of-{total:05}.gguf"))).filter(|p| p.is_file()).collect()
}

/// Apaga o modelo de vez (todas as partes). Recusa o que está ligado e o que está fora da pasta dos modelos.
pub fn apagar(app: &AppHandle, caminho: &str) -> Result<String, String> {
    let n = app.state::<Nucleo>();
    let mut cfg = n.config();
    let raiz = cfg.modelos().and_then(|r| r.canonicalize().ok()).ok_or("Pasta dos modelos não encontrada.")?;
    let alvo = Path::new(caminho).canonicalize().map_err(|_| "Esse modelo não está mais na pasta.".to_string())?;
    let dentro = alvo.starts_with(&raiz) && alvo != raiz;
    let gguf = alvo.extension().is_some_and(|e| e.eq_ignore_ascii_case("gguf"));
    if !dentro || !gguf || !alvo.is_file() {
        return Err("Só dá para apagar arquivos .gguf da pasta dos modelos.".into());
    }
    let e = n.estado();
    let ligado = !matches!(e.fase, servidor::Fase::Desligado | servidor::Fase::Erro);
    let em_uso = e.modelo.as_ref().and_then(|m| Path::new(m).canonicalize().ok()).is_some_and(|m| m == alvo);
    if ligado && em_uso {
        return Err("Esse modelo está ligado. Desligue o servidor antes de apagar.".into());
    }

    // Antes de apagar: depois, o caminho do padrão não existe mais para comparar
    let era_padrao = Path::new(&cfg.modelo_padrao).canonicalize().ok().is_some_and(|p| p == alvo);
    let opcoes_antes = cfg.modelos_opcoes.len();
    let arquivos = arquivos_do_modelo(&alvo);
    let bytes: u64 = arquivos.iter().filter_map(|a| std::fs::metadata(a).ok()).map(|m| m.len()).sum();
    for a in &arquivos {
        std::fs::remove_file(a).map_err(|e| format!("Não foi possível apagar {}: {e}", a.display()))?;
    }
    // Pastas que ficaram vazias (repositório, publicador)
    remover_vazias(&raiz, alvo.parent());

    let base = alvo.file_stem().unwrap_or_default().to_string_lossy().to_string();
    let nome = parte_de(&base).map_or(base.as_str(), |(n, _, _)| n);
    let mut m = format!("{nome} apagado: {} liberados.", tamanho_txt(bytes));
    // As opções guardadas dele saem junto
    cfg.definir_opcoes(caminho, crate::config::OpcoesModelo::default());
    cfg.definir_opcoes(&alvo.to_string_lossy(), crate::config::OpcoesModelo::default());
    if era_padrao {
        cfg.modelo_padrao.clear();
        m.push_str(" Era o modelo padrão: escolha outro nas configurações.");
    }
    if era_padrao || cfg.modelos_opcoes.len() != opcoes_antes {
        cfg.salvar(&n.cfg_arquivo)?;
        *n.cfg.lock().unwrap() = cfg;
    }
    crate::mudou(app);
    Ok(m)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parte(caminho: &str, tamanho: u64) -> Parte {
        Parte { caminho: caminho.into(), tamanho, sha256: "0".into() }
    }

    #[test]
    fn le_o_repositorio_do_link_ou_do_nome() {
        assert_eq!(repo_de("unsloth/gemma-4-12b-it-GGUF").as_deref(), Some("unsloth/gemma-4-12b-it-GGUF"));
        assert_eq!(repo_de("https://huggingface.co/unsloth/gemma-4-12b-it-GGUF").as_deref(), Some("unsloth/gemma-4-12b-it-GGUF"));
        assert_eq!(
            repo_de("https://huggingface.co/unsloth/gemma-4-12b-it-GGUF/blob/main/x-Q4_K_M.gguf?download=true").as_deref(),
            Some("unsloth/gemma-4-12b-it-GGUF")
        );
        assert_eq!(repo_de("hf.co/a/b").as_deref(), Some("a/b"));
        assert_eq!(repo_de("gemma 4"), None);
        assert_eq!(repo_de("gemma"), None);
        assert_eq!(repo_de("a/b/c"), None);
        assert_eq!(repo_de("../x"), None);
        assert_eq!(repo_de("https://example.com/a/b"), None);
    }

    #[test]
    fn junta_as_partes_e_tira_os_acessorios() {
        let g = agrupar(vec![
            parte("BF16/m-BF16-00002-of-00002.gguf", 5),
            parte("BF16/m-BF16-00001-of-00002.gguf", 50),
            parte("m-Q4_K_M.gguf", 16),
            parte("mmproj-F16.gguf", 1),
            parte("MTP/mtp-m-Q8_0.gguf", 1),
            parte("mtp-m.gguf", 1),
            parte("README.md", 1),
            // Partes faltando: não aparece
            parte("Q8/m-Q8-00001-of-00003.gguf", 9),
        ]);
        let nomes: Vec<&str> = g.iter().map(|x| x.0.as_str()).collect();
        assert_eq!(nomes, ["m-Q4_K_M", "m-BF16"]);
        assert_eq!(g[1].1[0].caminho, "BF16/m-BF16-00001-of-00002.gguf");
    }

    #[test]
    fn reconhece_parte_de_modelo_dividido() {
        assert_eq!(parte_de("m-BF16-00001-of-00002"), Some(("m-BF16", 1, 2)));
        assert_eq!(parte_de("m-Q4_K_M"), None);
        assert_eq!(parte_de("m-1-of-2"), None);
    }

    /// Baixa um GGUF de 16 MB do Hugging Face: retoma um provisório (Range depois do redirecionamento
    /// para o CDN), confere o SHA-256 e recusa um SHA-256 errado. Usa a rede: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn baixa_retoma_e_confere_de_verdade() {
        let repo = "ggml-org/stories15M_MOE";
        let p = listar_repo(repo).unwrap().into_iter().find(|g| g.0 == "moe_shakespeare15M").unwrap().1.remove(0);
        let dir = std::env::temp_dir().join("llm-tray-teste-download");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let prov = dir.join(format!("x.gguf{PARCIAL}"));
        let url = format!("{HF}/{repo}/resolve/main/{}", p.caminho);
        let agente = crate::atualizacao::agente();

        // O primeiro MiB já baixado, como se a conexão tivesse caído
        let mut r = agente.get(&url).header("Range", "bytes=0-1048575").call().unwrap();
        assert_eq!(r.status().as_u16(), 206);
        std::fs::write(&prov, r.body_mut().read_to_vec().unwrap()).unwrap();
        let maior = std::cell::Cell::new(0u64);
        let primeiro = std::cell::Cell::new(None::<u64>);
        let andou = |f: u64| {
            primeiro.set(primeiro.get().or(Some(f)));
            maior.set(f);
        };
        let nao = || false;
        baixar(&agente, &url, &p, &prov, &Controle { cancelou: &nao, andou: &andou }).unwrap();
        assert!(primeiro.get().unwrap() > 1 << 20, "recomeçou do zero em vez de continuar");
        assert_eq!(maior.get(), p.tamanho);
        assert_eq!(std::fs::metadata(&prov).unwrap().len(), p.tamanho);

        // SHA-256 diferente do informado: recusa
        let errado = Parte { sha256: "0".repeat(64), ..p.clone() };
        std::fs::remove_file(&prov).unwrap();
        let e = baixar(&agente, &url, &errado, &prov, &Controle { cancelou: &nao, andou: &|_| {} }).unwrap_err();
        assert!(e.contains("SHA-256"), "{e}");

        // Cancelado: para logo
        let sim = || true;
        let e = baixar(&agente, &url, &p, &dir.join("y"), &Controle { cancelou: &sim, andou: &|_| {} }).unwrap_err();
        assert_eq!(e, CANCELADO);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn procura_a_visao_no_repositorio_vizinho_sem_o_i1() {
        assert_eq!(
            repos_da_visao("mradermacher/Ornith-1.5-35B-A3B-3MPER0RR-abliterated-i1-GGUF"),
            ["mradermacher/Ornith-1.5-35B-A3B-3MPER0RR-abliterated-i1-GGUF", "mradermacher/Ornith-1.5-35B-A3B-3MPER0RR-abliterated-GGUF"]
        );
        assert_eq!(repos_da_visao("unsloth/gemma-4-26B-A4B-it-GGUF"), ["unsloth/gemma-4-26B-A4B-it-GGUF"]);
        let itens = vec![parte("m.mmproj-f16.gguf", 9), parte("m.mmproj-Q8_0.gguf", 6), parte("m.Q4_K_M.gguf", 50)];
        assert_eq!(escolher_mmproj(&itens).unwrap().caminho, "m.mmproj-Q8_0.gguf");
        let sem_q8 = vec![parte("mmproj-F32.gguf", 20), parte("mmproj-BF16.gguf", 10)];
        assert_eq!(escolher_mmproj(&sem_q8).unwrap().caminho, "mmproj-BF16.gguf");
        assert!(escolher_mmproj(&[parte("m.gguf", 1)]).is_none());
    }

    /// Acha o mmproj do Ornith no repositório vizinho, sem baixar. Usa a rede: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn acha_a_visao_do_ornith_de_verdade() {
        let repos = repos_da_visao("mradermacher/Ornith-1.5-35B-A3B-3MPER0RR-abliterated-i1-GGUF");
        assert!(arvore(&repos[0]).ok().and_then(|i| escolher_mmproj(&i)).is_none());
        let p = escolher_mmproj(&arvore(&repos[1]).unwrap()).unwrap();
        assert!(p.caminho.ends_with(".mmproj-Q8_0.gguf"), "{}", p.caminho);
        assert_eq!(p.sha256.len(), 64);
    }

    #[test]
    fn escreve_o_tamanho_em_portugues() {
        assert_eq!(tamanho_txt(88_201_792), "84 MiB");
        assert_eq!(tamanho_txt(13_623_759_488), "12,7 GiB");
    }

    #[test]
    fn codifica_a_busca() {
        assert_eq!(codificar("qwen3 0.6b/á"), "qwen3%200.6b%2F%C3%A1");
    }
}
