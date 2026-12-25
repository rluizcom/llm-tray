//! Instala a versão estável nova do llama.cpp com um clique. Escolhe o build pela placa e pelo
//! driver (o CUDA mais novo que o driver aceita, senão Vulkan, senão CPU), baixa, confere o SHA-256,
//! extrai numa pasta provisória, testa e só então dá o nome b<build>: o app nunca pega uma versão
//! pela metade. O runtime do CUDA (cudart, ~530 MB, igual em todos os builds da mesma versão do CUDA)
//! fica numa pasta cuda-<versão> compartilhada, que o servidor recebe no PATH. No fim, apaga as
//! versões além da atual e da anterior.

use crate::memoria::SEM_JANELA;
use crate::servidor::{self, Nucleo};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::{AppHandle, Manager};

/// Arquivo na pasta da versão que diz de qual cuda-<versão> ela precisa.
const MARCA: &str = "llm-tray.json";
/// Pasta provisória dentro da pasta do llama.cpp. Começa com ponto: não é confundida com uma versão.
pub const PROVISORIA: &str = ".llm-tray-instalando";
/// Versões guardadas: a atual e a anterior, para voltar se a nova quebrar.
const MANTER: usize = 2;
const ORIGEM: &str = "https://github.com/ggml-org/llama.cpp/releases/download/";
const MIB: f64 = 1024.0 * 1024.0;

#[derive(Clone, Debug, Default, Serialize)]
#[serde(tag = "fase", rename_all = "lowercase")]
pub enum Progresso {
    #[default]
    Parado,
    Baixando { arquivo: String, feito: u64, total: u64 },
    Conferindo,
    Extraindo,
    Testando,
    Concluido { mensagem: String },
    Erro { mensagem: String },
}

#[derive(Default)]
pub struct Instalacao {
    progresso: Mutex<Progresso>,
    rodando: AtomicBool,
    cancelar: AtomicBool,
}

pub fn progresso(app: &AppHandle) -> Progresso {
    app.state::<Instalacao>().progresso.lock().unwrap().clone()
}

fn fase(app: &AppHandle, p: Progresso) {
    *app.state::<Instalacao>().progresso.lock().unwrap() = p;
    crate::mudou(app);
}

/// Fecha o aviso de concluído ou de erro.
pub fn fechar(app: &AppHandle) {
    let ins = app.state::<Instalacao>();
    if !ins.rodando.load(Ordering::SeqCst) {
        *ins.progresso.lock().unwrap() = Progresso::Parado;
        crate::mudou(app);
    }
}

pub fn cancelar(app: &AppHandle) {
    let ins = app.state::<Instalacao>();
    ins.cancelar.store(true, Ordering::SeqCst);
}

/// Começa a instalação em segundo plano. Recusa se já houver uma em andamento.
pub fn iniciar(app: &AppHandle) -> Result<(), String> {
    let ins = app.state::<Instalacao>();
    if ins.rodando.swap(true, Ordering::SeqCst) {
        return Err("Já há uma instalação em andamento.".into());
    }
    ins.cancelar.store(false, Ordering::SeqCst);
    let app = app.clone();
    std::thread::spawn(move || {
        let fim = match executar(&app) {
            Ok(m) => Progresso::Concluido { mensagem: m },
            Err(m) => Progresso::Erro { mensagem: m },
        };
        if let Some(pasta) = pasta_llama(&app) {
            let _ = std::fs::remove_dir_all(pasta.join(PROVISORIA));
        }
        app.state::<Instalacao>().rodando.store(false, Ordering::SeqCst);
        fase(&app, fim);
    });
    Ok(())
}

fn pasta_llama(app: &AppHandle) -> Option<PathBuf> {
    let p = app.state::<Nucleo>().config().pasta_llama;
    (!p.is_empty()).then(|| PathBuf::from(p))
}

