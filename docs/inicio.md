# Empezar

Crea un proyecto, córrelo y haz tu primer cambio.

Necesitas [Rust](https://rustup.rs) 1.94 o posterior y un compilador de C, como `build-essential` en Ubuntu o las Xcode Command Line Tools en Mac. PostgreSQL es opcional: SQLite viene dentro. En Windows compila, pero no se ha probado.

## Un proyecto tuyo

```sh
cargo install --locked --git https://github.com/nimbomx/stroma-framework --tag v0.1.0-beta.9 stroma-cli
stroma new tienda
```

Crea `tienda/` con cuentas, un módulo de ejemplo, sus pruebas y un `AGENTS.md`, y dice los pasos que siguen. La guía es [comando.md](comando.md).

Con SQLite, en `.env` pon `BASE_URL=sqlite:tienda.sqlite` y `PRIMER_ACCESO=abierto`. Luego:

```sh
cargo run -- db migrate
cargo run -- serve
```

Abre `http://localhost:8080`: te lleva a [`/setup`](primer-acceso.md), donde creas la primera cuenta. En un servidor usa un token.

| Variable | Qué es | Si falta |
| --- | --- | --- |
| `BASE_URL` | `postgres://usuario:clave@host/base`, o `sqlite:archivo.sqlite` | No arranca |
| `ESCUCHA` | Dónde escucha. En un contenedor, `0.0.0.0:8080` | `127.0.0.1:8080` |
| `ORIGEN` | La dirección pública | `http://localhost:8080` |
| `PRIMER_ACCESO` y `TOKEN_INICIO` | [Quién crea la primera cuenta](primer-acceso.md) | Hace falta el token |
| `PROXIES` | Cuántos proxies tuyos hay delante, o `0` | Mira [el límite por dirección](programa.md) |

Las lee del ambiente o de un archivo `.env`, que nunca se sube.

## Tu primer cambio

Agrega un módulo con su tabla, sus reglas y sus rutas:

```sh
stroma module facturas factura
cargo run -- db migrate
```

Queda en `src/` y montado en `lib.rs`, para el papel `desarrollador`. Sigue en [modulos.md](modulos.md).

## Comprueba

```sh
cargo test && cargo clippy --all-targets
```
