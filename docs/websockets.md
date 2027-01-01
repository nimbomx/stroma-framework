# Mensajes en vivo

WebSockets con las mismas rutas y permisos que el resto. Léela para un chat, un tablero o cualquier página que cambia sola.

## Aceptar

Es una ruta normal, así que su guard ya sabe quién es:

```rust ejemplos/src/bin/sala.rs
#[get("/{sala}/vivo")]
async fn vivo(&self, yo: Identity, sala: String, #[extract] up: Upgrade) -> Response {
    self.vivos.accept(up, &self.origen, self.salas.clone(), Conectado { sala, yo })
}
```

`origen` es la dirección de tu sitio. Una página de otro sitio no puede conectarse con la cookie de la persona.

## Atender

`Gateway` dice qué pasa con cada conexión. `Data` es lo que la ruta sabía de ella:

```rust ejemplos/src/bin/sala.rs
impl Gateway for Salas {
    type Data = Conectado;
    async fn opened(&self, c: &Client<Conectado>) {
        c.join(&format!("sala:{}", c.data.sala));
    }
```

`message` recibe lo que dice, y `closed` avisa que se fue. `Client` tiene `send`, `join`, `leave` y `close`.

## Hablar a una sala

`Bus::publish("sala:uno", texto)` llega a todos los que entraron a `sala:uno`, desde cualquier ruta, trabajo o proceso. Los avisos están en [eventos.md](eventos.md).

## Arrancar

```rust ejemplos/src/bin/sala.rs
Program::new().serve(app, env_or("ESCUCHA", "127.0.0.1:8080".to_string())?).task(|alto| vivos.run(alto)).run().await?;
```

Al apagar, cada cliente recibe el código 1001 y puede volver a conectarse.

## Límites

`Limits` tiene 10,000 conexiones, 64 KiB por mensaje y 1 MiB en espera por cliente. Reserva un lugar antes de aceptar cada conexión; si ya no caben más, responde `503` antes del upgrade. Al que lee muy lento se le desconecta. Un ping cada 30 segundos descubre a los que se fueron.

## Quien pierde el acceso

Con cada ping se revisa otra vez la sesión o el token con que entró. Si cambió su contraseña, cerró la sesión, borró el token o perdió un permiso, la conexión se cierra con el código 1008 en 30 segundos o menos. `Limits::ping` cambia ese plazo. En el navegador, recarga la página al recibir 1008.

Vale para las rutas detrás de `Accounts::door` y `Screens::door`. Con un guard tuyo, deja un `ws::Pass` en las extensiones de la petición. Si la base no contesta, la conexión sigue.

**Más a fondo:** presencia, reconexión, avisos a una persona, candados y caché, en [a-fondo/tiempo-real.md](a-fondo/tiempo-real.md).
