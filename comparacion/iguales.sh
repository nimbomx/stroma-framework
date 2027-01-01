#!/usr/bin/env bash
# Checks that the programs on these ports answer the same: iguales.sh [PORTS]. The number of a new order may differ.
read -ra puertos <<< "${*:-8101 8102 8103}"
c() { curl -s --noproxy 127.0.0.1 -m 10 "$@"; }
j='Content-Type: application/json'
mal=0
igual() { # name, then curl arguments with PORT
  local n=$1 a b; shift
  local r=(); for p in "${puertos[@]}"; do r+=("$(c -H 'Accept: application/json' -w '|%{http_code}' "${@//PORT/$p}" | sed -E 's/^\{"id":[0-9]+,"producto_id"/{"producto_id"/')"); done
  [ -n "${SOLO_ESTADO:-}" ] && r=("${r[@]##*|}")
  if [ "${r[0]##*|}" != 000 ] && [ "$(printf '%s\n' "${r[@]}" | sort -u | wc -l)" = 1 ]; then echo "ok   $n (${r[0]##*|}, ${#r[0]} letras)"; else mal=1; echo "MAL  $n"; printf '     %.300s\n' "${r[@]}"; fi
}
u=http://127.0.0.1:PORT
igual salud $u/api/salud; igual espera $u/api/espera
igual lista "$u/api/productos?pagina=7"; igual 'lista sin página' $u/api/productos
igual uno $u/api/productos/4321
igual pedido -H "$j" -d '{"producto_id":5,"cliente":"Ana","cantidad":3}' $u/api/pedidos
igual entrar -H "$j" -d '{"correo":"ana@ejemplo.test","clave":"una-clave-larga"}' $u/api/entrar
SOLO_ESTADO=1
igual 'clave mala' -H "$j" -d '{"correo":"ana@ejemplo.test","clave":"otra-clave-larga"}' $u/api/entrar
igual 'no existe' $u/api/productos/99999999
igual 'pedido de algo que no existe' -H "$j" -d '{"producto_id":99999999,"cliente":"Ana","cantidad":3}' $u/api/pedidos
igual 'pedido inválido' -H "$j" -d '{"producto_id":5,"cliente":"","cantidad":0}' $u/api/pedidos
igual 'página' "$u/tienda?pagina=3"
exit $mal
