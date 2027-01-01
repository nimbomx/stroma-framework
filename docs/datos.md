# Base de datos y migraciones

Abre PostgreSQL o SQLite, crea tablas y escribe en una transacción. Léela antes de guardar datos.

PostgreSQL es la base principal. SQLite sirve para las pruebas y para un sitio pequeño. El mismo código corre en las dos, y la dirección elige: `postgres://...` o `sqlite:archivo.sqlite`.

## Crear tablas

Cada módulo declara sus pasos, en orden:

```rust ejemplos/src/bin/sala.rs
let salas = Migrations::new("sala")
    .step("mensajes", "CREATE TABLE mensajes (id {id}, sala TEXT NOT NULL, autor TEXT NOT NULL, texto TEXT NOT NULL)")
    .step("por sala", "CREATE INDEX mensajes_sala ON mensajes (sala, id)");
vec![auth::migrations(), cache::migrations(), salas]
```

Usa estas palabras donde las dos bases difieren. Si no bastan, `step_for` recibe un texto para cada una.

| Palabra | PostgreSQL | SQLite |
| --- | --- | --- |
| `{id}` | `BIGINT` que se numera solo | `INTEGER PRIMARY KEY` |
| `{int}` | `BIGINT` | `INTEGER` |
| `{bool}` | `BOOLEAN` | `BOOLEAN` |
| `{bytes}` | `BYTEA` | `BLOB` |
| `{real}` | `DOUBLE PRECISION` | `REAL` |
| `{json}` | `JSONB` | `TEXT` |
| `{uuid}` | `UUID` | `TEXT` |
| `{timestamp}` | `TIMESTAMPTZ` | `TEXT` |
| `{date}` y `{time}` | `DATE` y `TIME` | `TEXT` |

`migrate(&db, &tablas())` corre las que faltan. Nunca edites una que ya corrió: el arranque se detiene y dice cuál, antes de tocar nada. Agrega otra. Cada una es una transacción, y dos procesos que arrancan juntos esperan su turno.

```sh
stroma db status
stroma db migrate --plan
stroma db migrate
```

`--plan` dice qué correría y qué arriesgas con los datos que tiene hoy esa base: qué tabla o columna se borra, con cuántas filas, y qué detiene las escrituras. No corre nada. Con `--json` trae también cada sentencia. En una terminal, `migrate` pregunta antes de borrar datos; `--force` contesta que sí, y un script no recibe preguntas.

## Consultar

`sql!` manda cada valor entre llaves como parámetro, así que no hay SQL armado con texto:

```rust ejemplos/src/bin/tareas.rs
let parecido = format!("%{texto}%");
q = q.and(sql!(" AND titulo LIKE {parecido}"));
```

| Verbo | Devuelve |
| --- | --- |
| `.all(&db)` | Todas las filas |
| `.one(&db)` | La primera, o el error `NotFound` |
| `.opt(&db)` | La primera, si hay |
| `.scalar(&db)`, `.scalar_opt(&db)`, `.scalars(&db)` | Solo la primera columna |
| `.exec(&db)` | Cuántas filas cambió |

Una lista va en `IN ({ids})`. Para una columna `{json}` manda `Json(&valor)` y márcala con `#[row(json)]` en tu `struct`. En PostgreSQL escribe `{true}` y no `1`.

Los tipos de PostgreSQL se escriben y se leen con los de Rust. En SQLite van como texto que se ordena igual:

| Columna | En Rust |
| --- | --- |
| `SMALLINT`, `INTEGER`, `BIGINT` | Cualquier entero, como `i64` o `i32`. Al leer, falla si el número no cabe |
| `UUID` | `stroma::uuid::Uuid`. Su `now_v7` crea uno que se ordena por fecha |
| `TIMESTAMPTZ` | `stroma::jiff::Timestamp` |
| `TIMESTAMP`, `DATE`, `TIME` | `DateTime`, `Date` y `Time` de `stroma::jiff::civil` |
| `CREATE TYPE ... AS ENUM` | Se lee como `String`. Para guardarlo, `CAST({estado} AS mi_tipo)` |

