//! `stroma new tienda`, `stroma module facturas factura`, `stroma agent ayudante`, `stroma add r2`, `stroma rules`,
//! `stroma upgrade`, `stroma guide colas`, `stroma docs reintentar un trabajo`.

mod add;
mod docs;
mod generate;
mod guides;
mod mcp;
#[cfg(all(feature = "panel", unix))]
mod panel;
mod project;
mod speed;
mod style;
mod types;
mod upgrade;

use std::ffi::OsString;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{CommandFactory, FromArgMatches, Parser};
use generate::{Base, Copy, First, Recipe};

/// Empieza proyectos de Stroma, corre sus comandos y lee sus guías
#[derive(Parser)]
#[command(name = "stroma", version, styles = style::HELP)]
enum Tool {
    /// Crea un proyecto en una carpeta nueva
    New {
        /// Su nombre, en minúsculas y sin acentos
        name: String,
        /// Una copia limpia: cuentas y un módulo de ejemplo. Sin esto ni --demo, pregunta
        #[arg(long, conflicts_with = "demo")]
        clean: bool,
        /// Una tienda que enseña todas las piezas: páginas, sesiones, WebSockets, agentes y llamadas simultáneas
        #[arg(long)]
        demo: bool,
        /// Dónde guarda sus datos. Sin esto, pregunta
        #[arg(long, value_name = "BASE")]
        db: Option<Base>,
        /// Cómo se crea la primera cuenta, en /setup. Sin esto, pregunta
        #[arg(long, value_name = "MODO")]
        setup: Option<First>,
        /// Usa el Stroma de esta carpeta en lugar del publicado, para cambiarlo mientras lo pruebas
        #[arg(long)]
        path: Option<PathBuf>,
    },
    /// Agrega un módulo al proyecto de esta carpeta: tabla, reglas y rutas
    Module {
        /// En plural, como `facturas`
        name: String,
        /// En singular, como `factura`
        one: String,
    },
    /// Agrega al proyecto de esta carpeta un agente con sus guardrails y sus evals
    Agent {
        /// Su nombre, como `ayudante`
        name: String,
    },
    /// Activa una pieza en el proyecto de esta carpeta, como el lugar donde guarda archivos. Sin nombre, pregunta
    Add {
        /// Su nombre, como `r2`
        piece: Option<String>,
    },
    /// Pone al día las reglas para construir páginas de esta carpeta, sin pisar tus cambios
    Rules,
    /// Sube el proyecto de esta carpeta a la versión de este comando, y dice qué cambió
    Upgrade,
    /// Conecta un programa con tu plan de ChatGPT, solo en tu máquina y para desarrollar
    #[cfg(all(feature = "chatgpt", unix))]
    Chatgpt {
        /// El nombre de tu programa. OpenAI te lo enseña
        app: String,
        /// Cierra la conexión y borra el acceso
        #[arg(long)]
        leave: bool,
    },
    /// Abre en el navegador un panel para encender, vigilar y publicar el proyecto de esta carpeta
    #[cfg(all(feature = "panel", unix))]
    Panel {
        /// El puerto. Sin esto, 4747 o uno libre
        #[arg(long)]
        port: Option<u16>,
        /// Solo escribe la dirección, sin abrir el navegador
        #[arg(long)]
        no_open: bool,
    },
    /// Compila para un servidor Linux desde cualquier computadora, sin Docker. Deja el programa y sus islas en un archivo
    #[cfg(all(feature = "panel", unix))]
    Build(panel::Build),
    /// Pone el proyecto en un servidor por SSH, sin Docker. Si la versión nueva no contesta, vuelve la anterior
    #[cfg(all(feature = "panel", unix))]
    Publish(panel::Publish),
    /// Escribe para tus islas los tipos de tu API, desde el código de Rust
    Types {
        /// No escribe nada: falla si ya no son iguales
        #[arg(long)]
        check: bool,
        /// Cuál programa, si tu proyecto tiene varios
        #[arg(long)]
        bin: Option<String>,
    },
    /// Mide qué tan rápido abre una página, con Lighthouse
    Speed {
        /// La dirección, como http://localhost:8080/
        url: String,
        /// Falla si alguna nota, de 0 a 100, es menor
        #[arg(long)]
        min: Option<u8>,
        /// El informe completo de Lighthouse, en JSON
        #[arg(long)]
        json: bool,
        /// Como una computadora. Sin esto, como un teléfono con red lenta
        #[arg(long)]
        desktop: bool,
        /// Baja Lighthouse sin preguntar, si falta
        #[arg(long)]
        yes: bool,
    },
    /// Corre las pruebas del proyecto de esta carpeta. Lo que agregues va a `cargo test`
    Test {
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, value_name = "ARGS")]
        args: Vec<OsString>,
    },
    /// Revisa el código del proyecto de esta carpeta con las reglas de Rust
    Check,
    /// Revisa qué convendría optimizar en este proyecto. Sus opciones están en `stroma optimize --help`
    #[command(disable_help_flag = true)]
    Optimize {
        /// Lo que va después
        #[arg(trailing_var_arg = true, allow_hyphen_values = true, hide = true)]
        args: Vec<OsString>,
    },
    /// Conecta a tu agente con este proyecto, para que vea, explique y corra sus migraciones: `claude mcp add stroma -- stroma mcp`
    Mcp {
        /// De qué programa, si el proyecto tiene varios
        #[arg(long)]
        bin: Option<String>,
    },
    /// Lee una guía, o lista todas si no dices cuál
    Guide {
        /// El nombre de la guía
        name: Option<String>,
    },
    /// Busca en las guías y escribe la sección que contesta: `stroma docs paginar una lista`
    Docs {
        /// Lo que quieres hacer, o la dirección de una sección, como `datos#una-transaccion`
        #[arg(required = true)]
        words: Vec<String>,
    },
    /// Any other word is a command of the project.
    #[command(external_subcommand)]
    Project(Vec<OsString>),
}

