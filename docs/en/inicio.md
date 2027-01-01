# Get started

Create a project, run it and make your first change.

You need [Rust](https://rustup.rs) 1.94 or later and a C compiler, such as `build-essential` on Ubuntu or the Xcode Command Line Tools on a Mac. PostgreSQL is optional: SQLite is included. It compiles on Windows, but has not been tested there.

Stroma is a beta. For now, this page is the only guide in English: its links lead to guides in Spanish, and the code and messages of a new project are in Spanish too.

## Your own project

```sh
cargo install --locked --git https://github.com/nimbomx/stroma-framework --tag v0.1.0-beta.9 stroma-cli
stroma new shop
```

It creates `shop/` with accounts, an example module, its tests and an `AGENTS.md`, and prints the next steps. The guide is [comando.md](../comando.md).

For SQLite, set `BASE_URL=sqlite:shop.sqlite` and `PRIMER_ACCESO=abierto` in `.env`. Then:

```sh
cargo run -- db migrate
cargo run -- serve
```

Open `http://localhost:8080`: it takes you to [`/setup`](../primer-acceso.md), where you create the first account. On a server, use a token.

| Variable | What it is | If it is missing |
| --- | --- | --- |
| `BASE_URL` | `postgres://user:password@host/database`, or `sqlite:file.sqlite` | It does not start |
| `ESCUCHA` | The address it listens on. In a container, `0.0.0.0:8080` | `127.0.0.1:8080` |
| `ORIGEN` | The public address | `http://localhost:8080` |
| `PRIMER_ACCESO` and `TOKEN_INICIO` | [Who creates the first account](../primer-acceso.md) | The token is required |
| `PROXIES` | How many of your own proxies are in front, or `0` | See [the limit per address](../programa.md) |

It reads them from the environment or from a `.env` file, which you never commit.

## Your first change

Add a module with its table, its rules and its routes:

```sh
stroma module invoices invoice
cargo run -- db migrate
```

It goes in `src/` and is mounted in `lib.rs`, for the `desarrollador` role. Next: [modulos.md](../modulos.md).

## Check

```sh
cargo test && cargo clippy --all-targets
```
