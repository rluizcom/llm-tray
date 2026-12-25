//! Configuração salva em JSON na pasta de configuração do app. Fica no Rust, e não no
//! localStorage, porque a vigia e a bandeja trabalham sem janela aberta.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// O que um modelo tem de próprio. None segue a configuração geral.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpcoesModelo {
    pub contexto: Option<u32>,
    pub perfil: Option<Perfil>,
    /// Liga o servidor com o arquivo de visão (mmproj) da pasta do modelo, se houver.
    pub visao: bool,
}

/// O que vale ao ligar um modelo: as opções dele por cima das gerais.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Efetivo {
    pub contexto: u32,
    pub perfil: Perfil,
    pub visao: bool,
}

/// Chave do modelo nas opções: o caminho, sem diferença de maiúsculas e barras (Windows).
pub fn chave_modelo(caminho: &str) -> String {
    caminho.replace('/', "\\").to_lowercase()
}

/// Quanto o modelo raciocina antes de responder. Vale como padrão do servidor: o chat do llama-server
/// e quem usa a API ainda podem pedir outra coisa por conversa.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Perfil {
    /// Sem raciocínio.
    Rapido,
    /// Raciocina até o limite de tokens e depois é obrigado a responder.
    #[default]
    Equilibrado,
    /// Sem limite.
    Pensar,
}

impl Perfil {
    pub fn nome(self) -> &'static str {
        match self {
            Perfil::Rapido => "Rápido",
            Perfil::Equilibrado => "Equilibrado",
            Perfil::Pensar => "Pensar",
        }
    }
}

/// Limite do perfil Equilibrado quando não há outro configurado.
pub const LIMITE_EQUILIBRADO: i32 = 2048;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Pasta do llama.cpp: com o llama-server.exe direto ou com uma subpasta por versão (b12977...).
    pub pasta_llama: String,
    /// Pasta dos modelos (.gguf), lida com subpastas.
    pub pasta_modelos: String,
    /// Caminho completo do modelo padrão (o "Ligar" da bandeja).
    pub modelo_padrao: String,
    pub contexto: u32,
    pub porta: u16,
    /// Cache de prompt na RAM, em MiB. O padrão do llama-server é 8192, que fez o processo crescer ~6,5 GiB.
    pub cache_ram_mib: u32,
    pub threads: u32,
    /// Perfil de raciocínio usado ao ligar.
    pub perfil: Perfil,
    /// Limite de tokens de raciocínio do perfil Equilibrado.
    pub orcamento_raciocinio: i32,
    /// RAM que tem de sobrar depois de carregar, em GiB.
    pub margem_gib: f64,
    /// RAM disponível abaixo da qual a vigia avisa.
    pub aviso_gib: f64,
    /// RAM disponível abaixo da qual a vigia desliga o servidor.
    pub critico_gib: f64,
    /// Aceita conexões de outros aparelhos (rede local e Tailscale), sempre com a chave de API.
    pub acesso_rede: bool,
    /// Chave que o servidor exige quando aceita conexões da rede. Gerada pela interface.
    pub chave_api: String,
    /// Consulta o GitHub uma vez por semana e avisa quando sai versão estável nova do llama.cpp.
    pub avisar_versao: bool,
    /// Versão do llama.cpp fixada (subpasta "b12977"), para voltar à anterior. Vazio: a mais nova.
    pub versao_fixa: String,
    /// Opções próprias de cada modelo (contexto, raciocínio, visão), pela chave do caminho.
    pub modelos_opcoes: BTreeMap<String, OpcoesModelo>,
}

/// Margem, aviso e corte padrão (GiB) pela RAM do PC: um quarto dela, e 5/8 e 3/8 disso. Vai de 2 a 8 GiB
/// de margem: 32 GB ficam com 8/5/3, 16 GB com 4/2,5/1,5 e 8 GB com 2/1,5/1. Com 8 GiB fixos, num PC de
/// 8 GB não cabia modelo nenhum. Sempre para cima, de 0,5 em 0,5 (parte da RAM fica com a placa de vídeo).
fn limites(total: u64) -> (f64, f64, f64) {
    let gib = total as f64 / (1u64 << 30) as f64;
    let meio = |v: f64| (v * 2.0).ceil() / 2.0;
    // Sem a leitura da RAM, vale o mais seguro
    let margem = if total == 0 { 8.0 } else { meio(gib / 4.0).clamp(2.0, 8.0) };
    (margem, meio(margem * 5.0 / 8.0), meio(margem * 3.0 / 8.0))
}

