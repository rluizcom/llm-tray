# LLM Tray

App de bandeja para Windows que liga e desliga o [llama.cpp](https://github.com/ggml-org/llama.cpp) oficial (`llama-server`) e protege o PC de travar por falta de memória. Feito para quem roda modelo local num PC de uso diário, com o navegador e outros apps abertos ao mesmo tempo.

<p align="center">
  <img src="docs/popup.png" width="496" alt="Popup do LLM Tray com um modelo ligado: perfil de raciocínio, velocidade em tokens por segundo e uso de RAM e VRAM">
</p>

- **Abre com o Windows sem carregar modelo nenhum.** Só na bandeja, ocupa ~24 MB de memória privada.
- **Liga com as opções que economizam memória:**
  - `--load-mode none`: sem mmap e sem mlock, então nada fica preso na RAM;
  - `--fit on` e `-np 1`;
  - `--cache-ram` limitado a 1024 MiB. O padrão do servidor é 8192, que fez o processo crescer ~6,5 GiB numa bateria de testes.
- **Confere a margem antes de carregar.** O modelo (arquivo + contexto) tem de caber na RAM livre mais a VRAM livre, deixando uma margem sobrando: um quarto da RAM do PC, de 2 a 8 GiB. Se não couber, pergunta antes de carregar.
- **Vigia a RAM do PC inteiro** a cada 3 s, desde a carga. Num PC de 32 GB:
  - abaixo de 5 GiB disponíveis, avisa e mostra os programas que mais ocupam memória;
  - abaixo de 3 GiB, desliga o servidor antes de o Windows começar a paginar.

  Com 16 GB os limites são 2,5 e 1,5 GiB, e com 8 GB, 1,5 e 1 GiB. Os três se mudam nas configurações.
- **O servidor é filho do app** (Job Object): se o app fechar ou cair, o servidor cai junto e não fica sem vigia.
- **Acesso de outros aparelhos (opcional, desligado por padrão):** o servidor passa a escutar em todas as interfaces, e o celular chega pelo IP do Wi-Fi ou pelo do Tailscale. Exige uma chave de API gerada pelo app, passada ao servidor por arquivo (não aparece na linha de comando). O botão "Liberar no firewall" cria uma regra de entrada só para a sub-rede local e a faixa do Tailscale (100.64.0.0/10), com permissão de administrador.
- **Servidor ligado por fora:** se achar um `llama-server` da pasta configurada que o app não ligou, ele o adota e passa a vigiar.
- **Avisa quando sai versão nova do llama.cpp:** consulta o GitHub uma vez por semana (dá para desligar) e compara o build da versão estável com o da pasta em uso. Os builds diários ficam de fora. Cada versão gera uma notificação do Windows, e o popup mostra as novidades e o botão Instalar.
- **Instala a versão nova com um clique:** escolhe o build pela placa e pelo driver (o CUDA mais novo que o driver aceita, senão Vulkan, senão CPU), baixa, confere o SHA-256 informado pelo GitHub, extrai numa pasta provisória, testa (`--list-devices`) e só então dá o nome `b<build>`. O runtime do CUDA (~530 MB, igual em todos os builds da mesma versão do CUDA) fica numa pasta `cuda-<versão>` compartilhada, passada ao servidor pelo PATH. Ficam a versão atual e a anterior; as mais velhas e os `cuda-*` sem uso são apagados.
- **Opções por modelo** ("Opções deste modelo", sob o seletor de modelo no popup): contexto, perfil de raciocínio e visão próprios, por cima das configurações gerais. Ligar (pelo popup, pela bandeja ou pelos atalhos) usa as opções do modelo, e a conta da memória usa o contexto dele e soma a visão quando ligada.
  - **Visão:** com um `mmproj` na pasta do modelo (o Q8_0 se houver, senão o menor), o servidor liga com `--mmproj`. Sem ele, "Baixar a visão" procura no repositório do modelo e no vizinho sem o "i1" (o mradermacher guarda o mmproj no repositório das quantizações estáticas), baixa com SHA-256 e já liga a visão nas opções.
  - Mudar uma opção do modelo ligado mostra o aviso de religar, que junta tudo o que só vale ao religar (perfil, contexto, visão e versão do llama.cpp).
- **Volta à versão anterior do llama.cpp:** nas configurações, "Voltar para a b<anterior>" fixa a versão anterior, sem apagar nada, e "Usar a mais nova" desfaz. Com o servidor ligado, o popup e as configurações oferecem religar com o mesmo modelo. Com o acesso pela rede ligado, a versão escolhida ganha a regra do firewall dela. A limpeza automática nunca apaga a fixada. Instalar uma versão nova solta a fixada, que fica guardada como a anterior.
- **Perfis de raciocínio** (no popup e no submenu "Raciocínio" da bandeja), escolhidos ao ligar:
  - **Rápido:** sem raciocínio (`--reasoning off`);
  - **Equilibrado:** raciocina até um limite de tokens (2.048 por padrão, nas configurações) e depois é obrigado a responder (`--reasoning-budget`);
  - **Pensar:** sem limite.

  O perfil é só o padrão do servidor: o chat do `llama-server` e quem usa a API ainda podem ligar o raciocínio ou pedir um limite maior por conversa. Trocar com o servidor ligado pergunta se religa agora, com o mesmo modelo. Uma configuração antiga, só com o limite de raciocínio, vira o perfil que faz o mesmo (-1 é o Pensar, 0 é o Rápido e um limite é o Equilibrado).
- **Gerencia os modelos** (botão "Gerenciar modelos" no popup):
  - lista os da pasta com o tamanho e se cabem agora pela regra da margem, e apaga de vez, com confirmação. Recusa apagar o modelo ligado, e se o apagado era o padrão, o padrão fica vazio;
  - busca repositórios GGUF no Hugging Face pelo nome (os mais baixados primeiro), ou abre direto um link ou `publicador/repositório`. As quantizações aparecem da menor para a maior, com o que cabe, e a maior que cabe fica destacada;
  - baixa em `<pasta dos modelos>\<publicador>\<repositório>\`, num arquivo provisório que a lista ignora, conferindo o SHA-256 enquanto grava e retomando quando a conexão cai. Só depois de conferido o arquivo ganha o nome `.gguf`;
  - modelo dividido (`-00001-of-00003.gguf`) é baixado, listado e apagado inteiro;
  - a visão (`mmproj`) se baixa pelas opções do modelo; ficam de fora as cabeças `mtp-` e os repositórios que pedem login.
- **Histórico de velocidade** (botão "Histórico de velocidade" no popup): a média de cada modelo por versão do llama.cpp, gerando e lendo, com o número de respostas e a data da última. Serve para comparar modelos e ver se uma versão nova piorou algo.
  - Cada resposta do servidor ligado pelo app vira uma linha com data, modelo, versão, contexto, perfil, tokens e tempos, venha do chat, da API ou de outro aparelho. O texto da conversa nunca é gravado.
  - A média é o total de tokens pelo total de tempo, então uma resposta curta pesa pouco. A leitura só conta com 100 tokens ou mais: com o cache de prompt, o servidor lê 1 ou 2 tokens e a velocidade sai sem sentido. O "lendo" do popup segue a mesma regra.
  - Ficam as últimas 5.000 respostas, e "Limpar histórico" apaga tudo. O servidor ligado por fora do app não entra, porque o app não lê o log dele.
- **Popup sobre a bandeja:** o clique no ícone abre, encostado nele, o estado, o modelo, a velocidade da última resposta (tok/s gerando e lendo), a RAM e a VRAM. Clicar fora ou apertar Esc esconde o popup. Escondido por 30 s, ele é destruído e o WebView2 devolve a memória (~230 MB com ele aberto).

O chat é o do próprio `llama-server`, em `http://127.0.0.1:<porta>`.

A interface é só em português do Brasil.

## Requisitos

- Windows 10 ou 11, x64.
- O llama.cpp para Windows. O app o instala na primeira vez, ou usa um que você já tenha (para placa NVIDIA, o build CUDA com as DLLs do `cudart` na mesma pasta).
- O [Visual C++ Redistributable](https://aka.ms/vc14/vc_redist.x64.exe) da Microsoft, que o llama.cpp usa. Muitos PCs já têm; se faltar, o app avisa e abre o download.
- Placa NVIDIA é opcional: sem o `nvidia-smi`, o app conta a VRAM livre como zero.

## Instalar

Baixe o `LLM-Tray_<versão>_x64-setup.exe` na [última versão](https://github.com/rluizcom/llm-tray/releases/latest) e abra. Ele instala para o usuário atual, sem precisar de administrador.

O instalador ainda não tem assinatura digital. O SmartScreen pode avisar que o app não é reconhecido, e o Smart App Control do Windows 11, onde estiver ligado, bloqueia a instalação. Não desligue essa proteção por causa dele: espere uma versão assinada ou compile pelo código.

Ele é feito pelo GitHub Actions a partir deste código. Para conferir a origem: `gh attestation verify <arquivo> -R rluizcom/llm-tray`.

Na primeira vez, clique em **Instalar o llama.cpp** e escolha onde guardá-lo: o app baixa a versão certa para a sua placa de vídeo. Se a pasta escolhida já tiver outros arquivos, ele cria uma subpasta `llama.cpp`. Depois, **Baixar um modelo** abre a busca no Hugging Face. Se você já tem o llama.cpp, **Já tenho** abre as configurações para apontar as pastas.

## Pastas

- **Pasta do llama.cpp:** pode ter o `llama-server.exe` direto ou uma subpasta por build (`b12977`, `b13001`...). Com subpastas, o app usa a mais nova, ou a fixada nas configurações.
- **Pasta dos modelos:** os `.gguf` são lidos com subpastas (até 4 níveis). Sem pasta configurada, o app usa `models` dentro da pasta do llama.cpp. Arquivos `mmproj` (visão) e `mtp-` ficam fora da lista, e um modelo dividido aparece uma vez, pela parte 1.

A configuração fica em `%APPDATA%\com.rluiz.llm-tray\config.json`, o histórico de velocidade em `velocidade.jsonl`, na mesma pasta, e o log do servidor em `%LOCALAPPDATA%\com.rluiz.llm-tray\logs\llama-server.log`.

## Comandos de linha

Valem também com o app já aberto: a segunda instância passa o comando para a primeira e fecha.

| Comando | O que faz |
| --- | --- |
| `llm-tray.exe --ligar` | Liga o modelo padrão |
| `llm-tray.exe --ligar "<arquivo.gguf>"` | Liga outro modelo |
| `llm-tray.exe --ligar --chat` | Liga e abre o chat quando o servidor ficar pronto |
| `llm-tray.exe --chat` | Abre o chat |
| `llm-tray.exe --desligar` | Desliga o servidor, do app ou ligado por fora |

Servem para atalhos na Área de Trabalho ou para scripts.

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

## Contributors

- [Robson Luiz](https://github.com/rluizcom), autor do projeto
- [Claude](https://claude.com/claude-code), da Anthropic, pelo Claude Code: apoio no código, nos testes e na documentação

## Licença

[MIT](LICENSE). As fontes em `src/fonts` (Inter, Space Grotesk e JetBrains Mono) têm licença própria, a SIL Open Font License, nos arquivos `OFL-*.txt` da mesma pasta. As licenças dos pacotes Rust que entram no executável estão em [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt), que vai junto no instalador. Depois de mudar uma dependência, rode `python scripts/gerar-licencas.py`.

Projeto independente, sem vínculo com o llama.cpp nem com o Hugging Face.
