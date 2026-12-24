//! O llama-server como processo filho: achar o executável, conferir a margem de memória, ligar com as
//! opções que economizam memória, ler o log (pronto, tok/s, erro) e desligar. Também adota um servidor
//! ligado por fora (os scripts antigos), que passa a ser vigiado.

use crate::config::{Config, OpcoesModelo, Perfil};
use crate::memoria::{self, Processo, Ram, Vram, GIB, SEM_JANELA};
use crate::velocidade::{self, Historico, Resposta, Tempo};
use serde::Serialize;
use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// Quanto o modelo ocupa além do arquivo com 16k de contexto (medido no Gemma 26B IQ3_M, guia llms-locais).
const EXTRA_16K_GIB: f64 = 1.7;
/// Tempo máximo para o servidor ficar pronto.
const LIMITE_LIGAR: Duration = Duration::from_secs(180);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Fase {
    Desligado,
    Ligando,
    Ligado,
    Erro,
}

#[derive(Clone, Debug, Serialize)]
pub struct Estado {
    pub fase: Fase,
    pub modelo: Option<String>,
    pub pid: Option<u32>,
    /// Ligado por fora do app (scripts): sem log, então sem tok/s.
    pub adotado: bool,
    pub tok_s: Option<f64>,
    pub prompt_tok_s: Option<f64>,
    pub erro: Option<String>,
    /// A vigia já avisou desta queda de RAM (volta a avisar depois que a RAM sobe).
    pub avisou: bool,
    /// Ligado aceitando conexões da rede (com a chave de API).
    pub na_rede: bool,
    /// Perfil de raciocínio, contexto e visão com que o app ligou o servidor (None no adotado: não
    /// dá para saber).
    pub perfil: Option<Perfil>,
    pub contexto: Option<u32>,
    pub visao: Option<bool>,
    #[serde(skip)]
    pub desligando: bool,
    /// Abrir o chat no navegador assim que o servidor ficar pronto (--ligar --chat).
    #[serde(skip)]
    pub abrir_chat: bool,
}

impl Default for Estado {
    fn default() -> Self {
        Self {
            fase: Fase::Desligado,
            modelo: None,
            pid: None,
            adotado: false,
            tok_s: None,
            prompt_tok_s: None,
            erro: None,
            avisou: false,
            na_rede: false,
            perfil: None,
            contexto: None,
            visao: None,
            desligando: false,
            abrir_chat: false,
        }
    }
}

#[derive(Default)]
struct Cache {
    vram: Option<(Instant, Option<Vram>)>,
    maiores: Option<(Instant, Vec<Processo>)>,
}

/// Estado compartilhado do app, guardado pelo Tauri (`app.state::<Nucleo>()`).
pub struct Nucleo {
    pub cfg: Mutex<Config>,
    pub cfg_arquivo: PathBuf,
    pub log: PathBuf,
    pub estado: Mutex<Estado>,
    cache: Mutex<Cache>,
    /// Job Object com "matar ao fechar": se o app cair, o servidor cai junto e não fica sem vigia.
    job: usize,
}

impl Nucleo {
    pub fn novo(cfg_arquivo: PathBuf, log: PathBuf) -> Self {
        let cfg = Config::carregar(&cfg_arquivo).normalizar();
        Self {
            cfg: Mutex::new(cfg),
            cfg_arquivo,
            log,
            estado: Mutex::new(Estado::default()),
            cache: Mutex::new(Cache::default()),
            job: criar_job(),
        }
    }

    pub fn config(&self) -> Config {
        self.cfg.lock().unwrap().clone()
    }

    pub fn estado(&self) -> Estado {
        self.estado.lock().unwrap().clone()
    }

    /// VRAM com cache de 5 s: o nvidia-smi abre um processo a cada leitura.
    pub fn vram(&self) -> Option<Vram> {
        let mut c = self.cache.lock().unwrap();
        if let Some((t, v)) = c.vram {
            if t.elapsed() < Duration::from_secs(5) {
                return v;
            }
        }
        let v = memoria::vram();
        c.vram = Some((Instant::now(), v));
        v
    }

    pub fn limpar_cache(&self) {
        *self.cache.lock().unwrap() = Cache::default();
    }

