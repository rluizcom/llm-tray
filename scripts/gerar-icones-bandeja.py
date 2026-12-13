"""Gera os ícones da bandeja em src-tauri/icons/tray (32x32, um por estado).

Uso, na raiz do repositório: python -I scripts/gerar-icones-bandeja.py
Precisa do Pillow. O ícone do app sai do src/assets/icon.svg pelo `tauri icon`.

Balão de chat lavanda (o destaque padrão) com contorno escuro, para ler sobre a barra de tarefas
clara e a escura. O selo no canto diz o estado: âmbar ligando, verde ligado, vermelho alerta.
Desligado é o balão cinza, sem selo.
"""
import os
from PIL import Image, ImageDraw

S = 1024
CONTORNO = (29, 29, 32, 255)
LAVANDA = (188, 171, 241, 255)
CINZA = (150, 150, 160, 255)
ESTADOS = {
    "desligado": (CINZA, None),
    "ligando": (LAVANDA, (240, 180, 40, 255)),
    "ligado": (LAVANDA, (46, 175, 80, 255)),
    "alerta": (LAVANDA, (225, 60, 55, 255)),
}


def desenhar(cor, selo):
    im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
    d = ImageDraw.Draw(im)
    borda = 64
    # Contorno: o balão inteiro na cor escura, e o mesmo balão recuado pela borda por cima
    for i, c in ((0, CONTORNO), (borda, cor)):
        d.rounded_rectangle((20 + i, 90 + i, 1004 - i, 760 - i), radius=250 - i, fill=c)
        d.polygon([(150 + i, 640), (460 - i, 700), (90 + int(i * 1.5), 990 - int(i * 1.8))], fill=c)
    for cx in (300, 512, 724):
        d.ellipse((cx - 80, 425 - 80, cx + 80, 425 + 80), fill=CONTORNO)
    if selo:
        cx, cy, r = 790, 790, 200
        d.ellipse((cx - r - borda, cy - r - borda, cx + r + borda, cy + r + borda), fill=CONTORNO)
        d.ellipse((cx - r, cy - r, cx + r, cy + r), fill=selo)
    return im


def main():
    saida = os.path.join("src-tauri", "icons", "tray")
    os.makedirs(saida, exist_ok=True)
    for nome, (cor, selo) in ESTADOS.items():
        desenhar(cor, selo).resize((32, 32), Image.LANCZOS).save(os.path.join(saida, f"{nome}.png"))
        print(os.path.join(saida, f"{nome}.png"))


if __name__ == "__main__":
    main()