/// O llama.cpp oficial usa o runtime do Visual C++, que não vem no Windows: num PC novo ele nem abre
/// (código 0xC0000135, medido no Windows Sandbox em 24/12/2026).
pub fn falta_vc() -> bool {
    let sistema = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into())).join("System32");
    ["vcruntime140.dll", "vcruntime140_1.dll", "msvcp140.dll"].iter().any(|d| !sistema.join(d).is_file())
}

/// Página de download oficial do runtime (vai direto ao instalador da Microsoft).
pub const URL_VC: &str = "https://aka.ms/vc14/vc_redist.x64.exe";

/// Onde pôr o llama.cpp a partir da pasta escolhida: ela mesma, se já tiver um, estiver vazia ou se chamar
/// llama.cpp. Senão, uma subpasta llama.cpp, para não misturar as versões e os modelos com outros arquivos.
pub fn pasta_nova(escolhida: &Path) -> PathBuf {
    let com_nome = escolhida.file_name().is_some_and(|n| n.eq_ignore_ascii_case("llama.cpp"));
    let vazia = std::fs::read_dir(escolhida).is_ok_and(|mut d| d.next().is_none());
    if com_nome || vazia || servidor::achar_exe(&escolhida.to_string_lossy()).is_ok() {
        escolhida.to_path_buf()
    } else {
        escolhida.join("llama.cpp")
    }
}

fn cancelado(app: &AppHandle) -> Result<(), String> {
    if app.state::<Instalacao>().cancelar.load(Ordering::SeqCst) {
        Err("Instalação cancelada.".into())
    } else {
        Ok(())
    }
}

