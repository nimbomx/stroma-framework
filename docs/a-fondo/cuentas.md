# Cuentas y permisos, a fondo

Roles, dueños, tokens y otras formas de entrar. Cada sección se lee sola. Lo básico está en [autenticacion.md](../autenticacion.md).

## Definir roles y permisos
<!-- busca: roles permissions abilities rbac admin authorization policy autorización -->

Un rol es un nombre guardado en la cuenta. Lo que puede hacer está en tu código, y se revisa por permiso, nunca por rol:

```rust ejemplos/tests/fondo/cuentas.rs
Rules::new(origen)
    .role("admin", &["notas:ver", "notas:escribir", "notas:todas"])
    .role("miembro", &["notas:ver", "notas:escribir"])
    .role("invitado", &["notas:ver"])
```

Así un rol nuevo es una línea aquí y ningún cambio en las rutas. Se lee en cada petición: si cambias el rol de alguien, vale desde la siguiente.

## Proteger un módulo entero
<!-- busca: guard middleware protect routes 401 403 login required proteger ruta sesión obligatoria -->

```rust ejemplos/tests/fondo/cuentas.rs
.mount("/notas", Notas { db: db.clone() }.guard(cuentas.door().needs("notas:ver")))
```

Con `#[api(guard = Identity)]`, montar el módulo sin su guard no compila. Una ruta que pide algo más lo dice con `yo.authorize("notas:escribir")?`.

Pon siempre un permiso, con `needs` o con `authorize`: `door` sola deja pasar un token sin ninguno.

## Que cada quien vea solo lo suyo
<!-- busca: ownership owner row level policy tenant idor multi-tenant dueño propietario privado -->

El permiso dice qué clase de cosas puede hacer alguien. Falta revisar que esta fila sea suya, y eso va en la consulta:

```rust ejemplos/tests/fondo/cuentas.rs
let todas = yo.can("notas:todas");
let fila = sql!("SELECT id, duenio, texto FROM notas WHERE id = {id} AND (duenio = {yo.user.id} OR {todas})").opt(&self.db).await?;
fila.ok_or(Fallo::NoExiste)
```

- Contesta 404 y no 403: con 403 alguien aprende qué números existen.
- Usa esa función en todas las rutas que reciben un id, también en las que cambian o borran.
- El dueño sale de `yo`, nunca del cuerpo de la petición.
- Para varias empresas en una base, el mismo filtro lleva el id de la empresa.
- Si además usas las reglas por fila de PostgreSQL (`CREATE POLICY`), pon un índice que empiece con la columna de la regla. Sin él cada consulta lee la tabla completa, y con pocas filas no se nota. `db migrate` te avisa cuál falta, y en tus pruebas `db::review(&db)` debe salir vacío.

## Un sitio con varios subdominios
<!-- busca: subdomain wildcard multi-tenant custom domain origin csrf 403 cookie session negocio dominio propio varias direcciones -->

Al principio solo la dirección de `ORIGEN` puede mandar cambios, y desde otra la respuesta es 403. Si cada negocio entra por la suya, decláralas:

```rust ejemplos/tests/fondo/cuentas.rs
Rules::new("https://citas.example").also("https://*.citas.example").also_if(move |origen| dominios.read().unwrap().contains(origen))
```

`also` recibe una dirección, o `*` para un solo nombre delante del dominio. `also_if` es para dominios que cambian mientras el programa corre. Se pregunta en cada cambio, así que busca en memoria.

- Cada dirección tiene su propia sesión. Quien entra en `uno.citas.example` no ha entrado en `dos.citas.example`.
- La página de un negocio no puede mandar cambios a otro: la dirección de la página y la de la petición tienen que ser la misma.
- El proxy debe pasar el `Host` como llegó. Caddy lo hace solo; en Nginx es `proxy_set_header Host $host`.
- Que la persona sea de ese negocio lo decides tú. La sesión dice quién es, no a cuál pertenece.
- Para el correo de recuperación usa `Screens::reset_link_at`, con la dirección de su negocio.

## Entrar con la cuenta de otro servicio
<!-- busca: oauth social login google github sso saml oidc company single sign on -->

Stroma no trae botones de Google ni de otras empresas. Sí trae lo que sigue después: cuando ya comprobaste quién es, guarda el vínculo y abre la sesión.

```rust ejemplos/tests/fondo/cuentas.rs
let u = cuentas.within(&tx).create(correo, nombre, "miembro", &auth::secret(), false).await?;
sql!("INSERT INTO identidades (proveedor, clave, cuenta) VALUES ({proveedor}, {clave}, {u.id})").exec(&tx).await?;
```

`within` hace que la cuenta y su vínculo se guarden juntos. Luego `cuentas.open_session(id)` da la llave, y `cuentas.cookie(&llave)` el encabezado `Set-Cookie`.

- Reconoce a la persona por el id que da el servicio, no por su correo. Un correo puede cambiar de dueño.
- Si ya hay una cuenta con ese correo, falla con `EmailTaken`. Pide que entre con su contraseña antes de unirlas. Unirlas solo regala la cuenta a quien registre ese correo en el otro servicio.
- La ida y el regreso los hace [`Connect`](servicios.md), con su `state`. Como todavía nadie ha entrado, su `who` es un valor al azar que dejas en una cookie antes de ir y lees al regresar.
- Comprueba lo demás como dice la documentación del servicio.