    pub fn maiores(&self) -> Vec<Processo> {
        let mut c = self.cache.lock().unwrap();
        if let Some((t, v)) = &c.maiores {
            if t.elapsed() < Duration::from_secs(5) {
                return v.clone();
            }
        }
        let v = memoria::maiores_processos(5);
        c.maiores = Some((Instant::now(), v.clone()));
        v
    }
}

// ---------- Executável e modelos ----------

/// llama-server.exe e o nome da versão. Aceita a pasta com o exe direto ou com uma subpasta por
/// build (b12977, b13001...), e usa a mais nova.
pub fn achar_exe(pasta: &str) -> Result<(PathBuf, String), String> {
    if pasta.is_empty() {
        return Err("Escolha a pasta do llama.cpp nas configurações.".into());
    }
    let raiz = Path::new(pasta);
    let direto = raiz.join("llama-server.exe");
    if direto.is_file() {
        return Ok((direto, nome_pasta(raiz)));
    }
    if !raiz.is_dir() {
        return Err(format!("A pasta do llama.cpp não existe: {pasta}"));
    }
    versoes_llama(raiz)
        .into_iter()
        .next()
        .map(|(n, exe)| (exe, format!("b{n}")))
        .ok_or_else(|| format!("Nenhum llama-server.exe em {pasta} (nem numa subpasta b<build>)."))
}

/// As subpastas b<build> com o llama-server.exe, da mais nova para a mais velha.
pub fn versoes_llama(raiz: &Path) -> Vec<(u64, PathBuf)> {
    let mut v: Vec<(u64, PathBuf)> = std::fs::read_dir(raiz)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let nome = e.file_name().to_string_lossy().to_string();
            let n = nome.strip_prefix('b')?.parse::<u64>().ok()?;
            let exe = e.path().join("llama-server.exe");
            exe.is_file().then_some((n, exe))
        })
        .collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.0));
    v
}

/// O executável que o app usa para ligar: o da versão fixada ou, sem ela (ou se a pasta dela sumiu),
/// o da mais nova. Devolve também o nome da versão e se ela está fixada.
pub fn exe_em_uso(cfg: &Config) -> Result<(PathBuf, String, bool), String> {
    if !cfg.versao_fixa.is_empty() && !cfg.pasta_llama.is_empty() {
        let fixa = cfg.versao_fixa.strip_prefix('b').and_then(|n| n.parse::<u64>().ok());
        if let Some((n, exe)) = versoes_llama(Path::new(&cfg.pasta_llama)).into_iter().find(|v| Some(v.0) == fixa) {
            return Ok((exe, format!("b{n}"), true));
        }
    }
    achar_exe(&cfg.pasta_llama).map(|(exe, v)| (exe, v, false))
}

