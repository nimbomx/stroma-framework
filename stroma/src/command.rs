//! The commands of a project: read its settings, run what the person asked, and end with the right exit code.
//!
//! A project writes its commands as a `clap` enum and adds those of Stroma next to its own. `docs/comando.md` has one whole.

mod words;

use std::fmt::Display;
use std::future::Future;
use std::process::ExitCode;
use std::str::FromStr;
use std::sync::Mutex;

use clap::builder::styling::{Ansi256Color, Color, Style, Styles};
use clap::{Parser, Subcommand};

use crate::auth::Accounts;
use crate::db::{self, Migrations};

pub use words::WHOLE;

/// How a command ended. Any failure works with `?`, and so does a sentence with `.into()`.
pub type Outcome = Result<(), Box<dyn std::error::Error + Send + Sync>>;

const RED: Style = Style::new().fg_color(Some(Color::Ansi256(Ansi256Color(160)))).bold();
const BOLD: Style = Style::new().bold();
/// The colours of `--help` at a terminal. `clap` leaves them out for a script, and with `NO_COLOR`.
const HELP: Styles = Styles::plain()
    .header(RED)
    .usage(RED)
    .error(RED)
    .invalid(RED)
    .literal(BOLD)
    .valid(BOLD)
    .placeholder(Style::new().fg_color(Some(Color::Ansi256(Ansi256Color(243)))));

/// Reads `.env` and the arguments, starts the log, and runs `f`. A failure goes to stderr and the program ends with 1.
///
/// What the system already has wins over `.env`. A command of two words works in any order, with a space or `:`, and shortened while
/// it can only be one: `mig:db` is `db migrate`.
pub fn run<C, F, Fut>(f: F) -> ExitCode
where
    C: Parser,
    F: FnOnce(C) -> Fut,
    Fut: Future<Output = Outcome>,
{
    // It changes the environment, so it goes before the threads start...
    if let Err(e) = dotenvy::dotenv()
        && !e.not_found()
    {
        eprintln!("El archivo .env no se entiende: {e}");
        return ExitCode::FAILURE;
    }
    let mut all = C::command().styles(HELP);
    let args = match words::understand(&all, std::env::args_os().collect()) {
        Ok(a) => words::whole_flags(&all, a),
        Err(why) => {
            eprintln!("{why}");
            return ExitCode::from(2);
        }
    };
    let c = match C::from_arg_matches(&all.try_get_matches_from_mut(args).unwrap_or_else(|e| e.exit())) {
        Ok(c) => c,
        Err(e) => e.format(&mut all).exit(),
    };
    crate::program::log();
    let done = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(r) => r.block_on(f(c)),
        Err(e) => Err(e.into()),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            let said = e.to_string();
            eprintln!("{said}");
            // That sentence is for who visits a page. Who runs a command can know why...
            if said.contains(BROKEN)
                && let Some(why) = WHY.lock().ok().and_then(|mut w| w.take())
            {
                eprintln!("El motivo: {why}");
            }
            ExitCode::FAILURE
        }
    }
}

/// What a person reads when something broke on our side.
pub(crate) const BROKEN: &str = "Algo falló. Intenta de nuevo.";
static WHY: Mutex<Option<String>> = Mutex::new(None);

/// Keeps the reason of the last failure, for the terminal.
pub(crate) fn note(why: String) {
    if let Ok(mut last) = WHY.lock() {
        *last = Some(why);
    }
}

