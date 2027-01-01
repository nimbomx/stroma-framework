//! `stroma build` and `stroma publish`: what the panel does to publish, from a terminal, an agent or a CI. There is no Docker in any of them.

use std::io::IsTerminal;
use std::path::{Path, PathBuf};

use clap::{Args, ValueEnum};
use serde_json::Value;

use super::local::{Failed, Project};
use super::remote::{self, Server, has_var};
use super::{FIXED, size, zig};
use crate::{project, style};

/// The processor of the server.
#[derive(Debug, Clone, Copy, PartialEq, ValueEnum)]
pub enum Target {
    /// Intel o AMD: la mayoría de los servidores
    LinuxX64,
    /// ARM: Ampere, Graviton o Raspberry Pi
    LinuxArm64,
}

impl Target {
    fn triple(self) -> &'static str {
        match self {
            Self::LinuxX64 => "x86_64-unknown-linux-gnu",
            Self::LinuxArm64 => "aarch64-unknown-linux-gnu",
        }
    }
}

#[derive(Args)]
pub struct Build {
    /// El procesador del servidor
    #[arg(long, value_enum, default_value = "linux-x64")]
    target: Target,
    /// La versión más vieja de glibc donde tiene que correr. 2.28 es la de Debian 10
    #[arg(long, default_value = "2.28", value_parser = glibc)]
    glibc: String,
    /// Baja zig sin preguntar, si falta
    #[arg(long)]
    yes: bool,
}

#[derive(Args)]
pub struct Publish {
    /// El servidor, como `root@203.0.113.7`. Sin esto, el de la última vez
    server: Option<String>,
    /// La dirección pública, como https://tienda.example
    #[arg(long)]
    origin: Option<String>,
    /// El puerto del programa dentro del servidor. Sin esto, 8080
    #[arg(long)]
    port: Option<u16>,
    /// El puerto de SSH. Sin esto, 22
    #[arg(long, value_name = "PORT")]
    ssh_port: Option<u16>,
    /// Crea una base de PostgreSQL en el servidor, si todavía no tiene BASE_URL
    #[arg(long)]
    database: bool,
    /// Manda las variables de este archivo, escrito como un .env
    #[arg(long, value_name = "ARCHIVO")]
    vars: Option<PathBuf>,
    /// Publica un paquete que ya hizo `stroma build`. No compila ni corre las pruebas
    #[arg(long, value_name = "ARCHIVO")]
    package: Option<PathBuf>,
    /// Dice qué hay en el servidor, y no publica
    #[arg(long, conflicts_with_all = ["database", "vars", "package", "back"])]
    status: bool,
    /// Vuelve a una versión que sigue en el servidor. Sin decir cuál, a la anterior
    #[arg(long, value_name = "VERSION", num_args = 0..=1, default_missing_value = "", conflicts_with_all = ["database", "vars", "package"])]
    back: Option<String>,
    /// Baja zig sin preguntar, si falta
    #[arg(long)]
    yes: bool,
}

fn glibc(said: &str) -> Result<String, String> {
    let good = said.split_once('.').is_some_and(|(a, b)| a == "2" && b.parse::<u8>().is_ok());
    if good { Ok(said.into()) } else { Err("se escribe como 2.28".into()) }
}

fn now<T>(work: impl Future<Output = Result<T, Failed>>) -> Result<T, Failed> {
    tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?.block_on(work)
}

/// One line for each step, so that a log of a CI says where it is.
fn step(what: &str) {
    eprintln!("{what}…");
}

async fn compiler(target: &str, yes: bool) -> Result<(), Failed> {
    if zig::ready(target).await {
        return Ok(());
    }
    if !yes {
        let person = std::io::stdin().is_terminal() && std::io::stderr().is_terminal();
        let all = [("sí", "Ocupa unos 400 MB, en ~/.cache/stroma"), ("no", "No compila nada")];
        if !person || style::choose("Falta zig, que compila para Linux. ¿Lo bajo?", &all).map_err(|e| e.to_string())? != Some(0) {
            return Err("No compilé nada: falta zig. Con --yes se baja sin preguntar.".into());
        }
    }
    step("Bajar zig");
    zig::install(target).await
}

