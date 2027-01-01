#!/usr/bin/env bash
# Regresa los datos a una copia. Los de ahora no se borran: quedan en otra base.
#   ./restaurar.sh                                     las que hay, la última arriba
#   ./restaurar.sh 20270101-030000                     regresa a esa, que está cifrada
#   ./restaurar.sh respaldos/20270101-030000.dump      regresa a esa, que no lo está
#   ./restaurar.sh probar [COPIA]                      la abre completa en otra base y la borra. Los datos de ahora no se tocan
set -euo pipefail
cd "$(dirname "$0")"
base() { docker compose exec -T bd psql -v ON_ERROR_STOP=1 -q -U postgres -d postgres "$@" < /dev/null; }
. ./cifrar.sh
hay() {
    [ -z "$LLAVE_RESPALDOS" ] || cifrar list
    ls -t respaldos/*.dump 2> /dev/null || true
}
abrir() { case "$1" in *.dump) cat "$1" ;; *) cifrar open "$1" < /dev/null ;; esac; }
probar=
[ "${1:-}" != probar ] || { probar=1; shift; }
copia=${1:-}
[ -n "$copia" ] || [ -z "$probar" ] || copia=$(hay | head -1)
[ -n "$copia" ] || { hay; exit; }
case "$copia" in *.dump) [ -r "$copia" ] || { echo "No encuentro $copia." >&2; exit 1; } ;; esac
if [ -z "$probar" ]; then
    read -rp "Lo hecho después de $copia deja de verse. Escribe SI para seguir: " respuesta
    [ "$respuesta" = SI ] || exit 1
fi

# Primero se abre completa en una base nueva. Si algo falla hasta aquí, nada cambió.
base -c 'SET client_min_messages = error' -c 'DROP DATABASE IF EXISTS __NOMBRE___nueva WITH (FORCE)' -c 'CREATE DATABASE __NOMBRE___nueva'
abrir "$copia" | docker compose exec -T bd pg_restore -U postgres --exit-on-error -d __NOMBRE___nueva
if [ -n "$probar" ]; then
    base -c 'DROP DATABASE __NOMBRE___nueva WITH (FORCE)'
    echo "La copia $copia se abre completa."
    exit
fi
antes=__NOMBRE___antes_$(date +%Y%m%d_%H%M%S)
docker compose stop app
base -c "SELECT pg_terminate_backend(pid) FROM pg_stat_activity WHERE datname = '__NOMBRE__'" \
    -c "ALTER DATABASE __NOMBRE__ RENAME TO $antes" -c 'ALTER DATABASE __NOMBRE___nueva RENAME TO __NOMBRE__' > /dev/null
# Una copia de una versión anterior se pone al día aquí.
docker compose up -d --wait bd app entrada
echo "Listo: los datos están como en $copia. Lo de antes quedó en la base $antes. Cuando ya no haga falta:"
echo "  docker compose exec bd dropdb -U postgres $antes"
