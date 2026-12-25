"""Gera o THIRD-PARTY-LICENSES.txt, que o instalador leva junto com o app.

Junta a licença de cada pacote Rust que entra no executável do Windows e a das fontes.
Uso, na raiz do repositório: python scripts/gerar-licencas.py [--conferir]
Com --conferir, não grava: sai com erro se o arquivo estiver desatualizado.
"""

import json
import re
import subprocess
import sys
from pathlib import Path

RAIZ = Path(__file__).resolve().parent.parent
SAIDA = RAIZ / "THIRD-PARTY-LICENSES.txt"
MANIFESTO = str(RAIZ / "src-tauri" / "Cargo.toml")
ALVO = "x86_64-pc-windows-msvc"
ARQUIVOS = re.compile(r"(?i)^(licen[cs]e|copying|notice|unlicense|copyright)")
FONTES = {"Inter": "OFL-Inter.txt", "JetBrains Mono": "OFL-JetBrainsMono.txt", "Space Grotesk": "OFL-SpaceGrotesk.txt"}


def cargo(*args):
    return subprocess.run(["cargo", *args], check=True, capture_output=True, encoding="utf-8").stdout


def embarcados():
    """Nome e versão do que entra no executável: sem dependência de build nem de teste."""
    saida = cargo("tree", "--manifest-path", MANIFESTO, "--locked", "--target", ALVO, "-e", "normal", "--prefix", "none", "-f", "{p}")
    return {tuple(linha.split()[:2]) for linha in saida.splitlines() if linha.strip()}


def texto(caminho):
    linhas = caminho.read_text(encoding="utf-8", errors="replace").lstrip("\ufeff").splitlines()
    return "\n".join(linha.rstrip() for linha in linhas).strip()


def gerar():
    dentro = embarcados()
    meta = json.loads(cargo("metadata", "--locked", "--format-version", "1", "--filter-platform", ALVO, "--manifest-path", MANIFESTO))
    pacotes = [p for p in meta["packages"] if (p["name"], "v" + p["version"]) in dentro and p["source"]]
    pacotes.sort(key=lambda p: (p["name"], p["version"]))

    grupos, resumo = {}, []
    for p in pacotes:
        rotulo = f"{p['name']} {p['version']}"
        origem = p["repository"] or f"https://crates.io/crates/{p['name']}"
        resumo.append(f"{rotulo} | {p['license'] or 'ver o texto'} | {origem}")
        pasta = Path(p["manifest_path"]).parent
        achados = sorted(f for f in pasta.iterdir() if f.is_file() and ARQUIVOS.match(f.name))
        # Sem arquivo no pacote: vale o texto que guardamos, tirado do repositório de origem
        achados = achados or sorted((RAIZ / "scripts" / "licencas").glob(f"{p['name']}.txt"))
        if not achados:
            sys.exit(f"Sem o texto da licença de {rotulo} ({p['license']}, {origem}). Ponha em scripts/licencas/{p['name']}.txt")
        for f in achados:
            grupos.setdefault(texto(f), []).append(rotulo)

    linha = "=" * 80
    partes = [
        "LLM Tray: licenças de terceiros\n\nO LLM Tray (licença MIT) inclui os pacotes e as fontes abaixo, cada um com a sua licença.\n"
        "O código-fonte de cada pacote está no endereço ao lado dele e em https://crates.io.",
        f"{linha}\nPACOTES ({len(resumo)})\n{linha}\n\n" + "\n".join(resumo),
    ]
    for t, donos in sorted(grupos.items(), key=lambda g: (g[1][0], g[0])):
        partes.append(f"{linha}\n{', '.join(dict.fromkeys(donos))}\n{linha}\n\n{t}")
    for nome, arq in FONTES.items():
        partes.append(f"{linha}\nFonte {nome}\n{linha}\n\n{texto(RAIZ / 'src' / 'fonts' / arq)}")
    return "\n\n\n".join(partes) + "\n", len(resumo), len(grupos)


if __name__ == "__main__":
    novo, n, g = gerar()
    if "--conferir" in sys.argv:
        atual = SAIDA.read_text(encoding="utf-8") if SAIDA.exists() else ""
        if atual != novo:
            sys.exit("THIRD-PARTY-LICENSES.txt desatualizado: rode python scripts/gerar-licencas.py")
        print(f"Em dia: {n} pacotes")
    else:
        SAIDA.write_text(novo, encoding="utf-8", newline="\n")
        print(f"{n} pacotes, {g} textos, {len(novo) // 1024} KB")
