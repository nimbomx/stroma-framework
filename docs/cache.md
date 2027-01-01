# Caché y límites

Guarda un resultado por un rato y frena los abusos. Léela cuando una consulta se repite mucho o cuando alguien puede llamar demasiadas veces.

## Recordar

```rust ejemplos/src/bin/sala.rs
self.cache.remember(&format!("sala:{sala}"), 60, leer).await
```

Devuelve lo guardado, o corre `leer` y lo guarda 60 segundos. Si la caché falla, calcula el valor: nunca detiene una página. `forget` olvida una entrada cuando cambia.

## Limitar

```rust ejemplos/src/bin/sala.rs
self.cache.limit(&format!("decir:{}", autor.id), 30, 60).await?;
```

Permite 30 veces cada 60 segundos, y después responde `429` con cuánto esperar. `allow` hace lo mismo y devuelve un `bool`.

Eso limita a una cuenta o a un correo. Para limitar cada dirección de red en toda la aplicación, mira [programa.md](programa.md).

## Dónde vive

| | Úsala |
| --- | --- |
| `Cache::sql(&db)` | Varios procesos con la misma base. Agrega `cache::migrations()` |
| `Cache::redis(&redis)` | Mucho tráfico |
| `Cache::memory()` | Un solo proceso, y las pruebas |

`add` guarda solo si no había nada, así que sirve de candado. `bump` cuenta. Los dos son atómicos.

**Más a fondo:** presencia, reconexión, avisos a una persona, candados y caché, en [a-fondo/tiempo-real.md](a-fondo/tiempo-real.md).
