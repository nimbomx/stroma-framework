//! The application: modules on their paths, each behind its guard.

use std::future::Future;
use std::marker::PhantomData;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Router;
use axum::extract::{DefaultBodyLimit, Request};
use axum::handler::Handler;
use axum::http::request::Parts;
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{MethodFilter, on};
use bytes::Bytes;
use tower_http::catch_panic::CatchPanicLayer;

use crate::address::{self, Address, PerAddress};
use crate::auth::Setup;
use crate::body;
use crate::compress::Compress;
use crate::openapi::{self, Endpoint};
use crate::{Problem, http, page};

/// Decides who may pass, before the module runs.
pub trait Guard: Send + Sync + 'static {
    /// What the module receives: who asks.
    type Who: Clone + Send + Sync + 'static;
    /// Says who it is, or answers the request itself.
    fn enter(&self, req: &mut Parts) -> impl Future<Output = Result<Self::Who, Response>> + Send;
}

/// What `#[api]` writes for the routes of a module.
pub trait Routes: Sized {
    /// Who the routes need to know, or `()` when they are open.
    type Who: Clone + Send + Sync + 'static;
    /// The routes, ready to mount.
    fn routes(self) -> Module<Self::Who>;
    /// Puts the routes behind `guard`. A module that asks who it is cannot be mounted without this.
    fn guard<G: Guard<Who = Self::Who>>(self, guard: G) -> Module<()> {
        self.routes().behind(guard)
    }
    /// Puts open routes behind any guard.
    fn only<G: Guard>(self, guard: G) -> Module<()> {
        self.routes().behind(guard)
    }
}

/// A group of routes. `Who` is what it still needs from a guard.
pub struct Module<Who = ()> {
    router: Router,
    endpoints: Vec<Endpoint>,
    summary: String,
    who: PhantomData<fn(Who)>,
}

impl<Who: Clone + Send + Sync + 'static> Module<Who> {
    /// Without routes yet. `#[api]` is the usual way to make one.
    pub fn new(summary: &str) -> Self {
        Self { router: Router::new(), endpoints: vec![], summary: summary.into(), who: PhantomData }
    }

    #[doc(hidden)]
    pub fn route<H: Handler<T, ()>, T: 'static>(mut self, e: Endpoint, h: H) -> Self {
        let verb = match e.method {
            Method::GET => MethodFilter::GET,
            Method::POST => MethodFilter::POST,
            Method::PUT => MethodFilter::PUT,
            Method::PATCH => MethodFilter::PATCH,
            _ => MethodFilter::DELETE,
        };
        self.router = self.router.route(&e.path, on(verb, h));
        self.endpoints.push(e);
        self
    }

    /// Adds a router of axum. Its routes work, and do not appear in the documentation.
    pub fn merge(mut self, router: Router) -> Self {
        self.router = self.router.merge(router);
        self
    }

    /// The largest body that these routes take, in bytes.
    pub fn max_body(mut self, bytes: usize) -> Self {
        self.router = self.router.layer(DefaultBodyLimit::max(bytes));
        self
    }

    /// Lets the module know something else that comes in the request extensions.
    pub fn layer_fn<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(Request, Next) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = Response> + Send + 'static,
    {
        self.router = self.router.layer(middleware::from_fn(f));
        self
    }

    fn behind<G: Guard>(self, guard: G) -> Module<()> {
        let guard = Arc::new(guard);
        let layer = middleware::from_fn(move |req: Request, next: Next| {
            let guard = guard.clone();
            async move {
                let (mut parts, body) = req.into_parts();
                match guard.enter(&mut parts).await {
                    Ok(who) => {
                        parts.extensions.insert(http::Who(who));
                        next.run(Request::from_parts(parts, body)).await
                    }
                    Err(answer) => answer,
                }
            }
        });
        // `route_layer` lets an address that does not exist stay a 404...
        let router = if self.endpoints.is_empty() { self.router.layer(layer) } else { self.router.route_layer(layer) };
        Module { router, endpoints: self.endpoints.into_iter().map(Endpoint::guarded).collect(), summary: self.summary, who: PhantomData }
    }
}

impl<Who: Clone + Send + Sync + 'static> Routes for Module<Who> {
    type Who = Who;
    fn routes(self) -> Module<Who> {
        self
    }
}

/// How a project draws what went wrong.
type Draw = Arc<dyn Fn(&Problem, &Asked) -> Response + Send + Sync>;