#[cfg(all(feature = "chatgpt", unix))]
fn chatgpt(app: &str, leave: bool) -> Result<String, String> {
    use stroma::chatgpt;
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    rt.block_on(async { if leave { chatgpt::leave(app).await } else { chatgpt::connect(app).await } }).map_err(|e| e.to_string())
}

/// Asks until the answer is one of the options. The first one is the usual one, and `read` understands what is written where there is no colour.
fn ask<T>(question: &str, all: &[style::Answer], read: fn(&str) -> Option<T>) -> Result<T, String> {
    let none = || "No creé nada.".to_string();
    if style::err() {
        let i = style::choose(question, all).map_err(|e| e.to_string())?.ok_or_else(none)?;
        return read(all[i].0).ok_or_else(none);
    }
    let room = all.iter().map(|a| a.0.len()).max().unwrap_or(0);
    eprintln!("{question}\n");
    for (i, (name, about)) in all.iter().enumerate() {
        eprintln!("  {}  {name:<room$}  {about}", i + 1);
    }
    let names: Vec<&str> = all.iter().map(|a| a.0).collect();
    eprintln!();
    loop {
        eprint!("{} [{}]: ", names.join(" o "), names[0]);
        let mut said = String::new();
        if std::io::stdin().read_line(&mut said).map_err(|e| e.to_string())? == 0 {
            return Err(none());
        }
        if let Some(t) = read(&said) {
            eprintln!();
            return Ok(t);
        }
    }
}

