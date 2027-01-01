# Errores, a fondo

Cómo tratar los fallos en tu código, y qué hacer con los que más tiempo quitan. Cada sección se lee sola. La tabla corta está en [errores.md](../errores.md).

## Elegir qué hacer con un fallo
<!-- busca: error handling propagate question mark unwrap result map_err manejar error -->

| Escribes | Pasa |
| --- | --- |
| `f()?` | Sale de tu función con ese fallo, convertido al tuyo con `From` |
| `f().unwrap_or(valor)` | Usa ese valor y borra el motivo |
| `f().map_err(...)?` | Sale con otro fallo |
| `match f()` | Decide según cuál fue |

`unwrap` y `expect` van en las pruebas y al arrancar. En una ruta, un panic se convierte en 503 y no detiene el programa, pero la persona no sabe qué pasó.

## Escribir el fallo de un módulo
<!-- busca: thiserror enum derive Fail from custom error type status tipo de error propio -->

```rust ejemplos/tests/fondo/cuentas.rs
#[derive(Debug, Fail)]
pub enum Fallo {
    #[fail(404, "Esa nota no existe.")]
    NoExiste,
    #[fail(from)]
    Permiso(Problem),
    #[fail(from)]
    Base(stroma::db::Error),
}
```

`#[fail(from)]` escribe el `From` y conserva la respuesta del otro. Un `db::Error` ya contesta algo razonable: 404 si no hay fila, 409 si choca y 503 si la base falló. Si tus reglas necesitan distinguir el choque, escribe el `From` a mano, como en [datos.md](datos.md).

## Contestar un error a la persona
<!-- busca: http error response problem json message user friendly status mensaje de error respuesta -->

- El fallo de tus reglas dice **qué** pasó, con su estado y su frase.
- `Problem::new(409, "...")` sirve para uno suelto.
- El motivo técnico va al registro con `Problem::internal(motivo)`, nunca en la respuesta.

Escribe la frase con lo que puede hacer: «Ya hay un libro con ese título» sirve, «Error 409» no.

## Cambiar la página 404
<!-- busca: 404 not found page custom html error page 500 página de error personalizada no existe diseño dirección -->

Quien abre con el navegador una dirección que no existe ve la página de Stroma, con su dibujo y un enlace al inicio. También sale en `/setup` cuando la primera cuenta ya existe, y con otro número en los demás errores. Para poner la tuya:

```sh
stroma add 404
```

Escribe `src/404.html` con esa misma página y la conecta en tu `lib.rs`. Cambia el archivo como quieras: se sirve tal cual. A mano es una línea en tu `App`:

```rust ejemplos/tests/fondo/peticiones.rs
.not_found(include_str!("404.html"))
```

Un programa que no pide HTML recibe el error en JSON, con el mismo estado.

## Dibujar los errores con tu marco
<!-- busca: error page 403 500 503 layout template render problem página de error menú propio marco -->

`not_found` es un archivo fijo. Si la página necesita tu menú, o quieres dibujar también los demás errores, usa `error_page`, que recibe el `Problem`:

```rust ejemplos/tests/fondo/peticiones.rs
.error_page(|p| html! { h1 { "No se pudo" } p { (p.detail) } a href="/" { "Volver al inicio" } })
```

Para ofrecer el camino de regreso, `error_page_for` recibe también lo que la persona pidió:

```rust ejemplos/tests/fondo/peticiones.rs
let web = Web::new(App::new("Biblioteca").error_page_for(|p, pedido| {
    html! { h1 { "No se pudo" } p { (p.detail) } a href=(pedido.back.as_deref().unwrap_or("/")) { "Regresar" } }
}));
```

`back` es la página de tu sitio donde estaba, y `path` la dirección que falló. El navegador no siempre lo dice, y nunca da una de otro sitio: ten un enlace de repuesto.

- Solo lo ve quien pide HTML, como un navegador que abre una página o manda un formulario. Un programa o el `fetch` de una isla siguen recibiendo JSON.
- El estado y los encabezados, como `Retry-After`, no cambian.
- Lo que tu ruta ya dibujó se queda como está.
- `p.detail` ya es un texto para la persona. El motivo técnico está solo en el registro.
- Si pones los dos, la 404 es la de `not_found`.

