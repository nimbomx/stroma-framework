//! Running the web, the jobs and whatever else in one process, and stopping without cutting anything in half.

use std::collections::HashMap;
use std::future::Future;
use std::io::IsTerminal;
use std::pin::Pin;
use std::time::Duration;

use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto;
use hyper_util::server::graceful::GracefulShutdown;
use hyper_util::service::TowerToHyperService;
use tokio::net::{TcpListener, ToSocketAddrs};
use tokio::task::{Id, JoinError, JoinSet};
pub use tokio_util::sync::CancellationToken as Stop;

use crate::App;

/// Why the program ended before someone asked.
#[derive(Debug, thiserror::Error)]
pub enum ProgramError {
    /// The port is taken, or it is not ours to open.
    #[error("no se pudo abrir {0}: {1}")]
    Listen(String, std::io::Error),
    /// A part ended by itself. The whole program stops, so that whoever watches it starts it again.
    #[error("una parte del programa se detuvo: {0}")]
    Part(String),
}

type Part = Pin<Box<dyn Future<Output = Result<(), ProgramError>> + Send>>;

/// Everything that runs in this process.
///
/// ```no_run
/// # async fn e(app: stroma::App) -> Result<(), stroma::program::ProgramError> {
/// stroma::Program::new().serve(app, "127.0.0.1:8080").run().await
/// # }
/// ```
pub struct Program {
    stop: Stop,
    parts: Vec<(String, Part)>,
    grace: Duration,
}

impl Default for Program {
    fn default() -> Self {
        Self::new()
    }
}

impl Program {
    /// Without parts yet.
    pub fn new() -> Self {
        Self { stop: Stop::new(), parts: vec![], grace: Duration::from_secs(30) }
    }

    /// Says when the program should end. For the parts that you write.
    pub fn stop(&self) -> Stop {
        self.stop.clone()
    }

    /// How long what already started may take to finish. 30 seconds at first.
    pub fn grace(mut self, t: Duration) -> Self {
        self.grace = t;
        self
    }

    /// Answers `app` at `address`, such as `127.0.0.1:8080`, or `0.0.0.0:8080` inside a container.
    pub fn serve<A: ToSocketAddrs + std::fmt::Debug + Send + 'static>(self, app: App, address: A) -> Self {
        let stop = self.stop.clone();
        let shown = format!("{address:?}").replace('"', "");
        self.part(format!("la web en {shown}"), async move {
            let l = TcpListener::bind(address).await.map_err(|e| ProgramError::Listen(shown.clone(), e))?;
            tracing::info!("http://{}", l.local_addr().map_or(shown, |a| a.to_string()));
            answer(l, app, stop).await;
            Ok(())
        })
    }

    /// Runs something else until it sees `stop`. If it ends before, the whole program stops.
    pub fn task<F, Fut>(self, f: F) -> Self
    where
        F: FnOnce(Stop) -> Fut,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let name = format!("la parte {}", self.parts.len() + 1);
        self.named(&name, f)
    }

    /// The same with a name, such as `los trabajos`, which the log says when it ends before its time or does not end.
    pub fn named<F, Fut>(self, name: &str, f: F) -> Self
    where
        F: FnOnce(Stop) -> Fut,
        Fut: Future<Output = ()> + Send + 'static,
    {
        let run = f(self.stop.clone());
        self.part(name.into(), async move {
            run.await;
            Ok(())
        })
    }

    fn part(mut self, name: String, f: impl Future<Output = Result<(), ProgramError>> + Send + 'static) -> Self {
        self.parts.push((name, Box::pin(f)));
        self
    }

    /// Runs everything until Ctrl-C or a stop signal, and lets what already started finish.
    pub async fn run(self) -> Result<(), ProgramError> {
        let mut set = JoinSet::new();
        let mut names = HashMap::new();
        for (name, p) in self.parts {
            names.insert(set.spawn(p).id(), name);
        }
        let mut out = Ok(());
        tokio::select! {
            () = signal() => tracing::info!("apagando"),
            () = self.stop.cancelled() => {}
            Some(r) = set.join_next_with_id() => out = ended(r, &mut names),
        }
        self.stop.cancel();
        let rest = async {
            while let Some(r) = set.join_next_with_id().await {
                match r {
                    Ok((id, _)) => drop(names.remove(&id)),
                    Err(e) => tracing::error!("{}: {e}", names.remove(&e.id()).unwrap_or_default()),
                }
            }
        };
        if tokio::time::timeout(self.grace, rest).await.is_err() {
            let mut late: Vec<_> = names.into_values().collect();
            late.sort();
            tracing::warn!("no terminó en {} segundos y se cortó: {}", self.grace.as_secs(), late.join(", "));
            // Each part says what it leaves half done when it is let go...
            let _ = tokio::time::timeout(Duration::from_secs(1), set.shutdown()).await;
        }
        out
    }
}

fn ended(r: Result<(Id, Result<(), ProgramError>), JoinError>, names: &mut HashMap<Id, String>) -> Result<(), ProgramError> {
    let mut name = |id| names.remove(&id).unwrap_or_default();
    match r {
        Ok((id, Ok(()))) => Err(ProgramError::Part(format!("{} terminó antes de tiempo", name(id)))),
        Ok((id, Err(e))) => {
            name(id);
            Err(e)
        }
        Err(e) => Err(ProgramError::Part(format!("{}, {e}", name(e.id())))),
    }
}

async fn signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut term) = signal(SignalKind::terminate()) {
            tokio::select! { _ = tokio::signal::ctrl_c() => {}, _ = term.recv() => {} }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}

/// Answers on `l` until `stop`. A client that opens a connection and says nothing is let go after 30 seconds.
pub async fn answer(l: TcpListener, app: App, stop: Stop) {
    if let Some(s) = app.first() {
        s.announce().await;
    }
    let router = app.into_router();
    let mut http = auto::Builder::new(TokioExecutor::new());
    http.http1().timer(TokioTimer::new()).header_read_timeout(Duration::from_secs(30));
    http.http2().timer(TokioTimer::new()).keep_alive_interval(Duration::from_secs(30)).max_concurrent_streams(250);
    let graceful = GracefulShutdown::new();
    loop {
        let (socket, peer) = tokio::select! {
            () = stop.cancelled() => break,
            r = l.accept() => match r {
                Ok(x) => x,
                Err(e) => {
                    // Too many open files, most of the time. Trying again at once would only fill the log...
                    tracing::warn!("no se pudo aceptar una conexión: {e}");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            },
        };
        let _ = socket.set_nodelay(true);
        let conn = http.serve_connection_with_upgrades(
            TokioIo::new(socket),
            TowerToHyperService::new(tower::ServiceExt::map_request(router.clone(), move |mut r: axum::http::Request<hyper::body::Incoming>| {
                r.extensions_mut().insert(crate::address::Address(peer.ip()));
                r
            })),
        );
        let conn = graceful.watch(conn.into_owned());
        tokio::spawn(async move {
            let _ = conn.await;
        });
    }
    drop(l);
    graceful.shutdown().await;
}

/// Writes the log on stderr. `RUST_LOG` chooses how much, and `STROMA_LOG=json` writes one JSON object in each line.
pub fn log() {
    use tracing_subscriber::{EnvFilter, fmt};
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info,sqlx=warn,rmcp=warn"));
    let f = fmt().with_env_filter(filter).with_writer(std::io::stderr).with_ansi(std::io::stderr().is_terminal()).with_target(false);
    let _ = if std::env::var("STROMA_LOG").is_ok_and(|v| v == "json") { f.json().flatten_event(true).try_init() } else { f.try_init() };
}
