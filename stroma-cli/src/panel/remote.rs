//! The server of the project: everything goes through the `ssh` of this computer, with the keys that it already has.

use std::path::Path;
use std::process::Stdio;

use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

use super::local::{Failed, Project, tail};
use super::traffic;

const SCRIPT: &str = include_str!("remote.sh");

/// Where to publish. It has no secrets, and it stays on this computer.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Server {
    /// As `root@203.0.113.7`, or a name of `~/.ssh/config`.
    pub place: String,
    #[serde(default = "ssh_port")]
    pub ssh: u16,
    /// Where the program listens inside the server.
    #[serde(default = "web_port")]
    pub port: u16,
    /// The public address, as `https://tienda.example`.
    pub origin: String,
    /// The variables live only in memory, and someone has to send them again after the server restarts.
    #[serde(default)]
    pub ram: bool,
}

fn ssh_port() -> u16 {
    22
}
fn web_port() -> u16 {
    8080
}

fn quoted(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

impl Server {
    /// Refuses what `ssh` could take for one of its options.
    pub fn check(&self) -> Result<(), Failed> {
        let good = |c: char| c.is_ascii_alphanumeric() || "@.-_:".contains(c);
        if self.place.is_empty() || self.place.starts_with('-') || !self.place.chars().all(good) {
            return Err("Escribe el servidor como usuario@dirección, por ejemplo root@203.0.113.7.".into());
        }
        let host = self.origin.strip_prefix("https://").or(self.origin.strip_prefix("http://")).unwrap_or("");
        if host.is_empty() || !host.chars().all(|c| c.is_ascii_alphanumeric() || ".-:".contains(c)) {
            return Err("Escribe la dirección pública completa, por ejemplo https://tienda.example.".into());
        }
        if self.port < 1024 || self.ssh == 0 {
            return Err("El puerto del programa va de 1024 a 65535.".into());
        }
        Ok(())
    }

    pub fn mode(&self) -> &'static str {
        if self.ram { "ram" } else { "disk" }
    }

    fn file(p: &Project) -> std::path::PathBuf {
        p.own().join("servidor.json")
    }
    pub fn load(p: &Project) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(Self::file(p)).ok()?).ok()
    }
    pub fn save(&self, p: &Project) -> Result<(), Failed> {
        self.check()?;
        std::fs::write(Self::file(p), serde_json::to_vec_pretty(self).unwrap_or_default()).map_err(|e| e.to_string())
    }

    /// Runs a verb of `remote.sh` there. What is secret goes in `send`, never in `args`.
    pub async fn ask(&self, p: &Project, verb: &str, args: &[&str], send: &[u8]) -> Result<String, Failed> {
        self.check()?;
        let words: String = [verb, &p.name].iter().chain(args).map(|a| format!(" {}", quoted(a))).collect();
        let script = quoted(SCRIPT);
        let there = format!("if [ \"$(id -u)\" = 0 ]; then exec sh -c {script} stroma{words}; else exec sudo -n sh -c {script} stroma{words}; fi");
        let mut c = Command::new("ssh");
        c.args(["-C", "-o", "BatchMode=yes", "-o", "ConnectTimeout=8", "-o", "ServerAliveInterval=10"]);
        // In a CI nobody looks, so only the server that was written there is good...
        c.args(["-o", if std::env::var_os("CI").is_some() { "StrictHostKeyChecking=yes" } else { "StrictHostKeyChecking=accept-new" }]);
        c.args(["-p", &self.ssh.to_string(), "--", &self.place, &format!("sh -c {}", quoted(&there))]);
        let mut child =
            c.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).kill_on_drop(true).spawn().map_err(|e| format!("No pude abrir ssh: {e}"))?;
        let mut to = child.stdin.take();
        let write = async {
            if let Some(mut to) = to.take() {
                // The server may answer before it reads everything, and then its answer says why...
                let _ = to.write_all(send).await;
                let _ = to.shutdown().await;
            }
        };
        let (_, out) = tokio::join!(write, child.wait_with_output());
        let out = out.map_err(|e| e.to_string())?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(explain(&String::from_utf8_lossy(&out.stderr), out.status.code()))
        }
    }

    /// Sends the changes of the variables, and always the two that come from the data of the server.
    pub async fn send_vars(&self, p: &Project, mut set: Vec<(String, String)>) -> Result<(), Failed> {
        set.push(("ESCUCHA".into(), format!("127.0.0.1:{}", self.port)));
        set.push(("ORIGEN".into(), self.origin.clone()));
        self.ask(p, "vars", &[self.mode()], &changes(&set)?).await.map(drop)
    }

    /// Creates the tables and changes to a release that is there. If it does not answer, the one of before comes back.
    pub async fn activate(&self, p: &Project, release: &str, tables: bool) -> Result<(), Failed> {
        if release.is_empty() || !release.chars().all(|c| c.is_ascii_digit() || c == '-') {
            return Err("Esa versión no existe.".into());
        }
        self.ask(p, "activate", &[release, &self.port.to_string(), if tables { "tables" } else { "keep" }], b"").await.map(drop)
    }

    /// What there is on the server, and how the program is doing.
    pub async fn look(&self, p: &Project) -> Result<Value, Failed> {
        Ok(report(&self.ask(p, "check", &[], b"").await?))
    }
}