fn executar(app: &AppHandle) -> Result<String, String> {
    let pasta = pasta_llama(app).ok_or("Escolha a pasta do llama.cpp nas configurações.")?;
    if pasta.join("llama-server.exe").is_file() {
        return Err("A pasta do llama.cpp tem o llama-server.exe direto. Para instalar sozinho, cada versão precisa ficar numa subpasta (b12977, b13368...).".into());
    }
    // Antes de baixar centenas de MB para descobrir no teste que ele não abre
    if falta_vc() {
        return Err("Falta o Visual C++ Redistributable da Microsoft, que o llama.cpp usa. Instale-o e tente de novo.".into());
    }
    // Na primeira instalação ninguém consultou o GitHub ainda
    if crate::atualizacao::alvo(app).is_none() {
        crate::atualizacao::conferir(app)?;
    }
    let (versao, build) = crate::atualizacao::alvo(app).ok_or("O GitHub não informou a versão estável do llama.cpp.")?;
    let destino = pasta.join(format!("b{build}"));
    if destino.join("llama-server.exe").is_file() {
        return Err(format!("A b{build} já está instalada."));
    }

    let ativos = ativos(build)?;
    let plano = escolher(build, &ativos, versao_cuda_driver())?;
    cancelado(app)?;

    let prov = pasta.join(PROVISORIA);
    limpar_restos(&pasta);
    std::fs::create_dir_all(&prov).map_err(|e| format!("Não foi possível criar a pasta provisória: {e}"))?;

    // O runtime do CUDA só vem quando ainda não existe a pasta daquela versão
    let cuda = plano.cuda.as_ref().map(|(v, a)| (v.clone(), a.clone(), pasta.join(format!("cuda-{v}"))));
    let cudart = cuda.as_ref().filter(|(_, _, dir)| !dir.is_dir()).map(|(v, a, _)| (v.clone(), a.clone()));
    let mut arquivos = vec![plano.llama.clone()];
    if let Some((_, a)) = &cudart {
        arquivos.push(a.clone());
    }

    // Zip + extraído cabem com folga em 3 vezes o tamanho dos zips
    let precisa = arquivos.iter().map(|a| a.tamanho).sum::<u64>() * 3 + 512 * 1024 * 1024;
    if let Some(livre) = livre_em(&pasta) {
        if livre < precisa {
            return Err(format!(
                "Pouco espaço em disco: a instalação precisa de ~{:.1} GB livres na pasta do llama.cpp, e há {:.1} GB.",
                precisa as f64 / 1e9,
                livre as f64 / 1e9
            ));
        }
    }

    for a in &arquivos {
        let zip = prov.join(&a.nome);
        baixar(app, a, &zip)?;
        fase(app, Progresso::Conferindo);
        if sha256(&zip)? != a.sha256 {
            return Err(format!("O arquivo {} chegou diferente do que o GitHub informa (SHA-256). Nada foi instalado.", a.nome));
        }
        cancelado(app)?;
    }

    fase(app, Progresso::Extraindo);
    let nova = prov.join(format!("b{build}"));
    extrair(app, &prov.join(&plano.llama.nome), &nova)?;
    if let Some((v, a)) = &cudart {
        extrair(app, &prov.join(&a.nome), &prov.join(format!("cuda-{v}")))?;
    }
    let marca = Marca { cuda: cuda.as_ref().map(|(v, _, _)| v.clone()) };
    std::fs::write(nova.join(MARCA), serde_json::to_string(&marca).unwrap_or_default()).map_err(|e| e.to_string())?;
    cancelado(app)?;

    fase(app, Progresso::Testando);
    let dir_cuda = cuda.as_ref().map(|(v, _, dir)| if dir.is_dir() { dir.clone() } else { prov.join(format!("cuda-{v}")) });
    testar(&nova.join("llama-server.exe"), dir_cuda.as_deref(), cuda.is_some())?;

    // Daqui em diante é só renomear: a versão aparece inteira, de uma vez
    if let Some((v, _)) = &cudart {
        std::fs::rename(prov.join(format!("cuda-{v}")), pasta.join(format!("cuda-{v}")))
            .map_err(|e| format!("Não foi possível mover o runtime do CUDA: {e}"))?;
    }
    std::fs::rename(&nova, &destino).map_err(|e| format!("Não foi possível mover a versão nova para o lugar: {e}"))?;

    // Instalar a nova solta a versão fixada, que fica guardada como a anterior
    let solta = soltar_fixada(app);
    let apagadas = limpar_versoes(app, &pasta, solta.as_deref());
    let cfg = app.state::<Nucleo>().config();
    if cfg.acesso_rede {
        crate::rede::liberar_firewall(cfg.porta, &destino.join("llama-server.exe"));
    }

    let mut m = format!("Instalada a {versao} (b{build}, {}).", plano.variante);
    let ligado = !matches!(app.state::<Nucleo>().estado().fase, servidor::Fase::Desligado | servidor::Fase::Erro);
    m.push_str(if ligado { " Ela entra quando o servidor for desligado e ligado de novo." } else { " Ela entra na próxima vez que o servidor ligar." });
    if let Some(v) = &plano.cuda_melhor {
        m.push_str(&format!(" Com o driver da NVIDIA atualizado, dá para usar o build para CUDA {v}."));
    }
    if let Some(v) = &solta {
        m.push_str(&format!(" A {v}, que estava fixada, ficou guardada como a anterior."));
    }
    if !apagadas.is_empty() {
        m.push_str(&format!(" Apagadas para liberar espaço: {}.", apagadas.join(", ")));
    }
    if cfg.acesso_rede {
        m.push_str(" A regra do firewall foi refeita para a versão nova.");
    }
    Ok(m)
}

// ---------- Escolha do build ----------

#[derive(Clone, Debug, PartialEq)]
pub struct Ativo {
    pub nome: String,
    pub url: String,
    pub tamanho: u64,
    pub sha256: String,
}

#[derive(Debug)]
pub struct Plano {
    /// "CUDA 13.5", "Vulkan" ou "CPU".
    pub variante: String,
    pub llama: Ativo,
    /// Versão do CUDA e o zip do runtime dela.
    pub cuda: Option<(String, Ativo)>,
    /// Build de CUDA mais novo que existe mas o driver não aceita.
    pub cuda_melhor: Option<String>,
}