/// What the person did not say in the command. Without a person at a terminal, or with `--clean` or `--demo`, nothing is asked, so
/// scripts never wait: the clean copy, PostgreSQL, and a token, which is the way that is safe everywhere.
fn recipe(copy: Option<Copy>, base: Option<Base>, first: Option<First>) -> Result<Recipe, String> {
    let quiet = copy.is_some() || !person();
    let copy = match copy {
        Some(c) => c,
        None if quiet => Copy::Clean,
        None => ask(
            "¿Con qué empieza?",
            &[("limpia", "Cuentas y un módulo de ejemplo"), ("demo", "Una tienda con páginas, sesiones, WebSockets, agentes y llamadas simultáneas")],
            generate::answer,
        )?,
    };
    let base = match base {
        Some(b) => b,
        None if quiet => Base::Postgres,
        None => ask(
            "¿Dónde guarda sus datos?",
            &[("postgres", "El principal. Pones su dirección en .env"), ("sqlite", "Un archivo en la carpeta, sin instalar nada. Bueno para probar")],
            generate::base,
        )?,
    };
    let first = match first {
        Some(f) => f,
        None if quiet => First::Token,
        None => ask(
            "¿Cómo creas la primera cuenta, en /setup?",
            &[
                ("token", "Con un token que queda en tu .env. Sirve también en un servidor"),
                ("abierto", "La primera persona que entra. Solo desde esta misma máquina"),
            ],
            generate::first,
        )?,
    };
    Ok(Recipe { copy, base, first })
}

/// Creates the project, with the piece that the person chooses at the end.
fn start(here: &Path, name: &str, path: Option<&Path>, copy: Option<Copy>, base: Option<Base>, first: Option<First>) -> Result<String, String> {
    let (said, name) = (name, generate::tidy(name));
    generate::free(here, &name)?;
    if name != said {
        eprintln!("Rust no acepta guiones en un nombre: se llamará {name}.\n");
    }
    let quiet = copy.is_some() || !person();
    if !quiet && style::err() {
        eprint!("{}", style::banner());
    }
    let done = generate::project(here, &name, path, recipe(copy, base, first)?)?;
    let piece = if quiet { None } else { ask_piece()? };
    if !quiet && style::err() {
        eprintln!();
    }
    match piece {
        Some(p) => Ok(format!("{}\n\n{done}", (p.add)(&here.join(&name))?)),
        None => Ok(done),
    }
}

/// Whether there is a person to answer.
fn person() -> bool {
    std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

/// Asks which piece to turn on. An empty answer is none.
fn ask_piece() -> Result<Option<&'static add::Piece>, String> {
    if style::err() {
        let mut all = vec![("nada", "Lo que no elijas no entra en tu programa. Después: stroma add")];
        all.extend(add::PIECES.iter().map(|p| (p.name, p.about)));
        // Leaving here is also an answer: nothing else...
        let i = style::choose("¿Qué más activas?", &all).map_err(|e| e.to_string())?;
        return Ok(i.and_then(|i| add::named(all[i].0)));
    }
    eprintln!("¿Qué más activas? Lo que no elijas no entra en tu programa.\n\n{}", add::menu());
    loop {
        eprint!("nombre o número [nada]: ");
        let mut said = String::new();
        let n = std::io::stdin().read_line(&mut said).map_err(|e| e.to_string())?;
        if n == 0 || said.trim().is_empty() {
            return Ok(None);
        }
        if let Some(p) = add::named(&said) {
            return Ok(Some(p));
        }
    }
}

fn add_piece(here: &Path, piece: Option<&str>) -> Result<String, String> {
    let found = match piece {
        Some(n) => Some(add::named(n).ok_or_else(|| format!("No conozco `{n}`. Puedes activar:\n\n{}", add::menu()))?),
        None if person() => ask_piece()?,
        None => return Ok(format!("Di cuál, como `stroma add r2`:\n\n{}", add::menu())),
    };
    found.map_or(Ok("No activé nada.".into()), |p| (p.add)(here))
}

