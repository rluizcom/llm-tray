//! Configuração salva em JSON na pasta de configuração do app. Fica no Rust, e não no
//! localStorage, porque a vigia e a bandeja trabalham sem janela aberta.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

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
    /// Tokens de raciocínio; -1 sem limite, 0 desliga.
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
}

impl Default for Config {
    fn default() -> Self {
        Self {
            pasta_llama: String::new(),
            pasta_modelos: String::new(),
            modelo_padrao: String::new(),
            contexto: 16384,
            porta: 8089,
            cache_ram_mib: 1024,
            threads: 6,
            orcamento_raciocinio: -1,
            margem_gib: 8.0,
            aviso_gib: 5.0,
            critico_gib: 3.0,
            acesso_rede: false,
            chave_api: String::new(),
            avisar_versao: true,
        }
    }
}

impl Config {
    pub fn carregar(arquivo: &Path) -> Self {
        std::fs::read_to_string(arquivo)
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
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
        if self.orcamento_raciocinio < -1 { self.orcamento_raciocinio = -1; }
        if !(0.0..=64.0).contains(&self.margem_gib) { self.margem_gib = d.margem_gib; }
        if !(0.5..=64.0).contains(&self.critico_gib) { self.critico_gib = d.critico_gib; }
        if !(self.critico_gib..=64.0).contains(&self.aviso_gib) { self.aviso_gib = self.critico_gib + 2.0; }
        // A rede nunca abre sem uma chave de verdade
        self.chave_api = self.chave_api.trim().to_string();
        if self.chave_api.len() < 16 { self.acesso_rede = false; }
        self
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
    use super::Config;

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