fn nome_pasta(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

#[derive(Clone, Debug, Serialize)]
pub struct Modelo {
    pub caminho: String,
    pub nome: String,
    /// Pasta relativa à pasta de modelos (publicador\repo).
    pub origem: String,
    pub bytes: u64,
    /// Arquivo + contexto do modelo, mais a visão quando ligada.
    pub estimativa_gib: f64,
    /// As opções próprias e o contexto e o raciocínio que valem para ele.
    pub opcoes: OpcoesModelo,
    pub contexto: u32,
    pub perfil: Perfil,
    /// Arquivo de visão (mmproj) da pasta do modelo, se houver.
    pub mmproj: Option<String>,
    pub mmproj_bytes: u64,
}

/// GGUFs da pasta de modelos, com subpastas (até 4 níveis). Visão (mmproj) e mtp não são modelos para carregar sozinhos.
pub fn listar_modelos(cfg: &Config) -> Vec<Modelo> {
    let Some(raiz) = cfg.modelos() else { return Vec::new() };
    let mut lista = Vec::new();
    juntar_gguf(&raiz, &raiz, 0, cfg, &mut lista);
    lista.sort_by(|a, b| a.nome.to_lowercase().cmp(&b.nome.to_lowercase()));
    lista
}

fn juntar_gguf(raiz: &Path, dir: &Path, nivel: u32, cfg: &Config, lista: &mut Vec<Modelo>) {
    let Ok(itens) = std::fs::read_dir(dir) else { return };
    for e in itens.flatten() {
        let p = e.path();
        if p.is_dir() {
            if nivel < 4 {
                juntar_gguf(raiz, &p, nivel + 1, cfg, lista);
            }
            continue;
        }
        let nome = e.file_name().to_string_lossy().to_string();
        let Some(base) = nome.strip_suffix(".gguf") else { continue };
        if crate::modelos::acessorio(base) {
            continue;
        }
        // Modelo dividido: aparece uma vez, pela parte 1 (é ela que o llama-server recebe), com o tamanho somado
        let (base, bytes) = match crate::modelos::parte_de(base) {
            Some((_, n, _)) if n != 1 => continue,
            Some((nome, _, _)) => {
                let partes = crate::modelos::arquivos_do_modelo(&p);
                (nome, partes.iter().filter_map(|a| std::fs::metadata(a).ok()).map(|m| m.len()).sum())
            }
            None => (base, e.metadata().map(|m| m.len()).unwrap_or(0)),
        };
        let origem = p
            .parent()
            .and_then(|pai| pai.strip_prefix(raiz).ok())
            .map(|r| r.to_string_lossy().to_string())
            .unwrap_or_default();
        let caminho = p.to_string_lossy().to_string();
        let ef = cfg.efetivo(&caminho);
        let mm = mmproj_de(&p);
        let mm_bytes = mm.as_ref().map_or(0, |m| m.1);
        let com_visao = if ef.visao { mm_bytes } else { 0 };
        lista.push(Modelo {
            nome: base.to_string(),
            origem,
            bytes,
            estimativa_gib: estimativa_gib(bytes + com_visao, ef.contexto),
            opcoes: cfg.opcoes(&caminho),
            contexto: ef.contexto,
            perfil: ef.perfil,
            mmproj: mm.map(|m| m.0.to_string_lossy().to_string()),
            mmproj_bytes: mm_bytes,
            caminho,
        });
    }
}

/// O arquivo de visão (mmproj) na pasta do modelo, com o tamanho: o Q8_0 se houver, senão o menor.
pub fn mmproj_de(modelo: &Path) -> Option<(PathBuf, u64)> {
    let mut achados: Vec<(PathBuf, u64)> = std::fs::read_dir(modelo.parent()?)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let nome = e.file_name().to_string_lossy().to_lowercase();
            (nome.contains("mmproj") && nome.ends_with(".gguf")).then(|| (e.path(), e.metadata().map(|m| m.len()).unwrap_or(0)))
        })
        .collect();
    achados.sort_by_key(|(p, b)| (!p.to_string_lossy().to_lowercase().contains("q8_0"), *b));
    achados.into_iter().next()
}

/// Tamanho do modelo, com todas as partes quando ele é dividido.
pub fn bytes_do_modelo(caminho: &Path) -> u64 {
    crate::modelos::arquivos_do_modelo(caminho).iter().filter_map(|a| std::fs::metadata(a).ok()).map(|m| m.len()).sum()
}

/// Memória que o modelo ocupa, entre RAM e VRAM: o arquivo mais o contexto. Contexto maior que 16k
/// aumenta a parte extra na proporção; menor não diminui, para não prometer folga que não foi medida.
pub fn estimativa_gib(bytes: u64, contexto: u32) -> f64 {
    bytes as f64 / GIB + EXTRA_16K_GIB * (contexto as f64 / 16384.0).max(1.0)
}

#[derive(Clone, Debug, Serialize)]
pub struct Margem {
    pub precisa_gib: f64,
    pub ram_livre_gib: f64,
    pub vram_livre_gib: f64,
    /// RAM livre + VRAM livre - margem: o que dá para carregar com folga.
    pub cabe_gib: f64,
    pub ok: bool,
}

pub fn margem(nucleo: &Nucleo, cfg: &Config, bytes: u64, contexto: u32) -> Margem {
    let ram = memoria::ram();
    let vram_livre = nucleo
        .vram()
        .map(|v| v.total_mib.saturating_sub(v.usada_mib) as f64 / 1024.0)
        .unwrap_or(0.0);
    let ram_livre = ram.disponivel as f64 / GIB;
    let precisa = estimativa_gib(bytes, contexto);
    let cabe = ram_livre + vram_livre - cfg.margem_gib;
    Margem { precisa_gib: precisa, ram_livre_gib: ram_livre, vram_livre_gib: vram_livre, cabe_gib: cabe, ok: precisa <= cabe }
}

// ---------- Ligar e desligar ----------

