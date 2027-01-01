# El comando y los comandos de tu proyecto

`stroma` empieza proyectos, lee guías y, dentro de un proyecto, corre también los comandos de ese proyecto. Léela al crear un proyecto o al agregar un comando.

## `stroma`

Se instala con `cargo install --locked --git https://github.com/nimbomx/stroma-framework --tag v0.1.0-beta.12 stroma-cli`. Lleva dentro las plantillas, las guías y los ejemplos de su versión.

| Comando | Hace |
| --- | --- |
| `stroma new tienda` | Pregunta si quieres una copia limpia o con demo, qué base usa y cómo creas [la primera cuenta](primer-acceso.md), y crea el proyecto |
| `stroma new tienda --clean` | La copia limpia, sin preguntar: cuentas, un módulo, sus pruebas y un `AGENTS.md`. `CLAUDE.md` solo apunta a él |
| `stroma new tienda --demo` | La copia con [demo](demo.md), sin preguntar |
| `stroma new tienda --db sqlite` | Los datos en un archivo, sin instalar una base. Con `postgres`, el principal |
| `stroma new tienda --setup open` | La primera cuenta sin token, solo desde tu máquina. Con `token`, el modo de siempre |
| `stroma module facturas factura` | Agrega un módulo a `src/` y lo monta en `lib.rs`, para el papel `desarrollador`. Si cambiaste mucho ese archivo, no lo toca y dice qué agregar |
| `stroma agent ayudante` | Agrega un agente con sus guardrails y sus evals |
| `stroma panel` | Abre el [panel](panel.md) para encender, vigilar y publicar el proyecto |
| `stroma add 404` | Pone en `src/404.html` la página de una dirección que no existe, para que la [cambies](a-fondo/errores.md) |
| `stroma add r2` | Activa una pieza: el [lugar de los archivos](archivos.md), `imagenes`, `video`, o [islas](islas.md) con `preact` o `solid`. Sin nombre, pregunta cuál |
| `stroma add respaldos` | Agrega los comandos de los [respaldos cifrados](respaldos.md) de la base |
| `stroma build` | Compila [para un servidor Linux](linux.md), sin Docker |
| `stroma publish` | Lo pone en tu servidor por SSH, y vuelve a la versión anterior si algo falla |
| `stroma add ci` | Escribe cómo probarlo, compilarlo y publicarlo desde GitHub Actions |
| `stroma add docker` | Escribe cómo [instalarlo en un servidor](instalar.md), actualizarlo, regresar y guardar copias |
| `stroma types` | Escribe para tus [islas](islas.md) los tipos de tu API |
| `stroma test` y `stroma check` | Corren las pruebas del proyecto, y revisan su código con las reglas de Rust |
| `stroma mcp` | Conecta a tu agente con las migraciones de este proyecto |
| `stroma optimize` | Dice [qué convendría optimizar](a-fondo/optimizar.md), sin cambiar nada |
| `stroma serve` | Cualquier otra palabra es un comando de tu proyecto: mira abajo |
| `stroma rules` | Pone al día las reglas del proyecto, sin pisar tus cambios |
| `stroma upgrade` | Sube el proyecto a la [versión](versiones.md) de este comando, y dice qué cambió |
| `stroma chatgpt ensayo` | Conecta un programa con [tu plan de ChatGPT](suscripcion.md), solo en tu máquina |
| `stroma speed http://localhost:8080/` | Mide [qué tan rápido](velocidad.md) abre una página |
| `stroma guide` y `stroma guide colas` | Lista las guías, o escribe una |
| `stroma docs paginar una lista` | Escribe solo la sección de las guías que contesta, y dice en qué otras buscar |
| `stroma docs datos#una-transaccion` | Escribe esa sección |
| `stroma guide ejemplo-mensajes` | Escribe un programa de ejemplo completo |

Después de la copia, `stroma new` pregunta qué piezas activar. Si no hay una persona en la terminal, no pregunta y crea la copia limpia, con PostgreSQL y token. Un guion en el nombre se cambia por `_`, porque Rust no lo acepta. Escribe también tu `.env`, que git no ve. El proyecto nuevo queda fijo a la [versión](versiones.md) del comando con que lo creaste.

En una terminal, `stroma` usa color y sus preguntas se contestan con las flechas, un número o la primera letra. Un script o un agente reciben el mismo texto sin color y sin preguntas. Con `NO_COLOR=1` tampoco hay color, y las preguntas se contestan escribiendo.

## Conectar a tu agente

```sh
claude mcp add stroma -- stroma mcp
codex mcp add stroma -- stroma mcp
```

El agente ve en qué punto está la base, pide el plan de un cambio, te lo explica y lo hace si aceptas. Lee el mismo plan que enseña la terminal, completo.

- Solo hace un plan que pidió en los últimos 30 minutos, y si algo cambió desde entonces, se niega.
- Lo que borra o cambia datos, o toca una base que está en otra máquina, lo corres tú con el comando que te da.
- El plan no lleva la dirección de la base ni sus claves.
- Corre en tu máquina y solo mientras tu agente está abierto. El programa que publicas no lo lleva.

## Las reglas para construir páginas

