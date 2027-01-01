# Crear un módulo

Un módulo completo, con su tabla, reglas, rutas, guard y pruebas. Léela para agregar una API o una función propia.

En un proyecto tuyo, `stroma module facturas factura` escribe uno y lo monta. Aquí se explica cada parte con `ejemplos/src/bin/tareas.rs`.

## 1. Los datos

`#[data]` es lo que viaja como JSON. `#[data(row)]` además se lee de la base.

```rust ejemplos/src/bin/tareas.rs
#[data(row)]
pub struct Tarea {
    pub id: i64,
    pub titulo: String,
    pub hecha: bool,
}
```

## 2. Los errores

Cada uno dice su estado HTTP y la frase para la persona. `#[fail(from)]` deja pasar el error de otra pieza con su respuesta, y permite usar `?`.

```rust ejemplos/src/bin/tareas.rs
#[derive(Debug, Fail)]
pub enum Fallo {
    #[fail(404, "No hay una tarea {id}.")]
    NoExiste { id: i64 },
    #[fail(from)]
    Base(stroma::db::Error),
}
```

## 3. Las rutas

```rust ejemplos/src/bin/tareas.rs
/// Marca una tarea como hecha.
#[post("/{id}/completar")]
async fn completar(&self, id: i64) -> Result<Tarea, Fallo> {
    let hecha = sql!("UPDATE tareas SET hecha = {true} WHERE id = {id} RETURNING id, titulo, hecha").opt(&self.db).await?;
    hecha.ok_or(Fallo::NoExiste { id })
}
```

El comentario `///` es la descripción en OpenAPI y para los agentes. De dónde sale cada argumento está en [peticiones.md](peticiones.md).

## 4. El montaje y su guard

```rust ejemplos/src/bin/tareas.rs
.mount("/tareas", tareas.clone().routes().guard(Llave(llave)))
```

Un guard deja pasar la petición, o la contesta:

```rust ejemplos/src/bin/tareas.rs
impl Guard for Llave {
    type Who = ();
    async fn enter(&self, req: &mut Parts) -> Result<(), Response> {
        let dada = http::bearer(&req.headers).unwrap_or("");
        if auth::same(dada, self.0.expose()) { Ok(()) } else { Err(Problem::new(401, "Falta la llave o no es correcta.").into_response()) }
    }
}
```

`Who` es lo que el guard averigua. Si no es `()`, el módulo lo pide con `#[api(guard = Identity)]`, y un argumento de ese tipo lo recibe. Para cuentas de personas no escribas uno: usa [autenticacion.md](autenticacion.md).

## Con las cuentas de tu proyecto

Monta el módulo con la puerta de las cuentas y el permiso que pide:

```rust stroma-cli/plantilla/src/lib.rs
.mount("/notas", notas::Notas::new(db).guard(cuentas.door().needs("notas")))
```

## Comprueba

```sh
cargo test -p ejemplos --bin tareas
LLAVE=secreta cargo run -p ejemplos --bin tareas
curl -s localhost:8080/tareas -H "Authorization: Bearer secreta" \
  -H "Content-Type: application/json" -d '{"titulo":"Escribir la guía"}'
```

Responde `201` con `{"id":1,"titulo":"Escribir la guía","hecha":false}`. Sin la llave responde `401`.
