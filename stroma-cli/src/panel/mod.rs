//! `stroma panel`: a page on this computer for the person who watches over the project. It never becomes part of the program that is published.
//!
//! It listens only on `127.0.0.1`. Every call carries a key that travels in the fragment of the address, so no other page can use it.

mod local;
mod remote;
mod traffic;

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use crate::style;
use local::{Base, Failed, Project, tail};
use remote::Server;
use serde::Deserialize;
use serde_json::{Value, json};
use stroma::axum::extract::{Query, Request, State};
use stroma::axum::http::{StatusCode, header};
use stroma::axum::middleware::{self, Next};
use stroma::axum::response::{IntoResponse, Response};
use stroma::axum::routing::{get, post};
use stroma::axum::{Json, Router};
use stroma::{App, Program};
use tokio::io::{AsyncBufReadExt, BufReader};
use traffic::{Hit, now};

/// One thing that the person asked for, with what it takes.
#[derive(Default)]
struct Job {
    name: &'static str,
    /// Its text, how it goes (`wait`, `run`, `ok`, `fail`) and what came of it.
    steps: Vec<(&'static str, &'static str, String)>,
    /// The reason in the first line, and then the detail.
    error: Option<Failed>,
    done: bool,
}

struct Running {
    pid: u32,
    since: SystemTime,
}

/// What the panel remembers while it is open.
struct Panel {
    project: Project,
    key: String,
    hosts: [String; 2],
    job: Mutex<Job>,
    app: Mutex<Option<Running>>,
    /// Why the program ended when nobody asked.
    fell: Mutex<Option<String>>,
    up: Mutex<Option<(bool, u64)>>,
    hits: Mutex<VecDeque<Hit>>,
    said: Mutex<VecDeque<String>>,
    tests: Mutex<Value>,
    /// The database was off when the panel opened, so it turns it off when it closes.
    lit: AtomicBool,
    server: Mutex<Option<Server>>,
    seen: Mutex<(Option<Instant>, Value)>,
    changes: Mutex<(Option<Instant>, Value)>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn secret() -> Result<String, Failed> {
    use std::io::Read;
    let mut b = [0u8; 24];
    std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut b)).map_err(|e| e.to_string())?;
    Ok(b.iter().map(|b| format!("{b:02x}")).collect())
}

/// What the page can ask for. There is no way to ask for any other command.
#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "snake_case")]
enum Ask {
    Start,
    Stop,
    Test,
    Server(Server),
    Vars { set: Vec<(String, String)> },
    Database,
    Tools,
    Publish,
    Back { release: String },
}

impl Ask {
    fn plan(&self) -> (&'static str, &'static [&'static str]) {
        match self {
            Self::Start => ("Encender", &["Base de datos", "Compilar", "Tablas", "Servidor"]),
            Self::Stop => ("Apagar", &["Servidor", "Base de datos"]),
            Self::Test => ("Probar", &["Correr las pruebas"]),
            Self::Server(_) => ("Conectar", &["Entrar al servidor"]),
            Self::Vars { .. } => ("Guardar variables", &["Enviar", "Reiniciar"]),
            Self::Database => ("Crear la base", &["Crear la base en el servidor", "Reiniciar"]),
            Self::Tools => ("Instalar", &["Instalar lo que falta"]),
            Self::Publish => (
                "Publicar",
                &[
                    "Revisar el servidor",
                    "Correr las pruebas",
                    "Compilar para el servidor",
                    "Subir el programa",
                    "Enviar las variables",
                    "Crear tablas y cambiar de versión",
                ],
            ),
            Self::Back { .. } => ("Volver", &["Cambiar de versión"]),
        }
    }
}

impl Panel {
    /// Does one step and leaves on the page how it went.
    async fn step<T>(&self, i: usize, work: impl Future<Output = Result<(T, String), Failed>>) -> Result<T, Failed> {
        lock(&self.job).steps[i].1 = "run";
        let done = work.await;
        let mut j = lock(&self.job);
        match done {
            Ok((x, note)) => {
                j.steps[i] = (j.steps[i].0, "ok", note);
                Ok(x)
            }
            Err(e) => {
                j.steps[i].1 = "fail";
                Err(e)
            }
        }
    }

