# Stroma

Un framework en Rust para APIs, sitios y agentes. Está inspirado en Nest y en Laravel. Debajo usa bibliotecas maduras.

[Sitio y guías](https://stroma.nimbo.pro) · [In English](README.en.md)

**Estado: beta.** La forma de usarlo puede cambiar entre una versión y otra. Tiene pruebas en cada pieza, y esto todavía no se ha probado:

- **Windows.** Compila, pero nadie lo ha corrido ahí. Se prueba en Linux y se ha instalado en una Mac.
- **Las piezas de IA son experimentales.** Se probaron con respuestas de mentira, no con llaves reales de OpenAI, Anthropic, Gemini u OpenRouter. Son opcionales: si no las activas, no se compilan.
- **Stripe, Meta y Google.** Las firmas y los permisos siguen su documentación, pero no se han usado con cuentas reales. Tampoco Cloudflare R2.

Lo demás que falta está en [decisiones](docs/decisiones.md).

## Empieza

Necesitas [Rust](https://rustup.rs) 1.94 o posterior y un compilador de C. La instalación tarda unos minutos.

```sh
cargo install --locked --git https://github.com/nimbomx/stroma-framework --tag v0.1.0-beta.8 stroma-cli
stroma new tienda
```

`stroma new` pregunta si quieres una copia limpia o con demo, y dice los pasos que siguen. Con SQLite no necesitas instalar una base. Las guías empiezan en [docs/inicio.md](docs/inicio.md).

**¿La va a usar tu agente?** Dale [skills/stroma/SKILL.md](skills/stroma/SKILL.md).

## Una API

```rust ejemplos/src/bin/tareas.rs
/// Tareas
#[api(tools = "tareas_")]
impl Tareas {
```

```rust ejemplos/src/bin/tareas.rs
/// Anota una tarea.
#[post("/", status = 201)]
async fn crear(&self, nueva: NuevaTarea) -> Result<Tarea, Fallo> {
    Ok(sql!("INSERT INTO tareas (titulo, hecha) VALUES ({nueva.titulo}, {false}) RETURNING id, titulo, hecha").one(&self.db).await?)
}
```

Ese método es una ruta, su documentación en OpenAPI y una herramienta para agentes.

## Las piezas

| Carpeta | Qué tiene |
| --- | --- |
| `stroma` | Rutas, validación, base de datos, cola, cuentas, caché, eventos, WebSockets, correo, MCP, modelos, embeddings, agentes y evals |
| `stroma-macros` | `#[api]`, `#[tools]`, `#[data]`, `sql!` y los `derive` |
| `stroma-cli` | El comando `stroma`: crea proyectos, módulos y agentes, y lee las guías |
| `ejemplos` | Nueve programas pequeños: tareas, pedidos, sala, acceso, tienda, ayuda, ensayo, álbum y fotos |
| `comparacion` | Una tienda para medir la velocidad, y [los números de hoy](comparacion/README.md) |
| `docs` | Las guías, que una prueba compara con el código |

## Para cambiar Stroma

```sh
cargo test --all-features                                 # todo, con SQLite
cargo clippy --all-targets --all-features                 # revisión
```

Con `STROMA_PRUEBAS_PG` y `STROMA_PRUEBAS_REDIS`, las pruebas corren también en PostgreSQL y Redis. Con `STROMA_PRUEBAS_S3`, los archivos se prueban contra un servidor compatible con S3: `stroma/tests/archivos.rs` dice cómo.

## Licencia

[MIT](LICENSE). Lo que `stroma new` escribe en tu proyecto es tuyo: no tienes que conservar ningún aviso. Los créditos están en [AVISOS.md](AVISOS.md), los cambios en [CHANGELOG.md](CHANGELOG.md), y cómo pedir algo o reportar una falla en [CONTRIBUTING.md](CONTRIBUTING.md).

Hecho por Nimbo.