impl Default for Config {
    fn default() -> Self {
        let (margem_gib, aviso_gib, critico_gib) = limites(crate::memoria::ram().total);
        Self {
            pasta_llama: String::new(),
            pasta_modelos: String::new(),
            modelo_padrao: String::new(),
            contexto: 16384,
            porta: 8089,
            cache_ram_mib: 1024,
            threads: 6,
            perfil: Perfil::Equilibrado,
            orcamento_raciocinio: LIMITE_EQUILIBRADO,
            margem_gib,
            aviso_gib,
            critico_gib,
            acesso_rede: false,
            chave_api: String::new(),
            avisar_versao: true,
            versao_fixa: String::new(),
            modelos_opcoes: BTreeMap::new(),
        }
    }
}

impl Config {
    pub fn carregar(arquivo: &Path) -> Self {
        std::fs::read_to_string(arquivo).ok().and_then(|t| Self::de_json(&t)).unwrap_or_default()
    }

    /// Lê o JSON. Configuração de antes dos perfis (só com o limite de raciocínio) vira o perfil que
    /// faz o mesmo: -1 (sem limite) é o Pensar, 0 é o Rápido e um limite é o Equilibrado com ele.
    fn de_json(texto: &str) -> Option<Self> {
        let valor: serde_json::Value = serde_json::from_str(texto).ok()?;
        let mut c: Config = serde_json::from_value(valor.clone()).ok()?;
        if valor.get("perfil").is_none() {
            if let Some(o) = valor.get("orcamento_raciocinio").and_then(|v| v.as_i64()) {
                c.perfil = match o {
                    o if o < 0 => Perfil::Pensar,
                    0 => Perfil::Rapido,
                    _ => Perfil::Equilibrado,
                };
                if o <= 0 {
                    c.orcamento_raciocinio = LIMITE_EQUILIBRADO;
                }
            }
        }
        Some(c)
    }

    pub fn salvar(&self, arquivo: &Path) -> Result<(), String> {
        if let Some(pai) = arquivo.parent() {
            std::fs::create_dir_all(pai).map_err(|e| e.to_string())?;
        }
        let json = serde_json::to_string_pretty(self).map_err(|e| e.to_string())?;
        // Grava num temporário e troca, para não deixar o arquivo pela metade se o app cair
        let tmp = arquivo.with_extension("json.tmp");
        std::fs::write(&tmp, json).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, arquivo).map_err(|e| e.to_string())
    }

    /// Valores fora do razoável voltam ao padrão, e o crítico fica sempre abaixo do aviso.
    pub fn normalizar(mut self) -> Self {
        let d = Config::default();
        if !(512..=262_144).contains(&self.contexto) { self.contexto = d.contexto; }
        if self.porta < 1024 { self.porta = d.porta; }
        if self.cache_ram_mib > 65_536 { self.cache_ram_mib = d.cache_ram_mib; }
        if !(1..=256).contains(&self.threads) { self.threads = d.threads; }
        if !(64..=65_536).contains(&self.orcamento_raciocinio) { self.orcamento_raciocinio = LIMITE_EQUILIBRADO; }
        if !(0.0..=64.0).contains(&self.margem_gib) { self.margem_gib = d.margem_gib; }
        if !(0.5..=64.0).contains(&self.critico_gib) { self.critico_gib = d.critico_gib; }
        if !(self.critico_gib..=64.0).contains(&self.aviso_gib) { self.aviso_gib = self.critico_gib + 2.0; }
        // Contexto próprio fora do razoável volta a seguir o geral; opções vazias saem
        for o in self.modelos_opcoes.values_mut() {
            o.contexto = o.contexto.filter(|c| (512..=262_144).contains(c));
        }
        self.modelos_opcoes.retain(|_, o| *o != OpcoesModelo::default());
        // A rede nunca abre sem uma chave de verdade
        self.chave_api = self.chave_api.trim().to_string();
        if self.chave_api.len() < 16 { self.acesso_rede = false; }
        self
    }

    pub fn opcoes(&self, modelo: &str) -> OpcoesModelo {
        self.modelos_opcoes.get(&chave_modelo(modelo)).cloned().unwrap_or_default()
    }

    pub fn efetivo(&self, modelo: &str) -> Efetivo {
        let o = self.opcoes(modelo);
        Efetivo { contexto: o.contexto.unwrap_or(self.contexto), perfil: o.perfil.unwrap_or(self.perfil), visao: o.visao }
    }

    /// Grava as opções do modelo; tudo no padrão tira o modelo da lista.
    pub fn definir_opcoes(&mut self, modelo: &str, mut o: OpcoesModelo) {
        o.contexto = o.contexto.filter(|c| (512..=262_144).contains(c));
        if o == OpcoesModelo::default() {
            self.modelos_opcoes.remove(&chave_modelo(modelo));
        } else {
            self.modelos_opcoes.insert(chave_modelo(modelo), o);
        }
    }

    /// Pasta dos modelos: a configurada ou, se vazia, `<pasta do llama.cpp>\models`.
    pub fn modelos(&self) -> Option<PathBuf> {
        if !self.pasta_modelos.is_empty() {
            return Some(PathBuf::from(&self.pasta_modelos));
        }
        if self.pasta_llama.is_empty() {
            return None;
        }
        Some(Path::new(&self.pasta_llama).join("models"))
    }
}