/// A setting that is missing or wrong. Its value does not appear, because it may be a secret.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingError {
    /// It has no value.
    #[error("Falta {0}. Ponla en el entorno o en .env")]
    Missing(&'static str),
    /// Its value does not fit in its type.
    #[error("{0} no tiene la forma esperada: {1}")]
    Wrong(&'static str, String),
}

/// A setting that must exist, such as `env("BASE_URL")?`.
pub fn env<T: FromStr<Err: Display>>(name: &'static str) -> Result<T, SettingError> {
    match std::env::var(name).ok().filter(|v| !v.trim().is_empty()) {
        Some(v) => v.trim().parse().map_err(|e: T::Err| SettingError::Wrong(name, e.to_string())),
        None => Err(SettingError::Missing(name)),
    }
}

/// A setting with a value for when nobody says otherwise. A wrong one is still a failure.
pub fn env_or<T: FromStr<Err: Display>>(name: &'static str, otherwise: T) -> Result<T, SettingError> {
    match env(name) {
        Err(SettingError::Missing(_)) => Ok(otherwise),
        r => r,
    }
}

/// A setting that may be missing, such as the key of a service that this installation does not use. A wrong one is still a failure.
pub fn env_opt<T: FromStr<Err: Display>>(name: &'static str) -> Result<Option<T>, SettingError> {
    match env(name) {
        Err(SettingError::Missing(_)) => Ok(None),
        r => r.map(Some),
    }
}

/// A setting that only takes certain words, each with what it means. Any other word, and none, is a failure that says which ones there are.
/// With `""` among them, it may also be missing.
///
/// ```
/// use stroma::command::env_one_of;
/// # fn e() -> Result<(), stroma::command::SettingError> {
/// let real = env_one_of("CANALES", [("simulados", false), ("reales", true)])?;
/// # Ok(()) }
/// ```
pub fn env_one_of<T, const N: usize>(name: &'static str, words: [(&str, T); N]) -> Result<T, SettingError> {
    let said = match env::<String>(name) {
        Err(SettingError::Missing(_)) => String::new(),
        r => r?,
    };
    let named: Vec<&str> = words.iter().map(|(w, _)| *w).filter(|w| !w.is_empty()).collect();
    let all = format!("{}{}", named.join(" o "), if named.len() < N { ", o déjala vacía" } else { "" });
    words.into_iter().find(|(w, _)| *w == said).map(|(_, v)| v).ok_or_else(|| SettingError::Wrong(name, format!("elige {all}")))
}

/// A text that never prints. Its value only comes out with `expose`.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Hides `s`.
    pub fn new(s: impl Into<String>) -> Self {
        Self(s.into())
    }
    /// The value.
    pub fn expose(&self) -> &str {
        &self.0
    }
}
impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("•••")
    }
}
impl FromStr for Secret {
    type Err = std::convert::Infallible;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Ok(Self(s.into()))
    }
}

/// The database commands.
#[derive(Debug, Clone, Subcommand)]
pub enum Db {
    /// Corre las migraciones que faltan
    Migrate {
        /// Enseña qué haría, con sus riesgos, y no corre nada
        #[arg(long)]
        plan: bool,
        /// Lo mismo completo, para un agente
        #[arg(long)]
        json: bool,
        /// Corre solo si el plan sigue siendo este
        #[arg(long, value_name = "PLAN")]
        id: Option<String>,
        /// No pregunta aunque borre datos
        #[arg(long)]
        force: bool,
    },
    /// Dice en qué punto está la base y qué sigue
    Status {
        /// Completo, para un agente
        #[arg(long)]
        json: bool,
    },
    /// Lo que solo se usa para optimizar. Se corre como `stroma optimize`
    #[command(hide = true)]
    Optimize {
        /// Qué optimizar. Sin decirlo, revisa el proyecto
        #[command(subcommand)]
        what: Option<Optimize>,
        /// La revisión completa, para un agente
        #[arg(long)]
        json: bool,
    },
}

/// What makes a project lighter and is never needed for it to work. Without one, `stroma optimize` only looks.
#[derive(Debug, Clone, Subcommand)]
pub enum Optimize {
    /// Junta las migraciones desde el inicio, para que una base nueva corra una sola
    Genesis {
        /// Hasta cuál, como 0020. Sin ella, todas
        #[arg(long, value_name = "NUMERO")]
        until: Option<String>,
        /// De qué módulo, y si escribe
        #[command(flatten)]
        how: How,
    },
    /// Junta unas migraciones seguidas en un grupo, como las de una función nueva
    Group {
        /// Cómo se llama el grupo
        name: String,
        /// Cuáles: 0021..0027, o una por una
        #[arg(required = true, value_name = "NUMEROS")]
        migrations: Vec<String>,
        /// De qué módulo, y si escribe
        #[command(flatten)]
        how: How,
    },
    /// Deshace un grupo, o genesis: sus migraciones vuelven del freezer. No toca ninguna base
    Ungroup {
        /// El grupo, o genesis
        name: String,
        /// De qué módulo, y si escribe
        #[command(flatten)]
        how: How,
    },
    /// Pasa las migraciones del código a archivos, para poder juntarlas
    Files {
        /// De qué módulo, y si escribe
        #[command(flatten)]
        how: How,
    },
}

