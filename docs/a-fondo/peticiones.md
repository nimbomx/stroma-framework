# Peticiones y respuestas, a fondo

Cookies, formularios, descargas y CORS. Cada sección se lee sola. Lo básico está en [peticiones.md](../peticiones.md), y cómo tratar con otras empresas, en [servicios.md](servicios.md).

## Recibir filtros y páginas en la dirección
<!-- busca: query string params struct default pagination validate parámetros consulta filtros -->

Junta los datos de la consulta en un tipo con `Default`, y marca el argumento con `#[query]`:

```rust ejemplos/tests/fondo/peticiones.rs
#[data]
#[serde(default)]
pub struct Hoja {
    pub pagina: i64,
    pub por: i64,
    pub autor: Option<String>,
}
```

Un número mal escrito responde 400 solo. Los límites los pones tú:

```rust ejemplos/tests/fondo/peticiones.rs
v.check("por", (1..=100).contains(&self.por), "va de 1 a 100");
```

## Cambiar solo algunos campos
<!-- busca: patch partial update null optional undefined actualizar parcial editar -->

Un `Option` no distingue entre un campo que no vino y uno que vino en `null`. Si `null` significa «bórralo», usa dos:

```rust ejemplos/tests/fondo/peticiones.rs
#[serde(default, deserialize_with = "vino")]
pub anio: Option<Option<i64>>,
```

```rust ejemplos/tests/fondo/peticiones.rs
fn vino<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<i64>>, D::Error> {
    Option::deserialize(d).map(Some)
}
```

`None` es que no vino, `Some(None)` que lo borren y `Some(Some(x))` un valor nuevo.

## Responder 201, 204 u otro encabezado
<!-- busca: status code created location header no content response respuesta código encabezado -->

`status = 201` en la ruta fija el estado de siempre. Un método que devuelve `()` responde 204. Para agregar encabezados devuelve `Response`:

```rust ejemplos/tests/fondo/peticiones.rs
let mut r = http::json(201, &json!({ "id": 7 }));
r.headers_mut().insert(header::LOCATION, HeaderValue::from_static("/libros/7"));
r
```

`stroma::http` tiene también `text`, `empty` y `see_other`.

## Convertir los errores de tus reglas en estados
<!-- busca: error handling exception mapping 404 409 503 manejo de errores -->

```rust ejemplos/tests/fondo/datos.rs
#[derive(Debug, Fail, PartialEq)]
pub enum LibroFallo {
    #[fail(404, "No hay un libro {id}.")]
    NoExiste { id: i64 },
```

Una ruta que devuelve `Result<_, LibroFallo>` contesta ese estado y esa frase. La lee una persona, o un agente que llamó a tu herramienta: dile qué puede hacer.

## Recibir un formulario HTML
<!-- busca: form post urlencoded redirect 303 submit formulario enviar -->

```rust ejemplos/tests/fondo/peticiones.rs
async fn contacto(&self, #[form] datos: Contacto) -> Response {
```

Al terminar, manda a otra página. Así, si la persona recarga, no lo envía dos veces:

```rust ejemplos/tests/fondo/peticiones.rs
http::see_other("/gracias")
```

Con `Contacto` a secas, un dato incorrecto responde 422 y la persona pierde lo que escribió. Para que no lo pierda, sigue con la sección de abajo.

Un formulario que cambia algo de una cuenta va detrás de `door` o de la puerta de las [pantallas](../pantallas.md), que rechazan lo que viene de otro sitio.

## Mostrar otra vez el formulario con lo que falta corregir
<!-- busca: form validation errors redisplay keep input old values sticky form casillas checkbox group multiple errores validar guardar editar edit form -->

Recibe `Sent<T>` en lugar de `T`. Guarda lo que la persona escribió, aunque no sirva:

```rust ejemplos/tests/fondo/formularios.rs
#[post("/clases")]
async fn guardar(&self, #[form] enviado: Sent<Clase>) -> Response {
    enviado.finish(|clase| self.agregar(clase), |enviado| self.hoja(enviado)).await
}
```

La primera función guarda y contesta a dónde ir. La segunda dibuja la página, y solo corre si algo se puede corregir: un campo que no se entiende, tu `Validate`, o un 400, 409 o 422 de tu regla. Un 403 o una falla de la base salen como siempre.

Una sola función dibuja el formulario vacío, al editar y con errores:

```rust ejemplos/tests/fondo/formularios.rs
self.hoja(Sent::default()).await
```

```rust ejemplos/tests/fondo/formularios.rs
Ok(self.hoja(Sent::of(&clase)).await)
```

Dentro, `text` da lo escrito, `has` dice si una opción está elegida y `error` dice qué tiene mal ese campo:

```rust ejemplos/tests/fondo/formularios.rs
label { "Nombre" input name="nombre" value=(f.text("nombre")) aria-invalid[f.error("nombre").is_some()]; }
@if let Some(e) = f.error("nombre") { p { "El nombre " (e) } }
```

