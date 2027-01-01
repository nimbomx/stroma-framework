# En producción, a fondo

Llevar el programa a un servidor, actualizarlo, vigilarlo y guardar copias. Cada sección se lee sola. Lo básico está en [programa.md](../programa.md).

> Nadie de fuera ha revisado la seguridad de Stroma, y todavía no tiene uso en producción. Tenlo en cuenta con datos delicados.

¿Tu servidor tiene Docker? [instalar.md](../instalar.md) ya trae casi todo esto hecho.

## Qué copiar al servidor
<!-- busca: build release binary deploy compile glibc target linux compilar desplegar binario -->

Un solo archivo. Dentro van las rutas, las páginas y las migraciones:

```sh
cargo build --release        # queda en target/release/
```

- Compila en el mismo sistema del servidor, o en un contenedor igual. En una Mac sale un programa de Mac.
- En Linux usa la biblioteca de C del sistema. Compila con una versión igual o más vieja que la del servidor.
- No hace falta Rust, ni el código, en el servidor.
- `.env` no se copia. Los secretos van en las variables del servicio.

## Compilar sin acceso a GitHub
<!-- busca: cargo vendor offline private repository docker build ci container git clone failed authentication patch sin internet repositorio privado contenedor -->

Tu proyecto baja Stroma de GitHub. Para compilar en una máquina que no puede entrar ahí, lleva las bibliotecas junto al código. En una que sí puede:

```sh
mkdir -p .cargo
cargo vendor --locked > .cargo/config.toml     # copia todo a vendor/, unos 360 MB
```

Copia el proyecto con `vendor/` y `.cargo/`, y allá corre `cargo build --release --offline --locked`. No usa la red. Repítelo después de cada `stroma upgrade`.

- No subas `vendor/` ni ese archivo de `.cargo` a git: agrégalos a `.gitignore`.
- No lleves una llave de GitHub al servidor para esto. Quien entre ahí podría leer tus repositorios.
- Si solo necesitas correr el programa, basta con [llevarlo ya compilado](../panel.md), que es lo que hace `stroma panel`.

## Correrlo como servicio
<!-- busca: systemd unit service restart boot daemon supervisor arrancar reiniciar solo linux -->

`/etc/systemd/system/tienda.service`:

```ini
[Unit]
Description=Tienda
After=network-online.target
Wants=network-online.target

[Service]
ExecStart=/opt/tienda/tienda serve
WorkingDirectory=/opt/tienda
EnvironmentFile=/etc/tienda.env
DynamicUser=yes
Restart=always
RestartSec=2
TimeoutStopSec=40
NoNewPrivileges=yes
ProtectSystem=strict
ProtectHome=yes

[Install]
WantedBy=multi-user.target
```

`/etc/tienda.env` lleva `BASE_URL`, `ORIGEN` y lo demás de `.env.example`. Que solo lo lea root: `chmod 600`.

`Restart=always` importa: si una parte se detiene, el programa entero se apaga para que alguien lo levante. `TimeoutStopSec` va por encima de los 30 segundos de `Program::grace`. `DynamicUser` corre sin permisos de administrador. Con SQLite no podría escribir su archivo: agrega `StateDirectory=tienda` y pon la base en `/var/lib/tienda`.

## Poner HTTPS delante
<!-- busca: https tls certificate reverse proxy caddy nginx traefik let's encrypt dominio certificado -->

Con Caddy, que consigue el certificado solo, basta esto en el `Caddyfile`:

```text
tienda.ejemplo.com {
    reverse_proxy 127.0.0.1:8080
}
```

Pasa también los WebSockets. No agregues `encode`: el programa ya comprime [lo que puede sin riesgo](../comunicacion.md). En tu programa:

- `ORIGEN=https://tienda.ejemplo.com`. Con otra dirección, los formularios responden 403 y la cookie no se marca como segura.
- `App::proxies(1)`. Con 0, todas las personas comparten el límite por dirección. Si además usas Cloudflare, son dos.
- `ESCUCHA=127.0.0.1:8080`, para que nadie llegue sin pasar por el proxy. Usa `0.0.0.0` solo si el proxy está en otro contenedor.

## Publicar una versión nueva
<!-- busca: deploy update zero downtime rolling migrate restart rollback actualizar versión sin cortar volver atrás -->

1. Haz una copia de la base.
2. Copia el programa nuevo con otro nombre, junto al anterior.
3. `./tienda-nuevo db migrate`. Si una migración falla, esa no deja nada a medias. Las que ya pasaron se quedan.
4. Cambia el nombre y `systemctl restart tienda`.
5. Pide `/up` y una página de verdad.