#[cfg(test)]
mod tests {
    use super::{limites, Config, Perfil, LIMITE_EQUILIBRADO};

    #[test]
    fn limites_acompanham_a_ram_do_pc() {
        let gib = |g: f64| (g * (1u64 << 30) as f64) as u64;
        assert_eq!(limites(gib(63.7)), (8.0, 5.0, 3.0));
        assert_eq!(limites(gib(31.7)), (8.0, 5.0, 3.0));
        assert_eq!(limites(gib(15.7)), (4.0, 2.5, 1.5));
        assert_eq!(limites(gib(7.9)), (2.0, 1.5, 1.0));
        assert_eq!(limites(gib(3.9)), (2.0, 1.5, 1.0));
        assert_eq!(limites(0), (8.0, 5.0, 3.0));
    }

    #[test]
    fn opcoes_do_modelo_ficam_por_cima_das_gerais() {
        use super::OpcoesModelo;
        let mut c = Config { contexto: 25600, perfil: Perfil::Pensar, ..Config::default() };
        let m = r"D:\Modelos\Pub\Repo\m.gguf";
        assert_eq!(c.efetivo(m).contexto, 25600);
        c.definir_opcoes(m, OpcoesModelo { contexto: Some(8192), perfil: Some(Perfil::Rapido), visao: true });
        // Mesma chave com outra caixa e barra
        let e = c.efetivo("d:/modelos/pub/repo/M.gguf");
        assert_eq!((e.contexto, e.perfil, e.visao), (8192, Perfil::Rapido, true));
        // Contexto absurdo segue o geral; tudo no padrão sai da lista
        c.definir_opcoes(m, OpcoesModelo { contexto: Some(10), ..OpcoesModelo::default() });
        assert!(c.modelos_opcoes.is_empty());
        assert_eq!(c.efetivo(m).perfil, Perfil::Pensar);
    }

    #[test]
    fn configuracao_antiga_vira_o_perfil_que_faz_o_mesmo() {
        let c = Config::de_json(r#"{"orcamento_raciocinio": -1}"#).unwrap();
        assert_eq!((c.perfil, c.orcamento_raciocinio), (Perfil::Pensar, LIMITE_EQUILIBRADO));
        let c = Config::de_json(r#"{"orcamento_raciocinio": 0}"#).unwrap();
        assert_eq!((c.perfil, c.orcamento_raciocinio), (Perfil::Rapido, LIMITE_EQUILIBRADO));
        let c = Config::de_json(r#"{"orcamento_raciocinio": 3000}"#).unwrap();
        assert_eq!((c.perfil, c.orcamento_raciocinio), (Perfil::Equilibrado, 3000));
        // Com o perfil gravado, ele manda
        let c = Config::de_json(r#"{"perfil": "rapido", "orcamento_raciocinio": 3000}"#).unwrap();
        assert_eq!((c.perfil, c.orcamento_raciocinio), (Perfil::Rapido, 3000));
        // Configuração nova
        let c = Config::de_json("{}").unwrap();
        assert_eq!((c.perfil, c.orcamento_raciocinio), (Perfil::Equilibrado, LIMITE_EQUILIBRADO));
    }

    #[test]
    fn normaliza_limites_invertidos() {
        let c = Config { aviso_gib: 2.0, critico_gib: 3.0, ..Config::default() }.normalizar();
        assert!(c.aviso_gib > c.critico_gib);
    }

    #[test]
    fn rede_sem_chave_fica_fechada() {
        let c = Config { acesso_rede: true, chave_api: "curta".into(), ..Config::default() }.normalizar();
        assert!(!c.acesso_rede);
        let c = Config { acesso_rede: true, chave_api: "a".repeat(32), ..Config::default() }.normalizar();
        assert!(c.acesso_rede);
    }

    #[test]
    fn json_parcial_completa_com_padrao() {
        let c: Config = serde_json::from_str(r#"{"porta": 9000}"#).unwrap();
        assert_eq!(c.porta, 9000);
        assert_eq!(c.cache_ram_mib, 1024);
        assert!(c.avisar_versao);
    }
}