/// The package for a server. What the compiler says is seen as it happens.
async fn package(p: &Project, target: &str, yes: bool) -> Result<PathBuf, Failed> {
    compiler(target, yes).await?;
    step(&format!("Compilar para {target}"));
    let program = project::compile(&p.dir, &p.name, &["zigbuild", "--release", "--target", target], Some(zig::path()))?;
    p.package(&program).await
}

/// `stroma build`.
pub fn build(here: &Path, b: &Build) -> Result<String, Failed> {
    let p = Project::open(here)?;
    let name = b.target.to_possible_value().map(|v| v.get_name().to_string()).unwrap_or_default();
    let made = now(package(&p, &format!("{}.{}", b.target.triple(), b.glibc), b.yes))?;
    let to = p.dir.join("target").join(format!("{}-{name}.tar.gz", p.name));
    std::fs::create_dir_all(p.dir.join("target")).and_then(|()| std::fs::rename(&made, &to)).map_err(|e| format!("No pude dejar el paquete: {e}"))?;
    Ok(format!(
        "Listo: target/{}-{name}.tar.gz, {}. Corre en Linux con glibc {} o más nueva.\n\nAdentro, `app` es tu programa. Para ponerlo en un servidor:\n\n  stroma publish root@203.0.113.7 --origin https://tienda.example --package target/{}-{name}.tar.gz",
        p.name,
        size(&to),
        b.glibc,
        p.name
    ))
}

/// The server of this time: what was said, over what was saved.
fn server(p: &Project, a: &Publish) -> Result<Server, Failed> {
    let was = Server::load(p);
    let missing = |what: &str| format!("Falta {what}. La primera vez: stroma publish root@203.0.113.7 --origin https://tienda.example");
    // Another server has its own address and ports...
    let was = was.filter(|w| a.server.as_ref().is_none_or(|s| *s == w.place));
    let s = Server {
        place: a.server.clone().or(was.as_ref().map(|w| w.place.clone())).ok_or_else(|| missing("el servidor"))?,
        origin: a.origin.clone().or(was.as_ref().map(|w| w.origin.clone())).ok_or_else(|| missing("--origin"))?,
        port: a.port.or(was.as_ref().map(|w| w.port)).unwrap_or(8080),
        ssh: a.ssh_port.or(was.as_ref().map(|w| w.ssh)).unwrap_or(22),
        ram: was.is_some_and(|w| w.ram),
    };
    s.save(p)?;
    Ok(s)
}

/// The variables of a file like `.env`. The two that come from the server are not there.
fn variables(text: &str) -> Vec<(String, String)> {
    text.lines()
        .map(|l| l.trim().strip_prefix("export ").unwrap_or(l.trim()))
        .filter(|l| !l.starts_with('#'))
        .filter_map(|l| l.split_once('='))
        .map(|(k, v)| (k.trim().to_string(), v.trim()))
        .map(|(k, v)| {
            let bare = ['"', '\''].iter().find_map(|q| v.strip_prefix(*q)?.strip_suffix(*q)).unwrap_or(v);
            (k, bare.to_string())
        })
        .filter(|(k, v)| !v.is_empty() && !FIXED.contains(&k.as_str()))
        .collect()
}

