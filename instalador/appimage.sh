#!/bin/sh
# Monta o AppImage a partir da pasta que `quilha installable` faz:
#   instalador/appimage.sh out/quilha out/instaladores/Quilha-x86_64.AppImage
# Precisa de `curl` e de `mksquashfs` (pacote squashfs-tools).
set -eu
files="$1"
out="$2"
here="$(dirname "$(readlink -f "$0")")"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

mkdir -p "$work/app/usr" "$(dirname "$out")"
cp -r "$files" "$work/app/usr/bin"
cp "$here/quilha.desktop" "$here/quilha.png" "$work/app/"
cp "$here/quilha.png" "$work/app/.DirIcon"
install -m 755 "$here/AppRun" "$work/app/AppRun"
for program in quilha quilha-editor quilha-mcp player/quilha-player; do
    chmod 755 "$work/app/usr/bin/$program"
done

# O começo do arquivo, que monta o resto. A versão e a soma são fixas.
runtime="$work/runtime"
curl --fail --silent --show-error --location --output "$runtime" \
    https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64
echo "2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d  $runtime" | sha256sum --check --quiet

mksquashfs "$work/app" "$work/image" -root-owned -noappend -comp zstd -quiet -no-progress
cat "$runtime" "$work/image" > "$out"
chmod 755 "$out"
