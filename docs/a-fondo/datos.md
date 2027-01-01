# La base de datos, a fondo

Consultas reales: páginas, filtros, relaciones, choques y pruebas. Cada sección se lee sola. Lo básico está en [datos.md](../datos.md).

Todos los ejemplos corren igual en PostgreSQL y en SQLite.

## Leer una fila, varias o un número
<!-- busca: select find first get all count query scalar obtener buscar por id -->

`#[data(row)]` llena los campos por el nombre de la columna. Un `NULL` pide un campo `Option`:

```rust ejemplos/tests/fondo/datos.rs
pub struct Libro {
    pub id: i64,
    pub titulo: String,
    pub autor: String,
    pub anio: Option<i64>,
    pub precio: i64,
}
```

```rust ejemplos/tests/fondo/datos.rs
let fila = sql!("SELECT id, titulo, autor, anio, precio FROM libros WHERE id = {id}").opt(db).await?;
fila.ok_or(LibroFallo::NoExiste { id })
```

Para dos o tres columnas sueltas basta una tupla: `all::<(i64, String)>(&db)`. Una tupla llena los campos por su orden, no por su nombre. Escribe las columnas en lugar de `*`: una migración que agrega una no cambia lo que lees.

## Saber que un valor ya existe
<!-- busca: unique duplicate violation conflict 409 repetido duplicado único correo ya registrado db::Error -->

Pon `UNIQUE` en la tabla y trata el choque. Preguntar antes con un `SELECT` deja un hueco entre la pregunta y el `INSERT`.

```rust ejemplos/tests/fondo/datos.rs
impl From<db::Error> for LibroFallo {
    fn from(e: db::Error) -> Self {
        match e {
            db::Error::Unique(_) => Self::Repetido,
            _ => Self::Base,
        }
    }
}
```

`Unique` trae el nombre de la restricción en PostgreSQL y las columnas en SQLite: si tienes dos, mira cuál fue. `Reference` avisa que falta la fila a la que apuntas, o que otra usa la que borras.

## Impedir que dos cosas se encimen
<!-- busca: overlap exclusion constraint exclude gist range booking appointment double booking reserva cita horario ocupado check constraint 23P01 -->

En PostgreSQL la tabla misma puede rechazar dos citas a la misma hora. Revisarlo antes con un `SELECT` deja un hueco por donde entran dos a la vez. La tabla de `ejemplos/tests/fondo/citas.rs` lleva `EXCLUDE USING gist (tstzrange(empieza, termina) WITH &&)`.

El choque llega como `Overlap`, con el nombre de la restricción. Un `CHECK` llega como `Check`:

```rust ejemplos/tests/fondo/citas.rs
db::Error::Overlap(_) => Self::Ocupado,
db::Error::Check(regla) if regla == "dura_algo" => Self::SinDuracion,
```

Para que choquen solo las de un mismo profesional, agrega `profesional_id WITH =` y la extensión `btree_gist`. SQLite no tiene `EXCLUDE`: prueba esto con PostgreSQL.

## Paginar una lista
<!-- busca: pagination page limit offset cursor infinite scroll paginación siguiente anterior total -->

Con número de página, para una lista que alguien recorre con botones:

```rust ejemplos/tests/fondo/datos.rs
let salto = (numero - 1) * por;
let filas = sql!("SELECT id, titulo, autor, anio, precio FROM libros ORDER BY titulo, id LIMIT {por} OFFSET {salto}").all(db).await?;
Ok((filas, sql!("SELECT count(*) FROM libros").scalar(db).await?))
```

Con cursor, para listas largas, «cargar más» o una API. No se salta ni repite filas si alguien agrega una mientras lees, y la página mil cuesta lo mismo que la primera:

```rust ejemplos/tests/fondo/datos.rs
sql!("SELECT id, titulo, autor, anio, precio FROM libros WHERE id > {cursor} ORDER BY id LIMIT {por}").all(db).await
```

- Termina siempre el `ORDER BY` con `id`. Si dos filas empatan, la base puede cambiarlas de lugar entre páginas.
- Pon un máximo a `por`. Mira cómo se revisa en [peticiones.md](peticiones.md).