fn ativos(build: u64) -> Result<Vec<Ativo>, String> {
    let url = format!("https://api.github.com/repos/ggml-org/llama.cpp/releases/tags/b{build}");
    let v: serde_json::Value =
        serde_json::from_str(&crate::atualizacao::baixar(&url)?).map_err(|_| "O GitHub respondeu algo inesperado.".to_string())?;
    let lista = v["assets"].as_array().ok_or(format!("O GitHub não listou os arquivos da b{build}."))?;
    Ok(lista
        .iter()
        .filter_map(|a| {
            let url = a["browser_download_url"].as_str()?;
            // Só arquivos do próprio llama.cpp, por https
            url.starts_with(ORIGEM).then_some(())?;
            Some(Ativo {
                nome: a["name"].as_str()?.to_string(),
                url: url.to_string(),
                tamanho: a["size"].as_u64()?,
                sha256: a["digest"].as_str()?.strip_prefix("sha256:")?.to_lowercase(),
            })
        })
        .collect())
}

fn versao(v: &str) -> Option<(u32, u32)> {
    let (a, b) = v.split_once('.')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

/// O build para esta máquina: o CUDA mais novo que o driver aceita; sem placa NVIDIA, ou com driver
/// velho demais para qualquer um, Vulkan; sem Vulkan, CPU.
pub fn escolher(build: u64, ativos: &[Ativo], driver: Option<(u32, u32)>) -> Result<Plano, String> {
    let prefixo = format!("llama-b{build}-bin-win-");
    let achar = |nome: &str| ativos.iter().find(|a| a.nome == nome).cloned();
    let mut cudas: Vec<((u32, u32), String, Ativo, Ativo)> = ativos
        .iter()
        .filter_map(|a| {
            let v = a.nome.strip_prefix(&prefixo)?.strip_prefix("cuda-")?.strip_suffix("-x64.zip")?;
            let rt = achar(&format!("cudart-llama-bin-win-cuda-{v}-x64.zip"))?;
            Some((versao(v)?, v.to_string(), a.clone(), rt))
        })
        .collect();
    cudas.sort_by_key(|c| c.0);
    let melhor = cudas.last().map(|c| (c.0, c.1.clone()));

    if let Some(d) = driver {
        if let Some((v, nome, llama, rt)) = cudas.iter().rev().find(|c| c.0 <= d).cloned() {
            let cuda_melhor = melhor.filter(|(m, _)| *m > v).map(|(_, n)| n);
            return Ok(Plano { variante: format!("CUDA {nome}"), llama, cuda: Some((nome, rt)), cuda_melhor });
        }
    }
    let cuda_melhor = driver.and(melhor.map(|(_, n)| n));
    for (sufixo, variante) in [("vulkan-x64.zip", "Vulkan"), ("cpu-x64.zip", "CPU")] {
        if let Some(llama) = achar(&format!("{prefixo}{sufixo}")) {
            return Ok(Plano { variante: variante.into(), llama, cuda: None, cuda_melhor });
        }
    }
    Err(format!("A b{build} não tem build para Windows x64."))
}

/// Versão do CUDA que o driver da NVIDIA aceita, pelo cabeçalho do nvidia-smi
/// ("CUDA UMD Version: 13.5" nos drivers novos, "CUDA Version: 12.4" nos antigos).
fn versao_cuda_driver() -> Option<(u32, u32)> {
    let s = Command::new("nvidia-smi").creation_flags(SEM_JANELA).output().ok()?;
    ler_cuda_driver(&String::from_utf8_lossy(&s.stdout))
}

fn ler_cuda_driver(texto: &str) -> Option<(u32, u32)> {
    let i = texto.find("CUDA UMD Version:").map(|i| i + 17).or_else(|| texto.find("CUDA Version:").map(|i| i + 13))?;
    let v: String = texto[i..].trim_start().chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    versao(&v)
}

// ---------- Baixar, conferir, extrair, testar ----------

fn baixar(app: &AppHandle, a: &Ativo, destino: &Path) -> Result<(), String> {
    let tam = |p: &Path| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    let agente = crate::atualizacao::agente();
    // A conexão com o GitHub às vezes cai ou fica presa: retoma de onde parou
    for _ in 0..6 {
        if tam(destino) >= a.tamanho {
            break;
        }
        cancelado(app)?;
        let _ = baixar_parte(app, &agente, a, destino);
    }
    cancelado(app)?;
    if tam(destino) != a.tamanho {
        return Err(format!("O download de {} não terminou. Confira a conexão e tente de novo.", a.nome));
    }
    Ok(())
}

/// Uma tentativa: pede o que falta (Range) e grava até acabar, cair ou o usuário cancelar.
fn baixar_parte(app: &AppHandle, agente: &ureq::Agent, a: &Ativo, destino: &Path) -> Result<(), String> {
    let ja = std::fs::metadata(destino).map(|m| m.len()).unwrap_or(0);
    let mut req = agente.get(&a.url);
    if ja > 0 {
        req = req.header("Range", format!("bytes={ja}-"));
    }
    let resp = req.call().map_err(crate::atualizacao::erro_http)?;
    // 206: continua o arquivo; 200: o servidor mandou tudo de novo
    let continua = resp.status().as_u16() == 206;
    let mut feito = if continua { ja } else { 0 };
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .append(continua)
        .truncate(!continua)
        .open(destino)
        .map_err(|e| e.to_string())?;
    let mut leitor = resp.into_body().into_reader();
    let mut buf = vec![0u8; 256 * 1024];
    let ins = app.state::<Instalacao>();
    loop {
        cancelado(app)?;
        let n = leitor.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            return Ok(());
        }
        f.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        feito += n as u64;
        *ins.progresso.lock().unwrap() =
            Progresso::Baixando { arquivo: a.nome.clone(), feito: feito.min(a.tamanho), total: a.tamanho };
    }
}