/// Liga o servidor com o modelo dado (ou o padrão). Roda fora da thread principal: a pergunta da
/// margem é um diálogo que bloqueia até a resposta.
pub fn ligar(app: &AppHandle, modelo: Option<String>, abrir_chat: bool) {
    let app = app.clone();
    std::thread::spawn(move || {
        if let Err(msg) = ligar_agora(&app, modelo, abrir_chat) {
            if !msg.is_empty() {
                let n = app.state::<Nucleo>();
                {
                    let mut e = n.estado.lock().unwrap();
                    if e.fase == Fase::Desligado || e.fase == Fase::Erro {
                        e.fase = Fase::Erro;
                        e.erro = Some(msg.clone());
                    }
                }
                crate::mudou(&app);
                crate::avisar(&app, &msg, true);
            }
        }
    });
}

fn ligar_agora(app: &AppHandle, modelo: Option<String>, abrir_chat: bool) -> Result<(), String> {
    let n = app.state::<Nucleo>();
    let cfg = n.config();
    {
        // Já ligado: um modelo por vez. O pedido de chat vale para o servidor que já está lá.
        let mut e = n.estado.lock().unwrap();
        match e.fase {
            Fase::Ligado => {
                drop(e);
                if abrir_chat {
                    crate::abrir_chat(app);
                }
                return Ok(());
            }
            Fase::Ligando => {
                e.abrir_chat |= abrir_chat;
                return Ok(());
            }
            _ => {}
        }
    }
    let modelo = modelo.filter(|m| !m.is_empty()).unwrap_or_else(|| cfg.modelo_padrao.clone());
    if modelo.is_empty() {
        return Err("Escolha o modelo padrão nas configurações.".into());
    }
    let arquivo = Path::new(&modelo);
    if !arquivo.is_file() {
        return Err(format!("Modelo não encontrado:\n{modelo}"));
    }
    let ef = cfg.efetivo(&modelo);
    // A visão só entra se o arquivo dela estiver na pasta do modelo
    let mmproj = if ef.visao { mmproj_de(arquivo) } else { None };
    let bytes = bytes_do_modelo(arquivo) + mmproj.as_ref().map_or(0, |m| m.1);
    let (exe, versao, _) = exe_em_uso(&cfg)?;

    let m = margem(&n, &cfg, bytes, ef.contexto);
    if !m.ok {
        use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};
        let texto = format!(
            "Pouca memória para carregar o modelo com folga.\n\nPrecisa: ~{} GiB\nLivre: {} GiB de RAM + {} GiB de VRAM, menos {} GiB de margem = {} GiB\n\nFeche alguma coisa (o navegador pesa) e tente de novo. Carregar mesmo assim pode travar o PC.",
            memoria::num(m.precisa_gib),
            memoria::num(m.ram_livre_gib),
            memoria::num(m.vram_livre_gib),
            memoria::num(cfg.margem_gib),
            memoria::num(m.cabe_gib)
        );
        let mut d = app
            .dialog()
            .message(texto)
            .title("LLM Tray")
            .kind(MessageDialogKind::Warning)
            .buttons(MessageDialogButtons::OkCancelCustom("Carregar mesmo assim".into(), "Cancelar".into()));
        if let Some(w) = crate::janela::aberto(app) {
            d = d.parent(&w);
        }
        let sim = d.blocking_show();
        if !sim {
            return Err(String::new());
        }
    }

    let mut args: Vec<String> = vec![
        "--model".into(), modelo.clone(),
        // Na rede: todas as interfaces (Wi-Fi e Tailscale juntos, e o IP pode mudar sem religar).
        // Quem protege é a chave de API e a regra do firewall, limitada à rede local e ao Tailscale.
        "--host".into(), if cfg.acesso_rede { "0.0.0.0" } else { "127.0.0.1" }.into(),
        "--port".into(), cfg.porta.to_string(),
        "--jinja".into(),
        "-c".into(), ef.contexto.to_string(),
        "-np".into(), "1".into(),
        // Sem mmap e sem mlock: RAM estável desde a carga e nada preso que o Windows não consiga liberar
        "--load-mode".into(), "none".into(),
        "--fit".into(), "on".into(),
        "--fit-target".into(), "512".into(),
        "--threads".into(), cfg.threads.to_string(),
        "--flash-attn".into(), "auto".into(),
        "--cache-ram".into(), cfg.cache_ram_mib.to_string(),
    ];
    args.extend(args_raciocinio(ef.perfil, cfg.orcamento_raciocinio));
    if let Some((mm, _)) = &mmproj {
        args.extend(["--mmproj".into(), mm.to_string_lossy().into_owned()]);
    }

    if cfg.acesso_rede {
        // Por arquivo, e não por argumento: a linha de comando de um processo qualquer um no PC lê
        let arq = n.cfg_arquivo.with_file_name("chave-api.txt");
        std::fs::write(&arq, &cfg.chave_api).map_err(|e| format!("Não foi possível gravar a chave de API: {e}"))?;
        args.extend(["--api-key-file".into(), arq.to_string_lossy().into_owned()]);
    }

    if let Some(pai) = n.log.parent() {
        let _ = std::fs::create_dir_all(pai);
    }
    let mut cmd = Command::new(&exe);
    // Versão instalada pelo app: as DLLs do CUDA ficam numa pasta compartilhada (instalar.rs)
    if let Some(path) = crate::instalar::path_servidor(&exe) {
        cmd.env("PATH", path);
    }
    let mut filho = cmd
        .args(&args)
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .creation_flags(SEM_JANELA)
        .spawn()
        .map_err(|e| format!("Não foi possível iniciar o llama-server: {e}"))?;
    let pid = filho.id();
    {
        use std::os::windows::io::AsRawHandle;
        prender_no_job(n.job, filho.as_raw_handle() as usize);
    }
    // O que vai junto de cada resposta no histórico de velocidade
    let base = Resposta {
        em: 0,
        modelo: modelo.clone(),
        versao,
        contexto: ef.contexto,
        perfil: ef.perfil,
        visao: mmproj.is_some(),
        lidos: 0,
        ms_lendo: 0.0,
        gerados: 0,
        ms_gerando: 0.0,
    };
    {
        let mut e = n.estado.lock().unwrap();
        *e = Estado {
            fase: Fase::Ligando,
            modelo: Some(modelo),
            pid: Some(pid),
            abrir_chat,
            na_rede: cfg.acesso_rede,
            perfil: Some(ef.perfil),
            contexto: Some(ef.contexto),
            visao: Some(mmproj.is_some()),
            ..Estado::default()
        };
    }
    crate::mudou(app);

    let stderr = filho.stderr.take().expect("stderr com pipe");
    let log = n.log.clone();
    let app_leitor = app.clone();
    let leitor = std::thread::spawn(move || ler_log(&app_leitor, pid, stderr, &log, base));

    // Espera o processo sair e o leitor terminar (ele guarda o fim do log para a mensagem de erro)
    let app_fim = app.clone();
    std::thread::spawn(move || {
        let _ = filho.wait();
        let _ = leitor.join();
        terminou(&app_fim, pid);
    });

    // Se não ficar pronto no prazo, derruba
    let app_prazo = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(LIMITE_LIGAR);
        let n = app_prazo.state::<Nucleo>();
        let travado = {
            let e = n.estado.lock().unwrap();
            e.fase == Fase::Ligando && e.pid == Some(pid)
        };
        if travado {
            {
                let mut e = n.estado.lock().unwrap();
                e.erro = Some(format!("O llama-server não ficou pronto em {} s.", LIMITE_LIGAR.as_secs()));
            }
            memoria::encerrar(pid);
        }
    });
    Ok(())
}

