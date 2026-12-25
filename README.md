<div align="center">

<img src="src-tauri/icons/128x128@2x.png" width="96" alt="">

# LLM Tray

**Modelos de IA no seu PC, com a memória sob controle.**

App de bandeja que liga e desliga o [llama.cpp](https://github.com/ggml-org/llama.cpp) oficial e protege a memória do computador.

[![Versão](https://img.shields.io/github/v/release/rluizcom/llm-tray?label=vers%C3%A3o&color=7c6bb8)](https://github.com/rluizcom/llm-tray/releases/latest)
[![Windows 10 e 11](https://img.shields.io/badge/Windows-10%20e%2011-7c6bb8)](#requisitos)
[![Licença MIT](https://img.shields.io/badge/licen%C3%A7a-MIT-7c6bb8)](LICENSE)

[**Baixar para Windows**](https://github.com/rluizcom/llm-tray/releases/latest) · [Como instalar](#instalar) · [Recursos em detalhe](docs/recursos.md) · [Compilar](docs/desenvolvimento.md)

<img src="docs/popup.png" width="350" alt="Popup do LLM Tray com um modelo ligado: perfil de raciocínio, velocidade em tokens por segundo e uso de RAM e VRAM">

</div>

## Por que usar

Um modelo local ocupa muita memória e divide o PC com o navegador e os outros programas. Quando a RAM acaba, o Windows trava. O LLM Tray existe para evitar isso.

| Recurso | O que faz |
| --- | --- |
| 🛡️&nbsp;**Protege&nbsp;a&nbsp;memória** | Confere se o modelo cabe antes de carregar e vigia a RAM do PC inteiro. Se ela estiver acabando, avisa e, no limite, desliga o modelo antes de o Windows travar. |
| 🪶&nbsp;**Quase&nbsp;não&nbsp;pesa** | Abre com o Windows só na bandeja, com ~24 MB de memória e nenhum modelo carregado. |
| ⚡&nbsp;**Instala&nbsp;tudo&nbsp;sozinho** | Baixa o llama.cpp certo para a sua placa (CUDA, Vulkan ou CPU), avisa das versões novas e volta à anterior se precisar. |
| 🔎&nbsp;**Encontra&nbsp;modelos** | Busca no Hugging Face, mostra quais cabem no seu PC e confere cada download. |
| 🧠&nbsp;**Regula&nbsp;o&nbsp;raciocínio** | Rápido, Equilibrado ou Pensar, com opções próprias para cada modelo, inclusive visão. |
| 📱&nbsp;**Funciona&nbsp;no&nbsp;celular** | Acesso opcional pela rede local e pelo Tailscale, com chave de API e regra de firewall restrita. |
| 📊&nbsp;**Mede&nbsp;a&nbsp;velocidade** | Média de cada modelo por versão do llama.cpp. O texto das conversas nunca é gravado. |

O chat é o do próprio llama.cpp, aberto no navegador. A interface do app é só em português do Brasil.

## Instalar

1. Baixe o instalador na [última versão](https://github.com/rluizcom/llm-tray/releases/latest) e abra. Não precisa de administrador.
2. No popup, clique em **Instalar o llama.cpp** e escolha onde guardá-lo.
3. Clique em **Baixar um modelo**, escolha um que caiba e aperte **Ligar**.

Já tem o llama.cpp? Use **Já tenho** e aponte as pastas.

> ⚠️ **Aviso do Windows**
>
> O instalador não tem assinatura digital, então o SmartScreen pode avisar que o app não é reconhecido. Para continuar, clique em **Mais informações** e em **Executar assim mesmo**. Antes, se quiser, confira a origem do arquivo logo abaixo.
>
> Com o **Smart App Control** do Windows 11 ligado, o LLM Tray não funciona: o Windows bloqueia o instalador e pode bloquear também o llama.cpp oficial, que não é assinado. Não recomendo desligar essa proteção só por causa do app. Para ver se ela está ligada: Segurança do Windows > Controle de aplicativos e do navegador.

<details>
<summary>Conferir a origem do instalador</summary>

<br>

Ele é feito pelo GitHub Actions a partir deste código, com atestado de origem. Com a [CLI do GitHub](https://cli.github.com):

```powershell
gh attestation verify <arquivo> -R rluizcom/llm-tray
```

</details>

## Requisitos

- **Windows 10 ou 11**, x64.
- **[Visual C++ Redistributable](https://aka.ms/vc14/vc_redist.x64.exe)** da Microsoft, que o llama.cpp usa. Muitos PCs já têm; se faltar, o app avisa e abre o download.
- **Placa NVIDIA é opcional.** Sem ela, o app usa Vulkan ou a CPU, e só conta a RAM na hora de ver o que cabe.

## Saiba mais

- [Recursos em detalhe](docs/recursos.md): limites de memória, versões, modelos, rede, pastas e comandos de linha.
- [Desenvolvimento](docs/desenvolvimento.md): compilar, testar e o que há em cada arquivo.

## Contributors

- [Robson Luiz](https://github.com/rluizcom), autor do projeto
- [Claude](https://claude.com/claude-code), da Anthropic, pelo Claude Code: apoio no código, nos testes e na documentação

## Licença

[MIT](LICENSE). As fontes em `src/fonts` (Inter, Space Grotesk e JetBrains Mono) têm licença própria, a SIL Open Font License, nos arquivos `OFL-*.txt` da mesma pasta. As licenças dos pacotes Rust que entram no executável estão em [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt), que vai junto no instalador.

Projeto independente, sem vínculo com o llama.cpp nem com o Hugging Face.
