//! The MCP server: it lists and calls the tools of a `Toolbox`, and a door decides who enters.
//! The protocol is the one of `rmcp`, the official library.

use std::future::Future;
use std::sync::Arc;

use axum::Router;
use axum::body::Body;
use axum::extract::Request;
use axum::http::request::Parts;
use axum::http::{Method, header};
use axum::response::{IntoResponse, Response};
use axum::routing::any;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation, ListToolsResult, PaginatedRequestParams, ServerCapabilities,
    ServerConfig, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::session::never::NeverSessionManager;
use rmcp::transport::streamable_http_server::{StreamableHttpServerConfig, StreamableHttpService};
use rmcp::{ErrorData, RoleServer, ServerHandler};

use crate::tools::{Cx, Reply, Tool, Toolbox, Tools};
use crate::{Problem, auth, http};

/// The door of the MCP server. `Open` and `Token` are ready, and `oauth::Login` asks the person.
pub trait Gate: Send + Sync + 'static {
    /// Says who it is and what they may do, or answers the request itself.
    fn enter(&self, req: &Parts) -> impl Future<Output = Result<Cx, Response>> + Send;
    /// If a tool appears in the list of who may not use it. Then the answer of `lacks` says how to get the permission.
    fn shows(&self, _tool: &Tool) -> bool {
        false
    }
    /// The answer when someone calls a tool without its permission. `None` tells the model in words.
    fn lacks(&self, _who: &Cx, _scope: &str) -> impl Future<Output = Option<Response>> + Send {
        async { None }
    }
}

/// Anyone enters. A tool with a scope stays out, because there is nobody to give it to.
#[derive(Debug, Clone, Copy)]
pub struct Open;

impl Gate for Open {
    async fn enter(&self, _: &Parts) -> Result<Cx, Response> {
        Ok(Cx::new())
    }
}

/// Asks for `Authorization: Bearer <secret>`. Read the secret from the environment, never from the code. An empty one lets nobody in.
#[derive(Clone)]
pub struct Token {
    /// What the client must send.
    pub secret: String,
    /// The permissions of who brings it. The tools that need another stay out.
    pub scopes: Vec<String>,
}

impl Gate for Token {
    async fn enter(&self, req: &Parts) -> Result<Cx, Response> {
        let given = http::bearer(&req.headers).unwrap_or("");
        if self.secret.is_empty() || !auth::same(given, &self.secret) {
            let p = Problem::new(401, "Hace falta un token válido.").header(header::WWW_AUTHENTICATE, "Bearer").header(header::CACHE_CONTROL, "no-store");
            return Err(p.into_response());
        }
        Ok(Cx::new().allow(self.scopes.clone()))
    }
}

/// A MCP server.
///
/// It keeps nothing between two requests, so any process can answer any of them.
///
/// ```no_run
/// # fn e(api: impl stroma::tools::Tools) {
/// use stroma::{App, mcp::{Mcp, Open}};
/// App::new("Tareas").merge(Mcp::new("Tareas", api, Open).at("/mcp"));
/// # }
/// ```
pub struct Mcp<G> {
    name: String,
    version: String,
    origin: String,
    tools: Toolbox,
    gate: G,
    max_body: usize,
}

impl<G: Gate> Mcp<G> {
    /// `name` is how it presents itself.
    pub fn new(name: &str, tools: impl Tools, gate: G) -> Self {
        Self { name: name.into(), version: "0.1.0".into(), origin: String::new(), tools: tools.tools(), gate, max_body: 1_048_576 }
    }
    /// The public address, such as `https://tienda.example`. Without it only this machine may call, which also stops other web pages.
    pub fn origin(mut self, o: &str) -> Self {
        self.origin = o.trim_end_matches('/').into();
        self
    }
    /// The version that it says.
    pub fn version(mut self, v: &str) -> Self {
        self.version = v.into();
        self
    }
    /// The largest request, in bytes. 1 MiB at first.
    pub fn max_body(mut self, n: usize) -> Self {
        self.max_body = n;
        self
    }