fn sha256(arquivo: &Path) -> Result<String, String> {
    let mut f = std::fs::File::open(arquivo).map_err(|e| e.to_string())?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
    }
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Extrai o zip. Caminho que sairia da pasta (../, absoluto) é recusado: o zip inteiro é rejeitado.
fn extrair(app: &AppHandle, zip: &Path, dir: &Path) -> Result<(), String> {
    let nome = zip.file_name().unwrap_or_default().to_string_lossy().to_string();
    let falha = |e: String| format!("Não foi possível extrair {nome}: {e}");
    std::fs::create_dir_all(dir).map_err(|e| falha(e.to_string()))?;
    let arquivo = std::fs::File::open(zip).map_err(|e| falha(e.to_string()))?;
    let mut z = zip::ZipArchive::new(std::io::BufReader::new(arquivo)).map_err(|e| falha(e.to_string()))?;
    for i in 0..z.len() {
        cancelado(app)?;
        let mut item = z.by_index(i).map_err(|e| falha(e.to_string()))?;
        let rel = item.enclosed_name().ok_or_else(|| falha(format!("caminho inválido ({})", String::from_utf8_lossy(item.name_raw()))))?;
        let alvo = dir.join(rel);
        if item.is_dir() {
            std::fs::create_dir_all(&alvo).map_err(|e| falha(e.to_string()))?;
            continue;
        }
        if let Some(pai) = alvo.parent() {
            std::fs::create_dir_all(pai).map_err(|e| falha(e.to_string()))?;
        }
        let mut f = std::fs::File::create(&alvo).map_err(|e| falha(e.to_string()))?;
        std::io::copy(&mut item, &mut f).map_err(|e| falha(e.to_string()))?;
    }
    Ok(())
}