    async fn carry_out(self: &Arc<Self>, ask: Ask) -> Result<(), Failed> {
        let p = &self.project;
        match ask {
            Ask::Start => {
                self.step(0, async {
                    if !p.base_answers().await {
                        self.lit.store(true, Ordering::Relaxed);
                    }
                    p.start_base().await.map(|n| ((), n))
                })
                .await?;
                let program = self.step(1, async { p.build(false, None).await.map(|b| (b, String::new())) }).await?;
                self.step(2, async { p.tell(&program, &["db", "migrate"]).await.map(|s| ((), s.trim().into())) }).await?;
                self.step(3, async {
                    self.stop_app().await?;
                    self.start_app(&program).await.map(|()| ((), p.address()))
                })
                .await
            }
            Ask::Stop => {
                self.step(0, async { self.stop_app().await.map(|()| ((), String::new())) }).await?;
                let note = if matches!(p.base(), Base::Server { ours: false, .. }) { "No la creó este panel: sigue igual" } else { "" };
                self.step(1, async { p.stop_base().await.map(|()| ((), note.into())) }).await
            }
            Ask::Test => self.step(0, self.test()).await,
            Ask::Server(s) => {
                s.save(p)?;
                *lock(&self.server) = Some(s);
                *lock(&self.seen) = (None, Value::Null);
                self.step(0, async { self.look().await.map(|_| ((), "Conectado".into())) }).await
            }
            Ask::Vars { set } => {
                let s = self.server()?;
                if set.iter().any(|(k, _)| FIXED.contains(&k.as_str())) {
                    return Err("ESCUCHA y ORIGEN salen de los datos del servidor: cámbialos ahí.".into());
                }
                self.step(0, async { self.send_vars(&s, set).await.map(|()| ((), String::new())) }).await?;
                self.step(1, self.restart(&s)).await
            }
            Ask::Database => {
                let s = self.server()?;
                self.step(0, async { s.ask(p, "database", &[s.mode()], b"").await.map(|_| ((), "Su clave se quedó en el servidor".into())) }).await?;
                self.step(1, self.restart(&s)).await
            }
            Ask::Tools => {
                let target = remote::target(&self.look().await?)?;
                self.step(0, async { remote::install(&target).await.map(|()| ((), String::new())) }).await?;
                self.look().await.map(drop)
            }
            Ask::Publish => {
                let s = self.server()?;
                let target = self
                    .step(0, async {
                        let seen = self.look().await?;
                        let target = remote::target(&seen)?;
                        if !seen["vars"].as_array().is_some_and(|v| v.iter().any(|v| v == "BASE_URL")) {
                            return Err("Falta la base del servidor. Créala aquí, o agrega la variable BASE_URL.".into());
                        }
                        if !remote::ready(&target).await {
                            return Err("Falta zig, cargo-zigbuild o el destino de Rust para compilar para ese servidor. Usa «Instalar lo que falta».".into());
                        }
                        Ok((target, String::new()))
                    })
                    .await?;
                self.step(1, self.test()).await?;
                let program = self.step(2, async { p.build(true, Some(&target)).await.map(|b| (b.clone(), size(&b))) }).await?;
                let id = self.step(3, async { remote::upload(&s, p, &program).await.map(|id| (id.clone(), id)) }).await?;
                self.step(4, async { self.send_vars(&s, vec![]).await.map(|()| ((), "Sin dejar un archivo legible".into())) }).await?;
                self.step(5, async { s.ask(p, "activate", &[&id, &s.port.to_string(), "tables"], b"").await.map(|_| ((), s.origin.clone())) }).await
            }
            Ask::Back { release } => {
                let s = self.server()?;
                if release.is_empty() || !release.chars().all(|c| c.is_ascii_digit() || c == '-') {
                    return Err("Esa versión no existe.".into());
                }
                self.step(0, async {
                    s.ask(p, "activate", &[&release, &s.port.to_string(), "keep"], b"").await.map(|_| ((), "Las tablas se quedan como están".into()))
                })
                .await
            }
        }
    }