/// What there is on the server, for a person or an agent.
fn told(s: &Server, seen: &Value) -> String {
    let text = |k: &str| seen[k].as_str().unwrap_or("").to_string();
    let list = |k: &str| seen[k].as_array().into_iter().flatten().filter_map(Value::as_str).collect::<Vec<_>>().join(", ");
    let on = if seen["on"] == true { "encendido" } else { "apagado" };
    let mut out = format!("{} en {}: {on}.\nVariables: {}\n", s.origin, s.place, if list("vars").is_empty() { "ninguna".into() } else { list("vars") });
    if !list("lost").is_empty() {
        out += &format!("Se perdieron al reiniciar: {}\n", list("lost"));
    }
    for r in seen["releases"].as_array().into_iter().flatten() {
        let mark = if r["id"] == text("current").as_str() { "*" } else { " " };
        out += &format!("\n{mark} {}  {}", r["id"].as_str().unwrap_or(""), r["about"].as_str().unwrap_or(""));
    }
    out
}

/// The release before the current one. They come from the newest to the oldest.
fn previous(seen: &Value) -> Option<String> {
    let ids: Vec<&str> = seen["releases"].as_array()?.iter().filter_map(|r| r["id"].as_str()).collect();
    let i = ids.iter().position(|i| Some(*i) == seen["current"].as_str())?;
    ids.get(i + 1).map(ToString::to_string)
}

/// `stroma publish`.
pub fn publish(here: &Path, a: &Publish) -> Result<String, Failed> {
    let p = &Project::open(here)?;
    let s = server(p, a)?;
    now(async {
        step(&format!("Revisar {}", s.place));
        let seen = s.look(p).await?;
        if a.status {
            return Ok(told(&s, &seen));
        }
        if let Some(said) = &a.back {
            let to = if said.is_empty() { previous(&seen).ok_or("No hay una versión anterior en el servidor.")? } else { said.clone() };
            step(&format!("Volver a {to}"));
            s.activate(p, &to, false).await?;
            return Ok(format!("Listo: {} volvió a {to}. Las tablas se quedan como están.", s.origin));
        }
        let target = remote::target(&seen)?;
        let vars = match &a.vars {
            Some(f) => variables(&std::fs::read_to_string(f).map_err(|e| format!("No pude leer {}: {e}", f.display()))?),
            None => vec![],
        };
        if !has_var(&seen, "BASE_URL") && !a.database && !vars.iter().any(|(k, _)| k == "BASE_URL") {
            return Err("El servidor no tiene base. Agrega --database para crearla ahí, o pon BASE_URL en el archivo de --vars.".into());
        }
        let made = if let Some(f) = &a.package {
            f.clone()
        } else {
            step("Correr las pruebas");
            eprintln!("  {}", p.test().await?);
            package(p, &target, a.yes).await?
        };
        if a.database && !has_var(&seen, "BASE_URL") {
            step("Crear la base");
            s.ask(p, "database", &[s.mode()], b"").await?;
        }
        step(&format!("Subir {}", size(&made)));
        let id = remote::upload(&s, p, &made).await?;
        step("Crear tablas y cambiar de versión");
        s.send_vars(p, vars).await?;
        s.activate(p, &id, true).await?;
        Ok(format!("Listo: {} corre la versión {id}.\n\nPara volver a la anterior: stroma publish --back", s.origin))
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn las_variables_de_un_archivo() {
        let v = variables("# nota\nBASE_URL=\"postgres://a:b=c@x/y\"\n\nexport CLAVE='a b'\nVACIA=\nORIGEN=http://localhost\nESCUCHA=0.0.0.0:1\n");
        assert_eq!(v, [("BASE_URL".into(), "postgres://a:b=c@x/y".into()), ("CLAVE".into(), "a b".into())]);
    }

    #[test]
    fn la_version_anterior_es_la_que_sigue_a_la_puesta() {
        let seen = json!({ "current": "2", "releases": [{ "id": "3" }, { "id": "2" }, { "id": "1" }] });
        assert_eq!(previous(&seen).as_deref(), Some("1"));
        assert_eq!(previous(&json!({ "current": "1", "releases": [{ "id": "1" }] })), None);
    }

    #[test]
    fn glibc_se_escribe_bien() {
        assert!(glibc("2.28").is_ok() && glibc("2").is_err() && glibc("3.1").is_err() && glibc("2.x").is_err());
    }
}
