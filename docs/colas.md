# Trabajos en segundo plano

Deja para después lo lento, reintenta lo que falla y repite tareas por horario. Léela antes de mandar correos o llamar a otro servicio dentro de una petición.

Los trabajos viven en tu base. No hace falta Redis.

## Declarar y encolar

`KIND` es el nombre que queda guardado: no lo cambies mientras haya trabajos esperando.

```rust ejemplos/src/bin/mensajes.rs
impl Task for Enviar {
    const KIND: &'static str = "enviar";
}
```

```rust ejemplos/src/bin/mensajes.rs
Queue::sql(&tx).push(&Enviar { mensaje: m.id }, Options::default()).await?;
```

Con la `tx` de una transacción, el trabajo solo existe si la transacción termina bien. `Options` cambia la cola, la espera, la prioridad y los intentos. Con `unique`, no se agrega otro igual mientras uno espera o corre.

Agrega `queue::migrations()` a tus tablas.

## Atender

Un `Worker` tiene una función por cada tipo de trabajo:

```rust ejemplos/src/bin/mensajes.rs
Worker::new(Queue::sql(&db)).on(move |c: Enviar| {
    let db = db.clone();
    async move {
        sql!("UPDATE mensajes SET estado = 'enviado' WHERE id = {c.mensaje}").exec(&db).await.map_err(Failed::retry)?;
        Ok(())
    }
})
```

- `Failed::retry` lo intenta otra vez: a los 15 s, 30 s, 1 min, hasta una hora entre intentos. A los 5 intentos queda como fallido.
- `Failed::discard` lo guarda como fallido y ya no lo intenta.
- Un trabajo puede correr dos veces si su proceso muere a la mitad. Escríbelo para que repetirlo no haga daño.
- Corre 8 a la vez, y `size` lo cambia. Mientras trabaja renueva su préstamo solo, así que un trabajo largo no necesita ningún ajuste.

Dale `worker.run(alto)` a tu `Program`, como en [programa.md](programa.md). En PostgreSQL un aviso despierta a los trabajadores en milisegundos.

## Repetir por horario

`every` agrega un trabajo cada vez que toca, con cinco campos de cron en UTC. Aunque lo corran varios procesos, cada trabajo se agrega una vez:

```rust stroma/tests/cola.rs
.every(&db, "saludo", "*/5 * * * *", &saludo("cron"), Options::default())
```

## Con Redis

Enciende la característica `redis` y cambia `Queue::sql(&db)` por `Queue::redis(&redis)`. El resto es igual, pero el trabajo ya no entra en la transacción de tu base.

## Revisar y probar

`queue status` y `queue retry` en los comandos de tu proyecto cuentan los trabajos y repiten los fallidos. En una prueba, `drain` corre todo lo pendiente y dice cuántos fueron:

```rust ejemplos/src/bin/mensajes.rs
assert_eq!(trabajador(&db).drain().await.unwrap(), 1);
```

**Más a fondo:** cobros que no se repiten, trabajos largos, varias colas, los que fallan, en [a-fondo/colas.md](a-fondo/colas.md).