/// Opções de raciocínio do perfil. São o padrão do servidor: um pedido ainda pode ligar o raciocínio
/// (enable_thinking) ou pedir um limite maior (thinking_budget_tokens), medido no b13368.
pub fn args_raciocinio(perfil: Perfil, limite: i32) -> Vec<String> {
    match perfil {
        Perfil::Rapido => vec!["--reasoning".into(), "off".into()],
        Perfil::Equilibrado => vec![
            "--reasoning-budget".into(),
            limite.to_string(),
            "--reasoning-budget-message".into(),
            "Thinking budget reached. Write the complete final answer now.".into(),
        ],
        Perfil::Pensar => Vec::new(),
    }
}

/// Desliga e liga de novo com o mesmo modelo, para valer uma configuração nova (o perfil).
pub fn religar(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let n = app.state::<Nucleo>();
        let e = n.estado();
        let Some(modelo) = e.modelo else { return };
        desligar(&app);
        // O processo leva um instante para sair e devolver a memória e a porta (o adotado não tem
        // thread esperando por ele: confere pelo próprio processo)
        let vivo = |pid: Option<u32>| pid.is_some_and(|p| memoria::caminho(p).is_some());
        let inicio = Instant::now();
        while (n.estado().pid.is_some() || vivo(e.pid)) && inicio.elapsed() < Duration::from_secs(20) {
            std::thread::sleep(Duration::from_millis(200));
        }
        ligar(&app, Some(modelo), false);
    });
}

