"""Desenha o ícone da Quilha, com o mesmo "Q" do editor (`icons::logo`).

    python instalador/icone.py        precisa do Pillow
"""

from pathlib import Path

from PIL import Image, ImageDraw

here = Path(__file__).parent
S = 1024
image = Image.new("RGBA", (S, S), (0, 0, 0, 0))
draw = ImageDraw.Draw(image)
draw.rounded_rectangle((24, 24, S - 24, S - 24), 210, fill=(0x1B, 0x1D, 0x22, 255))
size = 760


def at(x, y):
    return (S / 2 + x * size / 2, S / 2 + y * size / 2)


(x, y), radius, width = at(-0.06, -0.1), size * 0.36, size * 0.15
outer = radius + width / 2
draw.ellipse((x - outer, y - outer, x + outer, y + outer), outline=(0x45, 0xC4, 0xD4, 255), width=round(width))
draw.polygon([at(0.02, 0.2), at(0.4, 0.2), at(0.98, 0.94), at(0.5, 0.94)], fill=(0xF6, 0xF7, 0xF9, 255))

image.resize((256, 256), Image.LANCZOS).save(here / "quilha.png")
image.save(here / "quilha.ico", sizes=[(s, s) for s in (16, 24, 32, 48, 64, 128, 256)])
window = image.resize((64, 64), Image.LANCZOS)
(here.parent / "crates/quilha-editor/src/icon.rgba").write_bytes(window.tobytes())
