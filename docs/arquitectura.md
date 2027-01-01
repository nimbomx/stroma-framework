# Cómo se arma Stroma

Las piezas y dónde vive cada una. Léela antes de decidir dónde va tu código.

| Para | Usas | Ejemplo |
| --- | --- | --- |
| Responder rutas | un `impl` con `#[api]` | `ejemplos/src/bin/tareas.rs` |
| Escribir las reglas | un `struct` sin HTTP que recibe lo que usa | `Salas` en `ejemplos/src/bin/sala.rs` |
| Montar los módulos | `App::mount("/ruta", modulo)` | `stroma-cli/plantilla/src/lib.rs` |
| Cuidar un módulo | `.guard(puerta)` en el montaje | `stroma-cli/plantilla/src/lib.rs` |
| Revisar lo que llega | `impl Validate` para el tipo de la entrada | `ejemplos/src/bin/mensajes.rs` |
| Convertir errores en respuestas | `#[derive(Fail)]` | `ejemplos/src/bin/mensajes.rs` |
| Envolver un módulo | `Module::layer_fn` | `App::layer_fn` en `ejemplos/tests/fondo/peticiones.rs` |
| Arrancar | `Program::new().serve(app, direccion).run()` | `stroma-cli/plantilla/src/main.rs` |

## La inyección de dependencias

Cada módulo es un `struct` y recibe por su constructor lo que usa. No hay contenedor, ni registro global, ni búsqueda al ejecutar: si falta algo, no compila.

```rust stroma-cli/plantilla/src/lib.rs
.mount("/", paginas::Paginas::new(cuentas))
.mount("/acceso", pantallas)
```

`Db`, `Queue`, `Cache`, `Bus`, `Accounts` y `Model` se clonan sin costo: todos los clones comparten lo mismo.

## Un módulo privado no se abre por olvido

Un módulo con `#[api(guard = Identity)]` dice qué necesita saber de quien pregunta. `mount` solo acepta módulos sin nada pendiente, así que montarlo sin su guard no compila.

## El camino de una petición

```text
petición
  └─ registro, tiempo máximo y tamaño máximo
      └─ App                 elige el módulo por la ruta
          └─ guard           responde 401 o 303, o dice quién es
              └─ layer_fn    lo que envuelve a ese módulo
                  └─ ruta    lee la entrada y la valida
                      └─ tus reglas
                          └─ Db
```

## Solo lo que usas

Las piezas con dependencias grandes van en una característica de Cargo: `redis`, `mail`, `mcp` y `ai`. Tu proyecto enciende las que use en su `Cargo.toml`.

## Reglas

- Las reglas no conocen HTTP. Una página y una herramienta del MCP llaman a los mismos métodos, así que validan igual.
- El guard va en el montaje, no en cada ruta.
- Para lo que no quepa en un módulo, `App::merge` recibe cualquier `Router` de axum.
- Los nombres de Stroma van en inglés. Los de tu dominio y los textos, en tu idioma.