/// Lê o stderr do servidor: grava no log, marca "pronto" e guarda a velocidade da última resposta,
/// também no histórico.
fn ler_log(app: &AppHandle, pid: u32, stderr: impl Read, log: &Path, base: Resposta) {
    let mut arquivo = std::fs::File::create(log).ok();
    let mut ultimas: VecDeque<String> = VecDeque::new();
    // A linha da leitura vem antes da linha da geração, da mesma resposta
    let mut leitura: Option<Tempo> = None;
    let leitor = BufReader::new(stderr);
    for linha in leitor.split(b'\n').map_while(Result::ok) {
        let linha = String::from_utf8_lossy(&linha).trim_end().to_string();
        if let Some(f) = arquivo.as_mut() {
            let _ = writeln!(f, "{linha}");
        }
        let n = app.state::<Nucleo>();
        let mut avisar = false;
        let mut chat = false;
        let mut resposta = None;
        {
            let mut e = n.estado.lock().unwrap();
            if e.pid != Some(pid) {
                break;
            }
            if e.fase == Fase::Ligando && linha.contains("listening on") {
                e.fase = Fase::Ligado;
                chat = std::mem::take(&mut e.abrir_chat);
                avisar = true;
            } else if let Some(t) = Tempo::ler(&linha) {
                if t.leitura {
                    leitura = Some(t);
                    if t.tokens >= velocidade::LEITURA_MINIMA {
                        e.prompt_tok_s = t.por_segundo();
                    }
                } else {
                    let l = leitura.take();
                    if let Some(v) = t.por_segundo() {
                        e.tok_s = Some(v);
                        resposta = Some(Resposta {
                            em: velocidade::agora(),
                            lidos: l.map_or(0, |l| l.tokens),
                            ms_lendo: l.map_or(0.0, |l| l.ms),
                            gerados: t.tokens,
                            ms_gerando: t.ms,
                            ..base.clone()
                        });
                    }
                    avisar = true;
                }
            }
        }
        // Antes do aviso, para a janela já ler o histórico com esta resposta
        if let Some(r) = resposta {
            let _ = app.state::<Historico>().gravar(&r);
        }
        if avisar {
            crate::mudou(app);
        }
        if chat {
            crate::abrir_chat(app);
        }
        if ultimas.len() == 6 {
            ultimas.pop_front();
        }
        ultimas.push_back(linha);
    }
    // Guarda o fim do log para explicar um erro de carga
    let n = app.state::<Nucleo>();
    let mut e = n.estado.lock().unwrap();
    if e.pid == Some(pid) && e.fase == Fase::Ligando && e.erro.is_none() {
        let fim: Vec<String> = ultimas.into_iter().filter(|l| !l.trim().is_empty()).collect();
        e.erro = Some(format!("O llama-server fechou ao carregar.\n\n{}", fim.join("\n")));
    }
}

/// O processo saiu (desligado, caiu ou não subiu).
fn terminou(app: &AppHandle, pid: u32) {
    let n = app.state::<Nucleo>();
    {
        let mut e = n.estado.lock().unwrap();
        if e.pid != Some(pid) {
            return;
        }
        let de_proposito = e.desligando;
        let carregando = e.fase == Fase::Ligando;
        if !de_proposito && (carregando || e.erro.is_some()) {
            e.fase = Fase::Erro;
            if e.erro.is_none() {
                e.erro = Some("O llama-server fechou ao carregar.".into());
            }
        } else if !de_proposito {
            e.fase = Fase::Erro;
            e.erro = Some("O llama-server fechou sozinho.".into());
        } else {
            *e = Estado::default();
        }
        e.pid = None;
    }
    crate::mudou(app);
}

