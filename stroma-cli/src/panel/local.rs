//! The project on this computer: its settings, its database, and the commands that a person would type.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};
use tokio::process::Command;

pub type Failed = String;

/// The project of the folder where the panel started.
pub struct Project {
    pub dir: PathBuf,
    pub name: String,
}

/// Where the project keeps its data.
#[derive(Debug, PartialEq)]
pub enum Base {
    /// Nobody chose one yet, or it is the one of the example.
    None,
    /// A SQLite file.
    File,
    /// A PostgreSQL. `ours` is the one that this panel created.
    Server { host: String, port: u16, ours: bool },
}

/// Runs a command and returns what it wrote. A failure brings the end of what it said.
pub async fn run(c: &mut Command) -> Result<String, Failed> {
    let shown = c.as_std().get_program().to_string_lossy().into_owned();
    let o = c.stdin(Stdio::null()).kill_on_drop(true).output().await.map_err(|e| format!("No pude correr {shown}: {e}"))?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).into_owned())
    } else {
        Err(tail(&format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))))
    }
}

/// The last lines, which are the ones that say what happened.
pub fn tail(s: &str) -> String {
    let all: Vec<&str> = s.lines().map(str::trim_end).filter(|l| !l.is_empty()).collect();
    all[all.len().saturating_sub(40)..].join("\n")
}

/// Whether a program can be run from here.
pub async fn has(program: &str) -> bool {
    Command::new("sh").args(["-c", "command -v \"$1\"", "sh", program]).stdout(Stdio::null()).status().await.is_ok_and(|s| s.success())
}

/// `text` with `key` set to `value`, in its place when it was already there.
fn with_setting(text: &str, key: &str, value: &str) -> String {
    let line = format!("{key}={value}");
    let mut found = false;
    let mut out: Vec<String> = text
        .lines()
        .map(|l| {
            if !found && l.trim_start().starts_with(&format!("{key}=")) {
                found = true;
                line.clone()
            } else {
                l.into()
            }
        })
        .collect();
    if !found {
        out.push(line);
    }
    out.join("\n") + "\n"
}

/// Reads an address without ever showing its password.
fn base(url: &str, own_port: Option<u16>) -> Base {
    if url.is_empty() || url.contains("://usuario:clave@") {
        return Base::None;
    }
    if url.starts_with("sqlite:") {
        return Base::File;
    }
    let rest = url.split_once("://").map_or(url, |u| u.1);
    let place = rest.split(['/', '?']).next().unwrap_or("");
    let place = place.rsplit_once('@').map_or(place, |p| p.1);
    let (host, port) = match place.rsplit_once(':') {
        Some((h, p)) if !p.ends_with(']') => (h, p.parse().unwrap_or(5432)),
        _ => (place, 5432),
    };
    let ours = own_port == Some(port) && matches!(host, "127.0.0.1" | "localhost");
    Base::Server { host: if host.is_empty() { "localhost".into() } else { host.trim_matches(['[', ']']).into() }, port, ours }
}

impl Project {
    /// Reads the folder, which must be a project of Stroma.
    pub fn open(dir: &Path) -> Result<Self, Failed> {
        let manifest = std::fs::read_to_string(dir.join("Cargo.toml")).unwrap_or_default();
        let name = manifest.lines().find_map(|l| l.strip_prefix("name = ")).map(|n| n.trim().trim_matches('"').to_string());
        let good = |n: &String| {
            manifest.contains("stroma")
                && dir.join("src/main.rs").exists()
                && n.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
        };
        let name = name.filter(good).ok_or("Aquí no hay un proyecto de Stroma. Entra a su carpeta.")?;
        Ok(Self { dir: dir.canonicalize().map_err(|e| e.to_string())?, name })
    }

