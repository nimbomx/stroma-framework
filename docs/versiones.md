# Versiones

Un proyecto queda fijo a una versión de Stroma y sube cuando tú quieres. Léela antes de cambiar de versión.

## A qué versión está fijo

`stroma new` escribe en `Cargo.toml` la versión del comando con que creaste el proyecto:

```toml
stroma = { git = "https://github.com/nimbomx/stroma-framework", tag = "v0.1.0-beta.1" }
```

Lo que cambie después en `main` no llega a tu proyecto. `Cargo.lock` guarda además el commit exacto: súbelo con tu código. Si el comando se instaló desde un commit que no es una versión, la línea lleva `rev` y ese commit.

## Subir a la siguiente

Guarda antes tu trabajo en Git. Luego, con el número de la versión nueva:

```sh
cargo install --locked --git https://github.com/nimbomx/stroma-framework --tag v0.1.0-beta.8 stroma-cli
cd tienda
stroma upgrade
cargo test
cargo run -- db migrate
```

`stroma upgrade` cambia la versión en `Cargo.toml` y pone al día las reglas para páginas. No toca tu código. Escribe lo que cambió desde tu versión: la parte «Al actualizar» dice qué tienes que cambiar tú. En un servidor, sigue además [Publicar una versión nueva](a-fondo/operacion.md).

Para volver atrás, regresa `Cargo.toml` y `Cargo.lock` a como estaban. Las tablas nuevas se quedan, así que haz una copia de la base antes de migrar.

## Qué puede cambiar

| Entre dos betas | Qué esperar |
| --- | --- |
| Nombres y argumentos de Rust | Pueden cambiar. El compilador te dice dónde y «Al actualizar» dice por qué |
| Las tablas de Stroma | `db migrate` lleva las de una beta a la siguiente sin borrar datos |
| Las bibliotecas de abajo | Suben con Stroma |

La lista de versiones está en [CHANGELOG.md](../CHANGELOG.md).

## Probar algo que aún no tiene versión

`stroma new tienda --path ../stroma` usa una carpeta de tu máquina. `stroma upgrade` no toca un proyecto así.
