# Guardar secretos

Cifra lo que tu programa tiene que volver a leer, como la clave de WhatsApp o de Stripe de cada negocio. Léela antes de guardar una clave ajena en la base.

Las contraseñas de las personas no van aquí: nadie necesita leerlas otra vez, y las [cuentas](autenticacion.md) ya las guardan sin vuelta atrás. Las claves de tu propio programa van en el entorno.

```rust ejemplos/tests/fondo/secretos.rs
let cifrada = self.boveda.seal(&lugar(negocio, servicio), clave.expose());
```

```rust ejemplos/tests/fondo/secretos.rs
Ok(self.boveda.open(&lugar(negocio, servicio), &cifrada.ok_or(Fallo::SinConectar)?)?)
```

La llave sale de un ajuste, `env::<Vault>("LLAVE_DATOS")?`, y la haces con `openssl rand -hex 32`. Ponla en el servidor, nunca en el repositorio ni en la base.

- El primer texto es el lugar: tabla, dueño y campo. Lo cifrado solo abre con el mismo lugar, así que copiarlo a la fila de otro negocio no sirve.
- `open` da un `Secret`, que no se imprime por accidente. Usa `expose` solo al llamar al servicio.
- En la pantalla di si hay clave y cuándo cambió. No la enseñes otra vez.
- **Guarda la llave aparte del respaldo de la base.** Si la pierdes, lo cifrado no se recupera. Si están juntas, quien robe el respaldo lo lee.

Cómo llamar a ese servicio, recibir sus avisos o pedir permiso a la persona: [a-fondo/servicios.md](a-fondo/servicios.md).

## Cambiar la llave

Pon la nueva primero y la anterior después, separadas por una coma: la primera cifra y las dos abren. Pasa lo guardado a la nueva, y entonces quita la anterior:

```rust ejemplos/tests/fondo/secretos.rs
if !self.boveda.is_current(&vieja) {
```

## Lo que no protege

Quien entra al servidor puede leer la llave y todo lo cifrado. Esto cuida un respaldo perdido, una copia de la base o a quien solo puede leerla. Si alguien entró al servidor, cambia las claves en cada servicio.