/// Desliga o servidor, do app ou adotado.
pub fn desligar(app: &AppHandle) {
    // App recém-aberto com --desligar: a vigia ainda não adotou o servidor ligado por fora
    adotar_existente(app);
    let n = app.state::<Nucleo>();
    let (pid, adotado) = {
        let mut e = n.estado.lock().unwrap();
        e.desligando = true;
        (e.pid, e.adotado)
    };
    if let Some(pid) = pid {
        memoria::encerrar(pid);
    }
    if adotado || pid.is_none() {
        // Sem thread esperando o processo: o estado volta aqui mesmo
        *n.estado.lock().unwrap() = Estado::default();
    }
    crate::mudou(app);
}

/// Limpa um erro mostrado (volta a "desligado").
pub fn limpar_erro(app: &AppHandle) {
    let n = app.state::<Nucleo>();
    {
        let mut e = n.estado.lock().unwrap();
        if e.fase == Fase::Erro {
            *e = Estado::default();
        }
    }
    crate::mudou(app);
}

// ---------- Servidor ligado por fora ----------

/// Procura um llama-server da pasta configurada que o app não ligou e passa a vigiá-lo.
pub fn adotar_existente(app: &AppHandle) {
    let n = app.state::<Nucleo>();
    let cfg = n.config();
    if cfg.pasta_llama.is_empty() {
        return;
    }
    {
        let e = n.estado.lock().unwrap();
        if e.fase != Fase::Desligado {
            return;
        }
    }
    let raiz = cfg.pasta_llama.to_lowercase();
    // O teste do build novo na instalação (--list-devices, na pasta provisória) não é servidor
    let provisoria = crate::instalar::PROVISORIA.to_lowercase();
    let achado = memoria::processos()
        .into_iter()
        .filter(|(_, nome)| nome.eq_ignore_ascii_case("llama-server"))
        .find(|(pid, _)| {
            memoria::caminho(*pid).is_some_and(|c| {
                let c = c.to_lowercase();
                c.starts_with(&raiz) && !c.contains(&provisoria)
            })
        });
    let Some((pid, _)) = achado else { return };
    // Enquanto carrega, a API não responde: fica "ligando" até a sondagem achar o modelo
    let modelo = modelo_do_servidor(&cfg);
    let fase = if modelo.is_some() { Fase::Ligado } else { Fase::Ligando };
    {
        let mut e = n.estado.lock().unwrap();
        if e.fase != Fase::Desligado {
            return;
        }
        *e = Estado { fase, modelo, pid: Some(pid), adotado: true, ..Estado::default() };
    }
    crate::mudou(app);
}

/// Servidor adotado ainda carregando: pergunta de novo pelo modelo, que só aparece quando ele fica pronto.
pub fn sondar_adotado(app: &AppHandle) {
    let n = app.state::<Nucleo>();
    let cfg = n.config();
    {
        let e = n.estado.lock().unwrap();
        if !e.adotado || e.fase != Fase::Ligando {
            return;
        }
    }
    let Some(modelo) = modelo_do_servidor(&cfg) else { return };
    {
        let mut e = n.estado.lock().unwrap();
        if !e.adotado || e.fase != Fase::Ligando {
            return;
        }
        e.modelo = Some(modelo);
        e.fase = Fase::Ligado;
    }
    crate::mudou(app);
}

/// Nome do modelo pela API do servidor (/v1/models), para o servidor adotado.
fn modelo_do_servidor(cfg: &Config) -> Option<String> {
    let corpo = http_get(cfg.porta, "/v1/models", &cfg.chave_api)?;
    let v: serde_json::Value = serde_json::from_str(&corpo).ok()?;
    v["data"][0]["id"].as_str().or_else(|| v["models"][0]["model"].as_str()).map(String::from)
}

/// GET local. A chave vai sempre que houver: um servidor sem chave ignora o cabeçalho.
fn http_get(porta: u16, caminho: &str, chave: &str) -> Option<String> {
    let end = std::net::SocketAddr::from(([127, 0, 0, 1], porta));
    let mut s = std::net::TcpStream::connect_timeout(&end, Duration::from_millis(800)).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(2))).ok()?;
    let auth = if chave.is_empty() { String::new() } else { format!("Authorization: Bearer {chave}\r\n") };
    write!(s, "GET {caminho} HTTP/1.0\r\nHost: 127.0.0.1\r\n{auth}Connection: close\r\n\r\n").ok()?;
    let mut resp = String::new();
    s.read_to_string(&mut resp).ok()?;
    let (cab, corpo) = resp.split_once("\r\n\r\n")?;
    cab.starts_with("HTTP/1.1 200").then(|| corpo.to_string()).or_else(|| cab.starts_with("HTTP/1.0 200").then(|| corpo.to_string()))
}

