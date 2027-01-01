#!/usr/bin/env bash
# Construye la imagen en una computadora que puede leer el repositorio de Stroma.
#   ./construir.sh            para un servidor linux/amd64
#   PLATAFORMA=linux/arm64 ./construir.sh
set -euo pipefail
cd "$(dirname "$0")/.."
mkdir -p vendor
# Dice cómo usar esas copias. No va en `.cargo/`, que también cambiaría cómo compila esta computadora.
ajustes=$(cargo vendor --locked)
printf '%s\n' "$ajustes" > vendor/config.toml
docker build --platform "${PLATAFORMA:-linux/amd64}" -t __NOMBRE__ "$@" .