/// What the commands that join migrations have in common.
#[derive(Debug, Clone, clap::Args)]
pub struct How {
    /// De qué módulo, si el proyecto tiene varios
    #[arg(long, value_name = "MODULO")]
    pub module: Option<String>,
    /// Escribe los archivos. Sin ella solo enseña qué haría
    #[arg(long)]
    pub force: bool,
    /// Enseña el plan completo, para un agente
    #[arg(long)]
    pub json: bool,
    /// Escribe solo si el plan sigue siendo este
    #[arg(long, value_name = "PLAN")]
    pub id: Option<String>,
}

fn show(plan: &db::Plan, json: bool) -> Outcome {
    if json {
        println!("{}", serde_json::to_string_pretty(plan)?);
    } else {
        print!("{plan}");
    }
    Ok(())
}

fn still(plan: &db::Plan, id: Option<&str>) -> Outcome {
    match id {
        Some(id) if id != plan.id => {
            Err(format!("El plan {id} ya no vale: algo cambió desde que se hizo. El de ahora es {}. Vuelve a leerlo antes de seguir.", plan.id).into())
        }
        _ => Ok(()),
    }
}

impl How {
    fn end(&self, plan: &db::Plan) -> Outcome {
        still(plan, self.id.as_deref())?;
        show(plan, self.json)?;
        if self.force {
            plan.write()?;
        }
        if !self.json {
            println!();
            println!("{}", if self.force { "Listo.".into() } else { format!("No se escribió nada. Para hacerlo: {}", plan.command) });
        }
        Ok(())
    }
}

/// Asks who is at the terminal. A script has nobody to ask, and goes on.
fn agrees() -> std::io::Result<bool> {
    use std::io::{IsTerminal, Write, stdin, stdout};
    if !stdin().is_terminal() || !stdout().is_terminal() {
        return Ok(true);
    }
    print!("\n¿Seguir? Escribe sí: ");
    stdout().flush()?;
    let mut said = String::new();
    stdin().read_line(&mut said)?;
    Ok(["si", "sí", "s"].contains(&said.trim().to_lowercase().as_str()))
}

impl Db {
    /// Runs one of them.
    pub async fn run(self, db: &crate::Db, modules: &[Migrations]) -> Outcome {
        match self {
            Self::Migrate { plan, json, id, force } => {
                let p = db::plan(db, modules).await?;
                still(&p, id.as_deref())?;
                // To run it and have its JSON, say which plan it is...
                if plan || json && id.is_none() {
                    return show(&p, json);
                }
                let deletes = p.risks.iter().any(|r| r.harm == db::Harm::Loses);
                if deletes && !json {
                    show(&p, false)?;
                    if !force && !agrees()? {
                        return Err("No se corrió nada.".into());
                    }
                }
                let n = db::migrate(db, modules).await?;
                if json {
                    return show(&p, true);
                }
                match n {
                    1 => println!("Corrió una migración."),
                    n => println!("Corrieron {n} migraciones."),
                }
                for s in p.places.iter().flat_map(|p| &p.next).filter(|s| s.of > 1) {
                    println!("{} junta {}.", s.name, s.of);
                }
                for slow in db::review(db).await? {
                    println!("Aviso: {slow}");
                }
            }
            Self::Status { json } => {
                let all = db::places(db, modules).await?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&all)?);
                } else {
                    all.iter().for_each(|p| print!("{p}"));
                }
            }
            Self::Optimize { what: Some(what), .. } => what.run(db, modules).await?,
            Self::Optimize { what: None, json } => {
                let all = db::advice(db, modules).await?;
                if json {
                    println!("{}", serde_json::to_string_pretty(&all)?);
                } else if all.is_empty() {
                    println!("No encontré nada que convenga optimizar.");
                } else {
                    for a in &all {
                        println!("{}\n  Ganas     {}\n  Con       {}\n", a.what, a.gain, a.how);
                    }
                    println!("No cambió nada. Son opciones: el proyecto funciona igual sin ellas.");
                }
            }
        }
        Ok(())
    }
}

