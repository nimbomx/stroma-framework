# Diseño

Lo que cada pieza promete y por qué. Léela antes de cambiar una garantía. Las de herramientas, modelos y agentes están en [diseno-ia.md](diseno-ia.md), y las decisiones propias de Rust en [decisiones.md](decisiones.md).

## La forma

- **Módulo:** un archivo con sus rutas, su lógica, su SQL y sus migraciones. La lógica no conoce HTTP.
- **Contrato:** un `impl` con `#[api]`. De cada método salen la ruta, el documento OpenAPI y la herramienta para agentes. Nadie escribe la ruta dos veces.
- **Inyección:** un `struct` recibe en su constructor lo que usa. Si falta algo, no compila. No hay contenedor ni búsqueda al ejecutar.
- **Middleware:** una capa que envuelve a un módulo o a la aplicación.
- **Guard:** una puerta que devuelve quién pide, o la respuesta que lo rechaza. Es parte del tipo del módulo: montar uno privado sin puerta no compila.
- **Lo que no se usa no pesa:** las piezas opcionales son características de Cargo, y ninguna registra nada global al cargarse.
- **Nombres:** la API y los comandos en inglés; lo que lee una persona, en español.

La hora sale de `Db::now` y va en segundos UTC, en columnas enteras. Así una prueba fija la hora y las dos bases se comportan igual.

## Conexiones

Código: `stroma/src/db/pool.rs`, `stroma/src/db/pg.rs`.

- Las lecturas cortas comparten conexión: varias salen en un paquete. Solo viaja junta una consulta que ya probó ser rápida y que no escribe.
- Una transacción tiene su conexión para ella sola, y `BEGIN` sale con su primera consulta.
- Una petición cancelada nunca deja una transacción a medias en una conexión que otro reciba.
- Si algo falla dentro de una transacción y nadie lo atiende, no se guarda nada y quien la abrió recibe el error.

## Migraciones

Código: `stroma/src/db/migrate.rs`.

- Solo avanzan. Cada módulo numera desde 1 y sin huecos, y se identifica por `(módulo, versión)`.
- Cada migración es una transacción que también anota su huella. Editar una que ya corrió es un error, nunca un aviso.
- Varios procesos pueden arrancar a la vez: un candado de transacción de PostgreSQL los pone en turno, y cada uno vuelve a revisar dentro de él.
- El SQL se escribe una vez. Seis palabras (`{id}`, `{int}`, `{bool}`, `{bytes}`, `{real}`, `{json}`) cambian según la base, y una migración puede dar otro texto para PostgreSQL.

## Cola

Código: `stroma/src/queue`. La tabla es la verdad; los avisos solo ahorran tiempo.

- **Se encola en la transacción de quien llama.** Si no se guarda el pedido, no existe el trabajo.
- **Al menos una vez.** Tomar un trabajo lo marca `running`, suma uno a `attempt` y pone en `run_at` la hora en que vence su préstamo, que se renueva solo mientras el trabajo sigue. Una sola condición (`run_at <= ahora`) encuentra los pendientes y los abandonados. En PostgreSQL usa `FOR UPDATE SKIP LOCKED`.
- **El turno es la prueba de propiedad.** `turn` sube uno cada vez que alguien toma el trabajo, y nunca vuelve atrás. Terminar o devolver exige `id`, `turn` y que siga `running`. Un trabajador lento que perdió su préstamo no toca nada. `attempt` no sirve para esto: reintentar los fallidos lo pone en cero.
- El que termina se borra. El que falla, o entra en pánico, espera 15 s, 30 s, 1 min y así hasta una hora. Al agotarse, o si se descarta, queda `failed` con su motivo.
- Si el proceso muere en el último intento, el siguiente que lo toma lo da por fallido sin ejecutarlo.
- `unique` es un índice único parcial sobre los que no han fallado. Repetir no es un error: responde que ya estaba.
- `NOTIFY` despierta a quien espera, y además todos miran la tabla cada segundo. PostgreSQL confirma de una en una las transacciones que avisan, así que solo una a la vez lleva el aviso (un candado que no espera). Tras cada aviso o trabajo, el trabajador vuelve a mirar tres veces cada 100 ms para encontrar a las que no avisaron.
- **Horarios:** una fila por nombre con su próxima hora. Quien logra adelantarla encola. Los momentos perdidos se vuelven uno solo. Si el proceso muere entre adelantar y encolar, esa vez se pierde.
- Redis cumple el mismo contrato, menos la transacción.

## Cuentas

Código: `stroma/src/auth`.

