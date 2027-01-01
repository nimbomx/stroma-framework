# La velocidad de hoy

Una tienda pequeña, solo para medir. Con el programa en un procesador, 64 clientes y PostgreSQL en la misma máquina, el 31 de diciembre de 2026:

| Prueba | Por segundo | La mitad tarda | 99 de 100 |
| --- | --- | --- | --- |
| Respuesta fija | 98,000 | 0.64 ms | 1.2 ms |
| Un producto | 43,700 | 1.4 ms | 2.5 ms |
| Lista de 20 | 10,400 | 6.9 ms | 11 ms |
| Página HTML | 9,900 | 7.1 ms | 9.2 ms |
| Guardar un pedido | 9,000 | 6.9 ms | 10 ms |
| Esperar 50 ms | 1,220 | 52 ms | 53 ms |
| Esperar 50 ms, con mil clientes | 18,600 | 52 ms | 55 ms |

- Usa 15 MB de memoria, y 42 con mil clientes.
- En la lista y la página, a Stroma le sobra casi medio procesador: el límite ahí es PostgreSQL, que usa los dos suyos.
- Los números son de una máquina compartida de cuatro procesadores. Sirven para comparar dos versiones medidas una junto a la otra, no para prometer una velocidad.

## Junto a Laravel (Rust) y Nest

La misma tienda está tres veces: `src/`, `laravel/` y `nest/`. Leen los mismos datos, hacen el mismo SQL y responden el mismo JSON. Por segundo, con 64 clientes y un procesador para el programa:

| Prueba | Stroma | Laravel | Nest |
| --- | --- | --- | --- |
| Respuesta fija | 77,700 | 55,800 | 45,300 |
| Un producto | 47,700 | 19,000 | 13,600 |
| Lista de 20 | 9,200 | 8,200 | 6,800 |
| Página HTML | 9,100 | 7,500 | 5,900 |
| Guardar un pedido | 10,000 | 6,300 | 4,500 |

Con dos procesadores para el programa y uno para PostgreSQL, Laravel guarda más pedidos: 6,000, contra 5,300 de Stroma y 4,000 de Nest.

- Son medianas de 5 vueltas del 31 de diciembre de 2026, con Stroma unas horas antes de su primera beta, laravel-rust 0.7.0 y Nest 12 en Node 26. No las compares con la tabla de arriba: se midieron en otro momento.
- Todos usan 16 conexiones. Nest guarda sus trabajos en Redis y los otros dos, en PostgreSQL. Con dos procesadores, Nest corre dos procesos.
- Cada vuelta está en `resultados/`: `comparacion/medir.py --leer comparacion/resultados/un-procesador.jsonl` saca estas medianas. También están `mil-clientes.jsonl` y `dos-procesadores.jsonl`.

No se midieron sesiones, HTTPS, varias máquinas ni horas seguidas de carga. El [demo](../docs/demo.md) trae rutas para medir lo tuyo.

## Repetir

Hace falta `wrk`, `taskset`, `psql` y una base vacía solo para esto, porque `datos.sql` borra sus tablas:

```sh
export BASE_URL=postgres://usuario@localhost/tienda_medir
psql "$BASE_URL" -f comparacion/datos.sql
cargo build --release -p comparacion
comparacion/medir.py target/release/tienda-rust
```

Con las tres tiendas hacen falta también Node 26, y un Redis solo para esto, porque se vacía:

```sh
export REDIS_URL=redis://127.0.0.1:6379/5
(cd comparacion/laravel && cargo build --release)
(cd comparacion/nest && npm ci && npx nest build)
PUERTO=8100 CONEXIONES=4 comparacion/laravel/tienda-laravel migrate --force
comparacion/medir.py target/release/tienda-rust comparacion/laravel/tienda-laravel comparacion/nest/tienda-nest
```

`medir.py` pone el programa en el procesador 0 y la carga en el 3. Deja el 1 y el 2 a PostgreSQL con `taskset -a -cp 1,2` y el número de cada uno de sus procesos. `iguales.sh`, con las tres corriendo en 8101, 8102 y 8103, revisa que respondan lo mismo.

Para saber si un cambio ayuda, da dos compilaciones: las mide por turnos. `comparacion/medir.py --help` tiene lo demás.