## Filtros opcionales
<!-- busca: dynamic where filter search in list like optional query builder condiciones dinámicas filtrar -->

`and` agrega un pedazo a la consulta, y sus valores siguen viajando como parámetros:

```rust ejemplos/tests/fondo/datos.rs
if !f.autores.is_empty() {
    q = q.and(sql!("AND autor IN ({f.autores})"));
}
if let Some(anio) = f.desde {
    q = q.and(sql!("AND anio >= {anio}"));
}
```

- Empieza con `WHERE 1 = 1` y cada filtro agrega su `AND`.
- Una lista vacía en `IN` no encuentra nada, por eso el `if`.
- `LIKE` distingue mayúsculas en PostgreSQL y no en SQLite. Compara `lower(titulo)`, como en ese archivo. En SQLite, `lower` no cambia las letras con acento.

## Dejar que la persona elija el orden
<!-- busca: order by sort dynamic column injection ordenar orden columna -->

El nombre de una columna no puede ser parámetro. Escógelo de una lista cerrada:

```rust ejemplos/tests/fondo/datos.rs
let orden = match f.orden.as_str() {
    "precio" => sql!("ORDER BY precio, id"),
    "nuevos" => sql!("ORDER BY anio DESC NULLS LAST, id"),
    _ => sql!("ORDER BY titulo, id"),
};
```

`sql!` solo acepta texto escrito en tu código, así que no puedes pegar por error lo que llegó.

## Leer relaciones sin una consulta por fila
<!-- busca: n+1 eager loading relationship join has many belongs to relaciones cargar -->

Trae todos los hijos en una consulta y agrúpalos por su dueño:

```rust ejemplos/tests/fondo/datos.rs
let ids: Vec<i64> = todos.iter().map(|l| l.id).collect();
let mut de_cada: HashMap<i64, Vec<Resena>> = HashMap::new();
for r in sql!("SELECT libro_id, texto, estrellas FROM resenas WHERE libro_id IN ({ids}) ORDER BY id").all::<Resena>(db).await? {
    de_cada.entry(r.libro_id).or_default().push(r);
}
```

Son dos consultas para cualquier número de libros. Si solo quieres un número por fila, usa `JOIN` con `GROUP BY`.

## Ver qué consultas hace una página
<!-- busca: slow query log profile debug explain queries count n+1 performance debugbar telescope lento consultas repetidas cuánto tarda medir -->

Enciende el programa con `STROMA_CONSULTAS=1`. Cada petición deja en el registro cuántas hizo, cuánto tardaron y cuáles son, con la más lenta arriba:

```text
GET /tienda: 3 consultas, 2.4 ms en la base
     1.6 ms  SELECT id, nombre, precio FROM productos ORDER BY id LIMIT $1
     0.8 ms  2 veces  SELECT count(*) FROM pedidos WHERE producto_id = $1
```

Muchas `veces` en la misma línea es una consulta por fila. El tiempo incluye la espera por una conexión. Los valores no se escriben. Es para tu máquina: en un servidor llena el registro.

En una prueba, `db::watch` da la lista, para que una página no crezca sin que lo notes:

```rust ejemplos/tests/fondo/datos.rs
let (f, vistas) = db::watch(fichas(&db)).await;
assert_eq!(vistas.len(), 2);
```

Sirve igual con una petición, como `web.get("/libros").send()`. Para saber por qué una es lenta, ponle `EXPLAIN ANALYZE` delante en `psql`.

## Guardar varias cosas o ninguna
<!-- busca: transaction commit rollback atomic savepoint bulk insert batch import csv seed transacción deshacer importar masivo -->

```rust ejemplos/tests/fondo/datos.rs
db.tx(|tx| async move {
    for (titulo, autor, precio) in nuevos {
        sql!("INSERT INTO libros (titulo, autor, precio) VALUES ({titulo}, {autor}, {precio})").exec(&tx).await?;
    }
    Ok(nuevos.len())
})
.await
```