    /// Where the panel keeps what is only of this computer. Git ignores it.
    pub fn own(&self) -> PathBuf {
        let own = self.dir.join(".stroma");
        if !own.exists() && std::fs::create_dir(&own).is_ok() {
            let _ = std::fs::write(own.join(".gitignore"), "*\n");
        }
        own
    }

    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut c = Command::new(program);
        c.current_dir(&self.dir);
        c
    }

    /// A setting, from the environment first, as the program does.
    pub fn setting(&self, key: &str) -> Option<String> {
        let file = || {
            let text = std::fs::read_to_string(self.dir.join(".env")).ok()?;
            text.lines().rev().find_map(|l| l.trim_start().strip_prefix(key)?.strip_prefix('=').map(|v| v.trim().trim_matches(['"', '\'']).to_string()))
        };
        std::env::var(key).ok().or_else(file).filter(|v| !v.is_empty())
    }

    fn set(&self, key: &str, value: &str) -> Result<(), Failed> {
        let path = self.dir.join(".env");
        let text = std::fs::read_to_string(&path).or_else(|_| std::fs::read_to_string(self.dir.join(".env.example"))).unwrap_or_default();
        std::fs::write(&path, with_setting(&text, key, value)).map_err(|e| format!("No pude escribir .env: {e}"))?;
        #[cfg(unix)]
        let _ = std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600));
        Ok(())
    }

    /// Where the program listens, as `127.0.0.1:8080`.
    pub fn listens(&self) -> String {
        self.setting("ESCUCHA").unwrap_or("127.0.0.1:8080".into()).replace("0.0.0.0", "127.0.0.1")
    }

    /// The address for a person.
    pub fn address(&self) -> String {
        self.setting("ORIGEN").unwrap_or_else(|| format!("http://{}", self.listens()))
    }

    pub fn base(&self) -> Base {
        let own = std::fs::read_to_string(self.own().join("puerto")).ok().and_then(|p| p.trim().parse().ok());
        base(&self.setting("BASE_URL").unwrap_or_default(), own)
    }

    /// Whether something answers there.
    pub async fn base_answers(&self) -> bool {
        match self.base() {
            Base::None => false,
            Base::File => true,
            Base::Server { host, port, .. } => answers(&host, port).await,
        }
    }

    fn data(&self) -> PathBuf {
        self.own().join("postgres")
    }

    /// Turns the database on. The first time it creates one inside the project, with a password that nobody has to know.
    pub async fn start_base(&self) -> Result<String, Failed> {
        if self.base_answers().await {
            return Ok("Ya estaba encendida".into());
        }
        let port = match self.base() {
            Base::Server { ours: false, host, port } => {
                return Err(format!("La base de .env está en {host}:{port} y no responde. No la creó este panel, así que no la puede encender."));
            }
            Base::Server { port, .. } => port,
            _ => 0,
        };
        let bin = postgres()
            .await
            .ok_or("Falta PostgreSQL en esta computadora. Instálalo con `brew install postgresql@17`, o baja Postgres.app, y vuelve a intentar.")?;
        let (data, new) = (self.data(), !self.data().join("PG_VERSION").exists());
        let port = if new { self.create_base(&bin, &data).await? } else { port };
        if let Err(e) = self.turn_on(&bin, &data, port, new).await {
            // What is left half made would never work: the next try starts again.
            if new {
                let _ = run(Command::new(bin.join("pg_ctl")).arg("-D").arg(&data).args(["-m", "immediate", "-w", "stop"])).await;
                let _ = std::fs::remove_dir_all(&data);
            }
            return Err(e);
        }
        Ok(if new { "Creada dentro del proyecto".into() } else { "Encendida".into() })
    }

    async fn turn_on(&self, bin: &Path, data: &Path, port: u16, new: bool) -> Result<(), Failed> {
        let options = format!("-p {port} -c listen_addresses=127.0.0.1 -c unix_socket_directories=");
        let log = self.own().join("postgres.log");
        // On macOS it doesn't start without a language...
        run(Command::new(bin.join("pg_ctl"))
            .env("LC_ALL", "C")
            .arg("-D")
            .arg(data)
            .arg("-l")
            .arg(&log)
            .args(["-w", "-t", "20", "-o", &options, "start"])
            .stdout(Stdio::null()))
        .await
        .map_err(|e| format!("No pude encender PostgreSQL.\n{e}\n{}", tail(&std::fs::read_to_string(&log).unwrap_or_default())))?;
        if !new {
            return Ok(());
        }
        let made = Command::new(bin.join("createdb"))
            .env("PGPASSFILE", self.own().join("clave"))
            .args(["-w", "-h", "127.0.0.1", "-p", &port.to_string(), "-U", &self.name, &self.name])
            .output()
            .await
            .map_err(|e| e.to_string())?;
        if made.status.success() { Ok(()) } else { Err(tail(&String::from_utf8_lossy(&made.stderr))) }
    }

    async fn create_base(&self, bin: &Path, data: &Path) -> Result<u16, Failed> {
        let port = std::net::TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| e.to_string())?.port();
        let password = super::secret()?;
        let file = self.own().join("clave-nueva");
        private(&file, &password)?;
        let made = run(Command::new(bin.join("initdb"))
            .arg("-D")
            .arg(data)
            .args(["-U", &self.name, "-A", "scram-sha-256", "-E", "UTF8", "--no-locale", "--pwfile"])
            .arg(&file))
        .await;
        let _ = std::fs::remove_file(&file);
        if let Err(e) = made {
            let _ = std::fs::remove_dir_all(data);
            return Err(e);
        }
        private(&self.own().join("clave"), &format!("127.0.0.1:{port}:*:{}:{password}\n", self.name))?;
        std::fs::write(self.own().join("puerto"), port.to_string()).map_err(|e| e.to_string())?;
        self.set("BASE_URL", &format!("postgres://{}:{password}@127.0.0.1:{port}/{}", self.name, self.name))?;
        Ok(port)
    }

    /// Turns off the database, only if this panel created it.
    pub async fn stop_base(&self) -> Result<(), Failed> {
        if !matches!(self.base(), Base::Server { ours: true, .. }) || !self.base_answers().await {
            return Ok(());
        }
        let bin = postgres().await.ok_or("Ya no encuentro PostgreSQL.")?;
        run(Command::new(bin.join("pg_ctl")).arg("-D").arg(self.data()).args(["-m", "fast", "-w", "stop"])).await.map(drop)
    }

    /// Compiles and says where the program is. `target` is another kind of machine.
    pub async fn build(&self, release: bool, target: Option<&str>) -> Result<PathBuf, Failed> {
        let mut c = self.command("cargo");
        c.arg(if target.is_some() { "zigbuild" } else { "build" }).args(["--bin", &self.name, "--message-format=json-render-diagnostics"]);
        if target.is_some() {
            c.env("PATH", super::zig::path());
        }
        if release {
            c.arg("--release");
        }
        if let Some(t) = target {
            c.args(["--target", t]);
        }
        let out = run(&mut c).await.map_err(|e| format!("El programa no compila.\n{e}"))?;
        let made = out.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).filter_map(|v| v["executable"].as_str().map(PathBuf::from)).next_back();
        made.ok_or_else(|| "La compilación no dejó un programa.".into())
    }

    /// What goes to a server, in one file: the program, its islands, and the migrations that were joined.
    pub async fn package(&self, program: &Path) -> Result<PathBuf, Failed> {
        let put = |e: std::io::Error| format!("No pude preparar el paquete: {e}");
        let (folder, file) = (self.own().join("paquete"), self.own().join("paquete.tar.gz"));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).map_err(put)?;
        std::fs::copy(program, folder.join("app")).map_err(put)?;
        let islands = self.dir.join("islas");
        if islands.join("package.json").exists() {
            let npm = |args: &[&str]| {
                let mut c = Command::new("npm");
                c.current_dir(&islands).args(args);
                c
            };
            if !islands.join("node_modules").exists() {
                run(&mut npm(&["ci"])).await.map_err(|e| format!("No se instaló lo que usan las islas.\n{e}"))?;
            }
            run(&mut npm(&["run", "build"])).await.map_err(|e| format!("Las islas no se construyen.\n{e}"))?;
            copy(&islands.join("dist"), &folder.join("islas")).map_err(put)?;
        }
        if self.dir.join("migraciones").is_dir() {
            copy(&self.dir.join("migraciones"), &folder.join("migraciones")).map_err(put)?;
        }
        // On a Mac, `tar` would add a file of its own next to each one...
        run(Command::new("tar").env("COPYFILE_DISABLE", "1").arg("-czf").arg(&file).arg("-C").arg(&folder).arg(".")).await?;
        let _ = std::fs::remove_dir_all(&folder);
        Ok(file)
    }

    /// Runs one of the commands of the project.
    pub async fn tell(&self, program: &Path, args: &[&str]) -> Result<String, Failed> {
        run(self.command(program).args(args)).await.map_err(|e| format!("Falló `{}`.\n{e}", args.join(" ")))
    }

    /// The program that answers the web, not started yet.
    pub fn serve(&self, program: &Path) -> Command {
        let mut c = self.command(program);
        c.arg("serve").env("STROMA_LOG", "json").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
        c
    }

    pub async fn test(&self) -> Result<String, Failed> {
        let out = run(self.command("cargo").arg("test")).await.map_err(|e| format!("Hay pruebas que fallan.\n{e}"))?;
        let count = |word: &str| -> u32 {
            out.lines()
                .filter(|l| l.starts_with("test result:"))
                .filter_map(|l| l.split([';', '.']).find_map(|p| p.trim().strip_suffix(word)?.trim().parse::<u32>().ok()))
                .sum()
        };
        Ok(match count("passed") {
            1 => "Pasó 1 prueba".into(),
            n => format!("Pasaron {n} pruebas"),
        })
    }

    /// When a source file changed for the last time.
    pub fn touched(&self) -> Option<SystemTime> {
        fn last(dir: &Path) -> Option<SystemTime> {
            std::fs::read_dir(dir).ok()?.flatten().filter_map(|f| if f.path().is_dir() { last(&f.path()) } else { f.metadata().ok()?.modified().ok() }).max()
        }
        let manifest = std::fs::metadata(self.dir.join("Cargo.toml")).and_then(|m| m.modified()).ok();
        last(&self.dir.join("src")).max(manifest)
    }

    /// What changed lately in the project, which is how a person sees the work of the agents.
    pub async fn changes(&self) -> Value {
        let log = run(self.command("git").args(["log", "-8", "--format=%ct%x09%s", "--", "."])).await.unwrap_or_default();
        let saved: Vec<Value> =
            log.lines().filter_map(|l| l.split_once('\t')).map(|(at, what)| json!({ "at": at.parse::<u64>().unwrap_or(0), "what": what })).collect();
        let open = run(self.command("git").args(["status", "--porcelain", "--", "."])).await.map(|s| s.lines().count()).ok();
        json!({ "saved": saved, "open": open })
    }
}

