# El demo

Una tienda que usa casi todas las piezas de Stroma. Sirve para conocerlas, para copiar de ellas y para medir tu servidor. Léela al crear un proyecto con demo o al publicarlo.

```sh
stroma new tazas --demo && cd tazas
# en .env, pon tu base; con BASE_URL=sqlite:demo.sqlite no necesitas PostgreSQL
cargo run -- db migrate          # crea las tablas y 10,000 productos
cargo run -- serve               # http://localhost:8080
```

| Página | Qué enseña |
| --- | --- |
| `/tienda` | Páginas desde la base, y un pedido que se guarda junto con su trabajo |
| `/cuenta` | Registro, sesión, un pedido que cambia a «cobrado» en vivo, y los agentes conectados |
| `/sala` | Una conversación por WebSocket. Pide entrar |
| `/carga` | Llamadas simultáneas y muchos WebSockets desde el navegador |
| `/api.md` y `/openapi.json` | La API, escrita desde el código |
| `/mcp` | Un agente entra con tu cuenta. Ve productos; para leer tus pedidos o crear uno necesita cada permiso explícito |

## Cómo está armado

Cada módulo recibe lo que usa, y los privados van detrás de una puerta:

```rust stroma-cli/demo/src/lib.rs
.mount("/sala", sala::Rutas::new(p, &marco).guard(pantallas.door()))
.mount("/cuenta", cuenta::Cuenta::new(p, &marco, &tienda).guard(pantallas.door()))
```

El pedido y el trabajo que lo cobra se guardan en la misma transacción:

```rust stroma-cli/demo/src/tienda.rs
Queue::sql(&tx).push(&Cobrar { pedido: p.id }, Options { delay: espera, ..Options::default() }).await?;
```

## Publicarlo en internet

- No trae cuentas ni contraseñas de ejemplo. La primera la creas en [`/setup`](primer-acceso.md), y hasta entonces nadie puede registrarse. Después, cualquiera se registra como miembro.
- Pon un proxy con TLS delante, y en `.env` cambia `ORIGEN` a tu dirección con `https://` y `PROXIES` a cuántos proxies tuyos hay. El proxy debe dejar pasar WebSockets.
- `LIMITE` es cuántas peticiones por minuto acepta de cada dirección: 600 si no dices nada. Sin `PROXIES` no hay límite, y el programa lo avisa al arrancar.
- Cada hora borra los pedidos y los mensajes de más de un día. Nunca borra productos ni cuentas.
- Conecta un [correo](correo.md) para recuperar contraseñas. Sin canal configurado, la recuperación responde 503. Solo en desarrollo local, `RECUPERACION_LOCAL=true` escribe los enlaces en el registro; nunca lo actives en un servidor compartido.

## Medir

`/carga` mide lo que vive una persona: el navegador abre unas 6 conexiones por sitio. Para el máximo del servidor usa `wrk` con el programa en `--release` y `LIMITE=0`, desde una red tuya:

```sh
wrk -t2 -c64 -d10s --latency http://localhost:8080/api/productos/1
```

`/api/salud` contesta sin base, `/api/espera` tarda 50 ms a propósito, y `/api/eco` es un WebSocket que repite hasta 4 KB. `POST /api/pedidos` no pide cuenta, para poder medirlo.
