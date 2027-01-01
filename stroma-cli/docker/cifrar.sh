# Lo usan respaldar.sh y restaurar.sh. Si en .env hay una LLAVE_RESPALDOS, los respaldos van cifrados por el programa.
de_env() { sed -n "s/^$1=//p" .env; }
LLAVE_RESPALDOS=${LLAVE_RESPALDOS:-$(de_env LLAVE_RESPALDOS)}
RESPALDOS_BUCKET=$(de_env RESPALDOS_BUCKET)
export LLAVE_RESPALDOS RESPALDOS_BUCKET
# La llave no está en programa.env para que la web no la tenga. Aquí viaja sin que se lea en la lista de procesos.
cifrar() {
    mkdir -p respaldos
    docker compose run --rm -T --no-deps --user "$(id -u):$(id -g)" -v "$PWD/respaldos:/copias/respaldos" \
        -e LLAVE_RESPALDOS -e RESPALDOS_BUCKET -e RESPALDOS_CARPETA=/copias app backups "$@"
}