/// The reason first, for a person, and then what the server said.
fn explain(said: &str, code: Option<i32>) -> Failed {
    let said = tail(&said.lines().filter(|l| !l.contains("is not located on encrypted media")).collect::<Vec<_>>().join("\n"));
    let why = if code == Some(255) && said.contains("Permission denied (") {
        "El servidor no aceptó la llave de esta computadora."
    } else if said.starts_with("sudo:") {
        "Ese usuario no puede administrar el servidor. Usa root, o uno con sudo sin contraseña."
    } else if said.contains("HOST IDENTIFICATION HAS CHANGED") {
        "El servidor no es el mismo de antes. Si tú lo reinstalaste, borra su línea en ~/.ssh/known_hosts. Si no, no publiques ahí."
    } else if code == Some(255) {
        "No pude llegar al servidor."
    } else {
        // The script ends with its reason...
        let (rest, last) = said.rsplit_once('\n').unwrap_or(("", &said));
        return format!("{last}\n{rest}");
    };
    format!("{why}\n{said}")
}

/// What `check` wrote, as the page takes it.
fn report(text: &str) -> Value {
    let (facts, log) = text.split_once("--log--\n").unwrap_or((text, ""));
    let one = |k: &str| facts.lines().find_map(|l| l.strip_prefix(k)?.strip_prefix('=')).unwrap_or("");
    let many = |k: &str| facts.lines().filter_map(|l| l.strip_prefix(k)?.strip_prefix('=')).collect::<Vec<_>>();
    let num = |k: &str| one(k).parse::<u64>().ok();
    let hits: Vec<_> = log.lines().filter_map(|l| l.split_once(' ')).filter_map(|(at, l)| traffic::hit(at.split('.').next()?.parse().ok()?, l)).collect();
    let releases: Vec<Value> = many("release").iter().filter_map(|r| r.split_once('|')).map(|(id, about)| json!({ "id": id, "about": about })).collect();
    json!({
        "os": one("os"), "arch": one("arch"), "libc": one("libc"), "systemd": num("systemd"), "postgres": one("postgres") == "yes", "curl": one("curl") == "yes",
        "disk_mb": num("disk_mb"), "memory_mb": num("memory_mb"), "now": num("now"), "mode": one("mode"), "on": one("state") == "active", "state": one("state"),
        "since": num("since"), "used": num("used"), "locked": one("locked") == "yes", "own_database": one("own_database") == "yes", "current": one("current"), "vars": many("var"), "lost": many("lost"), "releases": releases,
        "traffic": traffic::summary(hits.iter(), num("now").unwrap_or(0)),
    })
}

/// Whether the server already has that variable.
pub fn has_var(seen: &Value, name: &str) -> bool {
    seen["vars"].as_array().is_some_and(|v| v.iter().any(|v| v == name))
}