/// RAM do servidor (working set), se ligado.
pub fn ram_servidor(e: &Estado) -> Option<u64> {
    e.pid.and_then(memoria::working_set)
}

pub fn ram_agora() -> Ram {
    memoria::ram()
}

// ---------- Job Object ----------

fn criar_job() -> usize {
    use windows_sys::Win32::System::JobObjects::{
        CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    unsafe {
        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job.is_null() {
            return 0;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        job as usize
    }
}

fn prender_no_job(job: usize, processo: usize) {
    use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
    if job != 0 {
        unsafe { AssignProcessToJobObject(job as _, processo as _) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usa_a_versao_fixada_e_volta_a_mais_nova_se_ela_sumir() {
        let raiz = std::env::temp_dir().join("llm-tray-teste-versoes");
        let _ = std::fs::remove_dir_all(&raiz);
        for v in ["b12977", "b13368", "b9000"] {
            std::fs::create_dir_all(raiz.join(v)).unwrap();
            std::fs::write(raiz.join(v).join("llama-server.exe"), "falso").unwrap();
        }
        // Sem exe: não conta como versão
        std::fs::create_dir_all(raiz.join("b20000")).unwrap();
        let ordem: Vec<u64> = versoes_llama(&raiz).into_iter().map(|v| v.0).collect();
        assert_eq!(ordem, [13368, 12977, 9000]);

        let cfg = |fixa: &str| Config { pasta_llama: raiz.to_string_lossy().into(), versao_fixa: fixa.into(), ..Config::default() };
        assert_eq!(exe_em_uso(&cfg("")).map(|r| (r.1, r.2)), Ok(("b13368".into(), false)));
        assert_eq!(exe_em_uso(&cfg("b12977")).map(|r| (r.1, r.2)), Ok(("b12977".into(), true)));
        // Fixada que sumiu: a mais nova
        assert_eq!(exe_em_uso(&cfg("b11111")).map(|r| (r.1, r.2)), Ok(("b13368".into(), false)));
        let _ = std::fs::remove_dir_all(&raiz);
    }

    #[test]
    fn acha_a_visao_na_pasta_preferindo_o_q8() {
        let dir = std::env::temp_dir().join("llm-tray-teste-mmproj");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let modelo = dir.join("m.i1-IQ3_M.gguf");
        std::fs::write(&modelo, "m").unwrap();
        assert!(mmproj_de(&modelo).is_none());
        std::fs::write(dir.join("m.mmproj-f16.gguf"), "x".repeat(30)).unwrap();
        std::fs::write(dir.join("mmproj-BF16.gguf"), "x".repeat(20)).unwrap();
        // Sem Q8_0: o menor
        assert!(mmproj_de(&modelo).unwrap().0.ends_with("mmproj-BF16.gguf"));
        std::fs::write(dir.join("m.mmproj-Q8_0.gguf"), "x".repeat(25)).unwrap();
        assert_eq!(mmproj_de(&modelo).unwrap(), (dir.join("m.mmproj-Q8_0.gguf"), 25));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cada_perfil_passa_as_suas_opcoes() {
        use crate::config::Perfil;
        assert_eq!(args_raciocinio(Perfil::Rapido, 1500), ["--reasoning", "off"]);
        let eq = args_raciocinio(Perfil::Equilibrado, 1500);
        assert_eq!(&eq[..2], ["--reasoning-budget", "1500"]);
        assert_eq!(eq[2], "--reasoning-budget-message");
        assert!(args_raciocinio(Perfil::Pensar, 1500).is_empty());
    }

    #[test]
    fn estimativa_cresce_so_acima_de_16k() {
        let g = GIB as u64;
        assert!((estimativa_gib(10 * g, 16384) - 11.7).abs() < 1e-9);
        assert!((estimativa_gib(10 * g, 8192) - 11.7).abs() < 1e-9);
        assert!((estimativa_gib(10 * g, 32768) - 13.4).abs() < 1e-9);
    }
}