/// A folder with all that it has. Links stay out.
fn copy(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for f in std::fs::read_dir(from)? {
        let (f, kind) = f.and_then(|f| Ok((f.path(), f.file_type()?)))?;
        let there = to.join(f.file_name().unwrap_or_default());
        if kind.is_dir() {
            copy(&f, &there)?;
        } else if kind.is_file() {
            std::fs::copy(&f, there)?;
        }
    }
    Ok(())
}

fn private(path: &Path, text: &str) -> Result<(), Failed> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let _ = std::fs::remove_file(path);
    let file = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path);
    file.and_then(|mut f| f.write_all(text.as_bytes())).map_err(|e| format!("No pude escribir {}: {e}", path.display()))
}

pub async fn answers(host: &str, port: u16) -> bool {
    matches!(tokio::time::timeout(Duration::from_secs(1), tokio::net::TcpStream::connect((host, port))).await, Ok(Ok(_)))
}

/// The folder with the programs of PostgreSQL: the one of the terminal, or where the usual installers leave it.
async fn postgres() -> Option<PathBuf> {
    let look = r#"{ command -v initdb; ls -d /opt/homebrew/opt/postgresql*/bin/initdb /usr/local/opt/postgresql*/bin/initdb /Applications/Postgres.app/Contents/Versions/latest/bin/initdb /usr/lib/postgresql/*/bin/initdb; } 2>/dev/null"#;
    let found = Command::new("sh").args(["-c", look]).output().await.ok()?;
    let found = String::from_utf8_lossy(&found.stdout).into_owned();
    // `pg_ctl` and `createdb` must be there too...
    found.lines().filter_map(|l| Path::new(l).parent()).find(|p| p.join("pg_ctl").exists() && p.join("createdb").exists()).map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_base_se_lee_sin_su_clave() {
        assert_eq!(base("postgres://usuario:clave@localhost/x", None), Base::None);
        assert_eq!(base("sqlite:x.sqlite", None), Base::File);
        assert_eq!(base("postgres://a:b@db.example/x", Some(5432)), Base::Server { host: "db.example".into(), port: 5432, ours: false });
        assert_eq!(base("postgres://a:b%40@127.0.0.1:6000/x?sslmode=disable", Some(6000)), Base::Server { host: "127.0.0.1".into(), port: 6000, ours: true });
    }

    #[test]
    fn un_ajuste_cambia_en_su_lugar() {
        assert_eq!(with_setting("A=1\n# nota\nB=2\n", "A", "3"), "A=3\n# nota\nB=2\n");
        assert_eq!(with_setting("A=1", "B", "2"), "A=1\nB=2\n");
    }
}
