# Stroma

A Rust framework for APIs, websites and agents. It runs on axum, tokio and PostgreSQL or SQLite. [Website](https://stroma.nimbo.pro/en/)

**The guides, the command line and the error messages are in Spanish.** The names in the code are in English.

**Status: beta.** The API may change between releases. Every piece has tests, but these have not been tried yet:

- **Windows.** It compiles; nobody has run it there. It is tested on Linux and has been installed on a Mac.
- **The AI pieces are experimental.** They were tested with fake answers and with an open model on one machine, not with real OpenAI, Anthropic, Gemini or OpenRouter keys. They are optional and are not compiled unless you turn them on.
- **Stripe, Meta and Google.** Signatures and permissions follow their documentation, but were never used with real accounts. Neither was Cloudflare R2.
- **Publishing over SSH.** `stroma publish` has not been used with a real server.

## Start

You need [Rust](https://rustup.rs) 1.94 or later and a C compiler. Installing takes a few minutes.

```sh
cargo install --locked --git https://github.com/nimbomx/stroma-framework --tag v0.1.0-beta.12 stroma-cli
stroma new shop
```

[Get started](docs/en/inicio.md) has the steps in English. `stroma new` asks whether you want a clean copy or one with a demo, then prints the next steps. SQLite needs nothing else installed.

## See it work

With `stroma` installed, in a copy of this repository and without a key. The answers come from a simulated model:

```sh
stroma ia agente   # an agent asks before it deletes a note
stroma ia evals    # measures two agents, and one fails on purpose
```

The [benchmark](comparacion/README.md) has the same shop in Stroma, Laravel (Rust) and Nest, its raw data and how to repeat it.

## An API

One method is a route, its OpenAPI entry and a tool for agents:

```rust ejemplos/src/bin/tareas.rs
/// Anota una tarea.
#[post("/", status = 201)]
async fn crear(&self, nueva: NuevaTarea) -> Result<Tarea, Fallo> {
    Ok(sql!("INSERT INTO tareas (titulo, hecha) VALUES ({nueva.titulo}, {false}) RETURNING id, titulo, hecha").one(&self.db).await?)
}
```

Coding agents should start at [skills/stroma/SKILL.md](skills/stroma/SKILL.md).

[MIT license](LICENSE). Pull requests are closed for now; [issues are welcome](CONTRIBUTING.md), and vulnerabilities go [in private](SECURITY.md).

Made by Nimbo.