impl Optimize {
    async fn run(self, db: &crate::Db, modules: &[Migrations]) -> Outcome {
        match self {
            Self::Genesis { until, how } => {
                // A project in SQLite that is also tried in PostgreSQL needs both...
                let also = match env_opt::<String>("STROMA_PRUEBAS_PG")? {
                    Some(url) if db.dialect() == db::Dialect::Sqlite => Some(crate::Db::open(&url).await?),
                    _ => None,
                };
                how.end(&db::genesis(db, also.as_ref(), modules, how.module.as_deref(), until.as_deref()).await?)?;
            }
            Self::Group { name, migrations, how } => how.end(&db::group(db, modules, how.module.as_deref(), &name, &migrations).await?)?,
            Self::Ungroup { name, how } => how.end(&db::ungroup(modules, how.module.as_deref(), &name)?)?,
            Self::Files { how } => how.end(&db::to_files(modules, how.module.as_deref(), &std::env::current_dir()?)?)?,
        }
        Ok(())
    }
}

/// The account commands.
#[derive(Debug, Clone, Subcommand)]
pub enum Users {
    /// Crea una cuenta con una contraseña temporal
    Create {
        /// Su correo
        email: String,
        /// Su nombre
        name: String,
        /// Lo que puede hacer, según tus reglas
        #[arg(long)]
        role: String,
    },
    /// Lista las cuentas
    List,
    /// Escribe una liga para que alguien elija otra contraseña. Sirve una vez, durante un día
    Link {
        /// Su correo
        email: String,
        /// Dónde montaste las pantallas de las cuentas
        #[arg(long, default_value = "/acceso")]
        at: String,
    },
}

impl Users {
    /// Runs one of them.
    pub async fn run(self, accounts: &Accounts) -> Outcome {
        match self {
            Self::Create { email, name, role } => {
                if accounts.rules().abilities(&role).is_empty() {
                    let roles: Vec<&str> = accounts.rules().roles().collect();
                    return Err(format!("El papel `{role}` no existe en tus reglas. Los que hay: {}.", roles.join(", ")).into());
                }
                let password = &crate::auth::secret()[..20];
                let u = accounts.create(&email, &name, &role, password, true).await?;
                println!("Cuenta {}: {}\nContraseña temporal: {password}\nLa cambia al entrar.", u.id, u.email);
            }
            Self::Link { email, at } => {
                let u = accounts.find(&email).await?.ok_or("No hay una cuenta activa con ese correo.")?;
                let key = accounts.password_key(u.id, 24 * 3600).await?;
                println!("{}", crate::auth::Screens::new(accounts, "").at(&at).reset_link(&key));
                eprintln!("Mándasela solo a {}: quien la abra entra a su cuenta. Las ligas anteriores ya no sirven.", u.name);
            }
            Self::List => {
                for (u, active) in accounts.users().await? {
                    println!("{}  {}  {}  {}{}", u.id, u.email, u.name, u.role, if active { "" } else { "  apagada" });
                }
            }
        }
        Ok(())
    }
}

/// The commands of the place where the files are.
#[derive(Debug, Clone, Subcommand)]
pub enum Files {
    /// Escribe, lee y borra un archivo pequeño, para saber si el lugar y sus llaves funcionan
    Check,
}

impl Files {
    /// Runs one of them.
    pub async fn run(self, files: &crate::files::Files) -> Outcome {
        match self {
            Self::Check => {
                files.check().await?;
                println!("Funciona: escribí, leí y borré un archivo de prueba.");
            }
        }
        Ok(())
    }
}