    fn server(&self) -> Result<Server, Failed> {
        lock(&self.server).clone().ok_or_else(|| "Primero escribe cuál es tu servidor.".into())
    }

    async fn look(&self) -> Result<Value, Failed> {
        let s = self.server()?;
        let seen = s.look(&self.project).await;
        let shown = match &seen {
            Ok(v) => {
                let mut v = v.clone();
                v["ready"] = match remote::target(&v) {
                    Ok(t) => remote::ready(&t).await.into(),
                    Err(e) => json!({ "why": e }),
                };
                v
            }
            Err(e) => json!({ "error": e }),
        };
        *lock(&self.seen) = (Some(Instant::now()), shown);
        seen
    }

    /// Sends the changes, and always the two that come from the data of the server.
    async fn send_vars(&self, s: &Server, mut set: Vec<(String, String)>) -> Result<(), Failed> {
        set.push(("ESCUCHA".into(), format!("127.0.0.1:{}", s.port)));
        set.push(("ORIGEN".into(), s.origin.clone()));
        s.ask(&self.project, "vars", &[s.mode()], &remote::changes(&set)?).await.map(drop)
    }

    async fn restart(&self, s: &Server) -> Result<((), String), Failed> {
        let seen = self.look().await?;
        let has_base = seen["vars"].as_array().is_some_and(|v| v.iter().any(|v| v == "BASE_URL"));
        if seen["current"] == "" || !has_base {
            return Ok(((), if has_base { "Todavía no hay nada publicado" } else { "Falta BASE_URL para encender" }.into()));
        }
        if let Some(k) = seen["lost"].as_array().and_then(|l| l.first()).and_then(Value::as_str) {
            return Ok(((), format!("Falta mandar {k}")));
        }
        s.ask(&self.project, "restart", &[&s.port.to_string()], b"").await?;
        Ok(((), String::new()))
    }

    async fn test(&self) -> Result<((), String), Failed> {
        let r = self.project.test().await;
        *lock(&self.tests) = json!({ "ok": r.is_ok(), "at": now(), "note": r.as_ref().map_or("Hay pruebas que fallan", |n| n) });
        r.map(|n| ((), n))
    }

    async fn start_app(self: &Arc<Self>, program: &Path) -> Result<(), Failed> {
        let at = self.project.listens();
        let (host, port) = at.rsplit_once(':').and_then(|(h, p)| Some((h.to_string(), p.parse().ok()?))).ok_or("ESCUCHA no tiene la forma 127.0.0.1:8080.")?;
        if local::answers(&host, port).await {
            return Err(format!("Otro programa ya usa el puerto {port}. Ciérralo, o cambia ESCUCHA en .env."));
        }
        let mut child = self.project.serve(program).spawn().map_err(|e| format!("No pude encender el programa: {e}"))?;
        let (pid, err) = (child.id().unwrap_or(0), child.stderr.take());
        lock(&self.said).clear();
        *lock(&self.fell) = None;
        *lock(&self.app) = Some(Running { pid, since: SystemTime::now() });
        let me = self.clone();
        tokio::spawn(async move {
            let mut lines = err.map(|e| BufReader::new(e).lines());
            while let Some(l) = &mut lines
                && let Ok(Some(line)) = l.next_line().await
            {
                if let Some(h) = traffic::hit(now(), &line) {
                    let mut hits = lock(&me.hits);
                    hits.push_back(h);
                    if hits.len() > 20_000 {
                        hits.pop_front();
                    }
                } else if !line.contains("\"path\":\"/up\"") {
                    let mut said = lock(&me.said);
                    said.push_back(traffic::words(&line));
                    if said.len() > 40 {
                        said.pop_front();
                    }
                }
            }
            let _ = child.wait().await;
            // `stop_app` takes it out first, so what is still here fell by itself...
            if lock(&me.app).take().is_some() {
                *lock(&me.fell) = Some(me.words());
            }
            *lock(&me.up) = None;
        });
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            if lock(&self.app).is_none() {
                return Err(format!("El programa se detuvo al encender.\n{}", self.words()));
            }
            if local::answers(&host, port).await {
                return Ok(());
            }
        }
        Err(format!("El programa no abrió el puerto {port}.\n{}", self.words()))
    }

