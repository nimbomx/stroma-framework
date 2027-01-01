# Pantallas de las cuentas

Entrar, crear una cuenta y recuperar la contraseña, ya dibujadas. Léela cuando tu proyecto tiene páginas. Para una API sin páginas basta [autenticacion.md](autenticacion.md).

```rust ejemplos/src/bin/acceso.rs
let pantallas = Screens::new(cuentas, "Mi proyecto").theme(&tema());
App::new("Mi proyecto").mount("/", Privada.guard(pantallas.door())).mount("/acceso", pantallas)
```

`Screens::door` es como la puerta de las cuentas, pero manda a la persona a entrar y luego la regresa a donde iba. Con una contraseña temporal, la manda primero a cambiarla. No acepta tokens: una página hace todo lo que la persona puede, y un token quizá no.

| Ruta | Página |
| --- | --- |
| `/acceso/entrar` | Entrar. Con `?volver=/ruta` regresa ahí, y solo a este sitio |
| `/acceso/registro` | Crear una cuenta, si tus reglas tienen `sign_up` |
| `/acceso/olvide` y `/acceso/restablecer` | Recuperar la contraseña |
| `/acceso/clave` | Cambiarla |
| `/acceso/cuentas` | Ver las cuentas, crear otras, cambiar su papel y apagarlas, si las encendiste con `Screens::accounts` |
| `POST /acceso/salir` | Salir |

- `/acceso/cuentas` pide el permiso `auth::ACCOUNTS`. Da una contraseña temporal que se ve una vez, y la persona la cambia al entrar. Quien tiene ese permiso puede crear cuentas de cualquier papel.
- Un papel nuevo vale desde la siguiente petición, y apagar una cuenta cierra sus sesiones y tokens. Nadie cambia la suya ahí, así que siempre queda alguien que administra.
- Mientras falte [la primera cuenta](primer-acceso.md), estas páginas llevan a `/setup`.
- `at` cambia la dirección si no las montas en `/acceso`, y `home` dice a dónde va quien entra sin venir de otra página. Al principio es `/`.
- `reset_link(&llave)` arma el enlace para el correo.
- `Screens::door()` protege páginas con la sesión del navegador; un token bearer no abre esas páginas. Para rutas de API que aceptan tokens, usa `Accounts::door()`.
- Los colores y la letra salen de [apariencia.md](apariencia.md). Una letra o una imagen tuya carga si está en este mismo sitio.

Para probarlo: `cargo run -p ejemplos --bin acceso` y abre `http://localhost:8080`.
