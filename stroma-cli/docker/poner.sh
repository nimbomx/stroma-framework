#!/usr/bin/env bash
# Pone la versión de la carpeta donde está este archivo. Sirve igual para avanzar y para regresar.
#   cd /opt/__NOMBRE__ && versiones/a1b2c3d/poner.sh
# Antes hace una copia de la base. Si la nueva no contesta, vuelve sola a la anterior. Las tablas no se regresan: por eso una migración
# primero agrega, y quita en la versión siguiente.
set -euo pipefail
aqui=$(cd "$(dirname "$0")" && pwd)
version=$(basename "$aqui")
cd "$aqui/../.."
[ -e .env ] || { echo 'Falta .env: corre ./preparar.sh' >&2; exit 1; }
anterior=$(sed -n 's/^VERSION=//p' .env)
usar() {
    if [ -d "versiones/$1" ]; then
        gunzip -c "versiones/$1/imagen.tar.gz" | docker load -q &&
            cp "versiones/$1/"*.sh "versiones/$1/"compose*.yml "versiones/$1/Caddyfile" . || return 1
    fi
    sed -i "s/^VERSION=.*/VERSION=$1/" .env
    # Si agregas un servicio a compose.yml, nómbralo también aquí. `migrar` corre solo, antes de `app`.
    docker compose up -d --remove-orphans --wait --wait-timeout 180 bd app entrada || return 1
    docker compose exec -T entrada caddy reload --config /etc/caddy/Caddyfile --address unix//run/caddy.sock 2> /dev/null
}

if [ "$anterior" != latest ] && [ -n "$(docker compose ps -q bd)" ]; then
    ./respaldar.sh "antes-de-$version"
fi
if ! usar "$version"; then
    docker compose logs --tail 30 migrar app >&2 || true
    [ "$anterior" != latest ] || { echo 'No quedó bien, y no hay otra a la cual regresar.' >&2; exit 1; }
    echo "No quedó bien. Regresa a $anterior." >&2
    usar "$anterior" && echo "Sigue puesta $anterior." >&2
    exit 1
fi
# Quedan las últimas cinco versiones, para regresar.
touch "versiones/$version"
ls -dt versiones/*/ | tail -n +6 | while read -r vieja; do
    docker image rm "__NOMBRE__:$(basename "$vieja")" > /dev/null 2>&1 || true
    rm -r "$vieja"
done
echo "Puesta: $version en $(sed -n 's/^ORIGEN=//p' programa.env)"