```rust ejemplos/tests/fondo/formularios.rs
label { input type="checkbox" name="dias" value=(dia) checked[f.has("dias", dia)]; (dia) }
```

- Las casillas con el mismo nombre llegan a un `Vec`. Ponle `#[serde(default)]`, porque sin ninguna marcada el navegador no manda el campo.
- Un número vacío en un `Option<i64>` es `None`. Un texto vacío en un `Option<String>` es `Some("")`.
- No escribas de vuelta una contraseña.
- `problem()` trae el motivo general, como «Ya hay una clase que se llama Yoga». Va arriba del formulario, con `role="alert"`.

## Leer y escribir una cookie
<!-- busca: cookie set-cookie preferences theme httponly galleta preferencia -->

```rust ejemplos/tests/fondo/peticiones.rs
async fn tema(&self, #[extract] h: HeaderMap) -> String {
    http::cookie(&h, "tema").unwrap_or("claro").to_string()
}
```

```rust ejemplos/tests/fondo/peticiones.rs
([(header::SET_COOKIE, "tema=oscuro; Path=/; Max-Age=31536000; Secure; HttpOnly; SameSite=Lax")], ()).into_response()
```

Una cookie la puede cambiar quien la tiene. Guarda ahí preferencias, no permisos ni precios. La sesión ya la maneja [stroma::auth](../autenticacion.md).

## Bajar un archivo
<!-- busca: download file attachment csv export excel content-disposition descargar exportar -->

```rust ejemplos/tests/fondo/peticiones.rs
let cabezas = [(header::CONTENT_TYPE, "text/csv; charset=utf-8"), (header::CONTENT_DISPOSITION, "attachment; filename=\"libros.csv\"")];
(cabezas, csv).into_response()
```

- `attachment` evita que un archivo subido por alguien se abra como página de tu sitio.
- Una hoja de cálculo toma como fórmula lo que empieza con `=`, `+`, `-` o `@`. La función `celda` de ese archivo lo evita.
- Para algo muy grande no juntes todo en memoria: responde con un `Body` de axum hecho de un flujo, o prepáralo en un [trabajo](colas.md).

## Permitir que otro sitio llame a tu API
<!-- busca: cors cross origin preflight options access-control browser navegador frontend dominio -->

Un navegador bloquea las respuestas de otro dominio si tú no lo permites. Envuelve la aplicación completa:

```rust ejemplos/tests/fondo/peticiones.rs
App::new("Peticiones").mount("/", Rutas).layer_fn(|req, next| cors(&["https://tienda.test"], req, next))
```

`cors` está completa en ese archivo: contesta la pregunta previa que hace el navegador y nombra al sitio en cada respuesta. Ponla en `App` y no en un módulo, porque un módulo no ve un `OPTIONS` que no tiene ruta.

CORS no protege tu API: un programa que no es un navegador lo ignora. Para eso están los permisos. Desde otro dominio usa un token, porque la sesión rechaza cambios que vienen de fuera.

## Hacer algo en todas las peticiones
<!-- busca: middleware interceptor before after layer wrap envolver cabecera -->

`App::layer_fn` envuelve todas las rutas, y `Module::layer_fn` las de un módulo. Tu función recibe la petición y `next`: haz algo antes, después o en lugar de llamarla. La última que agregas recibe la petición primero.

Si tu función espera algo, como la base, dale lo suyo en cada llamada:

```rust ejemplos/tests/fondo/peticiones.rs
.layer_fn(move |req, next| avisa_si_cerro(db.clone(), req, next))
```

```rust ejemplos/tests/fondo/peticiones.rs
let ruta = req.uri().path().to_string();
let motivo: Option<String> = sql!("SELECT motivo FROM cierres WHERE ruta = {ruta}").scalar_opt(&db).await.unwrap_or_default();
```

Saca de la petición lo que necesitas **antes** del `.await`. Una referencia a `req` que sigue viva mientras esperas da `future cannot be sent between threads safely`, porque el cuerpo de la petición no se comparte entre hilos.

Para saber quién pregunta no uses esto: escribe un `Guard`, que además entrega el dato a la ruta con su tipo.

## Una ruta que acepta el resto de la dirección
<!-- busca: wildcard catch all splat path comodín carpeta -->

```rust ejemplos/tests/fondo/peticiones.rs
#[get("/archivos/{*ruta}")]
async fn archivo(&self, ruta: String) -> Result<String, Problem> {
```

`/archivos/fotos/mar.jpg` da `fotos/mar.jpg`. Si con eso buscas un archivo en disco, rechaza lo que tenga `..`, como ahí: alguien podría salir de tu carpeta.

## Recibir peticiones más grandes
<!-- busca: max body size limit upload 413 content too large tamaño límite -->

El máximo es 1 MiB. Súbelo solo donde haga falta, con `Module::max_body`. `App::max_body` lo cambia para todo. Lo que lees completo vive en memoria, así que multiplica ese número por las peticiones que esperas a la vez.