    fn words(&self) -> String {
        tail(&lock(&self.said).iter().cloned().collect::<Vec<_>>().join("\n"))
    }

    async fn stop_app(&self) -> Result<(), Failed> {
        let Some(r) = lock(&self.app).take() else { return Ok(()) };
        let signal = |s: &'static str| tokio::process::Command::new("kill").args([s, &r.pid.to_string()]).stderr(std::process::Stdio::null()).status();
        let _ = signal("-TERM").await;
        for _ in 0..350 {
            if !signal("-0").await.is_ok_and(|s| s.success()) {
                *lock(&self.up) = None;
                return Ok(());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        signal("-KILL").await.map(drop).map_err(|e| e.to_string())
    }

    /// Asks the program every few seconds, as a person would.
    async fn watch(&self) {
        loop {
            tokio::time::sleep(Duration::from_secs(3)).await;
            if lock(&self.app).is_some() {
                let start = Instant::now();
                let good = up(&self.project.listens()).await;
                *lock(&self.up) = Some((good, start.elapsed().as_micros() as u64));
            }
        }
    }

    async fn state(&self) -> Value {
        let p = &self.project;
        let base = match p.base() {
            Base::None => json!({ "kind": "none" }),
            Base::File => json!({ "kind": "file", "on": true }),
            Base::Server { host, port, ours } => {
                json!({ "kind": if ours { "ours" } else { "other" }, "on": p.base_answers().await, "place": format!("{host}:{port}") })
            }
        };
        let fresh = lock(&self.changes).0.is_some_and(|t| t.elapsed() < Duration::from_secs(5));
        if !fresh {
            let c = p.changes().await;
            *lock(&self.changes) = (Some(Instant::now()), c);
        }
        let touched = p.touched();
        let app = {
            let app = lock(&self.app);
            let up = *lock(&self.up);
            json!({
                "on": app.is_some(), "url": p.address(), "well": up.map(|u| u.0), "us": up.map(|u| u.1), "fell": lock(&self.fell).clone(),
                "since": app.as_ref().and_then(|a| a.since.duration_since(SystemTime::UNIX_EPOCH).ok()).map(|d| d.as_secs()),
                "stale": app.as_ref().is_some_and(|a| touched.is_some_and(|t| t > a.since)),
            })
        };
        let job = {
            let j = lock(&self.job);
            let steps: Vec<Value> = j.steps.iter().map(|(t, s, n)| json!({ "text": t, "state": s, "note": n })).collect();
            json!({ "name": j.name, "steps": steps, "error": j.error, "done": j.done })
        };
        json!({
            "fixed": FIXED, "project": p.name, "dir": p.dir.display().to_string(), "now": now(), "job": job, "base": base, "app": app,
            "tests": *lock(&self.tests), "changes": lock(&self.changes).1, "traffic": traffic::summary(lock(&self.hits).iter(), now()),
            "server": *lock(&self.server), "remote": lock(&self.seen).1,
        })
    }
}

/// They come from the data of the server, not from the list of variables.
const FIXED: [&str; 2] = ["ESCUCHA", "ORIGEN"];

fn size(program: &Path) -> String {
    std::fs::metadata(program).map_or_else(|_| String::new(), |m| format!("{:.1} MB", m.len() as f64 / 1e6))
}

/// `GET /up`, without bringing a whole HTTP client for it.
async fn up(at: &str) -> bool {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let ask = async {
        let mut s = tokio::net::TcpStream::connect(at).await?;
        s.write_all(format!("GET /up HTTP/1.1\r\nHost: {at}\r\nConnection: close\r\n\r\n").as_bytes()).await?;
        let mut head = [0u8; 12];
        s.read_exact(&mut head).await?;
        std::io::Result::Ok(&head == b"HTTP/1.1 200")
    };
    matches!(tokio::time::timeout(Duration::from_secs(2), ask).await, Ok(Ok(true)))
}

fn refused(p: &Panel, req: &Request) -> Option<StatusCode> {
    let head = |k: &str| req.headers().get(k).and_then(|v| v.to_str().ok()).unwrap_or("");
    if !p.hosts.iter().any(|h| h == head("host")) {
        return Some(StatusCode::MISDIRECTED_REQUEST);
    }
    let (sent, origin) = (head("x-stroma-key").as_bytes(), head("origin"));
    let same = sent.len() == p.key.len() && sent.iter().zip(p.key.as_bytes()).fold(0, |d, (a, b)| d | (a ^ b)) == 0;
    let ours = origin.is_empty() || p.hosts.iter().any(|h| origin == format!("http://{h}"));
    (req.uri().path().starts_with("/api/") && !(same && ours)).then_some(StatusCode::FORBIDDEN)
}

/// Only this computer, by its own name: a page that points its domain here gets nothing.
async fn door(State(p): State<Arc<Panel>>, req: Request, next: Next) -> Response {
    if let Some(no) = refused(&p, &req) {
        return no.into_response();
    }
    let mut r = next.run(req).await;
    for (k, v) in [
        (
            "content-security-policy",
            "default-src 'none'; style-src 'self'; script-src 'self'; connect-src 'self'; img-src data:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
        ("x-content-type-options", "nosniff"),
        ("referrer-policy", "no-referrer"),
        ("cache-control", "no-store"),
    ] {
        r.headers_mut().insert(k, header::HeaderValue::from_static(v));
    }
    r
}

#[derive(Deserialize)]
struct Which {
    #[serde(default)]
    remote: bool,
}

async fn state(State(p): State<Arc<Panel>>, Query(w): Query<Which>) -> Json<Value> {
    // The server is only asked while someone looks at it, and never twice at once...
    let late = {
        let mut seen = lock(&p.seen);
        let late = w.remote && lock(&p.server).is_some() && seen.0.is_none_or(|t| t.elapsed() > Duration::from_secs(15));
        if late {
            seen.0 = Some(Instant::now());
        }
        late
    };
    if late {
        let p = p.clone();
        tokio::spawn(async move { p.look().await });
    }
    Json(p.state().await)
}

async fn ask(State(p): State<Arc<Panel>>, Json(a): Json<Ask>) -> StatusCode {
    let (name, steps) = a.plan();
    {
        let mut j = lock(&p.job);
        if !j.done {
            return StatusCode::CONFLICT;
        }
        *j = Job { name, steps: steps.iter().map(|s| (*s, "wait", String::new())).collect(), error: None, done: false };
    }
    tokio::spawn(async move {
        // In a task of its own, so that a panic does not leave the panel busy forever...
        let work = tokio::spawn({
            let p = p.clone();
            async move {
                let there = matches!(a, Ask::Vars { .. } | Ask::Database | Ask::Publish | Ask::Back { .. });
                let r = p.carry_out(a).await;
                if there {
                    // However it ended, the page shows what is there now...
                    let _ = p.look().await;
                }
                r
            }
        });
        let ended = work.await.unwrap_or_else(|_| Err("El panel falló por dentro.".into()));
        let mut j = lock(&p.job);
        j.error = ended.err();
        j.done = true;
    });
    StatusCode::ACCEPTED
}

fn router(p: Arc<Panel>) -> Router {
    let file = |kind: &'static str, text: String| get(move || async move { ([(header::CONTENT_TYPE, kind)], text) });
    let css = stroma::ui::Theme::default().css() + include_str!("panel.css");
    Router::new()
        .route("/", file("text/html; charset=utf-8", include_str!("panel.html").into()))
        .route("/panel.css", file("text/css; charset=utf-8", css))
        .route("/panel.js", file("text/javascript; charset=utf-8", include_str!("panel.js").into()))
        .route("/api/state", get(state))
        .route("/api/ask", post(ask))
        .layer(middleware::from_fn_with_state(p.clone(), door))
        .with_state(p)
}

fn panel(project: Project, port: u16, key: String) -> Panel {
    let server = Server::load(&project);
    Panel {
        key,
        hosts: [format!("127.0.0.1:{port}"), format!("localhost:{port}")],
        job: Mutex::new(Job { done: true, ..Job::default() }),
        app: Mutex::default(),
        fell: Mutex::default(),
        up: Mutex::default(),
        hits: Mutex::default(),
        said: Mutex::default(),
        tests: Mutex::default(),
        lit: AtomicBool::new(false),
        server: Mutex::new(server),
        seen: Mutex::default(),
        changes: Mutex::default(),
        project,
    }
}

/// Opens the panel of the project in `here` until Ctrl-C, and turns off what it turned on.
pub fn open(here: &Path, port: Option<u16>, quiet: bool) -> Result<String, Failed> {
    let project = Project::open(here)?;
    let port = port.unwrap_or_else(|| if std::net::TcpListener::bind("127.0.0.1:4747").is_ok() { 4747 } else { 0 });
    // With 0 the system chooses one that is free...
    let port =
        std::net::TcpListener::bind(("127.0.0.1", port)).and_then(|l| l.local_addr()).map_err(|e| format!("No pude abrir el puerto {port}: {e}"))?.port();
    let key = secret()?;
    let p = Arc::new(panel(project, port, key.clone()));
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().map_err(|e| e.to_string())?;
    let url = format!("http://127.0.0.1:{port}/#{key}");
    let said = format!("El panel de {}: {url}\nCtrl-C lo cierra, y apaga lo que encendió.", p.project.name);
    eprintln!("{}", if style::err() { style::paint(&said) } else { said });
    if !quiet {
        let opener = if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
        let _ = std::process::Command::new(opener).arg(&url).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn();
    }
    rt.block_on(async {
        let watched = p.clone();
        tokio::spawn(async move { watched.watch().await });
        let app = App::new("Panel").quiet().merge(router(p.clone()));
        let ended = Program::new().grace(Duration::from_secs(2)).serve(app, format!("127.0.0.1:{port}")).run().await;
        p.stop_app().await?;
        if p.lit.load(Ordering::Relaxed) {
            p.project.stop_base().await?;
        }
        ended.map(|()| "Listo.".to_string()).map_err(|e| e.to_string())
    })
}

#[cfg(test)]
mod tests {
    use stroma::axum::body::Body;
    use tower::ServiceExt;

    use super::*;

    fn try_it(dir: &Path) -> Arc<Panel> {
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("src/main.rs"), "").unwrap();
        std::fs::write(dir.join("Cargo.toml"), "[package]\nname = \"tienda\"\n[dependencies]\nstroma = \"1\"\n").unwrap();
        std::fs::write(dir.join(".env"), "BASE_URL=postgres://yo:secretisima@db.invalid/x\n").unwrap();
        Arc::new(panel(Project::open(dir).unwrap(), 4747, "abc".into()))
    }

    #[tokio::test]
    async fn solo_entra_quien_tiene_la_llave_y_nada_enseña_la_clave() {
        let dir = std::env::temp_dir().join(format!("stroma-panel-{}", std::process::id()));
        let r = router(try_it(&dir));
        let call = |host: &'static str, key: &'static str, origin: &'static str| {
            let r = r.clone();
            async move {
                let mut q = Request::get("/api/state").header("host", host).header("x-stroma-key", key);
                if !origin.is_empty() {
                    q = q.header("origin", origin);
                }
                r.oneshot(q.body(Body::empty()).unwrap()).await.unwrap()
            }
        };
        assert_eq!(call("127.0.0.1:4747", "", "").await.status(), 403);
        assert_eq!(call("127.0.0.1:4747", "abd", "").await.status(), 403);
        assert_eq!(call("malo.example:4747", "abc", "").await.status(), 421);
        assert_eq!(call("127.0.0.1:4747", "abc", "https://malo.example").await.status(), 403);
        let good = call("127.0.0.1:4747", "abc", "http://127.0.0.1:4747").await;
        assert_eq!(good.status(), 200);
        let text = String::from_utf8(stroma::axum::body::to_bytes(good.into_body(), 100_000).await.unwrap().to_vec()).unwrap();
        assert!(text.contains("db.invalid:5432") && !text.contains("secretisima"), "{text}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
