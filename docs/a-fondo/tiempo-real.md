# Tiempo real, eventos y caché, a fondo

Presencia, reconexión, avisos entre procesos y datos que se guardan un rato. Cada sección se lee sola. Lo básico está en [websockets.md](../websockets.md), [eventos.md](../eventos.md) y [cache.md](../cache.md).

## Elegir cómo avisar
<!-- busca: websocket vs events vs queue vs pubsub choose realtime notify polling cuál usar -->

| Quieres | Usa | Si nadie escucha |
| --- | --- | --- |
| Que otras partes de tu código reaccionen, en la misma transacción | `Events::emit` | No pasa nada |
| Que lo sepan otros procesos o páginas abiertas | `Bus::publish` | Se pierde |
| Que algo se haga seguro, aunque sea después | `Queue::push` | Espera en la base |

Un aviso puede perderse, así que nunca es el único lugar donde está el dato. Guarda primero, avisa después, y que la página pueda leerlo de nuevo.

## Decir quién está en la sala
<!-- busca: presence online users typing indicator join leave connected presencia escribiendo conectado -->

```rust ejemplos/tests/fondo/prestamos.rs
async fn opened(&self, c: &Client<Presente>) {
    c.join(&format!("sala:{}", c.data.sala));
    self.avisar(&c.data, "entra").await;
}
```

`closed` avisa que salió. Corre también si se cayó la red, pero puede tardar más de un minuto: es lo que tarda en notarse el silencio.

- Una persona con dos ventanas cuenta dos veces. Lleva la cuenta por persona si enseñas una lista.
- Si el proceso muere no hay `closed`. Trata la lista como aproximada.

Lo que cambia rápido y no importa después, como «está escribiendo», se avisa sin guardarlo y con un límite:

```rust ejemplos/tests/fondo/prestamos.rs
if texto == "escribe" && self.cache.allow(&format!("escribe:{}", c.id), 5, 10).await.unwrap_or(false) {
```

`c.id` es de cada proceso. Con varios y una caché compartida, usa el id de la persona.

## Volver a conectar desde la página
<!-- busca: reconnect javascript client browser onclose backoff disconnected reconexión navegador se corta -->

Al publicar una versión nueva o al cambiar de red, la conexión se corta. El navegador no la recupera solo: en `onclose` espera y conecta otra vez, el doble de tiempo en cada intento y hasta 30 segundos. La [demo](../demo.md) lo hace.

Al volver faltan los mensajes de en medio. Pide por HTTP lo que siguió al último que tienes, con un cursor, como en [datos.md](datos.md).

## Mandar algo solo a una persona
<!-- busca: private channel user notification direct message privado notificación personal -->

Da a cada quien su sala, con un nombre que salga de su sesión, como `cuenta:7`. Publica ahí desde cualquier ruta o trabajo.

El nombre lo decide el servidor en `opened`, con lo que puso la ruta en `Hub::accept`. Nunca uses una sala que llegue en un mensaje del navegador sin revisar el permiso: alguien pediría la de otro.

## No detener a los demás
<!-- busca: slow handler blocking websocket thread throughput lento bloquea -->

Cada conexión es una tarea aparte. Mientras corre `message`, solo espera la siguiente palabra de ese mismo cliente, y tampoco se le entregan avisos.

- Una consulta corta está bien. Una llamada a un modelo va en un trabajo, que publica el resultado en la sala.
- Un cálculo largo sí detiene a otros, porque no suelta el hilo. Usa `spawn_blocking`.
- Un cliente que no lee acumula hasta 1 MiB y se desconecta.

## Que todo se guarde o nada, con sus oyentes
<!-- busca: event listener transaction rollback domain events consistency oyente transacción -->

Emite con la `tx` de la transacción:

```rust ejemplos/tests/fondo/prestamos.rs
let p: Prestamo = sql!("INSERT INTO prestamos (libro, vence) VALUES ({libro}, {vence}) RETURNING id, libro, vence").one(&tx).await?;
eventos.emit(&tx, p.clone()).await?;
Ok(p)
```

Cada oyente recibe esa misma `tx`. Lo que escriban entra en la transacción, y si uno falla no se guarda nada. Para que un aviso salga solo si todo terminó bien, usa `within`:

```rust ejemplos/tests/fondo/prestamos.rs
let avisos = avisos.within(&tx);
```

Eso vale con `Bus::sql` y PostgreSQL. Con los demás, el aviso sale en el momento. Un oyente no debe llamar a otro servicio: encola un trabajo.

## Que un solo proceso haga algo
<!-- busca: distributed lock mutex cron single instance leader lock candado una vez varias copias -->

`Cache::add` guarda solo si la clave está libre, y dice si lo estaba:

```rust ejemplos/tests/fondo/prestamos.rs
cache.add(&format!("resumen:{dia}"), "1", 86_400).await
```

Necesita `Cache::sql` o `Cache::redis`: `Cache::memory` es de cada proceso. Es un candado que vence, no una garantía: si el proceso muere después de tomarlo, nadie más lo hará ese día. Para algo que debe hacerse sin falta, usa un trabajo con `unique`, o `every`.

## Decidir qué guardar en la caché
<!-- busca: cache invalidation ttl stale key per user forget stampede invalidar caché expirar -->

- Guarda lo caro que se repite. Una fila por su id ya es rápida sin caché.
- La clave lleva todo lo que cambia la respuesta: `libros:{pagina}:{orden}`, y el id de la persona si depende de ella.
- Bórrala donde cambia el dato, con `forget`. Un oyente evita olvidarlo: mira [eventos.md](../eventos.md).
- Pon un tiempo corto de todos modos, por si se te pasa un lugar.
- Si guardas un tipo y le agregas un campo, `remember` no puede leer lo viejo y lo calcula otra vez.
- Cuando vence una clave muy pedida, varias peticiones la calculan a la vez. Si eso pesa, renuévala con un trabajo por horario.

## Limitar cuántas veces hace algo alguien
<!-- busca: rate limit throttle abuse 429 too many requests per user límite abuso -->

`limit(clave, veces, segundos)` cuenta por la clave que le des y ya responde 429. Úsala con el id de la persona para lo que cuesta dinero o molesta a otros. El plazo empieza con el primer intento, así que al terminar vuelve a dejar pasar todos de golpe.

Para frenar a quien no ha entrado, usa los límites por dirección de [programa.md](../programa.md).

## Probar una sala
<!-- busca: test websocket gateway bus memory heard prueba mensajes -->

`Bus::memory` y su `listen` enseñan lo que se publicó:

```rust ejemplos/tests/fondo/prestamos.rs
let mut ana = web.get("/uno/Ana").socket().await.unwrap();
assert_eq!(oido.recv().await.unwrap().text, r#"{"que":"entra","quien":"Ana"}"#);
```

`socket` abre la conexión sin usar un puerto: [cómo](pruebas.md). Las reglas que no dependen de la conexión pruébalas aparte: son métodos normales.