Al recibir `SIGTERM`, termina las peticiones y los trabajos que ya empezaron. Entre una versión y otra hay un corte de un instante. Para no tenerlo, corre dos copias en puertos distintos detrás del proxy y cámbialas una por una.

Durante el cambio, el programa viejo corre con las tablas nuevas. Agrega primero y quita en la siguiente versión: mira [datos.md](datos.md). Para volver atrás basta el programa anterior, si seguiste esa regla.

## Copias de la base
<!-- busca: backup restore pg_dump sqlite snapshot disaster recovery respaldo copias de seguridad recuperar -->

```sh
pg_dump --format=custom "$BASE_URL" > tienda-$(date +%F).dump
pg_restore --clean --if-exists --no-owner --dbname "$OTRA_BASE" tienda-2027-01-15.dump
```

Para cifrarlas y borrar las viejas, usa [respaldos.md](../respaldos.md).

- Restaura en **otra** base y arranca el programa contra ella. Una copia que nunca restauraste no cuenta.
- Guárdalas fuera de esa máquina.
- Con SQLite no copies el archivo mientras el programa corre: lo más nuevo está en otro archivo, a su lado. Usa `sqlite3 tienda.sqlite ".backup copia.sqlite"`.
- Si guardas archivos en un [bucket](../archivos.md), respáldalo aparte.

## Saber que algo va mal
<!-- busca: monitoring health check alerts logs uptime observability slow query metrics vigilar alertas registros -->

| Mira | Dónde |
| --- | --- |
| Si puede trabajar | `GET /up`: 200 o 503. El motivo sale en el registro |
| Errores y tiempos | El registro. `STROMA_LOG=json` escribe un objeto por línea |
| Consultas lentas o repetidas | [Ver qué consultas hace una página](datos.md) |
| Un apagado que tardó | La línea «no terminó en 30 segundos y se cortó» dice qué parte. Cada trabajo que quedó a la mitad deja la suya |
| Consultas que fallan | Las líneas que empiezan con `base:` |
| Trabajos atorados | `./tienda queue status` |
| Espacio en disco | El sistema. Una base sin espacio deja de escribir |

Con systemd, `journalctl -u tienda -f` muestra el registro. No lleva los parámetros de la dirección.

No hay métricas listas. Stroma usa `tracing`, así que puedes agregar el suscriptor que las mande a tu servicio. Que algo pida `/up` cada minuto desde otra máquina, y que avise a una persona.

## Cuántas conexiones
<!-- busca: tuning pool size connections performance scale cores memory threads rendimiento hilos conexiones -->

Tokio usa un hilo por procesador y no hay que tocarlo. La base empieza con 16 conexiones. Cambia algo solo si mides un problema:

| Ves | Prueba |
| --- | --- |
| Procesador al límite, consultas rápidas | Otro procesador |
| Procesador libre y peticiones que esperan a la base | Revisa los índices, y luego más `size` en `Db::open_with` |
| Todo se detiene a ratos | Un cálculo largo dentro de una ruta. Pásalo a `spawn_blocking` |
| «too many connections» en PostgreSQL | Suma las de todas las copias. Baja las de cada una |

El máximo de PostgreSQL suele ser 100 para todos. Cuenta también las migraciones, los comandos y quien entra a mirar.

## Varias máquinas
<!-- busca: scale horizontally multiple servers load balancer cluster sticky sessions escalar varias copias balanceador -->

Las sesiones y la cola viven en PostgreSQL, así que cualquier copia atiende a cualquiera. Revisa esto:

- `Cache::sql` o `Cache::redis`, no `Cache::memory`. También en `PerAddress`, o cada copia cuenta aparte.
- `Bus::sql` con PostgreSQL, o `Bus::redis`, para que un mensaje llegue a los WebSockets de otra máquina.
- Las migraciones pueden correr en todas al arrancar: se esperan.

Antes de agregar una segunda máquina, mira si la base es el límite. Más copias no la hacen más rápida.

## Guardar los secretos
<!-- busca: secrets environment variables rotate leaked password key env vault secretos llaves rotar -->

- Nunca en el repositorio, ni en un ejemplo. `Secret` evita que un ajuste salga impreso.
- Uno distinto en cada ambiente.
- Si se escapa la contraseña de la base, cámbiala en PostgreSQL y reinicia.
- Las sesiones y los tokens se guardan como huella. Quien lea una copia no entra con ellos, pero sí ve los datos: cuida las copias como la base.