/// O build novo abre e enxerga a placa? Sem as DLLs do CUDA ele nem abre (código 127, medido).
fn testar(exe: &Path, cuda: Option<&Path>, espera_cuda: bool) -> Result<(), String> {
    let mut c = Command::new(exe);
    c.arg("--list-devices").current_dir(exe.parent().unwrap_or(Path::new("."))).creation_flags(SEM_JANELA);
    if let Some(dir) = cuda {
        c.env("PATH", com_cuda(dir));
    }
    let s = c.output().map_err(|e| format!("O build novo não abriu: {e}"))?;
    let texto = String::from_utf8_lossy(&s.stdout).to_string() + &String::from_utf8_lossy(&s.stderr);
    if !s.status.success() {
        return Err(format!("O build novo não abriu (código {}). Nada foi instalado.", s.status.code().unwrap_or(-1)));
    }
    if espera_cuda && !texto.contains("CUDA") {
        return Err("O build novo abriu, mas não enxergou a placa NVIDIA. Nada foi instalado.".into());
    }
    Ok(())
}

fn com_cuda(dir: &Path) -> String {
    format!("{};{}", dir.display(), std::env::var("PATH").unwrap_or_default())
}

// ---------- Runtime compartilhado ----------

#[derive(Serialize, Deserialize, Default)]
struct Marca {
    cuda: Option<String>,
}

fn marca(versao: &Path) -> Marca {
    std::fs::read_to_string(versao.join(MARCA)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default()
}

/// PATH para o servidor desta versão, quando ela usa o runtime do CUDA compartilhado.
pub fn path_servidor(exe: &Path) -> Option<String> {
    let versao = exe.parent()?;
    let v = marca(versao).cuda?;
    let dir = versao.parent()?.join(format!("cuda-{v}"));
    dir.is_dir().then(|| com_cuda(&dir))
}

// ---------- Limpeza ----------

/// Sobras de uma instalação interrompida (app fechado no meio, PC desligado).
pub fn limpar_restos(pasta: &Path) {
    let _ = std::fs::remove_dir_all(pasta.join(PROVISORIA));
}

fn versoes(pasta: &Path) -> Vec<(u64, PathBuf)> {
    let mut v: Vec<(u64, PathBuf)> = std::fs::read_dir(pasta)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().strip_prefix('b')?.parse::<u64>().ok()?;
            e.path().join("llama-server.exe").is_file().then(|| (n, e.path()))
        })
        .collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.0));
    v
}