- Contraseñas con Argon2id (19 MiB, 2 vueltas, 1 hilo) y sal de 256 bits. Los secretos de sesión, token y enlace tienen 256 bits al azar, y la base guarda solo su SHA-256.
- Un correo que no existe tarda lo mismo que uno que sí. Olvidar la contraseña responde igual en los dos casos.
- El intento se cuenta **antes** de la comprobación lenta, para que muchos a la vez no pasen. Cinco en 15 minutos detienen la cuenta, y acertar los borra.
- Cambiar o restablecer la contraseña, o apagar la cuenta, cierra todas las sesiones y borra los tokens. Cada credencial lleva la generación de su cuenta, así que una que se estaba creando en ese momento tampoco sirve. Las tres avisan a `Accounts::on_closed`, para que el proyecto cierre lo suyo.
- La cookie es `HttpOnly` y `SameSite=Lax`. Con https es también `Secure` y se llama `__Host-...`, así que otro subdominio no puede poner la suya. Un cambio con cookie exige que `Origin` sea el del sitio. Un cambio con token no, porque el navegador no lo manda solo.
- Un token nunca tiene un permiso que le falte a su persona, ni al crearlo ni después: en cada uso se cruza con el rol. Un token no crea otros, no cambia la contraseña ni abre páginas.
- Una contraseña temporal solo sirve para cambiarla.
- Crear un token pide la contraseña actual.
- Sin quien entregue el enlace para restablecer, nadie recibe uno: no se escribe en el registro.
- El enlace para restablecer vale una hora y una vez. Hay tres pendientes como máximo por cuenta.

## Eventos y avisos

Código: `stroma/src/events.rs`. Son dos cosas distintas:

- **Evento:** algo pasó dentro de esta petición. Los oyentes corren en orden, en la misma transacción, y el fallo de uno deshace todo. Lo lento se deja en la cola.
- **Aviso:** un texto corto (7,500 bytes) para todos los procesos. Quien no escuchaba lo pierde. Con PostgreSQL sale al confirmarse la transacción.

## Archivos

Código: `stroma/src/files`.

- La clave vale lo mismo en un disco, en una dirección y en una firma: solo letras sin acentos, números, `.`, `-`, `_` y `/`. Nada se escapa, y ninguna parte empieza con punto, así que no sale de su lugar.
- El tipo sale de la terminación, nunca de quien sube. Lo que un navegador podría ejecutar, como HTML o SVG, es solo una descarga.
- En una carpeta, un archivo aparece entero o no aparece. En un bucket, la empresa compara la huella de lo que llega.
- El secreto no viaja: cada petición lleva una firma. Sin `https` no sale nada, salvo a esta máquina, y ninguna falla dice el secreto.
- Si el bucket está ocupado se insiste tres veces. Toda petición se puede repetir.
- Los bytes de un bucket no cruzan el servidor: `serve` manda al navegador con una dirección que vence en una hora.

## Caché

Código: `stroma/src/cache.rs`.

- Si la caché falla, `remember` calcula el valor. Nunca detiene una página.
- `add` y `bump` son atómicos: sirven de candado y de límite. El plazo de un contador empieza en la primera vez y no se alarga.
- La tabla de PostgreSQL es `UNLOGGED`.

## WebSockets

Código: `stroma/src/ws.rs`.

- La petición llega por la web normal, con sus guards. `accept` comprueba el origen, contesta y sigue en una tarea por cliente.
- Se habla a una sala con un aviso, desde cualquier petición, trabajo o máquina.
- Límites: 10,000 conexiones, 64 KiB por mensaje y 1 MiB en espera por cliente. Al lento se le desconecta. Un ping cada 30 s; dos sin respuesta cierran la conexión.
- Con cada ping se revisa de nuevo la credencial con que entró. Quien perdió la sesión, el token o un permiso recibe el código 1008. Si la base no contesta, sigue.
- Al apagar, cada cliente recibe el código 1001.

## Correo

Código: `stroma/src/mail.rs`.

- Va por la cola, así que puede repetirse si algo se corta justo después de entregar.
- Un rechazo 5xx es definitivo, menos el de la contraseña, que alguien puede corregir. Lo demás se reintenta.
- Sin TLS no sale nada, salvo a esta máquina. 
- Todo encabezado con acentos o saltos de línea se codifica, y una dirección con espacios o `<>` se rechaza: nadie agrega destinatarios desde un formulario.

## Programa

Código: `stroma/src/program.rs`, `stroma/src/address.rs`.

- Un proceso atiende web, cola y sockets, y todos oyen la misma señal de apagado.
- **Una petición que espera no detiene a otra:** cada una es una tarea.
- Con `SIGTERM`, lo que empezó termina, con un plazo. Si una parte cae, el proceso entero se apaga para que lo levanten.
- `GET /up` dice sí o no. El motivo va al registro.
- El registro no lleva parámetros de la dirección, valores de SQL ni secretos.
- La dirección de quien pide sale solo de los proxies que declaraste. Sin declararlos no hay límite por dirección, porque todos parecerían la misma.
- Un límite en memoria tiene tamaño fijo. Al llenarse suelta las claves que llevan más tiempo sin usarse, nunca todas a la vez, y no le cierra el paso a quien llega.

## Comando

Código: `stroma/src/command.rs`, `stroma-cli`. Cada pieza aporta sus subcomandos como un tipo, y el proyecto los reúne con los suyos en su propio binario. `stroma new` copia un proyecto real que se prueba con los demás, limpio o con demo. Sin una persona en la terminal no pregunta: crea el limpio.

## Pruebas

Toda pieza corre con SQLite en memoria, sin red ni puertos. Las de base corren también con PostgreSQL si `STROMA_PRUEBAS_PG` tiene una dirección, y las de Redis con `STROMA_PRUEBAS_REDIS`.