fn main() -> ExitCode {
    // Alone, or with `--help`, it introduces itself...
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let asks = |a: &OsString| a == "--help" || a == "-h" || a == "help";
    let alone = args.len() < 2 && args.first().is_none_or(asks);
    if alone && style::out() && style::err() {
        eprint!("{}", style::banner());
    }
    let from = std::env::current_dir().unwrap_or_else(|_| ".".into());
    let near = project::near(&from);
    let here = near.as_deref().unwrap_or(Path::new("."));
    let mut tool = Tool::command();
    let ours: Vec<String> = tool.get_subcommands().map(|c| c.get_name().to_string()).chain(["help".into()]).collect();
    // After `--` everything is for the project, also a word that is ours...
    let theirs = match args.as_slice() {
        [dashes, rest @ ..] if dashes == "--" && !rest.is_empty() => Some(rest.to_vec()),
        [help, what, rest @ ..] if help == "help" && !ours.iter().any(|o| what == o.as_str()) => {
            Some([std::slice::from_ref(what), rest, &["--help".into()]].concat())
        }
        // `stroma check files` has a word that `stroma check` does not take, so it is `files check`...
        [first, next, ..] if !next.to_string_lossy().starts_with('-') && tool.find_subcommand(first).is_some_and(|c| c.get_positionals().next().is_none()) => {
            Some(args.clone())
        }
        _ => None,
    };
    if alone {
        tool = tool.after_help(project::help(&from, &ours));
    }
    let tool = match theirs {
        Some(t) => Tool::Project(t),
        None => Tool::from_arg_matches(&tool.get_matches()).unwrap_or_else(|e| e.exit()),
    };
    let said = match tool {
        Tool::Project(args) => match project::run(&from, &args) {
            Ok(code) => return code,
            Err(why) => Err(why),
        },
        Tool::Test { args } => match project::tool(&from, &["test"], &args) {
            Ok(code) => return code,
            Err(why) => Err(why),
        },
        Tool::Check => match project::tool(&from, &["clippy", "--all-targets"], &[]) {
            Ok(code) => return code,
            Err(why) => Err(why),
        },
        Tool::Optimize { args } => {
            let all: Vec<OsString> = ["db", "optimize"].into_iter().map(Into::into).chain(args).collect();
            match project::run(&from, &all) {
                Ok(code) => return code,
                Err(why) => Err(why),
            }
        }
        Tool::Mcp { bin } => match mcp::serve(&from, bin.as_deref()) {
            Ok(()) => return ExitCode::SUCCESS,
            Err(why) => Err(why),
        },
        Tool::New { name, clean, demo, db, setup, path } => {
            let copy = if demo { Some(Copy::Demo) } else { clean.then_some(Copy::Clean) };
            start(Path::new("."), &name, path.as_deref(), copy, db, setup)
        }
        Tool::Module { name, one } => generate::module(here, &name, &one),
        Tool::Agent { name } => generate::agent(here, &name),
        Tool::Types { check, bin } => types::run(here, bin.as_deref(), check),
        Tool::Add { piece } => add_piece(here, piece.as_deref()),
        Tool::Rules => generate::rules(here),
        Tool::Upgrade => upgrade::project(here),
        #[cfg(all(feature = "chatgpt", unix))]
        Tool::Chatgpt { app, leave } => chatgpt(&app, leave),
        #[cfg(all(feature = "panel", unix))]
        Tool::Panel { port, no_open } => panel::open(here, port, no_open),
        #[cfg(all(feature = "panel", unix))]
        Tool::Build(b) => panel::build(here, &b),
        #[cfg(all(feature = "panel", unix))]
        Tool::Publish(a) => panel::publish(here, &a),
        Tool::Speed { url, min, json, desktop, yes } => speed::run(&speed::Ask { url, min, json, desktop, yes }),
        Tool::Guide { name: Some(n) } => guides::one(&n),
        Tool::Guide { name: None } => Ok(guides::all()),
        Tool::Docs { words } => docs::find(&words.join(" ")),
    };
    match said {
        Ok(s) => {
            // `stroma guide | head` closes the pipe before the end, and that is not a failure...
            let s = if style::out() { style::paint(s.trim_end()) } else { s.trim_end().into() };
            let _ = std::io::Write::write_all(&mut std::io::stdout(), format!("{s}\n").as_bytes());
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("{}", if style::err() { style::failed(&why) } else { why });
            ExitCode::FAILURE
        }
    }
}