## El futuro no es Send
<!-- busca: future cannot be sent between threads safely Send MutexGuard await across tokio spawn handler not satisfied -->

`future cannot be sent between threads safely`, o una ruta que «no implementa `Handler`», casi siempre es un valor que no puede cambiar de hilo y sigue vivo durante un `.await`. El mensaje dice cuál y en qué línea.

- Una referencia a la petición, como `&Request`, en una capa: saca antes lo que necesitas, como en [peticiones.md](peticiones.md).
- Un `MutexGuard` de `std`: ciérralo en un bloque antes del `.await`.
- Un `Rc` o un `RefCell`: usa `Arc` y `Mutex`.

## El valor se movió al cierre
<!-- busca: borrow moved value closure clone async move captured lifetime 'static does not live long enough prestado -->

Un trabajador o un oyente corre muchas veces, así que cada vuelta necesita su copia:

```rust ejemplos/tests/fondo/colas.rs
let lentos = Worker::new(Queue::sql(db)).size(1).on(move |i: Informe| {
    let db = d2.clone();
    async move { informar(&db, i).await }
});
```

Un clon afuera para el cierre y otro adentro para cada vuelta. Clonar `Db`, `Cache`, `Bus` o `Model` es barato: todos comparten lo mismo.

## No se sabe el tipo
<!-- busca: type annotations needed cannot infer type parameter turbofish E0282 E0283 anotar tipo tx -->

- `scalar` y `all` devuelven lo que pidas: `scalar::<i64>(&db)`, o el tipo en la variable.
- Un `tx` que usa `?` no sabe con qué fallo termina. Dilo en su `Ok`:

```rust ejemplos/tests/fondo/cuentas.rs
Ok::<_, Fault>(u.id)
```

## Una transacción que se queda esperando
<!-- busca: deadlock busy transaction nested sqlite locked hang bloqueo se cuelga pool timed out -->

Dentro de `Db::tx`, una consulta con la `Db` de afuera no usa la transacción. En PostgreSQL va por otra conexión: no ve lo que acabas de escribir, y puede esperar un candado que tú mismo tienes. Con SQLite en memoria hay una sola conexión, así que espera hasta que se acaba el tiempo.

Usa `tx` en todo lo que llames, también en la cola, los eventos y las cuentas: `Queue::sql(&tx)`, `eventos.emit(&tx, ..)` y `cuentas.within(&tx)`.

## Funciona en SQLite y no en PostgreSQL
<!-- busca: postgres operator does not exist type mismatch boolean integer error serializing parameter dialect diferencias -->

PostgreSQL no convierte tipos solo:

- Un `bool` no es un 1. Escribe `{true}`.
- Una columna `{int}` es `BIGINT`: léela como `i64`.
- Un parámetro sin contexto no tiene tipo. Escribe `CAST({x} AS BIGINT)`.
- `sum` sobre `BIGINT` devuelve `NUMERIC`. Escribe `CAST(sum(total) AS BIGINT)`.

Por eso conviene correr las pruebas en las dos: mira [pruebas.md](pruebas.md).

## Cuando el arranque falla
<!-- busca: startup fails port in use migration mismatch database connection env no arranca puerto ocupado -->

| Dice | Es |
| --- | --- |
| Una variable que falta | Ponla en `.env` o en el servicio |
| La base no respondió | Prueba la misma dirección con `psql`. Con un certificado propio en tu máquina, agrega `?sslmode=disable` |
| Una migración que ya corrió con otro texto | Alguien la editó. Devuélvela a como estaba y agrega otra |
| `no se pudo abrir` | Otro programa usa el puerto. Cambia `ESCUCHA`, o mira cuál con `lsof -i :8080` |

## Preguntar antes de adivinar
<!-- busca: docs guide cargo doc signature help api reference compiler ayuda firma -->

```sh
stroma docs paginar una lista                    # la sección que contesta
stroma guide ejemplo-mensajes                     # un programa completo
cargo doc -p stroma --all-features --no-deps     # todas las firmas
```

Si algo no compila, lee el mensaje completo: suele traer el arreglo. Corrige el primero y vuelve a correr.