/// How to compile for that server.
pub fn target(seen: &Value) -> Result<String, Failed> {
    let (os, arch, libc) = (seen["os"].as_str().unwrap_or(""), seen["arch"].as_str().unwrap_or(""), seen["libc"].as_str().unwrap_or(""));
    if os != "Linux" || seen["systemd"].as_u64().unwrap_or(0) < 247 || libc.is_empty() {
        return Err("Ese servidor no sirve todavía: hace falta Linux con systemd 247 o más nuevo, como Ubuntu 22.04 o Debian 11.".into());
    }
    if seen["curl"] != true {
        return Err("Falta curl en el servidor. Instálalo con `apt install curl`.".into());
    }
    let arch = match arch {
        "x86_64" => "x86_64",
        "aarch64" | "arm64" => "aarch64",
        a => return Err(format!("No sé compilar para un procesador {a}.")),
    };
    // A program made for a newer libc does not start, so the version of the server goes in the name...
    Ok(format!("{arch}-unknown-linux-gnu.{libc}"))
}

/// The changes of the variables as `remote.sh` reads them. An empty value takes the variable out.
pub fn changes(vars: &[(String, String)]) -> Result<Vec<u8>, Failed> {
    let mut out = String::new();
    for (k, v) in vars {
        if k.is_empty()
            || k.len() > 80
            || !k.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            || k.starts_with(|c: char| c.is_ascii_digit())
        {
            return Err(format!("`{k}` no sirve de nombre: usa mayúsculas, números y _."));
        }
        if v.is_empty() { out += &format!("-{k}\n") } else { out += &format!("{k}={}\n", base64::engine::general_purpose::STANDARD.encode(v)) }
    }
    Ok(out.into_bytes())
}

/// Sends the package and returns the name of its release.
pub async fn upload(s: &Server, p: &Project, package: &Path) -> Result<String, Failed> {
    let bytes = tokio::fs::read(package).await.map_err(|e| e.to_string())?;
    let sum: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
    let about = p.changes().await["saved"][0]["what"].as_str().unwrap_or("").chars().filter(|c| !c.is_control()).take(120).collect::<String>();
    let id = s.ask(p, "upload", &[&sum, &about], &bytes).await?;
    Ok(id.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssh_no_recibe_opciones_ajenas() {
        let s = |place: &str, origin: &str| Server { place: place.into(), ssh: 22, port: 8080, origin: origin.into(), ram: false }.check().is_ok();
        assert!(s("root@203.0.113.7", "https://tienda.example") && s("mi-servidor", "http://tienda.example:81"));
        for malo in ["", "-oProxyCommand=x", "a b", "a;b", "a@$(x)"] {
            assert!(!s(malo, "https://tienda.example"), "{malo}");
        }
        assert!(!s("a@b", "tienda.example") && !s("a@b", "https://x/'"));
        assert_eq!(quoted("a'b"), r"'a'\''b'");
    }

    #[test]
    fn las_variables_viajan_sin_romperse() {
        let v = |k: &str, v: &str| changes(&[(k.into(), v.into())]);
        assert_eq!(v("CLAVE", "a b\n'").unwrap(), b"CLAVE=YSBiCic=\n");
        assert_eq!(v("CLAVE", "").unwrap(), b"-CLAVE\n");
        for malo in ["", "a", "A-B", "1A", "A=B"] {
            assert!(v(malo, "x").is_err(), "{malo}");
        }
    }

    #[test]
    fn el_informe_y_para_que_compilar() {
        let r = report(
            "os=Linux\narch=aarch64\nlibc=2.39\nsystemd=255\ncurl=yes\nnow=1000\nstate=active\nvar=BASE_URL\nvar=ORIGEN\nrelease=2|Hola | mundo\n--log--\n990.5 {\"method\":\"GET\",\"path\":\"/\",\"status\":200,\"us\":9}\n991.0 otra cosa\n",
        );
        assert_eq!((r["on"].as_bool(), r["vars"].as_array().unwrap().len(), r["traffic"]["count"].as_u64()), (Some(true), 2, Some(1)));
        assert_eq!(r["releases"][0]["about"], "Hola | mundo");
        assert_eq!(target(&r).unwrap(), "aarch64-unknown-linux-gnu.2.39");
        assert!(target(&json!({ "os": "Darwin" })).is_err());
        assert!(explain("Starting\nNo respondió.", Some(1)).starts_with("No respondió.\n"));
    }
}
