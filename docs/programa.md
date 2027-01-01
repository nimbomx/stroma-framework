# Arrancar el programa

Junta la web, los trabajos y los sockets en un solo programa, y apágalo sin cortar nada. Léela al escribir `main`.

```rust ejemplos/src/bin/mensajes.rs
let cola = trabajador(&db);
let escucha = env_or("ESCUCHA", "127.0.0.1:8080".to_string())?;
Program::new().serve(app(&db), escucha).task(|alto| cola.run(alto)).run().await?;
```

- `serve` atiende una aplicación. `task` corre otra cosa hasta que `alto` diga. `named` hace lo mismo con un nombre, que sale en el registro si esa parte se detiene o tarda en terminar.
- Cada petición es una tarea de Tokio. Una que espera a la base o a otro servicio no detiene a las demás ni ocupa un hilo.
- Con Ctrl-C o `SIGTERM`, lo que ya empezó termina, con un máximo de 30 segundos que cambia `grace`.
- Si una parte se detiene sola, se apaga todo el programa, para que quien lo vigila lo levante de nuevo.
- No corras cálculos largos dentro de una ruta: usa `tokio::task::spawn_blocking`, o un trabajo de la [cola](colas.md).

## Límites

| Qué | Al principio | Se cambia con |
| --- | --- | --- |
| Tiempo para empezar a responder | 30 segundos | `App::timeout` |
| Tamaño de una petición | 1 MiB | `App::max_body`, `Module::max_body` |
| Conexiones a la base | mira `Options` | `Db::open_with` |

Al que manda de más se le contesta `413`, después de leer lo que falta, hasta 16 MiB o 5 segundos. Así un proxy recibe la respuesta y no un corte.

## Límite por dirección

Frena a quien prueba muchas contraseñas o pide sin parar:

```rust stroma-cli/demo/src/main.rs
let limites = PerAddress::new(&Cache::memory()).all(a.limite, 60).writes("/acceso", 20, 60).writes("/oauth", 60, 60);
app = app.proxies(n).per_address(limites);
```

`all` cuenta todo, y `writes` solo lo que cambia algo en esa ruta y las de abajo. Al pasarse, responde `429` con cuánto esperar. `/up` no cuenta. Una red IPv6 cuenta como una sola dirección.

`proxies` dice cuántos proxies **tuyos** hay delante: `0` si el programa recibe a las personas directamente. Con un número mayor que el real, cualquiera inventa su dirección y evita el límite. Con uno menor, todas las personas comparten el mismo.

- `Cache::memory()` cuenta en cada proceso. Con varios, usa `Cache::redis` para que cuenten juntos.
- En memoria caben 100,000 direcciones. Una avalancha de direcciones nuevas no borra la cuenta de quien sigue insistiendo.
- Si la caché falla, las peticiones pasan.
- Muchas personas de una oficina o de un celular comparten dirección, así que no pongas límites muy bajos.

En una ruta, `#[extract] quien: Address` recibe la dirección. Es un dato personal: no la guardes más de lo necesario.

## Saber si está bien

`App::health` responde `GET /up`: `200` si todo funciona y `503` si no. El motivo va al registro, nunca a quien pregunta.

```rust stroma-cli/plantilla/src/lib.rs
.health(move || {
    let db = salud.clone();
    async move { db.problem().await }
})
```

## Registro

Cada petición deja una línea con su método, ruta, estado y tiempo, sin sus parámetros. `RUST_LOG` cambia el detalle, y `STROMA_LOG=json` lo escribe como JSON para los servicios que juntan registros. Con `STROMA_CONSULTAS=1` dice también [qué consultas hizo](a-fondo/datos.md). `tracing` funciona como en cualquier programa de Rust.

## En internet

El programa habla HTTP. Pon delante un proxy con TLS, como Caddy, Nginx o el balanceador de tu nube, y di en `ORIGEN` la dirección pública con `https://`: de ahí sale que la cookie sea segura.

Si declaraste tus `proxies` y el tuyo manda `X-Forwarded-Proto: https`, como hacen Caddy y Traefik, la respuesta pide al navegador volver siempre con HTTPS durante 180 días (`Strict-Transport-Security`). Vale solo para esa dirección, no para sus subdominios. `App::remember_https` cambia el plazo, y con cero no lo pide.

**Más a fondo:** systemd, HTTPS, versiones nuevas, copias, vigilancia, en [a-fondo/operacion.md](a-fondo/operacion.md).
