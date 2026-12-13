# Modelo App Tauri

Modelo de app desktop Windows em Tauri 2 com o visual do My Claude Code Memories: barra de título nativa pintada na cor da interface, moldura com um cartão arredondado no meio, tema claro/escuro (ou o do Windows) e uma cor de destaque escolhida por um número só.

A tela que abre é um guia de estilo vivo com todos os componentes. Num app real ela sai (`css/demo.css`, `js/app.js` e o conteúdo do `index.html`), e o resto fica.

## Começar um app novo

1. **Use this template** no GitHub (ou clone) e troque o nome em todos os lugares onde aparece `modelo-app-tauri` / `modelo_app_tauri` / `Modelo App Tauri`:
   - `src-tauri/Cargo.toml`: `name`, `description`, `repository` e o `name` da `[lib]` (`<nome>_lib`);
   - `src-tauri/src/main.rs`: `<nome>_lib::run()`;
   - `src-tauri/tauri.conf.json`: `productName`, `identifier`, `title` da janela e `shortDescription`;
   - `.cargo/config.toml`: `target-dir = "C:/build/cargo-target/<projeto>"`;
   - `src/index.html`: `<title>` e a marca da lateral.
2. Troque o ícone: um SVG em `src/assets/icon.svg` e `tauri icon src/assets/icon.svg -o src-tauri/icons` (depois apague `icons/android` e `icons/ios`).
3. Se quiser outro destaque padrão, mude `--accent-h` em `src/css/tokens.css` e `accent` em `DEFAULTS` de `src/js/settings.js`.

## Rodar e compilar

Tauri CLI global (`npm i -g @tauri-apps/cli`), sem `node_modules` no repositório. O build do Rust vai para `C:\build\cargo-target\<projeto>` pelo `.cargo/config.toml`: nunca dentro do repo.

```powershell
tauri dev
```

```powershell
tauri build
```

O instalador NSIS (usuário atual, em português) sai em `C:\build\cargo-target\<projeto>\release\bundle\nsis`.

## Como o visual funciona

**Barra de título.** É a nativa do Windows, com fundo, texto e borda trocados pelo DWM (`DwmSetWindowAttribute`): ficam de graça os botões, o Snap Layouts, o arrasto, o duplo clique e o menu do sistema. O JS lê `--surface`, `--text` e `--border` do CSS calculado, converte para `#rrggbb` num canvas 1x1 (`solid()`) e chama `set_title_bar_colors`. A barra acompanha a troca de tema no app e, no tema "sistema", a troca de claro/escuro do Windows. Sem foco, o título vai para `--muted`, como faria a barra padrão. No Windows 10 os atributos não existem e a barra fica a padrão. Com alto contraste ligado, o Windows ignora as cores e usa as do tema de contraste.

**Sem clarão ao abrir.** A janela nasce oculta (`"visible": false`). O `boot.js`, no `<head>`, aplica o tema e o destaque salvos antes da primeira pintura. A primeira chamada a `set_title_bar_colors` também pinta o fundo do WebView com `--surface` e só então mostra a janela. Se a página falhar antes de pintar, um temporizador no Rust mostra a janela depois de 3 s.

**Moldura e cartão.** `.app` tem o fundo `--surface`, o mesmo da barra, da lateral, do painel e da barra de status. A área principal (`.main`) é um cartão com raio de 20px (`--radius-lg`) e fundo `--bg`, sem borda e sem sombra: a diferença de tom separa sozinha. Quem rola são as áreas internas, nunca a janela.

**Tokens** (`css/tokens.css`). Os valores comuns vêm da fonte única dos projetos do Robson, tirada do site rluiz.com: cores, fontes (Inter, Space Grotesk e JetBrains Mono, embarcadas em `src/fonts`), espaços, raios e movimento. São do app a escala de tamanhos, com base de 13px, as predefinições de destaque, `--warn` e `--danger`. As superfícies vão de `--bg` a `--surface-3`. O destaque sai de um só número, `--accent-h` (matiz OKLCH, Lavanda 295 por padrão), com croma `--accent-c` de 0.1. Dele vêm `--accent-soft`, `--accent-line` e `--focus`. A luminosidade é 0.78 no escuro e 0.48 no claro, e as sete predefinições passam de 4.5:1 nos dois temas (a menor é 5.63:1, Ciano no claro sobre `--bg`). Sem `data-theme`, o tema segue o Windows. Cores próprias de cada app (tipos, categorias) ficam num bloco do app, não aqui.

**Alto contraste.** Em `forced-colors`, foco, seleção, amostras e progresso voltam por `outline` e `Highlight`, e o cartão ganha borda.

## Arquivos

| Arquivo | O que tem |
| --- | --- |
| `src/css/tokens.css` | Cores, fontes, espaços, raios, movimento, nos dois temas |
| `src/css/components.css` | Botões, campos, lista, selos, chip, segmentado, amostras, avisos, números, progresso, grupo recolhível, rolagem |
| `src/css/app.css` | Moldura: grade, lateral, cartão, ferramentas flutuantes, menu, painel com alça, barra de status, diálogos |
| `src/css/demo.css` | Só a diagramação da demonstração |
| `src/js/boot.js` | Tema e destaque antes da primeira pintura |
| `src/js/api.js` | Chamadas ao Rust |
| `src/js/settings.js` | Configuração salva, `applyAppearance`, `solid`, pintura da barra, controles de aparência |
| `src/js/resize.js` | Alça do painel da direita |
| `src/js/app.js` | Liga a demonstração |
| `src-tauri/src/lib.rs` | `set_window_theme`, `set_title_bar_colors`, estado da janela |
