# Eventos y avisos

Un módulo dice qué pasó y otros reaccionan sin que él los conozca. Léela cuando una acción tiene consecuencias en otra parte, o para avisar a otros procesos.

| | Evento | Aviso |
| --- | --- | --- |
| Quién lo recibe | Los que escuchan, en esta petición | Todos los procesos |
| Si uno falla | Falla la acción completa | Nadie se entera |
| Sirve para | Mantener los datos de acuerdo | Refrescar pantallas |

## Eventos

Cualquier tipo es un evento. Se dice con `emit`:

```rust ejemplos/src/bin/sala.rs
self.eventos.emit(&self.db, m.clone()).await?;
```

Y se escucha en un solo lugar, que `main` entrega a los módulos:

```rust ejemplos/src/bin/sala.rs
Events::new()
    .on(move |m: Arc<Mensaje>, _db| {
        let cache = cache.clone();
        async move { Ok(cache.forget(&format!("sala:{}", m.sala)).await?) }
    })
```

Corren en orden. Quien escucha recibe la `Db` de quien habló: dentro de una transacción, es la misma, y un error deshace todo. Lo lento va a la cola con `Queue::sql(&db)`.

## Avisos

`Bus::publish(canal, texto)` manda un texto corto a todos los procesos, y `listen` los recibe:

- `publish_json` manda un dato en JSON. Úsalo si lo lee una [isla](islas.md).
- `Bus::sql(&db)` usa los avisos de PostgreSQL y salen al confirmarse la transacción si lo haces con `within(&tx)`. Con SQLite solo llegan a este proceso.
- `Bus::redis(&redis)` los manda por Redis, y `Bus::memory()` es para pruebas.
- Caben 7,500 bytes. Para algo más grande, manda dónde leerlo.
- Quien no estaba escuchando lo pierde. Lo que importa se guarda en la base.

Para llevarlos a una página, sigue en [websockets.md](websockets.md).

**Más a fondo:** presencia, reconexión, avisos a una persona, candados y caché, en [a-fondo/tiempo-real.md](a-fondo/tiempo-real.md).
