# Otras empresas, a fondo

> Lo de Stripe, Meta y Google sigue su documentación y se probó con un servicio de mentira, no con cuentas reales. Pruébalo con la tuya antes de publicar.

Llamar a un servicio de fuera, recibir sus avisos, mandar a la persona a pagar, pedirle permiso para usar su cuenta y probar todo sin salir a internet. Cada sección se lee sola. Las claves de cada cliente se guardan como dice [secretos.md](../secretos.md).

Lo de aquí pide la característica `client`, menos los avisos firmados y la salida a otro sitio, que siempre están.

## Llamar a otro servicio
<!-- busca: http client reqwest fetch external api call timeout redirect bearer json webhook cliente llamar servicio otra empresa -->

Trae el cliente y la biblioteca `reqwest`, así que tu proyecto no agrega otra:

```rust ejemplos/tests/fondo/servicios.rs
let r = client().post(format!("{}/checkout/sessions", self.url)).bearer_auth(self.clave.expose()).form(&campos).send().await?;
Ok(r.error_for_status()?.json::<Pagina>().await?.url)
```

- Espera 10 segundos para conectar y 30 por toda la respuesta. Cambia el segundo en una llamada con `.timeout(..)`.
- No sigue desvíos, porque podrían llevarse tu clave a otro lado. Un 302 te llega como respuesta.
- Un 404 o un 500 no es un fallo hasta que llamas a `error_for_status`.
- Al registrar un fallo usa `.without_url()`: hay servicios que llevan la clave en la dirección.
- Si la dirección la escribe otra persona, este cliente no basta: con ella podrían llegar a tu red interna. Acepta solo los sitios que conoces.
- No lo llames dentro de `Db::tx`: la conexión a la base esperaría con él. Si puede tardar o repetirse, hazlo en una [cola](colas.md).

## Mandar a la persona a pagar
<!-- busca: stripe checkout payment redirect form-action csp content security policy blocked form nothing happens pago no abre formulario bloqueado otro sitio -->

Si un botón envía un formulario y la respuesta lleva a otro sitio, contesta con `http::leave`:

```rust ejemplos/tests/fondo/servicios.rs
Ok(http::leave(&self.pagos.cobrar(id, 25_000).await?))
```

Con `http::see_other`, Chrome no abre el pago y la persona no ve nada: la política de tus páginas dice `form-action 'self'`, y el navegador también la aplica al desvío que sigue a un formulario. `leave` contesta una página que avanza sola, así que ninguna página tiene que abrir su política. Mientras desarrollas, el registro avisa si un formulario terminó en otro sitio con un desvío.

Desde una liga no hace falta: ahí usa `http::see_other`.

**Que la persona regrese no prueba que pagó.** Márcalo pagado cuando llegue el aviso firmado.

## Recibir avisos firmados de otra empresa
<!-- busca: webhook signature hmac stripe meta whatsapp github raw body verify payments firma pagos callback x-hub-signature -->

La firma se calcula sobre los bytes exactos que llegaron, así que pide el cuerpo sin leer:

```rust ejemplos/tests/fondo/servicios.rs
async fn aviso(&self, #[extract] h: HeaderMap, #[extract] cuerpo: Bytes) -> Result<(), Fallo> {
    let firma = http::head(&h, "stripe-signature").unwrap_or("");
    if !webhook::stripe(&self.pagos.firma, firma, &cuerpo, self.db.now()) {
        return Err(Fallo::Firma);
    }
```

| Quién lo manda | Encabezado | Revisa con |
| --- | --- | --- |
| Stripe | `Stripe-Signature` | `webhook::stripe`, que también rechaza lo que tiene más de cinco minutos |
| WhatsApp, Messenger e Instagram, de Meta | `X-Hub-Signature-256` | `webhook::hub` |
| GitHub | `X-Hub-Signature-256` | `webhook::hub` |
| Otra, con HMAC-SHA256 en hexadecimal | Lo dice su documentación | `webhook::signed`, con las partes en su orden |

- Comparan en un tiempo que no da pistas, y con un secreto vacío no pasa nadie.
- El mismo aviso puede llegar dos veces. Guarda su id con `UNIQUE`, deja el trabajo en la cola y contesta pronto.
- Puede llegar en desorden. Si importa, pregunta al servicio cómo está ahora.
- En tus pruebas, `webhook::sign` firma como lo haría la empresa.

## Pedir permiso para usar la cuenta de la persona
<!-- busca: oauth client google calendar connect account refresh token consent pkce state authorize conectar calendario permiso cuenta autorización -->

Para leer el calendario de Google de alguien, esa persona lo permite en la página de Google y regresa a la tuya. `Connect` hace la ida y el regreso:

```rust ejemplos/tests/fondo/servicios.rs
Ok(http::see_other(&self.google.start(&yo.user.id.to_string(), self.db.now())?))
```

```rust ejemplos/tests/fondo/servicios.rs
let dio = self.google.finish(&cuenta.to_string(), &code, &state, self.db.now()).await?;
let permiso = dio.refresh.as_ref().ok_or(ConnectError::Ended)?;
```

Lo que viaja va cifrado con tu [`Vault`](../secretos.md): dice quién lo pidió y hasta cuándo. No hay nada que guardar mientras tanto, y nadie conecta su cuenta en la de otra persona. Sirve 15 minutos.

Guarda `refresh` cifrado, y pide con él una clave cada vez que la necesites:

```rust ejemplos/tests/fondo/servicios.rs
let permiso = self.boveda.open(&lugar(cuenta), &cifrado).map_err(|_| ConnectError::Ended)?;
Ok(Some(self.google.renew(&permiso).await?.access))
```

- Google solo da `refresh` si pides `.with("access_type", "offline")` y `.with("prompt", "consent")`.
- Hay servicios que dan otro `refresh` en cada renovación. Si `renew` trae uno, guárdalo en lugar del anterior.
- `ConnectError::Ended` es que la persona retiró el permiso: dile que conecte otra vez, y no lo intentes de nuevo. `Away` sí se intenta después.
- La persona puede permitir menos de lo que pediste. Mira `scope`.
- Al desconectar, borra el permiso.

Para que otros programas pidan permiso de usar el tuyo, lee [herramientas.md](../herramientas.md).

## Probar sin salir a internet
<!-- busca: mock server fake http stub external api test webhook servicio de mentira simular pruebas -->

`testing::Fake` contesta lo que le digas y recuerda lo que le pidieron. Da su dirección a tu código en lugar de la verdadera:

```rust ejemplos/tests/fondo/servicios.rs
let stripe = Fake::start().await;
```

```rust ejemplos/tests/fondo/servicios.rs
stripe.answer("POST /checkout/sessions", 200, json!({ "url": "https://pagos.test/c/1?a=1&b=2" }));
```

```rust ejemplos/tests/fondo/servicios.rs
let pidio = stripe.asked().pop().unwrap();
```

- Lo que no preparaste contesta 404, así que una dirección mal escrita se nota.
- Prueba también un 503 y un permiso retirado. Son los que llegan en producción.
- Si la respuesta depende de lo que le pidan, escribe un `App` y levántalo con `testing::serve`.
- Esto comprueba tu código, no el servicio. Haz al menos una llamada de verdad a su ambiente de pruebas antes de publicar.
