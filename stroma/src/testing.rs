//! For tests: every database at hand, and calls to an application without a port.

use std::sync::{Arc, Mutex, PoisonError};

use axum::Router;
use axum::body::Body;
use axum::extract::State;
use axum::http::{HeaderMap, Request, StatusCode};
use futures_util::{SinkExt, StreamExt};
use http_body_util::BodyExt;
use hyper_util::rt::TokioIo;
use hyper_util::service::TowerToHyperService;
use serde::de::DeserializeOwned;
use tokio::io::DuplexStream;
use tokio_tungstenite::tungstenite::{Error as WsError, Message, client::IntoClientRequest};
use tokio_tungstenite::{WebSocketStream, client_async};
use tower::ServiceExt;

use crate::db::migrate::{empty_database, empty_schema};
use crate::db::{Db, Options};

/// An empty SQLite in memory and, when `STROMA_PRUEBAS_PG` has the address of a PostgreSQL, an empty schema `prueba_{name}` in it.
pub async fn databases(name: &str) -> Vec<Db> {
    let mut all = vec![Db::memory().await];
    if let Ok(url) = std::env::var("STROMA_PRUEBAS_PG") {
        let schema = format!("prueba_{name}");
        let db = Db::open_with(&url, Options { schema: schema.clone(), size: 4, ..Default::default() }).await.expect("STROMA_PRUEBAS_PG no responde");
        empty_schema(&db, &schema).await.expect("el esquema de prueba");
        all.push(db);
    }
    all
}

/// A whole PostgreSQL database for one test, empty and called `prueba_{name}`, or nothing without `STROMA_PRUEBAS_PG`.
/// For what a schema cannot give: functions that say `search_path = public`, or extensions. Making it takes a moment, so prefer `databases`.
pub async fn postgres(name: &str) -> Option<Db> {
    let mut url = url::Url::parse(&std::env::var("STROMA_PRUEBAS_PG").ok()?).expect("STROMA_PRUEBAS_PG debe ser una dirección postgres://");
    let all = Db::open_with(url.as_str(), Options { size: 1, ..Default::default() }).await.expect("STROMA_PRUEBAS_PG no responde");
    empty_database(&all, &format!("prueba_{name}")).await.expect("la base de prueba");
    url.set_path(&format!("prueba_{name}"));
    Some(Db::open_with(url.as_str(), Options { size: 4, ..Default::default() }).await.expect("la base de prueba no responde"))
}

/// An answer, already read.
#[derive(Debug, Clone)]
pub struct Answer {
    /// Its status.
    pub status: u16,
    /// Its headers.
    pub headers: HeaderMap,
    /// Its body.
    pub body: Vec<u8>,
}

impl Answer {
    /// The body as text.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
    /// The body read as JSON. A test stops when it is something else.
    pub fn json<T: DeserializeOwned>(&self) -> T {
        serde_json::from_slice(&self.body).unwrap_or_else(|e| panic!("{e} en: {}", self.text()))
    }
    /// A header, or an empty text.
    pub fn header(&self, name: &str) -> &str {
        crate::http::head(&self.headers, name).unwrap_or("")
    }
}

/// An application that answers at a real address of this machine, in the place of the service that your code calls. It stops when dropped.
///
/// ```no_run
/// # async fn e(fake: stroma::App) {
/// let clima = stroma::testing::serve(fake).await;
/// // Give `clima.url()` to your code, in the place of https://api.tienda.example...
/// # }
/// ```
pub async fn serve(app: crate::App) -> Served {
    open(app.into_router()).await
}

async fn open(app: Router) -> Served {
    let door = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("esta máquina tiene un puerto libre");
    let url = format!("http://{}", door.local_addr().expect("el puerto ya está abierto"));
    Served { url, task: tokio::spawn(async move { axum::serve(door, app).await }) }
}

/// What `serve` opened.
#[must_use = "se apaga al soltarlo: guárdalo mientras dure la prueba"]
pub struct Served {
    url: String,
    task: tokio::task::JoinHandle<std::io::Result<()>>,
}

impl Served {
    /// Its address, without a slash at the end.
    pub fn url(&self) -> &str {
        &self.url
    }
}