/// What a person asked for when something went wrong. `App::error_page_for` gives it.
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct Asked {
    /// The path, without the query.
    pub path: String,
    /// The page of this site where they were, with its query, to offer them the way back. The browser says it, and not always.
    pub back: Option<String>,
}

impl Asked {
    fn of(r: &Request) -> Self {
        let path = r.uri().path().to_string();
        // Only from here: an address of another site could be a trap...
        let back = http::head(r.headers(), "referer").and_then(|from| {
            let from: axum::http::Uri = from.parse().ok()?;
            let here = r.uri().authority().map(|a| a.as_str()).or_else(|| http::head(r.headers(), "host"))?;
            let back = http::local_path(from.path_and_query()?.as_str(), "");
            (from.authority()?.as_str() == here && !back.is_empty() && (back != path || r.method() == Method::POST)).then_some(back)
        });
        Self { path, back }
    }
}

/// Something that wraps every route.
type Layer = Box<dyn FnOnce(Router) -> Router + Send + Sync>;

/// The whole application. `main` builds it, and the tests call it without a port.
pub struct App {
    title: String,
    version: String,
    router: Router,
    endpoints: Vec<Endpoint>,
    shared: Vec<openapi::Describe>,
    timeout: Duration,
    max_body: usize,
    log: bool,
    proxies: usize,
    per_address: Option<PerAddress>,
    compress: Compress,
    https: Duration,
    setup: Option<Setup>,
    drawn: Draw,
    lost: Option<Bytes>,
    layers: Vec<Layer>,
}

impl App {
    /// An application without routes.
    pub fn new(title: &str) -> Self {
        Self {
            title: title.into(),
            version: "1.0.0".into(),
            router: Router::new(),
            endpoints: vec![],
            shared: vec![],
            timeout: Duration::from_secs(30),
            max_body: 1_048_576,
            log: true,
            proxies: 0,
            per_address: None,
            compress: Compress::Safe,
            https: Duration::from_secs(180 * 24 * 3600),
            setup: None,
            drawn: Arc::new(|p, _| page::error(p)),
            lost: None,
            layers: vec![],
        }
    }

    /// Puts a module on `path`. It does not compile while the module still needs a guard.
    pub fn mount<R: Routes<Who = ()>>(mut self, path: &str, module: R) -> Self {
        let m = module.routes();
        self.router = if path == "/" { self.router.merge(m.router) } else { self.router.nest(path, m.router) };
        self.endpoints.extend(m.endpoints.into_iter().map(|e| e.under(path)));
        self
    }

    /// Adds a router of axum, for what does not fit in a module.
    pub fn merge(mut self, router: Router) -> Self {
        self.router = self.router.merge(router);
        self
    }

