# Trabajos, a fondo

Cobros que no se repiten, trabajos largos, varias colas y qué hacer con los que fallan. Cada sección se lee sola. Lo básico está en [colas.md](../colas.md).

## Encolar junto con lo que guardas
<!-- busca: enqueue transaction commit outbox after commit atomic encolar transacción se pierde -->

Con `Queue::sql(&tx)`, el trabajo se guarda si la transacción termina, y no se guarda si se deshace. Viaja junto con el final y no cuesta otro viaje a la base.

- Por eso, si la base lo rechaza, el error sale en la siguiente consulta o al terminar `Db::tx`, y nada queda guardado.
- Con `unique` sí hace el viaje en ese momento, porque `push` contesta si ya estaba.
- Si tu programa entra a PostgreSQL con una cuenta limitada, dale `GRANT SELECT, INSERT ON stroma_jobs`. El trabajador necesita también `UPDATE` y `DELETE`.
- Un trabajador despierta al llegar un trabajo. Si llegan muchos a la vez, algunos esperan hasta una décima de segundo. En casos raros, como una transacción larga, hasta un segundo.

## Que un cobro no se haga dos veces
<!-- busca: idempotent idempotency key exactly once duplicate charge payment retry repetido doble -->

Un trabajo puede correr dos veces: si el proceso muere después de cobrar y antes de anotarlo, otro lo toma. La cola no puede evitarlo, y tu trabajo sí:

```rust ejemplos/tests/fondo/colas.rs
if hecho.is_some() {
    return Ok(());
}
let (estado, texto) = pagos.cobrar(&format!("pedido-{}", c.pedido), &c).await.map_err(Failed::retry)?;
```

1. Mira si ya está hecho.
2. Manda una llave que sea siempre la misma para ese pedido. Las empresas de pagos la usan para no cobrar otra vez.
3. Guarda el recibo con una columna única y `ON CONFLICT DO NOTHING`.

El paso 2 cubre el hueco entre cobrar y guardar. Sin él, los otros dos no bastan.

## Decidir si se intenta otra vez
<!-- busca: retry backoff discard permanent failure 4xx 5xx timeout reintentar descartar -->

```rust ejemplos/tests/fondo/colas.rs
match estado {
    200..=299 => {}
    400..=499 if estado != 429 => return Err(Failed::discard(format!("pagos contestó {estado}"))),
    _ => return Err(Failed::retry(format!("pagos contestó {estado}"))),
}
```

- `retry` es para lo que se arregla solo: la red, un servicio saturado, la base. Un error de la base con `?` ya es un `retry`.
- `discard` es para lo que dará lo mismo siempre: datos malos, una tarjeta rechazada.
- La espera crece: 15 s, 30 s, 1 min, hasta una hora. Con `max_attempts: 8` insiste cerca de media hora. Para otras esperas, `Worker::waits(&[60, 600, 3600])`: la última se repite.
- `Failed::retry_in(120, motivo)` espera justo eso. Úsalo si el servicio te dijo cuándo volver.
- El motivo se guarda en la tabla y sale en el registro. No pongas datos de la persona ni llaves.

## Evitar trabajos repetidos en la fila
<!-- busca: unique job dedupe debounce double click único duplicado -->

```rust ejemplos/tests/fondo/colas.rs
let o = Options { queue: "pagos".into(), unique: format!("pedido-{pedido}"), priority: 10, max_attempts: 8, ..Options::default() };
```

Mientras uno con la misma llave espera o corre, `push` devuelve `false` y no agrega otro. Al terminar, la llave queda libre. Por eso no reemplaza a la primera sección: evita dos clics seguidos, no un cobro de ayer.

## Hacer algo más tarde
<!-- busca: delay later schedule once tomorrow reminder recordatorio mañana programar -->

`Options { delay: 86_400, ..Options::default() }` espera un día. Al correr, revisa otra vez si todavía tiene sentido: el pedido pudo cancelarse. Para algo que se repite usa `every`, en [colas.md](../colas.md).

## Partir un trabajo largo
<!-- busca: long running chunk batch progress resume big import timeout largo por partes avance -->