impl Drop for Served {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// A service of another company that answers what you say and remembers what it was asked. It stops when dropped.
///
/// ```no_run
/// # use stroma::serde_json::json;
/// # async fn e() {
/// let stripe = stroma::testing::Fake::start().await;
/// stripe.answer("POST /checkout/sessions", 200, json!({ "url": "https://checkout.stripe.com/c/pay/1" }));
/// // Your code calls `stripe.url()`...
/// let asked = stripe.asked();
/// assert_eq!(asked[0].field("mode"), "payment");
/// # }
/// ```
///
/// What nobody prepared is a `404`, so that a wrong address is noticed.
pub struct Fake {
    served: Served,
    told: Arc<Told>,
}

#[derive(Default)]
struct Told {
    answers: Mutex<Vec<(String, u16, serde_json::Value)>>,
    asked: Mutex<Vec<Asked>>,
}

/// One request that a `Fake` received.
#[derive(Debug, Clone)]
pub struct Asked {
    /// Such as `POST /token?a=1`.
    pub what: String,
    /// The headers.
    pub headers: HeaderMap,
    /// The body.
    pub body: Vec<u8>,
}

impl Asked {
    /// The body as JSON. It panics if it is not.
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|e| panic!("{}: {e}: {}", self.what, String::from_utf8_lossy(&self.body)))
    }
    /// A field of the form, or empty text.
    pub fn field(&self, name: &str) -> String {
        crate::http::pairs(&self.body).into_iter().find(|p| p.0 == name).map(|p| p.1).unwrap_or_default()
    }
    /// A header, or empty text.
    pub fn header(&self, name: &str) -> &str {
        crate::http::head(&self.headers, name).unwrap_or("")
    }
}

impl Fake {
    /// Opens it at a free port of this machine.
    pub async fn start() -> Self {
        let told = Arc::new(Told::default());
        let app = Router::new().fallback(Self::hears).with_state(told.clone());
        Self { served: open(app).await, told }
    }
    /// Its address, without a slash at the end.
    pub fn url(&self) -> &str {
        self.served.url()
    }
    /// What it answers to the requests that start like this, such as `GET /v1/`. The last one you said wins.
    pub fn answer(&self, what: &str, status: u16, body: serde_json::Value) {
        self.told.answers.lock().unwrap_or_else(PoisonError::into_inner).push((what.into(), status, body));
    }
    /// What it was asked since the last time you looked, in order.
    pub fn asked(&self) -> Vec<Asked> {
        std::mem::take(&mut *self.told.asked.lock().unwrap_or_else(PoisonError::into_inner))
    }
    async fn hears(State(me): State<Arc<Told>>, r: Request<Body>) -> axum::response::Response {
        let (p, body) = r.into_parts();
        let what = format!("{} {}", p.method, p.uri);
        let body = body.collect().await.map(|b| b.to_bytes().to_vec()).unwrap_or_default();
        let found = me.answers.lock().unwrap_or_else(PoisonError::into_inner).iter().rev().find(|a| what.starts_with(&a.0)).map(|a| (a.1, a.2.clone()));
        let (status, said) = found.unwrap_or_else(|| (404, serde_json::json!({ "error": format!("nadie preparó {what}") })));
        me.asked.lock().unwrap_or_else(PoisonError::into_inner).push(Asked { what, headers: p.headers, body });
        crate::http::json(status, &said)
    }
}

/// Talks to an application as a client would.
///
/// ```
/// # async fn e(app: stroma::App) {
/// let web = stroma::testing::Web::new(app);
/// let r = web.get("/tareas").header("authorization", "Bearer secreta").send().await;
/// assert_eq!(r.status, 200);
/// # }
/// ```
#[derive(Clone)]
pub struct Web(Router);

impl Web {
    /// The application, as `Program` would serve it.
    pub fn new(app: crate::App) -> Self {
        Self(app.into_router())
    }
    /// A request with any verb.
    pub fn call(&self, method: &str, path: &str) -> Call {
        Call {
            web: self.0.clone(),
            method: method.into(),
            path: path.into(),
            headers: vec![("host".into(), "localhost".into())],
            body: vec![],
            from: "127.0.0.1".into(),
        }
    }
    /// A `GET`.
    pub fn get(&self, path: &str) -> Call {
        self.call("GET", path)
    }
    /// A `POST`.
    pub fn post(&self, path: &str) -> Call {
        self.call("POST", path)
    }
}