fn tamanho(dir: &Path) -> u64 {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => tamanho(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

/// Tira a versão fixada da configuração e devolve qual era.
fn soltar_fixada(app: &AppHandle) -> Option<String> {
    let n = app.state::<Nucleo>();
    let mut cfg = n.config();
    if cfg.versao_fixa.is_empty() {
        return None;
    }
    let era = std::mem::take(&mut cfg.versao_fixa);
    if cfg.salvar(&n.cfg_arquivo).is_ok() {
        *n.cfg.lock().unwrap() = cfg;
    }
    Some(era)
}

/// Quais versões ficam: a mais nova e a anterior, que é a guardada (a que estava fixada) ou, sem ela,
/// a segunda mais nova. A fixada atual e a que está rodando nunca saem.
pub fn manter(lista: &[(u64, PathBuf)], guardada: Option<&str>, fixa: &str) -> Vec<PathBuf> {
    let nome = |d: &PathBuf| d.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let mut fica: Vec<PathBuf> = lista.iter().take(1).map(|v| v.1.clone()).collect();
    let anterior = guardada
        .and_then(|g| lista.iter().find(|v| nome(&v.1) == g))
        .or_else(|| lista.get(MANTER - 1))
        .map(|v| v.1.clone());
    fica.extend(anterior);
    fica.extend(lista.iter().filter(|v| !fixa.is_empty() && nome(&v.1) == fixa).map(|v| v.1.clone()));
    fica
}

/// Apaga as versões além da mais nova e da anterior (nunca a que está rodando nem a fixada) e os
/// cuda-<versão> que nenhuma versão guardada usa. Devolve o que apagou, com o tamanho.
fn limpar_versoes(app: &AppHandle, pasta: &Path, guardada: Option<&str>) -> Vec<String> {
    let rodando = app.state::<Nucleo>().estado().pid.and_then(crate::memoria::caminho).map(|c| c.to_lowercase());
    let fixa = app.state::<Nucleo>().config().versao_fixa;
    let mut apagadas = Vec::new();
    let lista = versoes(pasta);
    let fica = manter(&lista, guardada, &fixa);
    for (_, dir) in lista.iter().filter(|v| !fica.contains(&v.1)) {
        let em_uso = rodando.as_ref().is_some_and(|r| r.starts_with(&dir.to_string_lossy().to_lowercase()));
        if em_uso {
            continue;
        }
        let mb = tamanho(dir) as f64 / MIB;
        if std::fs::remove_dir_all(dir).is_ok() {
            apagadas.push(format!("{} ({mb:.0} MB)", dir.file_name().unwrap_or_default().to_string_lossy()));
        }
    }
    let usados: Vec<String> = versoes(pasta).iter().filter_map(|(_, d)| marca(d).cuda).collect();
    for e in std::fs::read_dir(pasta).into_iter().flatten().flatten() {
        let nome = e.file_name().to_string_lossy().to_string();
        let Some(v) = nome.strip_prefix("cuda-") else { continue };
        if e.path().is_dir() && !usados.iter().any(|u| u == v) {
            let mb = tamanho(&e.path()) as f64 / MIB;
            if std::fs::remove_dir_all(e.path()).is_ok() {
                apagadas.push(format!("{nome} ({mb:.0} MB)"));
            }
        }
    }
    apagadas
}

pub(crate) fn livre_em(pasta: &Path) -> Option<u64> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let largo: Vec<u16> = pasta.as_os_str().to_string_lossy().encode_utf16().chain(std::iter::once(0)).collect();
    let mut livre = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(largo.as_ptr(), &mut livre, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(livre)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ativo(nome: &str) -> Ativo {
        Ativo { nome: nome.into(), url: format!("{ORIGEM}x/{nome}"), tamanho: 1, sha256: "0".into() }
    }

    fn release() -> Vec<Ativo> {
        [
            "cudart-llama-bin-win-cuda-12.4-x64.zip",
            "cudart-llama-bin-win-cuda-13.5-x64.zip",
            "llama-b13368-bin-win-cpu-x64.zip",
            "llama-b13368-bin-win-cuda-12.4-x64.zip",
            "llama-b13368-bin-win-cuda-13.5-x64.zip",
            "llama-b13368-bin-win-cuda-13.5-arm64.zip",
            "llama-b13368-bin-win-vulkan-x64.zip",
        ]
        .iter()
        .map(|n| ativo(n))
        .collect()
    }

    #[test]
    fn primeira_instalacao_nao_mistura_com_outros_arquivos() {
        let base = std::env::temp_dir().join(format!("llm-tray-pasta-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let cria = |p: &str| {
            let d = base.join(p);
            std::fs::create_dir_all(&d).unwrap();
            d
        };
        let vazia = cria("vazia");
        assert_eq!(pasta_nova(&vazia), vazia);
        let usada = cria("usada");
        std::fs::write(usada.join("foto.jpg"), "x").unwrap();
        assert_eq!(pasta_nova(&usada), usada.join("llama.cpp"));
        let nome = cria("Llama.cpp");
        std::fs::write(nome.join("leia.txt"), "x").unwrap();
        assert_eq!(pasta_nova(&nome), nome);
        let tem = cria("tem");
        std::fs::create_dir_all(tem.join("b13368")).unwrap();
        std::fs::write(tem.join("b13368").join("llama-server.exe"), "x").unwrap();
        assert_eq!(pasta_nova(&tem), tem);
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn escolhe_o_cuda_mais_novo_que_o_driver_aceita() {
        let p = escolher(13368, &release(), Some((13, 5))).unwrap();
        assert_eq!(p.variante, "CUDA 13.5");
        assert_eq!(p.llama.nome, "llama-b13368-bin-win-cuda-13.5-x64.zip");
        assert_eq!(p.cuda.unwrap().1.nome, "cudart-llama-bin-win-cuda-13.5-x64.zip");
        assert_eq!(p.cuda_melhor, None);
        // Driver com CUDA mais novo que qualquer build também serve
        assert_eq!(escolher(13368, &release(), Some((13, 9))).unwrap().variante, "CUDA 13.5");
    }

    #[test]
    fn driver_velho_cai_no_12_4_e_avisa() {
        let p = escolher(13368, &release(), Some((13, 1))).unwrap();
        assert_eq!(p.variante, "CUDA 12.4");
        assert_eq!(p.cuda_melhor.as_deref(), Some("13.5"));
    }

    #[test]
    fn sem_nvidia_vai_de_vulkan_e_sem_vulkan_de_cpu() {
        let p = escolher(13368, &release(), None).unwrap();
        assert_eq!(p.variante, "Vulkan");
        assert!(p.cuda.is_none() && p.cuda_melhor.is_none());
        let sem_vulkan: Vec<Ativo> = release().into_iter().filter(|a| !a.nome.contains("vulkan")).collect();
        assert_eq!(escolher(13368, &sem_vulkan, None).unwrap().variante, "CPU");
        // Driver anterior a qualquer CUDA do build
        let p = escolher(13368, &release(), Some((11, 8))).unwrap();
        assert_eq!(p.variante, "Vulkan");
        assert_eq!(p.cuda_melhor.as_deref(), Some("13.5"));
    }

    #[test]
    fn cuda_sem_runtime_nao_conta() {
        let sem_rt: Vec<Ativo> = release().into_iter().filter(|a| a.nome != "cudart-llama-bin-win-cuda-13.5-x64.zip").collect();
        assert_eq!(escolher(13368, &sem_rt, Some((13, 5))).unwrap().variante, "CUDA 12.4");
    }

    #[test]
    fn guarda_a_que_estava_fixada_como_anterior() {
        let l: Vec<(u64, PathBuf)> = [14000, 13368, 12977, 12000].iter().map(|n| (*n, PathBuf::from(format!("b{n}")))).collect();
        let nomes = |v: Vec<PathBuf>| v.iter().map(|p| p.to_string_lossy().to_string()).collect::<Vec<_>>();
        // Sem fixada: a mais nova e a segunda
        assert_eq!(nomes(manter(&l, None, "")), ["b14000", "b13368"]);
        // A fixada que o Instalar soltou fica como a anterior, no lugar da segunda
        assert_eq!(nomes(manter(&l, Some("b12977"), "")), ["b14000", "b12977"]);
        // Uma fixada que continua fixada nunca sai
        assert_eq!(nomes(manter(&l, None, "b12000")), ["b14000", "b13368", "b12000"]);
    }

    #[test]
    fn le_o_cuda_do_cabecalho_do_nvidia_smi() {
        assert_eq!(ler_cuda_driver("| NVIDIA-SMI 621.14   KMD Version: 621.14   CUDA UMD Version: 13.5     |"), Some((13, 5)));
        assert_eq!(ler_cuda_driver("| NVIDIA-SMI 551.86   Driver Version: 551.86   CUDA Version: 12.4     |"), Some((12, 4)));
        assert_eq!(ler_cuda_driver("sem placa"), None);
    }
}