Haz una parte y deja la siguiente en la cola, en la misma transacción:

```rust ejemplos/tests/fondo/colas.rs
let parte = sql!("SELECT pedido FROM cobros WHERE pedido > {i.desde} ORDER BY pedido LIMIT 100").scalars::<i64>(db).await?;
let Some(ultimo) = parte.last().copied() else { return Ok(()) };
```

```rust ejemplos/tests/fondo/colas.rs
Queue::sql(&tx).push(&Informe { desde: ultimo }, Options::default()).await.map_err(Failed::retry)?;
```

- Un reinicio pierde una parte, no todo.
- Entre parte y parte corren los demás.
- Para enseñar el avance, guárdalo en una tabla, como `avance` en ese archivo.

## Separar lo urgente de lo lento
<!-- busca: multiple queues priority worker dedicated concurrency varias colas prioridad urgente -->

`priority` ordena dentro de una cola: el número menor sale primero. No interrumpe a uno que ya empezó. Si un informe puede tardar minutos, dale a lo urgente su propio `Worker`:

```rust ejemplos/tests/fondo/colas.rs
let urgentes = Worker::new(Queue::sql(db)).queues(&["pagos"]).size(4).on(move |c: Cobro| {
```

Cada uno va en su `task` de `Program`. `size` dice cuántos trabajos hace a la vez. Una cola que ningún `Worker` atiende se llena sin avisar.

## Elegir cuánto dura el préstamo
<!-- busca: lease visibility timeout stuck running crashed worker atorado préstamo -->

`lease` son los segundos que tarda otro en tomar el trabajo de un proceso que murió: 60 al principio. Mientras el trabajo corre, su préstamo se renueva solo, así que no depende de cuánto tarde.

Un cálculo que no suelta el hilo puede impedir la renovación. Ponlo en `spawn_blocking`. Y pon un tiempo máximo a cada llamada externa: un trabajo que espera para siempre también se renueva para siempre.

## Revisar y repetir los que fallaron
<!-- busca: failed jobs dead letter retry inspect monitor status fallidos reintentar revisar -->

Si tu proyecto montó `stroma::command::Queue`:

```sh
./tienda queue status      # cuántos esperan, corren y fallaron
./tienda queue retry       # los fallidos vuelven a la fila
```

Desde tu código, `Queue::counts` y `Queue::retry_failed`. Los fallidos se quedan con su motivo hasta que los repitas o los borres. Avisa a alguien cuando `failed` suba.

`Worker::on_failed` corre cuando un trabajo ya no se va a intentar, con el trabajo y su motivo. Sirve para avisar a una persona o para marcar el pedido como no cobrado. Si el proceso muere antes de que termine, otro trabajador toma el trabajo y avisa. Por eso puede correr dos veces: que repetirlo no haga daño.

## Cambiar la forma de un trabajo
<!-- busca: deploy versioning payload change kind rename schema compat cambiar datos despliegue -->

Al publicar una versión nueva puede haber trabajos escritos por la anterior. Un campo nuevo necesita un valor propio, o los viejos se descartan como «datos ilegibles»:

```rust ejemplos/tests/fondo/colas.rs
#[serde(default = "pesos_mexicanos")]
pub moneda: String,
```

- No cambies `KIND`. Para una forma muy distinta, crea otro trabajo y atiende los dos hasta que la fila se vacíe.
- Guarda el id y no la fila entera. Al correr, lee el dato actual.

## Probar un trabajo que llama afuera
<!-- busca: test job http stub fake drain prueba simular mock -->

Pide el servicio como un `trait` y en la prueba entrega uno que contesta lo que digas:

```rust ejemplos/tests/fondo/colas.rs
struct Fingidos(u16, AtomicUsize);
impl Pagos for Fingidos {
```

```rust ejemplos/tests/fondo/colas.rs
assert_eq!(urgentes.drain().await.unwrap(), 1);
assert_eq!(cola.counts().await.unwrap(), Counts { waiting: 0, running: 0, failed: 1 });
```

`drain` solo toma lo que ya toca. Un trabajo con `delay` o que espera su siguiente intento se queda, y puedes comprobarlo con `counts`.
