# Documentar tu API

OpenAPI para las herramientas y Markdown para los agentes, escritos desde tus propias rutas. Léela al publicar una API que otros van a llamar.

`App::docs` publica dos direcciones con todos los módulos montados antes de esa línea:

| Ruta | Para |
| --- | --- |
| `/openapi.json` | Swagger UI, Postman o generar clientes. Es OpenAPI 3.1 |
| `/api.md` | Dársela a un agente en pocos tokens |

El comentario `///` de cada método es su descripción. El que va sobre un argumento o un campo describe ese dato:

```rust ejemplos/src/bin/tareas.rs
/// Las tareas, primero las pendientes.
#[get("/")]
async fn lista(
    &self,
    /// Solo las que tienen este texto en el título.
    buscar: Option<String>,
) -> Result<Vec<Tarea>, Fallo> {
```

Los tipos se describen solos, porque `#[data]` ya trae su esquema.

El documento muestra todas las rutas, también las privadas. Si eso no conviene, no llames a `docs`. Un proyecto nuevo también las escribe en la terminal: `cargo run -- routes` y `cargo run -- openapi`.

Las reglas de `Validate` no salen en el documento. Escríbelas en el comentario.