Un proyecto nuevo trae estos archivos, y su `AGENTS.md` pide leerlos antes de tocar una página:

| Archivo | Qué tiene |
| --- | --- |
| `reglas/base/interfaz.md` | Las reglas de [interfaz](interfaz.md), para que no parezca salida de un molde |
| `reglas/base/accesibilidad.md` | Las de [accesibilidad y HTML semántico](accesibilidad.md) |
| `reglas/base/nativo.md` | Las de [HTML y CSS nativos](nativo.md) |
| `reglas/base/encontrar.md` | Las de [buscadores y agentes](encontrar.md) |
| `reglas/proyecto.md` | Lo tuyo: la dirección del producto y las reglas que cambias, quitas o agregas. Manda sobre la base |

Son tuyos: cámbialos o bórralos. Lo más simple es escribir solo en `reglas/proyecto.md`, porque así `stroma rules` puede poner la base al día cuando cambies de versión. Si cambiaste un archivo de la base, no lo toca y deja el nuevo en `reglas/nuevas/` para que compares. En un proyecto anterior a las reglas, el mismo comando los crea.

## Los comandos de tu proyecto

`stroma db migrate` compila tu programa si cambió y le pasa `db migrate`. `stroma --help` los enseña junto a los suyos.

- Sirve desde cualquier carpeta del proyecto. El programa corre en la principal, donde está tu `.env`: las rutas de archivos que le des cuentan desde ahí.
- `db migrate`, `migrate db`, `db:mig` y `mig:db` son lo mismo. Vale para cualquier comando de dos palabras, también los tuyos: en cualquier orden, con espacio o dos puntos, y abreviado. Si lo que escribes puede ser varios, no adivina y te los enseña.
- Lo que borra o deshace datos pide su verbo completo. Lo sabe por nombres como `delete`, `reset` o `borrar`. Si el tuyo no lo dice, márcalo con `#[command(before_help = command::WHOLE)]`.
- Lo que escribe, lo que lee y cómo termina son los de tu programa, así que también sirve en un script.
- Si un comando tuyo se llama como uno de `stroma`, gana el de `stroma`. El tuyo se corre con `stroma -- speed`.
- Con varios programas, corre el de `default-run` en `Cargo.toml` o el que se llama como el proyecto. Para otro, di su nombre primero.
- En un servidor no hace falta `stroma`: ahí corres tu programa, `./tienda serve`. En tu máquina, `cargo run -- serve` hace lo mismo que `stroma serve`.

Son un `enum`. Cada pieza de Stroma trae los suyos, y tú agregas los tuyos al lado:

```rust stroma-cli/plantilla/src/main.rs
#[derive(Parser)]
enum Comando {
    /// Atiende la web
    Serve,
    /// Las tablas de la base
    #[command(subcommand)]
    Db(command::Db),
    /// Las cuentas
    #[command(subcommand)]
    Users(command::Users),
```

Una rama de `match` corre cada uno. Si olvidas una, no compila:

```rust stroma-cli/plantilla/src/main.rs
Comando::Db(d) => d.run(&db, &tablas()).await?,
Comando::Users(u) => u.run(&cuentas).await?,
Comando::Notes => println!("Hay {} notas.", sql!("SELECT count(*) FROM notas").scalar::<i64>(&db).await?),
```

| Comando | Viene de |
| --- | --- |
| `db migrate`, `db status`, y `stroma optimize` | `stroma::command::Db` |
| `users create`, `users list`, `users link` | `stroma::command::Users` |
| `queue status`, `queue retry` | `stroma::command::Queue` |
| `files check` | `stroma::command::Files` |
| `backups key`, `backups save`, `backups list`, `backups open` | `stroma::command::Backups` |
| `evals run` | `stroma::evals::Command` |

`command::run` arranca Tokio y el registro, y si algo falla escribe el motivo y termina con error. Una página dice «Algo falló», y la terminal dice además qué fue. `--help` sale de los comentarios `///`.

`users link ana@tienda.example` escribe una liga para quien olvidó su contraseña y no tiene correo que la reciba. Vale un día, se usa una vez y apaga las anteriores. Quien la abra entra a esa cuenta: mándasela solo a su dueño. Si tus [pantallas](pantallas.md) no están en `/acceso`, dilo con `--at`.

## Los ajustes

Salen de las variables del sistema y luego de `.env`. Si falta uno o tiene mal el tipo, el programa lo dice al arrancar:

```rust stroma-cli/plantilla/src/ajustes.rs
base: env("BASE_URL")?,
escucha: env_or("ESCUCHA", "127.0.0.1:8080".into())?,
```

Si puede faltar, como la clave de un servicio que esta instalación no usa, `env_opt("CLAVE_STRIPE")?` da un `Option`.

Si solo admite ciertas palabras, `env_one_of("CANALES", [("simulados", false), ("reales", true)])?` da lo que significa cada una. Otra palabra, o ninguna, detiene el arranque y dice cuáles hay. Si también puede faltar, agrega `""` a la lista. Úsalo donde equivocarse haría algo de verdad, como mandar mensajes o cobrar.

Un secreto va en `Secret`, que nunca se imprime. Su valor sale solo con `.expose()`.