/// The commands of the backups. What makes the copy is the program of your database, and these encrypt it, keep it and give it back:
/// `{ pg_dump -Fc tienda && printf stroma:completo; } | tienda backups save`.
#[cfg(feature = "backup")]
#[derive(Debug, Clone, Subcommand)]
pub enum Backups {
    /// Escribe una llave nueva. No la guarda en ningún lado
    Key,
    /// Cifra lo que le llega y lo guarda. Lo que le llega termina con `stroma:completo`, para saber que no se cortó
    Save {
        /// Algo que lo distinga, como `antes-de-a1b2c3`
        label: Option<String>,
    },
    /// Los que hay, el último arriba
    List,
    /// Escribe uno ya abierto, para restaurarlo
    Open {
        /// Como sale en la lista. Sin nombre, el último
        name: Option<String>,
    },
}

#[cfg(feature = "backup")]
impl Backups {
    /// Runs one of them. `open` runs only if it is needed, so that `key` works before there is one.
    pub async fn run<E: Into<Box<dyn std::error::Error + Send + Sync>>>(self, open: impl FnOnce() -> Result<crate::backup::Backups, E>) -> Outcome {
        match self {
            Self::Key => {
                let (secret, public) = crate::backup::Key::create();
                println!("{}", secret.expose());
                eprintln!("Guárdala también fuera del servidor: sin ella no se abre ningún respaldo.\nSu parte pública, que cifra y no abre: {public}");
            }
            Self::Save { label } => {
                let b = open().map_err(Into::into)?;
                let s = b.save(label.as_deref().unwrap_or(""), std::io::stdin()).await?;
                println!("Respaldo: {} ({} KB cifrados)", s.name, s.bytes.div_ceil(1024));
                if !s.opened {
                    eprintln!("Esta llave cifra y no abre, así que no comprobé que se pueda abrir.");
                }
            }
            Self::List => open().map_err(Into::into)?.list().await?.iter().rev().for_each(|n| println!("{n}")),
            Self::Open { name } => {
                let b = open().map_err(Into::into)?;
                let name = match name {
                    Some(n) => n,
                    None => b.list().await?.pop().ok_or("Todavía no hay respaldos.")?,
                };
                b.open(&name, std::io::stdout()).await?;
            }
        }
        Ok(())
    }
}

/// The queue commands.
#[derive(Debug, Clone, Subcommand)]
pub enum Queue {
    /// Cuenta los trabajos que esperan, corren y fallaron
    Status,
    /// Vuelve a intentar los trabajos que fallaron
    Retry,
}

impl Queue {
    /// Runs one of them.
    pub async fn run(self, queue: &crate::queue::Queue) -> Outcome {
        match self {
            Self::Status => {
                let n = queue.counts().await?;
                println!("Esperan {}, corren {}, fallaron {}.", n.waiting, n.running, n.failed);
            }
            Self::Retry => println!("Vuelven a la cola: {}.", queue.retry_failed().await?),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_ajustes_dicen_que_falta() {
        assert_eq!(env::<u16>("STROMA_NO_EXISTE"), Err(SettingError::Missing("STROMA_NO_EXISTE")));
        assert_eq!(env_or("STROMA_NO_EXISTE", 7), Ok(7));
        assert_eq!(env_opt::<u16>("STROMA_NO_EXISTE"), Ok(None));
        assert!(env_opt::<u16>("PATH").is_err() && env_opt::<String>("PATH").unwrap().is_some());
        assert!(matches!(env::<u16>("PATH"), Err(SettingError::Wrong(..))));
        assert!(matches!(env_one_of("PATH", [("uno", 1), ("dos", 2)]), Err(SettingError::Wrong("PATH", e)) if e == "elige uno o dos"));
        assert!(env_one_of("STROMA_NO_EXISTE", [("uno", 1)]).is_err());
        assert_eq!(env_one_of("STROMA_NO_EXISTE", [("uno", 1), ("", 0)]), Ok(0));
        assert!(matches!(env_one_of("PATH", [("uno", 1), ("", 0)]), Err(SettingError::Wrong(_, e)) if e == "elige uno, o déjala vacía"));
        assert_eq!(env_one_of("PATH", [(&std::env::var("PATH").unwrap(), 7)]), Ok(7));
        assert_eq!(format!("{:?}", Secret::new("clave")), "•••");
    }
}