/// A request that has not left yet.
pub struct Call {
    web: Router,
    method: String,
    path: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    from: String,
}

impl Call {
    /// The address that asks, instead of `127.0.0.1`.
    pub fn from(mut self, address: &str) -> Self {
        self.from = address.into();
        self
    }
    /// Puts a header, instead of the one with that name.
    pub fn header(mut self, name: &str, value: impl Into<String>) -> Self {
        self.headers.retain(|(k, _)| k != name);
        self.headers.push((name.into(), value.into()));
        self
    }
    /// A JSON body.
    pub fn json(mut self, body: serde_json::Value) -> Self {
        self.body = body.to_string().into_bytes();
        self.header("content-type", "application/json")
    }
    /// The body of a form.
    pub fn form(mut self, fields: &[(&str, &str)]) -> Self {
        self.body = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(fields).finish().into_bytes();
        self.header("content-type", "application/x-www-form-urlencoded")
    }
    /// Raw bytes.
    pub fn bytes(mut self, kind: &str, body: impl Into<Vec<u8>>) -> Self {
        self.body = body.into();
        self.header("content-type", kind)
    }
    /// Opens a WebSocket with the headers of this call, still without a port. When the application refuses it, the answer says why.
    ///
    /// ```
    /// # async fn e(web: stroma::testing::Web) {
    /// let mut ana = web.get("/sala").header("origin", "http://sitio.test").socket().await.unwrap();
    /// ana.send("hola").await;
    /// assert_eq!(ana.next().await.as_deref(), Some("hola"));
    /// # }
    /// ```
    pub async fn socket(self) -> Result<Socket, Answer> {
        let (near, far) = tokio::io::duplex(65_536);
        let peer = crate::address::Address(self.from.parse().expect("una dirección válida"));
        let app = self.web.map_request(move |mut r: Request<hyper::body::Incoming>| {
            r.extensions_mut().insert(peer);
            r
        });
        tokio::spawn(hyper::server::conn::http1::Builder::new().serve_connection(TokioIo::new(far), TowerToHyperService::new(app)).with_upgrades());
        let mut r = format!("ws://localhost{}", self.path).into_client_request().expect("una ruta válida");
        for (k, v) in &self.headers {
            let name: axum::http::HeaderName = k.parse().expect("una cabecera válida");
            r.headers_mut().insert(name, v.parse().expect("un valor válido"));
        }
        match client_async(r, near).await {
            Ok((s, _)) => Ok(Socket(s)),
            Err(WsError::Http(no)) => {
                let (p, body) = no.into_parts();
                Err(Answer { status: p.status.as_u16(), headers: p.headers, body: body.unwrap_or_default() })
            }
            Err(e) => panic!("el WebSocket no abrió: {e}"),
        }
    }

    /// Sends it.
    pub async fn send(self) -> Answer {
        let mut r = Request::builder().method(self.method.as_str()).uri(&self.path);
        for (k, v) in &self.headers {
            r = r.header(k, v);
        }
        let peer = crate::address::Address(self.from.parse().expect("una dirección válida"));
        let r = self.web.oneshot(r.extension(peer).body(Body::from(self.body)).expect("una petición válida")).await.expect("infalible");
        let (p, b) = r.into_parts();
        let status: StatusCode = p.status;
        Answer { status: status.as_u16(), headers: p.headers, body: b.collect().await.map(|b| b.to_bytes().to_vec()).unwrap_or_default() }
    }
}

/// An open WebSocket.
pub struct Socket(WebSocketStream<DuplexStream>);

impl Socket {
    /// Says something. A test stops when the other side is gone.
    pub async fn send(&mut self, text: &str) {
        self.0.send(Message::text(text)).await.expect("el WebSocket ya se cerró");
    }
    /// The next text, or nothing when the application says goodbye. A test stops after five seconds of silence.
    pub async fn next(&mut self) -> Option<String> {
        let one = async {
            loop {
                match self.0.next().await {
                    Some(Ok(Message::Text(t))) => return Some(t.to_string()),
                    Some(Ok(Message::Close(_)) | Err(_)) | None => return None,
                    Some(Ok(_)) => {}
                }
            }
        };
        tokio::time::timeout(std::time::Duration::from_secs(5), one).await.expect("nada llegó en cinco segundos")
    }
}
