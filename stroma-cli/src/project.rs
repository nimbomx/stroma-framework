//! The commands of a project, run from `stroma`: `stroma db migrate` builds the program of this folder and gives it `db migrate`.
//!
//! What the program reads, writes and answers is its own: on Unix it takes the place of this process.

use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::style;

/// The package that uses Stroma in this folder or in the closest one above, with its `Cargo.toml`.
pub fn near(from: &Path) -> Option<PathBuf> {
    from.ancestors().find(|d| std::fs::read_to_string(d.join("Cargo.toml")).is_ok_and(|t| uses_stroma(&t))).map(Path::to_path_buf)
}

/// Like `near`. A repository with several packages may also say which one it means, in `[workspace.metadata.stroma]`.
pub fn root(from: &Path) -> Option<PathBuf> {
    from.ancestors().find_map(|d| {
        let text = std::fs::read_to_string(d.join("Cargo.toml")).ok()?;
        if uses_stroma(&text) {
            return Some(d.to_path_buf());
        }
        let said = text.split_once("[workspace.metadata.stroma]")?.1.lines().find_map(|l| l.trim().strip_prefix("project"))?;
        Some(d.join(said.trim_matches(|c: char| c.is_whitespace() || c == '=' || c == '"')))
    })
}

fn uses_stroma(manifest: &str) -> bool {
    let named = |l: &str| l.strip_prefix("stroma").is_some_and(|r| r.starts_with('.') || r.trim_start().starts_with('='));
    let mut table = "";
    manifest.contains("[package]")
        && manifest.lines().map(str::trim).any(|l| {
            if l.starts_with('[') {
                table = l;
            }
            l == "[dependencies.stroma]" || (table == "[dependencies]" && named(l))
        })
}

/// What `cargo` knows about the package.
struct Programs {
    names: Vec<String>,
    /// Its `default-run`, or the one with the name of the package.
    main: Option<String>,
    built: PathBuf,
}

impl Programs {
    fn of(root: &Path) -> Result<Self, String> {
        let out = cargo(root).args(["metadata", "--no-deps", "--format-version", "1"]).stderr(Stdio::inherit()).output().map_err(no_cargo)?;
        let all: Value = serde_json::from_slice(&out.stdout).map_err(|_| "Cargo no entiende el Cargo.toml de este proyecto.")?;
        let own = root.join("Cargo.toml").canonicalize().map_err(|e| e.to_string())?;
        let is_own = |p: &&Value| p["manifest_path"].as_str().is_some_and(|m| Path::new(m).canonicalize().is_ok_and(|m| m == own));
        let p = all["packages"].as_array().into_iter().flatten().find(is_own).ok_or("Cargo no encontró el paquete de este proyecto.")?;
        let is_bin = |t: &&Value| t["kind"][0] == "bin" && t["required-features"].as_array().is_none_or(Vec::is_empty);
        let names: Vec<String> = p["targets"].as_array().into_iter().flatten().filter(is_bin).filter_map(|t| t["name"].as_str().map(Into::into)).collect();
        let main = p["default_run"].as_str().or(p["name"].as_str().filter(|n| names.iter().any(|x| x == n))).map(Into::into);
        let main = if names.len() == 1 { names.first().cloned() } else { main };
        Ok(Self { names, main, built: Path::new(all["target_directory"].as_str().unwrap_or("target")).join("debug") })
    }

