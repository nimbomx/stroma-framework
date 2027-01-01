# La primera cuenta

Un sitio recién instalado no tiene cuentas. Mientras falte la primera, cualquier página lleva a `/setup`, donde se crea. Léela al instalar un proyecto en una máquina o en un servidor.

La primera cuenta de un proyecto nuevo es `desarrollador`: puede hacer todo y crear las demás en `/acceso/cuentas`.

## Las dos maneras

`stroma new` pregunta cuál quieres y la deja en tu `.env`:

| `PRIMER_ACCESO` | Quién crea la primera cuenta |
| --- | --- |
| `token`, o nada | Quien escribe en `/setup` el valor de `TOKEN_INICIO` |
| `abierto` | La primera persona que entra, solo desde la misma máquina donde corre el programa |
| `abierto-en-internet` | La primera persona que entra, desde donde sea. Un robot puede llegar antes que tú |

Si hay `TOKEN_INICIO`, el token hace falta aunque el modo sea abierto.

## En un servidor

1. Haz un token con `openssl rand -hex 24` y ponlo en la variable `TOKEN_INICIO`. Necesita 20 caracteres o más.
2. Enciende el programa y abre `/setup`.
3. Escribe el token, tu nombre, tu correo y una contraseña.
4. Quita `TOKEN_INICIO`. Ya no sirve, y el programa lo recuerda en el registro cada vez que enciende.

Sin token ni modo abierto, `/setup` dice qué variable falta. Una instalación limpia en otro servidor, con su base nueva, repite estos pasos con el mismo código.

## Ponerla en tu proyecto

Un proyecto de `stroma new` ya la trae. Las cuentas dicen el papel de la primera persona y quién puede crearla:

```rust stroma-cli/plantilla/src/main.rs
let cuentas = Accounts::new(&db, reglas(&a.origen)).first_access(PRIMERO, a.primer_acceso);
```

`First::from_env` lee las dos variables. La página se monta con `App::setup`:

```rust stroma-cli/plantilla/src/lib.rs
.setup(Setup::new(cuentas, paginas::NOMBRE))
```

`Setup` acepta `home`, a dónde va la persona al terminar, y `theme`, con tus colores.

## Lo que garantiza

- Se cierra para siempre en esa base. La marca se guarda en la misma transacción que la cuenta, y después `/setup` responde lo mismo que una dirección que nunca existió, con cualquier método: la página 404 a una persona y el error en JSON a un programa.
- Dos personas a la vez no crean dos cuentas. La segunda recibe 404.
- Borrar todas las cuentas no la vuelve a abrir. Si perdiste la tuya, crea otra con `users create` desde la terminal del servidor.
- Una base que ya tenía cuentas queda cerrada al correr `db migrate`. También la cierra una cuenta creada desde la terminal.
- Nadie se registra solo antes de la primera cuenta: el registro responde 409.
- El token viaja en el formulario, nunca en la dirección, y no se escribe en el registro. Son 10 intentos cada 15 minutos por dirección.
- `abierto` rechaza lo que llega de otra máquina, por un proxy o con otro nombre de sitio. En un contenedor, tu navegador cuenta como otra máquina: usa el token.
