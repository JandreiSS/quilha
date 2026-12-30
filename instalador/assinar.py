"""Assina os instaladores e escreve o `latest.ron`, que os editores instalados leem.

    python instalador/assinar.py 0.1.0 out/instaladores chave.key

Usa o `rsign` (cargo install rsign2). O comentário assinado diz a versão e o nome
do arquivo: o editor recusa um arquivo assinado que não seja o que ele pediu.
"""

import re
import subprocess
import sys
from pathlib import Path


def sign(file: Path, about: str, key: str) -> None:
    subprocess.run(
        ["rsign", "sign", "-W", "-s", key, "-x", f"{file}.minisig", "-t", about, "-c", "Quilha", str(file)],
        check=True,
        stdout=subprocess.DEVNULL,
    )


def main() -> None:
    version, folder, key = sys.argv[1], Path(sys.argv[2]), sys.argv[3]
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        sys.exit(f"{version!r} não é uma versão como 1.2.3")
    news = (Path(__file__).parent / "novidades.ron").read_text(encoding="utf-8")
    start = news.index("(") + 1
    latest = folder / "latest.ron"
    text = f'{news[:start]}\n    version: "{version}",{news[start:]}'
    latest.write_bytes(text.encode("utf-8"))
    sign(latest, "quilha latest.ron", key)
    for name in ["Quilha-Setup.exe", "Quilha-x86_64.AppImage"]:
        sign(folder / name, f"quilha {version} {name}", key)


main()