## Dar acceso a un programa
<!-- busca: api token bearer personal access key machine service account llave integración -->

Un token es de una persona y solo tiene los permisos que ella eligió. Se crea en `POST /cuenta/tokens` con la contraseña actual en `clave`, se ve una sola vez y se manda como `Authorization: Bearer ...`. `DELETE /cuenta/tokens/{id}` lo apaga al instante. Prefiere que venza.

Para un agente que abre el navegador y pide permiso, usa OAuth: mira [herramientas.md](../herramientas.md).

## Crear la primera cuenta
<!-- busca: first admin seed create user invite registration closed command primer administrador invitar -->

Abre el sitio: mientras no haya cuentas te lleva a `/setup`, y ahí la creas. Cómo elegir quién puede, y qué hacer en un servidor, está en [la primera cuenta](../primer-acceso.md).

Las demás se crean en `/acceso/cuentas`. También desde la terminal: `cargo run -- users create ana@tienda.example Ana --role miembro` escribe una contraseña temporal, y Ana la cambia al entrar. Es la salida si perdiste tu acceso.

Para abrir el registro, `sign_up` dice el rol de quien llega. Nunca el de administrador.

Para invitar, `Accounts::invite` crea la cuenta y devuelve la llave con que la persona elige su contraseña. Tú dices cuántos segundos dura, y la mandas con `Screens::reset_link`. Si se venció, `Accounts::password_key` da otra para la misma cuenta y apaga la anterior. `Accounts::invited` dice quién sigue sin elegirla y hasta cuándo sirve su llave. La llave vale una vez y entrega la cuenta a quien la tenga: revisa el permiso de quien invita y no la escribas en el registro.

La página donde la elige dice «Te invitaron a» y el nombre de tu programa. Si invitas a un negocio, dilo con `Screens::welcome`, que recibe la cuenta y da la frase.

## Traer cuentas de otro sistema
<!-- busca: import migrate users passwords bcrypt laravel django rails hash legacy importar migrar contraseñas usuarios -->

Nadie tiene que elegir otra contraseña. Pasa el texto que el otro sistema guardó:

```rust ejemplos/tests/fondo/cuentas.rs
let u = cuentas.import(correo, nombre, "miembro", guardada).await?;
```

- Lee Argon2, y bcrypt si enciendes la característica `bcrypt`. Con otra forma responde `BadHash`: usa `Accounts::invite` para esas personas.
- La primera vez que alguien entra, su contraseña bcrypt se guarda como Argon2. Puedes apagar la característica cuando no quede ninguna: `SELECT count(*) FROM auth_users WHERE password LIKE '$2%'`.
- Mientras quede alguna, una contraseña equivocada cuesta más tiempo en todas las cuentas. Así el tiempo no dice qué correos existen.
- Las sesiones no pasan: cada quien entra una vez.
- Corre la copia dentro de `Db::tx`, con `within`, para que no quede a medias.
- Si otras tablas ya apuntan a esas cuentas, `Accounts::import_as` les deja su número. Pide el usuario dueño de las tablas, como las migraciones.

## Cerrar sesiones y apagar cuentas
<!-- busca: logout everywhere revoke disable ban user session expire cerrar sesión bloquear -->

| Quieres | Llama |
| --- | --- |
| Cerrar esta sesión | `sign_out(llave)` |
| Apagar la cuenta y todo lo suyo | `update(id, rol, false, Some("admin"))` |
| Cerrar todo y pedir otra contraseña | `set_password(id, clave, true, None)` |
| Cambiar cuánto dura una sesión | `session_days` en tus reglas |

Un WebSocket ya abierto se cierra en 30 segundos o menos: mira [websockets.md](../websockets.md).

## Pedir más que una contraseña
<!-- busca: two factor 2fa totp mfa passkey webauthn second factor verificación dos pasos -->

Stroma no trae segundo factor ni llaves de acceso. `recent` y `confirm` piden otra vez la contraseña antes de algo delicado: mira [autenticacion.md](../autenticacion.md). No lo uses para datos que necesiten más protección.

## Probar rutas con sesión
<!-- busca: testing acting as login user test session cookie prueba autenticada -->

Una función crea a la persona y devuelve su cookie:

```rust ejemplos/tests/fondo/cuentas.rs
let llave = cuentas.open_session(u.id).await.unwrap();
cuentas.cookie(&llave).split(';').next().unwrap().to_string()
```

```rust ejemplos/tests/fondo/cuentas.rs
assert_eq!((ver(&ana).await, ver(&beto).await, ver(&jefa).await), (200, 404, 200));
```

- Manda también `origin` con la dirección de tus reglas. Con otra, los cambios responden 403.
- Prueba siempre tres casos: sin sesión, con otra persona y sin permiso.
- Para probar tus reglas sin HTTP, arma un `Identity` a mano: sus campos son públicos.