    /// Answers what no route does.
    pub fn fallback<H: Handler<T, ()>, T: 'static>(mut self, h: H) -> Self {
        self.router = self.router.fallback(h);
        self
    }

    /// Draws every `Problem` as a page of yours for whoever asks from the address bar, a link or a form. Programs still receive JSON.
    /// It also draws the address that does not exist. The status, and headers such as `Retry-After`, stay as they were.
    /// Without this, they see `page::error`, with the look of Stroma.
    ///
    /// ```
    /// use stroma::{App, maud::html};
    /// let app = App::new("Tienda").error_page(|p| html! { h1 { "No se pudo" } p { (p.detail) } });
    /// ```
    pub fn error_page<R: IntoResponse>(self, draw: impl Fn(&Problem) -> R + Send + Sync + 'static) -> Self {
        self.error_page_for(move |p, _| draw(p))
    }

    /// The same, with what they asked for, to offer them where to go.
    ///
    /// ```
    /// use stroma::{App, maud::html};
    /// let app = App::new("Tienda").error_page_for(|p, asked| html! {
    ///     h1 { "No se pudo" }
    ///     p { (p.detail) }
    ///     a href=(asked.back.as_deref().unwrap_or("/")) { "Regresar" }
    /// });
    /// ```
    pub fn error_page_for<R: IntoResponse>(mut self, draw: impl Fn(&Problem, &Asked) -> R + Send + Sync + 'static) -> Self {
        self.drawn = Arc::new(move |p, asked| draw(p, asked).into_response());
        self
    }

    /// The HTML that a person sees when an address does not exist, whole and as it is: `.not_found(include_str!("404.html"))`.
    /// It wins over `error_page`. `stroma add 404` writes the file, ready to change.
    pub fn not_found(mut self, html: impl Into<Bytes>) -> Self {
        self.lost = Some(html.into());
        self
    }

    /// The version that the documentation shows.
    pub fn version(mut self, v: &str) -> Self {
        self.version = v.into();
        self
    }

    /// How long an answer may take to start. 30 seconds at first.
    pub fn timeout(mut self, t: Duration) -> Self {
        self.timeout = t;
        self
    }

    /// The largest body that a route takes. 1 MiB at first.
    pub fn max_body(mut self, bytes: usize) -> Self {
        self.max_body = bytes;
        self
    }

    /// How many proxies of yours stand between the person and this program, to know which address asks. None at first.
    /// With a number larger than the real one, anybody can pretend to be another address.
    pub fn proxies(mut self, n: usize) -> Self {
        self.proxies = n;
        self
    }

    /// Answers 429 to the address that asks too much. Behind a proxy, call `proxies` too, or everybody will count as one.
    ///
    /// ```
    /// use stroma::{App, address::PerAddress, cache::Cache};
    /// let app = App::new("Tienda").proxies(1).per_address(PerAddress::new(&Cache::memory()).all(600, 60).writes("/acceso", 20, 60));
    /// ```
    pub fn per_address(mut self, rules: PerAddress) -> Self {
        self.per_address = Some(rules);
        self
    }

    /// Which answers travel compressed. At first, only those that cannot hold a secret.
    pub fn compress(mut self, which: Compress) -> Self {
        self.compress = which;
        self
    }

    /// Puts at `/setup` the page of the first account, and takes there whoever opens a page while it is missing.
    /// See `Accounts::first_access`.
    pub fn setup(mut self, page: Setup) -> Self {
        // As a service, because around a route axum adds `Allow` to every answer, and that would say that it is there once it is over...
        self.router = self.router.nest_service("/setup", page.clone().routes().router.method_not_allowed_fallback(wrong_method));
        self.setup = Some(page);
        self
    }
    pub(crate) fn first(&self) -> Option<Setup> {
        self.setup.clone()
    }

    /// How long a browser remembers to come only with https, once it came that way. 180 days at first, and nothing with `Duration::ZERO`.
    /// It is said only behind one of your `proxies` that marks the request with `X-Forwarded-Proto: https`, and only for this very address.
    pub fn remember_https(mut self, t: Duration) -> Self {
        self.https = t;
        self
    }

    /// Runs `f` around every request, also those that no route answers. The last one that you add receives the request first.
    /// `Module::layer_fn` does it for one module, and does not see an `OPTIONS` that the module has no route for.
    pub fn layer_fn<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(Request, Next) -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = Response> + Send + 'static,
    {
        self.layers.push(Box::new(move |r| r.layer(middleware::from_fn(f))));
        self
    }

    /// Turns off the line that each request leaves in the log.
    pub fn quiet(mut self) -> Self {
        self.log = false;
        self
    }

    /// Publishes `/openapi.json` and `/api.md`, with every module mounted before this call.
    pub fn docs(mut self) -> Self {
        let doc = Bytes::from(self.openapi().to_string());
        let md = Bytes::from(self.markdown());
        self.router = self
            .router
            .route("/openapi.json", axum::routing::get(move || async move { ([("content-type", "application/json")], doc) }))
            .route("/api.md", axum::routing::get(move || async move { ([("content-type", "text/markdown; charset=utf-8")], md) }));
        self
    }

    /// Answers `GET /up`: 200 when `problem` finds nothing wrong, and 503 when it does. The reason goes to the log.
    pub fn health<F, Fut>(mut self, problem: F) -> Self
    where
        F: Fn() -> Fut + Clone + Send + Sync + 'static,
        Fut: Future<Output = Option<String>> + Send + 'static,
    {
        self.router = self.router.route(
            "/up",
            axum::routing::get(move || async move {
                match problem().await {
                    None => http::text(200, "ok".into()),
                    Some(why) => {
                        tracing::error!("GET /up: {why}");
                        http::text(503, "no disponible".into())
                    }
                }
            }),
        );
        self
    }

    /// Every route with its documentation.
    pub fn endpoints(&self) -> &[Endpoint] {
        &self.endpoints
    }

    /// Every route on a line, for a terminal.
    pub fn routes_text(&self) -> String {
        self.endpoints.iter().map(|e| format!("{:<7} {:<40} {}\n", e.method.as_str(), e.path, e.summary)).collect()
    }

    /// Adds `T` to the data that the documentation and `stroma types` describe, for what a page gives to an island and no route
    /// answers. For many, a tuple: `shares::<(Week, Service)>()`. Say it before `docs`.
    pub fn shares<T: schemars::JsonSchema>(mut self) -> Self {
        self.shared.push(|g| g.subschema_for::<T>());
        self
    }

    /// The OpenAPI document.
    pub fn openapi(&self) -> serde_json::Value {
        openapi::document(&self.endpoints, &self.shared, &self.title, &self.version, "")
    }

    /// The API as Markdown.
    pub fn markdown(&self) -> String {
        openapi::markdown(&self.endpoints, &self.title, "")
    }

    /// The router of axum, with what every application needs: time and size limits, a log, and an answer when something breaks.
    pub fn into_router(self) -> Router {
        let https = (self.proxies > 0 && !self.https.is_zero()).then(|| HeaderValue::from_str(&format!("max-age={}", self.https.as_secs())).ok()).flatten();
        let every = Arc::new(Every {
            timeout: self.timeout,
            log: self.log,
            proxies: self.proxies,
            rules: self.per_address,
            compress: self.compress,
            https,
            setup: self.setup,
            drawn: self.drawn,
            lost: self.lost,
        });
        let queries = std::env::var("STROMA_CONSULTAS").is_ok_and(|v| v == "1");
        let router = self.router.method_not_allowed_fallback(wrong_method);
        let router = match every.setup.clone() {
            // Over the whole router, so `/setup` ends the same way as an address that never existed, with any method...
            Some(s) => router.layer(middleware::from_fn(move |req: Request, next: Next| {
                let s = s.is_here(&req).then(|| s.clone());
                async move {
                    if let Some(s) = s
                        && s.is_over().await
                    {
                        StatusCode::NOT_FOUND.into_response()
                    } else {
                        next.run(req).await
                    }
                }
            })),
            None => router,
        };
        let router = self.layers.into_iter().fold(router, |r, wrap| wrap(r));
        router
            .layer(DefaultBodyLimit::max(self.max_body))
            .layer(CatchPanicLayer::custom(|_| Problem::internal("un panic detuvo una petición").into_response()))
            .layer(middleware::from_fn(move |req, next| around(req, next, every.clone())))
            .layer(tower::util::option_layer(queries.then(|| middleware::from_fn(told))))
    }
}

