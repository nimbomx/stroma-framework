#!/usr/bin/env bash
# Copia la base y comprueba que la copia se pueda leer.
#   ./respaldar.sh
# Cada noche, con `crontab -e`:   0 3 * * * /opt/__NOMBRE__/respaldar.sh
# Con LLAVE_RESPALDOS en .env va cifrada: LEEME.md dice cómo. Sin ella no, y quedan las últimas catorce en respaldos/.
# Las que quedan aquí se pierden con el servidor: llévalas a otra máquina.
set -euo pipefail
cd "$(dirname "$0")"
umask 077
mkdir -p respaldos
. ./cifrar.sh
copiar() { docker compose exec -T bd pg_dump -U postgres -Fc __NOMBRE__ < /dev/null; }
if [ -n "$LLAVE_RESPALDOS" ]; then
    # Lo último dice que la copia terminó bien. Sin eso no se guarda.
    { copiar && printf stroma:completo; } | cifrar save ${1:+"$1"}
    exit
fi
copia="respaldos/$(date +%Y%m%d-%H%M%S)${1:+-$1}.dump"
trap 'rm -f "$copia.parte"' EXIT
copiar > "$copia.parte"
docker compose exec -T bd pg_restore --list < "$copia.parte" > /dev/null
mv "$copia.parte" "$copia"
ls -t respaldos/*.dump | tail -n +15 | while read -r vieja; do rm "$vieja"; done
echo "Copia: $copia"
