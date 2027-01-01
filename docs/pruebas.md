# Probar

Prueba la aplicación completa en memoria. Léela antes de dar un cambio por terminado.

`Web` llama a tu aplicación sin abrir un puerto. Las rutas, el guard y el SQL son los mismos que en el servidor:

```rust ejemplos/src/bin/tareas.rs
for db in databases("tareas").await {
    migrate(&db, &[tablas()]).await.unwrap();
    let web = Web::new(app(&db, Secret::new("secreta")));
    assert_eq!(web.get("/tareas").send().await.status, 401);
```

`databases` da una base SQLite en memoria. Si `STROMA_PRUEBAS_PG` tiene la dirección de un PostgreSQL, da también esa, con su propio esquema vacío que se llama `prueba_` y el nombre que pasas. Usa un nombre distinto en cada prueba, porque corren a la vez. `testing::postgres` da una base completa y no un esquema, para funciones o extensiones que lo piden.

| Para | Usa |
| --- | --- |
| Mandar JSON, un formulario o bytes | `.json(..)`, `.form(..)`, `.bytes(..)` |
| Una cookie, un token o el origen | `.header("cookie", ..)` |
| Leer la respuesta | `.status`, `.text()`, `.json::<T>()`, `.header("location")` |
| Abrir un WebSocket | `.socket()` en lugar de `.send()` |
| Mover la hora | `Clock::fixed` y `advance` |
| Correr los trabajos pendientes | `Worker::drain` |
| Leer los correos | `Mailer::kept` |
| Un modelo de IA que responde lo que escribas | `Model::script` |

Las reglas se prueban sin HTTP: crea el `struct` y llama a sus métodos, como los de `ejemplos/tests/fondo/prestamos.rs`.

## Comandos

```sh
cargo test                          # todo
cargo test -p ejemplos --bin sala   # un ejemplo
STROMA_PRUEBAS_PG=postgres://... STROMA_PRUEBAS_REDIS=redis://... cargo test --all-features
```

## Qué probar

- El caso que funciona, de punta a punta.
- Sin sesión o sin llave: `401`, o `303` en una página.
- Con datos incorrectos: `422`. Con algo que no existe: `404`.
- Dos personas a la vez, si guardan lo mismo.

**Más a fondo:** mover el reloj, simular otros servicios, provocar fallos, en [a-fondo/pruebas.md](a-fondo/pruebas.md).