Un tipo tuyo se lee si le das `stroma::db::Column`, y se manda con `ToValue`. `NUMERIC` no tiene uno: conviértelo en la consulta, como `total::text`.

Un valor que se calcula se guarda antes en una variable si lleva comillas, porque la macro lee un solo texto.

## Una transacción

Lo que recibe `tx` entra en ella. Si el bloque devuelve un error, se deshace todo. Aquí el mensaje y su trabajo se guardan juntos, o ninguno:

```rust ejemplos/src/bin/mensajes.rs
.tx(|tx| async move {
    let m: Mensaje = sql!("INSERT INTO mensajes (para, texto) VALUES ({nuevo.para}, {nuevo.texto}) RETURNING id, para, texto, estado").one(&tx).await?;
    Queue::sql(&tx).push(&Enviar { mensaje: m.id }, Options::default()).await?;
    Ok(m)
})
```

Usa siempre `tx` adentro, no la `Db` de afuera. No llames a otro servicio dentro de una transacción: retiene una conexión.

Si ignoras el error de una consulta dentro de `tx`, PostgreSQL ya no guarda nada, y `tx` devuelve el error aunque el bloque diga `Ok`.

## Las conexiones

Se abren cuando hacen falta, hasta el número de `Options`. Si la base se reinicia, las rotas se cambian solas: una consulta que ya iba en camino falla, y las siguientes no. Si una persona cierra la página a media transacción, esta se deshace antes de que otra petición use la conexión.

En PostgreSQL, una de cada cuatro es un carril: por ella viajan juntas las lecturas cortas de muchas peticiones, y cada una cuesta mucho menos. No tienes que hacer nada. Una consulta entra al carril si es un `SELECT` que ya contestó rápido tres veces, y sale si un día tarda más de 20 milisegundos. Lo que escribe, lo que espera un candado y las transacciones siempre tienen una conexión para ellas solas.

En la dirección, `sslmode` dice cómo se protege el viaje. Si la base está en otra máquina, usa `verify-full`: `require` cifra, pero no comprueba quién contesta. `sslrootcert` nombra el archivo de tu autoridad, si no es una pública.

Una lista por páginas con `JOIN` puede gastar más en planear que en leer. Si `EXPLAIN` lo muestra, agrega `options=-c%20plan_cache_mode%3Dforce_generic_plan` a la dirección. Afecta a todas las consultas, así que mide antes y después.

`db.postgres()` da PostgreSQL directo, con una conexión aparte: `listen` oye un canal, y `connect` abre un cliente de `tokio_postgres`, por ejemplo para `COPY`.

## La hora

`db.now()` son segundos UTC. En una prueba, `Db::with_clock(Clock::fixed(..))` la detiene y `advance` la adelanta. El reloj de verdad no se adelanta: `advance` detiene la prueba y lo dice.

## Errores

| Error | Cuándo | Si no lo tratas |
| --- | --- | --- |
| `NotFound` | `.one` no encontró nada | `404` |
| `Unique` | Ese valor ya está | `409` |
| `Reference` | Falta la fila a la que apunta, o alguien usa la que borras | `409` |
| `Overlap` | Choca con una restricción `EXCLUDE`, como dos citas encimadas | `409` |
| `Check` | No cumple un `CHECK` | `422` |
| `Failed` | Lo demás | `503` |

`Unique`, `Reference`, `Overlap` y `Check` llevan el nombre de la restricción. El motivo de `Failed` va al registro sin los valores de la consulta, y a la persona le llega un `503`.

**Más a fondo:** páginas, filtros, relaciones, choques entre dos personas, migraciones con datos, en [a-fondo/datos.md](a-fondo/datos.md).