    /// The routes, for `App::merge`.
    pub fn at(self, path: &str) -> Router {
        let gate = Arc::new(self.gate);
        let info = Arc::new((Implementation::new(self.name, self.version), self.tools.clone(), {
            let gate = gate.clone();
            Box::new(move |t: &Tool| gate.shows(t)) as Box<dyn Fn(&Tool) -> bool + Send + Sync>
        }));
        let mut c = StreamableHttpServerConfig::default().with_legacy_session_mode(false).with_json_response(true).with_max_request_body_bytes(self.max_body);
        if self.origin.is_empty() {
            c = c.with_allowed_origins(["http://localhost:*", "http://127.0.0.1:*"]);
        } else {
            let host = self.origin.split_once("://").map_or(self.origin.as_str(), |x| x.1).to_string();
            let with_port =
                if host.contains(':') { self.origin.clone() } else { format!("{}:{}", self.origin, if self.origin.starts_with("https") { 443 } else { 80 }) };
            c = c.with_allowed_hosts([host]).with_allowed_origins([with_port]);
        }
        let service = StreamableHttpService::new(move || Ok(Server(info.clone())), Arc::new(NeverSessionManager::default()), c);
        let (tools, max) = (self.tools, self.max_body);
        Router::new().route(
            path,
            any(move |req: Request| {
                let (gate, tools, service) = (gate.clone(), tools.clone(), service.clone());
                async move { answer(&*gate, &tools, service, max, req).await.unwrap_or_else(|r| r) }
            }),
        )
    }
}

async fn answer<G: Gate>(
    gate: &G,
    tools: &Toolbox,
    service: StreamableHttpService<Server, NeverSessionManager>,
    max: usize,
    req: Request,
) -> Result<Response, Response> {
    let (mut parts, body) = req.into_parts();
    let who = gate.enter(&parts).await?;
    let body = axum::body::to_bytes(body, max).await.map_err(|_| Problem::new(413, "El cuerpo es demasiado grande.").into_response())?;
    // Before the protocol answers, a client without the permission gets the HTTP answer that sends it to ask the person...
    if parts.method == Method::POST
        && let Some(t) = called(&body).and_then(|n| tools.get(&n))
        && !who.may(&t.scope)
        && let Some(r) = gate.lacks(&who, &t.scope).await
    {
        return Err(r);
    }
    parts.extensions.insert(who);
    Ok(service.handle(Request::from_parts(parts, Body::from(body))).await.map(Body::new))
}

/// The tool that a request calls.
fn called(body: &[u8]) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Call {
        method: String,
        params: Option<Params>,
    }
    #[derive(serde::Deserialize)]
    struct Params {
        name: Option<String>,
    }
    let c: Call = serde_json::from_slice(body).ok()?;
    (c.method == "tools/call").then_some(c.params?.name?)
}

type About = (Implementation, Toolbox, Box<dyn Fn(&Tool) -> bool + Send + Sync>);

#[derive(Clone)]
struct Server(Arc<About>);

impl Server {
    fn who(cx: &RequestContext<RoleServer>) -> Cx {
        cx.extensions.get::<Parts>().and_then(|p| p.extensions.get::<Cx>()).cloned().unwrap_or_default()
    }
    fn sees(&self, t: &Tool, who: &Cx) -> bool {
        who.may(&t.scope) || self.0.2(t)
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_server_info(self.0.0.clone())
    }

    async fn list_tools(&self, _: Option<PaginatedRequestParams>, cx: RequestContext<RoleServer>) -> Result<ListToolsResult, ErrorData> {
        let who = Self::who(&cx);
        let tools = self
            .0
            .1
            .list()
            .filter(|t| self.sees(t, &who))
            .map(|t| {
                let notes = ToolAnnotations::new().read_only(t.read_only).destructive(t.destructive);
                rmcp::model::Tool::new(t.name.clone(), t.description.clone(), t.input_schema.clone()).with_annotations(notes)
            })
            .collect();
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(&self, r: CallToolRequestParams, cx: RequestContext<RoleServer>) -> Result<CallToolResponse, ErrorData> {
        let who = Self::who(&cx);
        let reply = match self.0.1.get(&r.name) {
            // A tool that does not appear does not exist either...
            Some(t) if !self.sees(t, &who) => Reply::error(format!("No existe la herramienta `{}`.", r.name)),
            _ => self.0.1.call(&r.name, r.arguments.map_or(serde_json::Value::Null, Into::into), &who).await,
        };
        let content = vec![ContentBlock::text(reply.text)];
        Ok(if reply.is_error { CallToolResult::error(content) } else { CallToolResult::success(content) }.into())
    }
}
