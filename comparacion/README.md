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

No se midieron sesiones, HTTPS, varias máquinas ni horas seguidas de carga. El [demo](../docs/demo.md) trae rutas para medir lo tuyo.

## Repetir

Hace falta `wrk`, `taskset`, `psql` y una base vacía solo para esto, porque `datos.sql` borra sus tablas:

```sh
export BASE_URL=postgres://usuario@localhost/tienda_medir
psql "$BASE_URL" -f comparacion/datos.sql
cargo build --release -p comparacion
comparacion/medir.py target/release/tienda-rust
```

Para saber si un cambio ayuda, da dos programas: los mide por turnos. `comparacion/medir.py --help` tiene lo demás.
