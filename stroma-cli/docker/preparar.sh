#!/bin/sh
# Crea los ajustes con claves nuevas, una vez.
#   ./preparar.sh                             para probar en esta computadora
#   ./preparar.sh tienda.ejemplo.mx           en un servidor propio, con los puertos 80 y 443 libres
#   ./preparar.sh tienda.ejemplo.mx traefik   en un servidor compartido, detrás de su Traefik
set -eu
cd "$(dirname "$0")"
[ ! -e .env ] || { echo "Ya hay un .env. Edítalo: con otras claves no se abre la base." >&2; exit 1; }
azar() { openssl rand -hex 24; }
case "${1:-}:${2:-}" in
    :) origen=http://localhost:8080 modo=local ;;
    *:traefik) origen="https://$1" modo=traefik ;;
    *:) origen="https://$1" modo=internet ;;
    *) sed -n '2,5s/^# //p' "$0" >&2; exit 1 ;;
esac
umask 077
cat > .env <<FIN
# De la instalación. El programa no ve nada de aquí.
COMPOSE_PROJECT_NAME=__NOMBRE__
COMPOSE_FILE=compose.yml:compose.$modo.yml
DOMINIO=${1:-}
CLAVE_BD=$(azar)
CLAVE_BD_WEB=$(azar)
# Para cifrar los respaldos. LEEME.md dice cómo hacerla.
LLAVE_RESPALDOS=
# La que está puesta. La cambia poner.sh.
VERSION=latest
FIN
cat > programa.env <<FIN
# Del programa. Agrega aquí lo demás que pida tu .env.example, menos BASE_URL, ESCUCHA y PROXIES, que pone compose.yml.
ORIGEN=$origen
PRIMER_ACCESO=token
# Para crear la primera cuenta en /setup. Quítalo después.
TOKEN_INICIO=$(azar)
FIN
echo "Listo para $origen. Revisa programa.env."
