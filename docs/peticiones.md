# Rutas y peticiones

Leer datos, validarlos y responder. Léela para escribir o cambiar una ruta.

## De dónde sale cada argumento

| Dato | Cómo se escribe |
| --- | --- |
| Parte de la ruta | `#[get("/{id}")]` y un argumento `id: i64` |
| Consulta `?buscar=` | en `GET` y `DELETE`, un argumento `buscar: String`, `Option<String>` si puede faltar, o `Vec<String>` si se repite |
| Cuerpo JSON | en las demás, un argumento con un tipo `#[data]` |
| Muchos datos de la consulta juntos | `#[query] filtro: Filtro` |
| Un formulario | `#[form] datos: Sent<Datos>`, que [no pierde lo escrito](a-fondo/peticiones.md) si algo está mal; `#[form] datos: Datos`; o `#[form] p: Vec<(String, String)>` si los campos cambian |
| Quien pregunta | un argumento del tipo del guard |
| Encabezados, archivos o un WebSocket | `#[extract]` con cualquier extractor de axum, al final |

Los nombres de los argumentos son los de la ruta y la consulta.

## Validar

Con `impl Validate`, la entrada se revisa antes de llegar a tu método:

```rust ejemplos/src/bin/pedidos.rs
impl Validate for NuevoPedido {
    fn validate(&self, v: &mut Validator) {
        v.text("cliente", &self.cliente, 80);
        v.check("total", self.total > 0, "debe ser mayor que cero");
    }
}
```

`text` exige que haya algo escrito y pone un máximo de caracteres. `check` recibe cualquier condición. Junta todos los errores y responde una sola vez:

```json
{"title":"Datos no válidos","status":422,
 "errors":[{"field":"cliente","message":"es obligatorio"}]}
```

Dentro de una regla sin HTTP úsalo a mano:

```rust ejemplos/src/bin/sala.rs
let mut v = Validator::new();
v.text("texto", texto, 2000);
v.finish()?;
```

## Responder

| El método devuelve | Sale |
| --- | --- |
| Un valor | JSON con `200`, o el estado de `#[post("/", status = 201)]` |
| `String` | Texto |
| `()` | `204` |
| `Html`, `Response` o cualquier `impl IntoResponse` | Tal cual |
| `Result<_, Fallo>` | Lo de arriba, o la respuesta del error |

Los errores salen como `application/problem+json`. Para responder uno sin un tipo propio, usa `Problem::new(403, "Tu frase.")`. `Problem::internal(motivo)` escribe el motivo en el registro y a la persona solo le dice que algo falló.

## Archivos

`#[extract] m: Multipart` recibe los archivos de un formulario, y `Bytes`, uno que llega solo:

```rust ejemplos/src/bin/album.rs
async fn guardar(&self, #[extract] datos: Bytes) -> Result<Foto, Fallo> {
```

El límite de una petición es 1 MiB. `App::max_body` lo cambia para todo, y `Module::max_body` para un módulo.

## Páginas

Se dibujan con `maud`, que revisa el HTML al compilar y escapa todo lo que pones entre paréntesis:

```rust stroma-cli/demo/src/paginas.rs
h2 { (p.nombre) }
p { (p.descripcion) }
p class="muted" { (p.categoria) }
```

No uses `Html::from_already_escaped` con texto de una persona.

**Más a fondo:** cookies, formularios, descargas, CORS, avisos firmados, cambios parciales, en [a-fondo/peticiones.md](a-fondo/peticiones.md).
