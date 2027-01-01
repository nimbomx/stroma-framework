# Tu API como MCP

Tus métodos también son herramientas para un agente. Léela para abrir un MCP propio, libre, con token o con inicio de sesión. Enciende la característica `mcp`.

## Las herramientas salen solas

`#[api(tools = "tareas_")]` convierte cada ruta en una herramienta con ese prefijo:

```rust ejemplos/src/bin/tareas.rs
/// Tareas
#[api(tools = "tareas_")]
impl Tareas {
```

Si no necesitas rutas, usa `#[tools]` en el `impl` y `#[tool]` en cada método, como en la tienda del [demo](demo.md):

```rust stroma-cli/demo/src/tienda.rs
/// Hace un pedido a nombre de la persona. Confirma con ella el producto y la cantidad.
#[tool(name = "pedidos_crear", scope = "pedidos:crear")]
async fn crear(&self, yo: Identity, producto_id: i64, cantidad: i64) -> Result<Pedido, Fallo> {
```

- El comentario `///` es lo que lee el modelo para elegir. Si falta, no compila. El que va sobre un argumento lo describe.
- Los tipos dan el esquema. Las frases de tus errores dicen al modelo qué hacer después.
- `get` marca la herramienta como de lectura y `delete` como destructiva. `#[tool(..)]` lo cambia, pide un permiso con `scope`, la renombra con `name` u oculta la ruta con `hide`.
- Una ruta con `#[extract]` no se vuelve herramienta.

`Tools::tools(..)` da un `Toolbox`. `add` junta varios, y `only` y `read_only` lo recortan.

## Libre o con un token

```rust ejemplos/src/bin/tareas.rs
.merge(Mcp::new("Tareas", tareas, puerta).at("/mcp"))
```

La puerta es `Open`, donde entra cualquiera y una herramienta con `scope` no aparece, o `Token` con su secreto y sus permisos. Sin `.origin("https://...")` solo atiende a esta máquina.

`cargo run -p ejemplos --bin ia -- mcp`, en una copia de Stroma, enseña lo que ve un agente con cada permiso. Con `--abierto` puedes conectar el tuyo.

## Con inicio de sesión

Usa las cuentas de [autenticacion.md](autenticacion.md). Di qué permisos puede pedir un agente, y monta la puerta y sus páginas, como hace el demo:

```rust stroma-cli/demo/src/lib.rs
let permisos = vec![Scope::new(LEER_PEDIDOS, "Leer tus pedidos").only_if_asked(), Scope::new(PEDIR, "Hacer pedidos a tu nombre").only_if_asked()];
let login = Login::new(&p.cuentas, paginas::NOMBRE, "/mcp", permisos).sign_in("/acceso/entrar").theme(&paginas::tema()).confirm_after(900);
```

```rust stroma-cli/demo/src/lib.rs
.merge(login.site())
.merge(Mcp::new(paginas::NOMBRE, herramientas, login).origin(p.origen()).at("/mcp"))
```

Agrega `oauth::migrations()` después de `auth::migrations()`. El agente abre el navegador, la persona entra y elige qué permitir. Después:

- El agente nunca puede más que la persona. Si le falta un permiso, el cliente recibe cuál pedir.
- Cada acceso es un token de su cuenta. Borrarlo lo desconecta. Cambiar o restablecer la contraseña, o apagar la cuenta, también.
- `only_if_asked` deja un permiso fuera hasta que el agente lo pida por su nombre. Con `confirm_after(900)`, darlo pide además la contraseña si pasaron 15 minutos. `confirm_password()` exige lo mismo para un permiso básico, sin quitarlo de la solicitud inicial.
- `sign_in("/acceso/entrar")` usa tus [pantallas](pantallas.md) en lugar de las suyas.

## Saber quién pregunta

Con `#[tools(guard = Identity)]`, un argumento `yo: Identity` es la persona, y `yo.token` el nombre de su agente.

El servidor no guarda nada entre dos peticiones, así que puedes correr varios procesos detrás de un balanceador.
