#!/usr/bin/env bash
# Construye aquí lo que está en el último commit y lo pone en el servidor. Allá no se compila ni hace falta GitHub.
#   ./enviar.sh usuario@servidor
# Va a /opt/__NOMBRE__; CARPETA=otra lo cambia. La primera vez solo deja los archivos y dice qué sigue.
# CONSTRUIDA=1 usa la imagen que ya está aquí.
set -euo pipefail
cd "$(dirname "$0")"
servidor=${1:-} carpeta=${CARPETA:-/opt/__NOMBRE__}
[[ $servidor == *?@?* && $servidor != -* ]] || { sed -n '2,5s/^# //p' "$0" >&2; exit 1; }
[[ $carpeta =~ ^/[A-Za-z0-9._/-]+$ ]] || { echo 'CARPETA es una ruta completa, sin espacios.' >&2; exit 1; }
[ -z "$(git status --porcelain)" ] || { echo 'Hay cambios sin guardar en git.' >&2; exit 1; }
version=$(git rev-parse --short=7 HEAD)
alla="$carpeta/versiones/$version"

[ -n "${CONSTRUIDA:-}" ] || ./construir.sh
docker tag __NOMBRE__ "__NOMBRE__:$version"
temporal=$(mktemp)
trap 'rm -f "$temporal"' EXIT
docker save "__NOMBRE__:$version" | gzip > "$temporal"
echo "Envía $version: $(du -h "$temporal" | cut -f1)"
# Desde la raíz del repositorio, aunque el proyecto sea una carpeta de otro.
git -C "$(git rev-parse --show-toplevel)" archive "HEAD:$(git rev-parse --show-prefix)" | ssh "$servidor" "mkdir -p '$alla' && tar x -C '$alla'"
ssh "$servidor" "cat > '$alla/imagen.tar.gz' && gunzip -t '$alla/imagen.tar.gz'" < "$temporal"
ssh "$servidor" "cd '$carpeta' && if [ -e .env ]; then '$alla/poner.sh'; else
    cp '$alla'/*.sh '$alla'/compose*.yml '$alla/Caddyfile' . && echo 'Ahora, en $carpeta del servidor: ./preparar.sh con tu dominio, y luego versiones/$version/poner.sh'; fi" < /dev/null