async fn wrong_method() -> Problem {
    Problem::new(405, "Esa dirección no acepta este método.")
}

/// What `App` does around every request.
struct Every {
    timeout: Duration,
    log: bool,
    proxies: usize,
    rules: Option<PerAddress>,
    compress: Compress,
    https: Option<HeaderValue>,
    setup: Option<Setup>,
    drawn: Draw,
    lost: Option<Bytes>,
}

/// What an address that does not exist says.
pub(crate) const WRONG: &str = "Revisa que la dirección esté bien escrita.";

/// The page of what went wrong, in the place of its JSON.
fn redraw(old: Response, asked: &Asked, draw: &Draw, lost: Option<&Bytes>) -> Response {
    let (mut head, body) = old.into_parts();
    let Some(problem) = head.extensions.remove::<Problem>() else { return Response::from_parts(head, body) };
    let mut page = match lost.filter(|_| head.status == StatusCode::NOT_FOUND) {
        Some(html) => Html(html.clone()).into_response(),
        None => draw(&problem, asked),
    };
    *page.status_mut() = head.status;
    for gone in [header::CONTENT_TYPE, header::CONTENT_LENGTH, header::CONTENT_ENCODING] {
        head.headers.remove(gone);
    }
    let h = page.headers_mut();
    for (k, v) in &head.headers {
        h.append(k, v.clone());
    }
    h.append(header::VARY, HeaderValue::from_static("accept"));
    h.entry(header::CACHE_CONTROL).or_insert(HeaderValue::from_static("no-store"));
    page
}

/// Writes in the log which queries each request made.
async fn told(req: Request, next: Next) -> Response {
    let (method, path) = (req.method().clone(), req.uri().path().to_string());
    let (answer, seen) = crate::db::watch(next.run(req)).await;
    if !seen.is_empty() {
        tracing::info!("{method} {path}: {}", crate::db::watch::summary(&seen));
    }
    answer
}

