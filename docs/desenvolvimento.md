# Desenvolvimento

[Voltar ao README](../README.md)

## Rodar e compilar

Precisa do [Rust](https://rustup.rs), das ferramentas de C++ do Visual Studio e da Tauri CLI 2 global (`npm i -g @tauri-apps/cli`), sem `node_modules` no repositório.

```powershell
tauri dev
```

```powershell
tauri build
```

O instalador NSIS (usuário atual, em português) sai em `src-tauri\target\release\bundle\nsis`. O build passa de gigas: para pôr em outra pasta, crie um `.cargo\config.toml` na raiz (o git o ignora):

```toml
[build]
target-dir = "C:/caminho/para/o/build"
```

Testes: `cargo test` na pasta `src-tauri`. O `cargo test -- --ignored` roda também o que usa a rede: baixa um GGUF de 16 MB do Hugging Face para conferir a retomada e o SHA-256.

Ícones: o do app sai de `src/assets/icon.svg` pelo `tauri icon`. Os da bandeja, um por estado, saem de `python scripts/gerar-icones-bandeja.py`.

## Instalador publicado

O instalador das versões sai do workflow [instalador.yml](../.github/workflows/instalador.yml), que só roda à mão: testa, compila, gera o atestado de origem e deixa um rascunho de release. Publicar o rascunho cria a tag.

Depois de mudar uma dependência, rode `python scripts/gerar-licencas.py`, que refaz o [THIRD-PARTY-LICENSES.txt](../THIRD-PARTY-LICENSES.txt). O workflow para se ele estiver desatualizado.

## Arquivos

| Arquivo | O que tem |
| --- | --- |
| `src-tauri/src/lib.rs` | Início, plugins, comandos da janela e comandos de linha |
| `src-tauri/src/servidor.rs` | Ligar, desligar, margem, leitura do log (pronto, tok/s, erro), adoção, Job Object |
| `src-tauri/src/vigia.rs` | Vigia de memória: aviso e corte |
| `src-tauri/src/memoria.rs` | RAM (API do Windows), VRAM (`nvidia-smi`), processos que mais ocupam |
| `src-tauri/src/bandeja.rs` | Ícone, dica e menu da bandeja |
| `src-tauri/src/janela.rs` | Popup criado sob demanda: posição junto ao ícone, altura pelo conteúdo, esconder ao perder o foco |
| `src-tauri/src/rede.rs` | Acesso de outros aparelhos: endereços do Wi-Fi e do Tailscale e a regra do firewall |
| `src-tauri/src/atualizacao.rs` | Aviso de versão nova do llama.cpp (versão estável do GitHub) |
| `src-tauri/src/instalar.rs` | Instalação da versão nova: escolha do build, download, SHA-256, extração, teste e limpeza |
| `src-tauri/src/modelos.rs` | Gerência dos modelos: busca e arquivos do Hugging Face, download com SHA-256 e retomada, apagar |
| `src-tauri/src/velocidade.rs` | Histórico de velocidade: linhas de tempo do log, arquivo e médias |
| `src-tauri/src/config.rs` | Configuração em JSON |
| `src/js/app.js` | Popup: estado, modelos, memória, configurações e altura pelo conteúdo |
| `src/js/modelos.js` | Janela "Modelos": lista da pasta, busca no Hugging Face e andamento do download |
| `src/js/velocidade.js` | Janela "Velocidade": médias por modelo e versão, limpar |
| `src/css/llm.css` | Diagramação do popup |
| `src/css/tokens.css`, `components.css`, `app.css`, `js/settings.js`, `js/boot.js` | Visual do modelo de app (tokens, moldura e cartão, barra de título sem clarão) |