- Un error deshace todo. También si la persona cierra la conexión a la mitad.
- Dentro usa solo `tx`. Con la `Db` de afuera, la consulta va por otra conexión.
- Una `tx` dentro de otra es un punto de guardado: si falla la de adentro y tratas el error, la de afuera sigue.
- No llames a otro servicio dentro. Retiene una conexión mientras esperas.
- Para cientos de miles de filas en PostgreSQL usa `COPY`, con el cliente que da `db.postgres()`.

## Dos personas cambian lo mismo
<!-- busca: concurrency optimistic locking lost update race version stock inventario concurrencia choque -->

Escribe solo si nadie cambió lo que leíste, y mira cuántas filas tocaste:

```rust ejemplos/tests/fondo/datos.rs
Ok(sql!("UPDATE libros SET precio = {ahora} WHERE id = {id} AND precio = {antes}").exec(db).await? == 1)
```

Si da `false`, vuelve a leer y dile a la persona. Con una columna `version` que sube en cada cambio funciona para toda la fila. Para restar existencias basta una sola orden: `UPDATE ... SET quedan = quedan - 1 WHERE id = {id} AND quedan > 0`.

## Varias lecturas a la vez
<!-- busca: concurrent parallel join try_join dashboard latency rendimiento lento viajes juntas -->

Las consultas que no dependen una de otra pueden correr juntas:

```rust ejemplos/tests/fondo/datos.rs
stroma::tokio::try_join!(
    sql!("SELECT count(*) FROM libros").scalar(db),
    sql!("SELECT id, titulo, autor, anio, precio FROM libros ORDER BY id DESC LIMIT 5").all(db),
)
```

Cada una puede ocupar una conexión. Dentro de una transacción no ganas nada: comparten la misma y esperan su turno. Y como corren aparte, pueden ver momentos distintos de la base.

## Cambiar una tabla que ya tiene datos
<!-- busca: migration alter table add column rename index migración agregar columna índice foreign key -->

Agrega un paso al final. Nunca edites uno que ya corrió ni lo cambies de lugar: su número es su posición.

```rust ejemplos/tests/fondo/datos.rs
.step("por autor", "CREATE INDEX libros_autor ON libros (autor, id)")
```

- Una columna nueva obligatoria necesita `DEFAULT`, porque las filas de antes no la tienen.
- Para quitar o renombrar una columna sin cortar el servicio, hazlo en dos entregas: primero el código que ya no la usa, y luego la migración.
- Pon un índice donde filtras u ordenas. Crear uno en una tabla grande detiene las escrituras mientras dura.
- No hay vuelta atrás automática. Para deshacer, escribe otra migración.

## Fechas y horas
<!-- busca: date time timestamp timezone created_at zona horaria fecha -->

Para saber cuándo se creó algo, guarda los segundos de `db.now()` en una columna `{int}`: una prueba puede [mover el reloj](pruebas.md). Para una cita o un horario usa `{timestamp}`, `{date}` y `{time}`, que se leen con los tipos de `stroma::jiff`:

```rust ejemplos/tests/fondo/citas.rs
pub id: Uuid,
pub cliente: String,
#[schemars(with = "String")]
pub empieza: Timestamp,
```

- `Timestamp` es un momento, igual en todas las zonas. Se muestra en la de la persona con `empieza.in_tz("America/Mexico_City")`.
- `schemars(with = "String")` le dice a la API cómo se ve. Solo hace falta con las fechas de `jiff`, y en un `struct` con `#[data]`.
- `Time` llega hasta las 23:59. PostgreSQL acepta `24:00`, y leerlo falla.

## Probar contra PostgreSQL
<!-- busca: testing database postgres sqlite test real base de datos pruebas ssl certificate -->

`databases` da SQLite siempre, y PostgreSQL si `STROMA_PRUEBAS_PG` tiene una dirección. Escribe la prueba una vez y corre en las dos:

```rust ejemplos/tests/fondo/datos.rs
for db in databases("fondo_datos").await {
    migrate(&db, &[libros()]).await.unwrap();
```

El nombre es el de su esquema, que se borra y se crea vacío. Usa uno distinto en cada prueba. Si tu PostgreSQL local usa un certificado propio, termina la dirección con `?sslmode=disable`, y solo en tu máquina.
