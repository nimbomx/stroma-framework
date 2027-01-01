# Pruebas, a fondo

El reloj, los servicios de otros, los fallos a propósito y la base real. Cada sección se lee sola. Lo básico está en [pruebas.md](../pruebas.md).

## Qué entregar en cada prueba
<!-- busca: test doubles fake mock provide sqlite memory setup fixtures simular -->

Tus reglas reciben sus piezas al crearse, así que la prueba entrega otras:

| En `main` | En la prueba | Para mirar qué pasó |
| --- | --- | --- |
| `Db::open` | `databases("nombre")` | consultas normales |
| `Mailer::smtp` | `Mailer::kept` | `Mailer::sent` |
| `Bus::sql` | `Bus::memory` | `Bus::listen` |
| `Cache::sql` | `Cache::memory` | `Cache::get` |
| `Model::new` | `Model::script` | el `Run` que devuelve |
| el servicio de otra empresa | un `struct` tuyo con el mismo `trait` | lo que guarde |

## Mover el reloj
<!-- busca: time travel freeze clock expire carbon fake time vencer caducar tiempo -->

```rust ejemplos/tests/fondo/prestamos.rs
let reloj = Clock::fixed(1_800_000_000);
let db = db.with_clock(reloj.clone());
```

```rust ejemplos/tests/fondo/prestamos.rs
assert_eq!(vencidos(&db).await.unwrap(), []);
reloj.advance(8 * 86_400);
assert_eq!(vencidos(&db).await.unwrap(), [p]);
```

Funciona porque la regla pide la hora a `db.now()` y la manda a la consulta. Si escribes `now()` dentro del SQL, la prueba no puede moverla. Las sesiones, la cola y la caché en la base usan ese mismo reloj. Para `Cache::memory`, usa `Cache::memory_with`.

## Simular el servicio de otra empresa
<!-- busca: mock http external api stub response error timeout simular respuesta -->

Declara lo que necesitas como un `trait`, y no el cliente HTTP:

```rust ejemplos/tests/fondo/colas.rs
pub trait Pagos: Send + Sync + 'static {
    /// Devuelve el estado de la respuesta y su texto.
    fn cobrar(&self, llave: &str, c: &Cobro) -> impl Future<Output = Result<(u16, String), String>> + Send;
}
```

- El verdadero lo implementa con [el cliente de Stroma](servicios.md), y el de la prueba contesta lo que digas.
- Para probar también la llamada HTTP, `testing::Fake` es [un servicio de mentira](servicios.md) con su dirección.
- Prueba también un 503 y una respuesta que no se entiende. Son los que rompen en producción.
- Esto comprueba tu código, no el servicio. Haz al menos una llamada de verdad a su ambiente de pruebas antes de publicar.

## Comprobar que algo falla
<!-- busca: assert error expect exception throws fails should_panic esperar fallo -->

```rust ejemplos/tests/fondo/datos.rs
assert_eq!(uno(&db, 99).await, Err(LibroFallo::NoExiste { id: 99 }));
```

Eso pide `PartialEq` en tu fallo. Sin él usa `assert!(matches!(...))`. Nombra el que esperas: `is_err()` pasa también si la base se cayó.

## Provocar un fallo a la mitad
<!-- busca: failure injection rollback test broken dependency fallar a propósito -->

Agrega una pieza que falle y comprueba que no quedó nada a medias:

```rust ejemplos/tests/fondo/prestamos.rs
let terco = oyentes(&avisos).on(|_: Arc<Prestamo>, _db| async { Err(Problem::new(503, "no")) });
assert!(prestar(&db, &terco, "Balún Canán").await.is_err());
```

## Leer la respuesta de una ruta
<!-- busca: http call response body json header assert leer cuerpo respuesta -->

`send` devuelve el estado, los encabezados y el cuerpo:

```rust ejemplos/tests/fondo/peticiones.rs
let r = web.post("/libros").send().await;
assert_eq!((r.status, r.header("location")), (201, "/libros/7"));
```

`r.json::<Tipo>()` lee el cuerpo como tu tipo. Compara el valor completo cuando puedas, y no un pedazo del texto. Para otro verbo, `web.call("PATCH", "/libros/1")`. Para rutas con sesión, mira [cuentas.md](cuentas.md).

## Probar un WebSocket
<!-- busca: websocket test client socket connect send receive probar tiempo real sin puerto -->

`socket` abre la conexión con los encabezados que pusiste, sin usar un puerto:

```rust ejemplos/tests/fondo/prestamos.rs
let mut ana = web.get("/uno/Ana").socket().await.unwrap();
```

`ana.send("hola").await` habla. `ana.next().await` da el siguiente texto, o `None` si tu programa cerró. Si nada llega en cinco segundos, la prueba falla. Cuando la ruta rechaza la conexión, `socket` devuelve la respuesta, con su estado.

Lo que se publica en una sala llega solo si corre `Hub::run`. Arráncalo en la prueba con `tokio::spawn` y un `Stop`, que está en `stroma::program::Stop`.

## Una base completa para una prueba
<!-- busca: postgres schema search_path public extension create database función trigger esquema -->

`databases` da a cada prueba un esquema, que se crea en un momento. No alcanza si tus funciones dicen `SET search_path = public` o si usas extensiones. Para eso, `testing::postgres("nombre").await` crea la base `prueba_nombre`, vacía, y devuelve `None` si falta `STROMA_PRUEBAS_PG`. La cuenta de esa dirección necesita permiso para crear bases. Si la base ya existía, la borra.

## Datos de prueba
<!-- busca: factory seed fixtures builder faker datos semilla -->

Usa una función que cree lo que necesitas con tus propias reglas, no con `INSERT` sueltos: si la regla cambia, los datos cambian con ella. Cada prueba abre su propia base, así que no hay que limpiar ni importa el orden.

Pon los datos que la prueba compara dentro de la prueba. Un número que viene de otro archivo no se entiende al fallar.

## Correr también con PostgreSQL y Redis
<!-- busca: integration tests postgres redis docker ci environment variable integración github actions -->

SQLite cubre casi todo y tarda milisegundos. PostgreSQL es más estricto con tipos, fechas y bloqueos, así que corre las dos:

```sh
STROMA_PRUEBAS_PG="postgres://usuario:clave@localhost/pruebas" \
STROMA_PRUEBAS_REDIS="redis://127.0.0.1:6379/9" stroma test
```

Sin `STROMA_PRUEBAS_PG`, `databases` solo da SQLite y **no avisa**. En tu integración continua, revisa que esté puesta.

## Cuando una prueba falla
<!-- busca: debug failing test rerun filter print nocapture depurar -->

- `stroma test prestamo` corre solo las que tienen ese texto en el nombre.
- Lo que escribas con `eprintln!` sale cuando la prueba falla. Para verlo siempre, `stroma test prestamo -- --nocapture`.
- Para ver las consultas que rechazó la base, mira el texto del error: `Failed` trae el código y el mensaje.
- Una prueba que a veces falla suele compartir algo: el nombre en `databases`, un puerto fijo o una variable del sistema.
