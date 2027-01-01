# Autenticación

Registro, sesiones, contraseña olvidada, tokens y permisos, ya hechos. Léela antes de proteger una ruta o de guardar una contraseña.

## Ponerla

Agrega `auth::migrations()` a tus tablas, escribe tus reglas y monta las rutas:

```rust ejemplos/src/bin/sala.rs
Rules::new(origen).role("miembro", &["sala:leer", "sala:escribir"]).role("invitado", &["sala:leer"]).sign_up("miembro")
```

```rust ejemplos/src/bin/sala.rs
App::new("Salas").mount("/cuenta", auth::Api::new(&cuentas)).mount("/salas", rutas.guard(cuentas.door()))
```

Montada en `/cuenta`, atiende JSON. Si tu proyecto tiene páginas, usa las [pantallas ya dibujadas](pantallas.md):

| Ruta | Hace |
| --- | --- |
| `POST /registro`, `POST /entrar`, `POST /salir` | Abre o cierra la sesión, en una cookie que JavaScript no lee |
| `GET /yo` | Dice quién es |
| `POST /clave` | Cambia la contraseña con la actual |
| `POST /olvide`, `POST /restablecer` | Manda una llave de una hora y la cambia por una contraseña nueva |
| `GET`, `POST /tokens` y `DELETE /tokens/{id}` | Tokens para programas, con permisos y vencimiento. Para crearlos, manda también `clave` con tu contraseña actual |

La primera cuenta se crea [en `/setup`](primer-acceso.md). Sin `sign_up` el registro queda cerrado, y las demás se crean en la [pantalla de cuentas](pantallas.md), con `Accounts::create` o con el comando `users create`.

## Proteger una ruta

`door` acepta la cookie o `Authorization: Bearer`, y sin ninguna responde 401. `door().needs("notas")` pide además un permiso para todo el módulo. Para una sola ruta, `authorize` responde 403:

```rust ejemplos/src/bin/sala.rs
async fn escribir(&self, yo: Identity, sala: String, nuevo: Nuevo) -> Result<Mensaje, Fallo> {
    yo.authorize("sala:escribir")?;
```

Un token nunca puede más que su dueño: si al dueño le cambias el papel, el token pierde lo mismo.
`Identity` lleva la generación de credenciales con la que se autenticó. Si emites tokens desde tu propio código con `Accounts::create_token`, pasa esa identidad autenticada: una identidad anterior a un cambio de contraseña o a la desactivación de la cuenta ya no puede emitir tokens válidos.

## Mandar la llave

`on_reset` recibe a la persona y su llave. Mira `cuentas` en `ejemplos/src/bin/acceso.rs`, que la manda por la cola de correo. Sin un canal configurado, `/olvide` responde 503 para cualquier correo y no crea llaves. Solo para desarrollo local, el [demo](demo.md) escribe los enlaces en el registro con `RECUPERACION_LOCAL=true`.

## Pedir otra vez la contraseña

Una sesión abierta no prueba que la persona siga ahí. Antes de algo delicado, `recent(llave, segundos)` dice si la escribió hace poco, y `confirm` la comprueba y cuenta los fallos como al entrar.

`POST /tokens` pide la contraseña actual en `clave` incluso si la sesión es reciente. `dias: 0` crea un token sin vencimiento: úsalo solo cuando sea necesario y bórralo al terminar. Cambiar la contraseña revoca todos los tokens y accesos de agentes y cierra todas las sesiones. La API borra la cookie; las pantallas llevan de nuevo al inicio de sesión.

## Manejar cuentas

`update(id, rol, activa, Some("admin"))` cambia el papel o apaga la cuenta, y falla si dejaría al proyecto sin nadie con ese papel. `set_password` pone una temporal. Si dejas algo más abierto para una persona, ciérralo en `on_closed`.

## Lo que ya hace

- Guarda las contraseñas con Argon2id, y de las sesiones y los tokens solo su huella.
- Detiene los intentos repetidos sobre un mismo correo.
- Responde igual si un correo existe o no, al entrar y al pedir la llave.
- Rechaza cambios que vienen de otro sitio.
- Con una contraseña temporal, solo deja cambiarla.
- Cambiar o restablecer la contraseña cierra todas las sesiones y revoca los tokens y agentes.

**Más a fondo:** roles, dueños de cada fila, entrar con otro servicio, primera cuenta, pruebas con sesión, en [a-fondo/cuentas.md](a-fondo/cuentas.md).
