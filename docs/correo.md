# Correo

Escribe a las personas por SMTP, desde la cola. Léela al mandar cualquier correo. Enciende la característica `mail`.

## Dejarlo en la cola

`later` guarda el correo como un trabajo, así que la petición no espera al servidor:

```rust ejemplos/src/bin/acceso.rs
if let Err(e) = Mailer::later(&cola, &carta(&persona, &enlace)).await {
```

```rust ejemplos/src/bin/acceso.rs
Mail {
    to: a.email.clone(),
    subject: "Cambia tu contraseña".into(),
    text: format!("Hola, {}:\n\nAbre este enlace en la próxima hora:\n{enlace}", a.name),
    ..Default::default()
}
```

Si el trabajo que lo manda puede repetirse, deja el correo con una llave: `cola.push(&carta, Options { unique: format!("bienvenida/{id}"), ..Default::default() })`. Mientras ese espera, otro igual no se agrega.

`html` y `reply_to` son opcionales. `text` siempre va, para quien lee sin HTML. El trabajo contiene el texto completo, también una llave, y se borra al entregarse.

## Entregarlo

```rust ejemplos/src/bin/acceso.rs
let trabajador = Worker::new(cola.clone()).on(cartero.deliver());
```

Si el servidor está ocupado, la cola lo intenta otra vez. Si rechaza a la persona, no insiste. Un corte justo después de entregar puede repetir un correo.

## Por dónde sale

| `Mailer` | Úsalo |
| --- | --- |
| `Mailer::smtp(url, "Tienda <hola@tienda.example>")` | En producción |
| `Mailer::terminal()` | Al desarrollar: lo escribe en la terminal |
| `Mailer::kept()` | En pruebas: `sent()` devuelve lo enviado |

La dirección lleva la contraseña, así que es un secreto. Escribe `@` como `%40` y `/` como `%2F`:

- `smtps://usuario:clave@smtp.tienda.example` usa TLS desde el inicio, en el puerto 465.
- `smtp://usuario:clave@smtp.tienda.example` pasa a TLS antes de la contraseña, en el puerto 587. Si el servidor no lo ofrece, no manda nada.
- `smtp://localhost:1025` va sin cifrar, y solo se acepta en esta máquina.