    /// The program, and whether the first word was its name. With several, the first word may say which.
    fn pick(&self, first: Option<&OsStr>) -> Result<(&str, bool), String> {
        if self.names.len() > 1
            && let Some(n) = self.names.iter().find(|n| first == Some(OsStr::new(n)))
        {
            return Ok((n, true));
        }
        match &self.main {
            Some(m) => Ok((m, false)),
            None if self.names.is_empty() => Err("Este proyecto no tiene un programa: falta src/main.rs.".into()),
            None => Err(format!("Este proyecto tiene varios programas. Di cuál primero, como `stroma {0}`:\n\n  {1}", self.names[0], self.names.join("\n  "))),
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.built.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
    }
}

fn cargo(root: &Path) -> Command {
    let mut c = Command::new("cargo");
    c.current_dir(root);
    c
}

#[allow(clippy::needless_pass_by_value)]
fn no_cargo(e: std::io::Error) -> String {
    format!("No pude correr cargo, que compila tu proyecto: {e}. Viene con Rust: https://rustup.rs")
}

/// Builds one program and says where it is. What `cargo` says goes to stderr, without its lines for when all went well.
pub fn build(root: &Path, name: &str) -> Result<PathBuf, String> {
    compile(root, name, &["build"], None)
}

/// The same, with another way to build and another `PATH`.
pub fn compile(root: &Path, name: &str, how: &[&str], path: Option<OsString>) -> Result<PathBuf, String> {
    let mut c = cargo(root);
    if let Some(p) = path {
        c.env("PATH", p);
    }
    c.args(how).args(["--bin", name, "--message-format", "json-render-diagnostics"]).stdout(Stdio::piped()).stderr(Stdio::piped());
    if style::err() && std::env::var_os("CARGO_TERM_COLOR").is_none() {
        c.env("CARGO_TERM_COLOR", "always");
    }
    let mut child = c.spawn().map_err(no_cargo)?;
    let said = child.stderr.take().map(|e| {
        std::thread::spawn(move || {
            let (live, mut steps) = (style::err(), 0);
            for l in BufReader::new(e).split(b'\n').map_while(Result::ok) {
                let l = String::from_utf8_lossy(&l);
                let plain = console::strip_ansi_codes(&l);
                let (what, rest) = plain.trim_start().split_once(' ').unwrap_or_default();
                match what {
                    "Finished" => {}
                    // A person sees one line that changes, and a log gets them all...
                    "Updating" | "Locking" | "Adding" | "Downloading" | "Downloaded" | "Compiling" if live => {
                        steps += 1;
                        eprint!("\r\x1b[2K{}", style::working(&format!("{steps}  {}", rest.split(" (").next().unwrap_or(rest))));
                    }
                    _ => eprintln!("{}{l}", if live { "\r\x1b[2K" } else { "" }),
                }
            }
            if steps > 0 {
                eprint!("\r\x1b[2K");
            }
        })
    });
    let mut found = None;
    for l in child.stdout.take().into_iter().flat_map(|o| BufReader::new(o).lines()).map_while(Result::ok) {
        if let Ok(v) = serde_json::from_str::<Value>(&l)
            && v["target"]["name"] == name
            && let Some(e) = v["executable"].as_str()
        {
            found = Some(PathBuf::from(e));
        }
    }
    let end = child.wait().map_err(|e| e.to_string())?;
    if let Some(t) = said {
        let _ = t.join();
    }
    found.filter(|_| end.success()).ok_or_else(|| "El proyecto no compila: arriba está el motivo.".into())
}

/// The program of a project, built. `bin` says which one, if there are several.
pub fn program(root: &Path, bin: Option<&str>) -> Result<PathBuf, String> {
    let all = Programs::of(root)?;
    build(root, all.pick(bin.map(OsStr::new))?.0)
}

/// Runs a command of the project where `from` is, from the folder of the project, where its `.env` and its files are.
pub fn run(from: &Path, args: &[OsString]) -> Result<ExitCode, String> {
    let Some(root) = root(from) else {
        let what = args.first().map(|a| a.to_string_lossy()).unwrap_or_default();
        return Err(format!(
            "No conozco `{what}`, y aquí no hay un proyecto de Stroma. Si es un comando de tu proyecto, entra a su carpeta. Los demás están en `stroma --help`."
        ));
    };
    let all = Programs::of(&root)?;
    let (name, named) = all.pick(args.first().map(OsString::as_os_str))?;
    if !all.path(name).exists() {
        eprintln!("Compilo tu proyecto. La primera vez tarda unos minutos.");
    }
    let exe = build(&root, name)?;
    become_it(Command::new(exe).args(&args[usize::from(named)..]).current_dir(&root))
}

/// Runs `cargo` in the project: its tests or its review.
pub fn tool(from: &Path, what: &[&str], args: &[OsString]) -> Result<ExitCode, String> {
    let root = root(from).ok_or("Aquí no hay un proyecto de Stroma. Entra a su carpeta.")?;
    become_it(cargo(&root).args(what).args(args))
}

/// Ends as the program ends. On Unix it is the same process, so signals also reach it.
fn become_it(c: &mut Command) -> Result<ExitCode, String> {
    let name = c.get_program().to_string_lossy().into_owned();
    let failed = |e: std::io::Error| format!("No pude correr {name}: {e}");
    #[cfg(unix)]
    return Err(failed(std::os::unix::process::CommandExt::exec(c)));
    #[cfg(not(unix))]
    c.status().map(|s| ExitCode::from(u8::try_from(s.code().unwrap_or(1)).unwrap_or(1))).map_err(failed)
}

/// The commands of the project of this folder, for `stroma --help`. It does not build: it asks the program that is already there.
pub fn help(from: &Path, ours: &[String]) -> String {
    let Some(root) = root(from) else {
        return "Dentro de un proyecto, `stroma` corre también sus comandos, como `stroma serve`.".into();
    };
    let Ok(all) = Programs::of(&root) else { return String::new() };
    let Ok((name, _)) = all.pick(None) else {
        return style::section("Los programas de este proyecto:", &all.names.iter().map(|n| format!("  {n}")).collect::<Vec<_>>());
    };
    let exe = all.path(name);
    let Some(text) = ask(&exe, &root) else {
        return "Los comandos de este proyecto saldrán aquí cuando lo compiles, por ejemplo con `stroma routes`.".into();
    };
    let mut lines = commands(&text, ours);
    let when = |p: &Path| p.metadata().and_then(|m| m.modified()).ok();
    if when(&root.join("src/main.rs")) > when(&exe) {
        lines.push("\nCambiaste src/main.rs después de compilar: corre uno para ver aquí los nuevos.".into());
    }
    style::section("Los comandos de este proyecto:", &lines)
}

/// What the program says with `--help`. One that does not understand it, and stays there, is stopped.
fn ask(exe: &Path, root: &Path) -> Option<String> {
    let mut child = Command::new(exe).arg("--help").current_dir(root).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let start = Instant::now();
    while child.try_wait().ok()?.is_none() {
        if start.elapsed() > Duration::from_secs(3) {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    std::io::read_to_string(child.stdout.take()?).ok()
}

/// The list of commands in a help text. One with the name of ours says how to reach it.
fn commands(help: &str, ours: &[String]) -> Vec<String> {
    let list = help.lines().skip_while(|l| *l != "Commands:").skip(1).take_while(|l| !l.trim().is_empty());
    list.filter(|l| !l.starts_with("  help "))
        .map(|l| match l.split_whitespace().next() {
            Some(n) if l.starts_with("  ") && !l.starts_with("   ") && ours.iter().any(|o| o == n) => format!("{l} (con `stroma -- {n}`)"),
            _ => l.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encuentra_el_proyecto_desde_adentro() {
        let t = std::env::temp_dir().join(format!("stroma-proyecto-{}", std::process::id()));
        let put = |f: &str, text: &str| crate::generate::write(&t.join(f), text).unwrap();
        put("tienda/Cargo.toml", "[package]\nname = \"tienda\"\n[dependencies]\nstroma = { git = \"x\" }\n");
        put("tienda/src/main.rs", "");
        put("otro/Cargo.toml", "[package]\nname = \"otro\"\n[dependencies]\nstroma-macros = \"1\"\n[dev-dependencies]\nstroma = \"1\"\n");
        put("varios/Cargo.toml", "[workspace]\nmembers = []\n\n[workspace.metadata.stroma]\nproject = \"uno\"\n");
        put("varios/uno/Cargo.toml", "[package]\n[dependencies]\nstroma.workspace = true\n");
        assert_eq!(root(&t.join("tienda/src")), Some(t.join("tienda")));
        assert_eq!(root(&t.join("otro")), None);
        assert_eq!((root(&t.join("varios")), near(&t.join("varios"))), (Some(t.join("varios/uno")), None));
        std::fs::remove_dir_all(t).unwrap();
    }

    #[test]
    fn elige_el_programa() {
        let p = |names: &[&str], main: Option<&str>| Programs {
            names: names.iter().map(ToString::to_string).collect(),
            main: main.map(Into::into),
            built: PathBuf::new(),
        };
        assert_eq!(p(&["tienda"], Some("tienda")).pick(Some(OsStr::new("tienda"))), Ok(("tienda", false)));
        assert_eq!(p(&["a", "b"], Some("a")).pick(Some(OsStr::new("b"))), Ok(("b", true)));
        assert_eq!(p(&["a", "b"], Some("a")).pick(Some(OsStr::new("serve"))), Ok(("a", false)));
        assert!(p(&["a", "b"], None).pick(None).unwrap_err().contains("  a\n  b"));
    }

    #[test]
    fn la_ayuda_trae_los_comandos_del_proyecto() {
        let help =
            "Mi tienda\n\nUsage: tienda <COMMAND>\n\nCommands:\n  serve  Atiende la web\n  speed  Mide algo\n  help   Print this message\n\nOptions:\n  -h\n";
        assert_eq!(commands(help, &["speed".into()]), ["  serve  Atiende la web", "  speed  Mide algo (con `stroma -- speed`)"]);
    }
}