async fn around(mut req: Request, next: Next, every: Arc<Every>) -> Response {
    let Every { timeout, log, proxies, rules, compress, https, setup, drawn, lost } = &*every;
    let (timeout, proxies) = (*timeout, *proxies);
    let start = Instant::now();
    if let Some(Address(p)) = req.extensions().get().copied() {
        let real = address::seen(p, req.headers(), proxies);
        // In its place: one more value would make every request ask for more memory...
        req.extensions_mut().get_mut::<Address>().into_iter().for_each(|a| *a = real);
    }
    // A browser would also apply it to every other program of this machine...
    let https = https.as_ref().filter(|_| {
        http::head(req.headers(), "x-forwarded-proto") == Some("https") && !http::head(req.headers(), "host").is_some_and(|h| h.starts_with("localhost"))
    });
    // A browser asks for HTML by name when it opens a page, and a script or a program does not...
    let person = http::head(req.headers(), "accept").is_some_and(|a| a.contains("text/html")).then(|| Asked::of(&req));
    // Only while developing: each form would pay for it...
    let form = cfg!(debug_assertions) && person.is_some() && *req.method() == axum::http::Method::POST;
    let form_from = form.then(|| http::head(req.headers(), "host").unwrap_or_default().to_string());
    let rest = body::keep(&mut req);
    let shown = (*log && tracing::enabled!(tracing::Level::INFO)).then(|| {
        // Without the query, which may carry personal data...
        (req.method().clone(), req.uri().path().to_string(), http::head(req.headers(), "x-request-id").unwrap_or("").to_string())
    });
    let limited = match (rules, req.extensions().get().copied()) {
        // Boxed, because most requests have no rules and would carry its room for nothing...
        (Some(r), Some(a)) => {
            let (method, path) = (req.method().clone(), req.uri().path().to_string());
            tokio::time::timeout(timeout, Box::pin(r.check(a, &method, &path))).await.map(Result::err)
        }
        _ => Ok(None),
    };
    let late = || Problem::new(504, "La respuesta tardó demasiado.").into_response();
    let limited = match setup {
        Some(s) if matches!(limited, Ok(None)) && s.may_take(&req) => tokio::time::timeout(timeout, Box::pin(s.take())).await,
        _ => limited.map(|no| no.map(IntoResponse::into_response)),
    };
    let mut answer = match limited {
        // Boxed, for the same reason...
        Ok(None) if compress.wants(req.headers()) => tokio::time::timeout(timeout, Box::pin(compress.run(req, next))).await.unwrap_or_else(|_| late()),
        Ok(None) => tokio::time::timeout(timeout, next.run(req)).await.unwrap_or_else(|_| late()),
        Ok(Some(instead)) => instead,
        Err(_) => late(),
    };
    if let Some(host) = form_from.filter(|h| http::stops_at_the_door(&answer, h)) {
        tracing::warn!(
            "{host}: un formulario terminó con un desvío a otro sitio. Si su página lleva `form-action 'self'`, el navegador lo detiene sin avisar: usa `http::leave`"
        );
    }
    if let Some(rest) = rest.filter(|_| !answer.status().is_success()) {
        // Boxed, like everything here that few requests need...
        Box::pin(rest.finish()).await;
    }
    // What axum answers when no route does. A program gets the same JSON as from any other error...
    if answer.status() == StatusCode::NOT_FOUND && !answer.headers().contains_key(header::CONTENT_TYPE) && axum::body::HttpBody::is_end_stream(answer.body()) {
        let mut said = Problem::new(404, WRONG).into_response();
        for (k, v) in answer.headers().iter().filter(|(k, _)| *k != header::CONTENT_LENGTH) {
            said.headers_mut().append(k, v.clone());
        }
        answer = said;
    }
    if let Some(asked) = person.filter(|_| answer.status().is_client_error() || answer.status().is_server_error()) {
        answer = redraw(answer, &asked, drawn, lost.as_ref());
    }
    if let Some(v) = https {
        answer.headers_mut().entry(header::STRICT_TRANSPORT_SECURITY).or_insert_with(|| v.clone());
    }
    if let Some((method, path, id)) = shown {
        let us = start.elapsed().as_micros() as u64;
        tracing::info!(%method, path, status = answer.status().as_u16(), us, id, "petición");
    }
    answer
}
