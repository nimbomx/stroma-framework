//! The login of an agent with the accounts of `auth`: OAuth 2.1 with PKCE, open registration and a page where the person approves.
//!
//! Each approval hangs from a token of the account, which the person sees in their list: deleting it, resetting the password or
//! turning off the account disconnects the agent.

use std::sync::Arc;

use axum::Router;
use axum::extract::{RawQuery, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use maud::{DOCTYPE, Html, html};
use serde::Serialize;
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::auth::{Accounts, Fault, Identity, User, fingerprint, same, secret};
use crate::db::{Db, Error, Migrations};
use crate::mcp::Gate;
use crate::tools::{Cx, Tool};
use crate::ui::Theme;
use crate::{Problem, Row, http, sql};

const CODE_LIFE: i64 = 300;
const ACCESS_LIFE: i64 = 3_600;
const REFRESH_LIFE: i64 = 2_592_000;
const MAX_UNUSED: i64 = 500;

/// Its tables. They go after those of `auth`.
pub fn migrations() -> Migrations {
    Migrations::new("stroma.oauth").step(
        "oauth",
        "CREATE TABLE oauth_clients (
            seq {id},
            id TEXT NOT NULL UNIQUE,
            name TEXT NOT NULL,
            redirects TEXT NOT NULL,
            created_at {int} NOT NULL
        );
        CREATE TABLE oauth_grants (
            id {id},
            client_id TEXT NOT NULL REFERENCES oauth_clients(id) ON DELETE CASCADE,
            anchor TEXT NOT NULL UNIQUE,
            resource TEXT NOT NULL,
            created_at {int} NOT NULL
        );
        CREATE INDEX oauth_grants_client ON oauth_grants (client_id);
        CREATE TABLE oauth_codes (
            hash TEXT PRIMARY KEY,
            grant_id {int} NOT NULL REFERENCES oauth_grants(id) ON DELETE CASCADE,
            redirect TEXT NOT NULL,
            challenge TEXT NOT NULL,
            expires_at {int} NOT NULL,
            used {bool} NOT NULL DEFAULT FALSE
        );
        CREATE TABLE oauth_tokens (
            hash TEXT PRIMARY KEY,
            grant_id {int} NOT NULL REFERENCES oauth_grants(id) ON DELETE CASCADE,
            kind TEXT NOT NULL,
            expires_at {int} NOT NULL,
            used {bool} NOT NULL DEFAULT FALSE
        );
        CREATE INDEX oauth_tokens_grant ON oauth_tokens (grant_id)",
    )
}

/// One permission that a person can give to an agent. `name` is an ability of `auth::Rules`.
#[derive(Debug, Clone)]
pub struct Scope {
    name: String,
    text: String,
    basic: bool,
    confirm: bool,
}

impl Scope {
    /// `text` says what it allows, in words for the person: `Ver tus tareas`.
    pub fn new(name: &str, text: &str) -> Self {
        Self { name: name.into(), text: text.into(), basic: true, confirm: false }
    }
    /// Asks for a recent password before giving this permission when `Login::confirm_after` is set.
    pub fn confirm_password(mut self) -> Self {
        self.confirm = true;
        self
    }
    /// It is only given when the agent asks for it by name. For what cannot be undone.
    pub fn only_if_asked(mut self) -> Self {
        self.basic = false;
        self.confirm = true;
        self
    }
}

struct Inner {
    accounts: Accounts,
    name: String,
    path: String,
    scopes: Vec<Scope>,
    sign_in: String,
    css: String,
    confirm: i64,
}

/// The door of a MCP server with login, and the pages where an agent gets in. Cloning it is cheap.
///
/// ```no_run
/// # fn e(accounts: stroma::auth::Accounts, api: impl stroma::tools::Tools) {
/// use stroma::{App, mcp::Mcp, oauth::{Login, Scope}};
/// let login = Login::new(&accounts, "Tareas", "/mcp", vec![Scope::new("ver", "Ver tus tareas")]);
/// App::new("Tareas").merge(login.site()).merge(Mcp::new("Tareas", api, login).origin("https://tienda.example").at("/mcp"));
/// # }
/// ```
#[derive(Clone)]
pub struct Login(Arc<Inner>);

/// What an agent asked for, already checked.
struct Request {
    client: String,
    agent: String,
    redirect: String,
    challenge: String,
    state: String,
    scopes: Vec<String>,
}

enum Refusal {
    /// The client or its address cannot be trusted, so the error stays on this site.
    Here(&'static str),
    /// The error goes back to the client.
    Back(String),
    Down,
}
impl From<Error> for Refusal {
    fn from(_: Error) -> Self {
        Self::Down
    }
}

#[derive(Serialize)]
struct Issued {
    access_token: String,
    token_type: &'static str,
    expires_in: i64,
    refresh_token: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    scope: String,
}

enum Trade {
    Refused(&'static str),
    Down,
}
impl From<Error> for Trade {
    fn from(_: Error) -> Self {
        Self::Down
    }
}

type Pairs = Vec<(String, String)>;

fn pairs(s: &str) -> Pairs {
    url::form_urlencoded::parse(s.as_bytes()).into_owned().collect()
}
fn field<'a>(p: &'a Pairs, name: &str) -> &'a str {
    p.iter().find(|(k, _)| k == name).map_or("", |(_, v)| v)
}

impl Login {
    /// `path` is where the MCP server is. The person only gives permissions that they have.
    pub fn new(accounts: &Accounts, name: &str, path: &str, scopes: Vec<Scope>) -> Self {
        Self(Arc::new(Inner {
            accounts: accounts.clone(),
            name: name.into(),
            path: path.into(),
            scopes,
            sign_in: String::new(),
            css: Theme::default().css(),
            confirm: 0,
        }))
    }
    fn change(self, f: impl FnOnce(&mut Inner)) -> Self {
        let i = &self.0;
        let mut i = Inner {
            accounts: i.accounts.clone(),
            name: i.name.clone(),
            path: i.path.clone(),
            scopes: i.scopes.clone(),
            sign_in: i.sign_in.clone(),
            css: i.css.clone(),
            confirm: i.confirm,
        };
        f(&mut i);
        Self(Arc::new(i))
    }
    /// The page of the application to sign in, such as `/acceso/entrar`. It gets where to go back in `volver`.
    pub fn sign_in(self, path: &str) -> Self {
        self.change(|i| i.sign_in = path.into())
    }
    /// The look of the project.
    pub fn theme(self, t: &Theme) -> Self {
        self.change(|i| i.css = t.css())
    }

    /// Asks for the password again before giving a permission marked `confirm_password` or `only_if_asked`,
    /// unless the person wrote it in the last `seconds`.
    /// It stops a program that finds the session of the browser open.
    pub fn confirm_after(self, seconds: i64) -> Self {
        self.change(|i| i.confirm = seconds)
    }

    /// The addresses that a client looks for on its own: metadata, registration, approval and tokens. For `App::merge`.
    pub fn site(&self) -> Router {
        Router::new()
            .route("/.well-known/oauth-protected-resource", get(resource_meta))
            .route(&format!("/.well-known/oauth-protected-resource{}", self.0.path), get(resource_meta))
            .route("/.well-known/oauth-authorization-server", get(server_meta))
            .route("/oauth/registro", post(register))
            .route("/oauth/autorizar", get(ask).post(decide))
            .route("/oauth/entrar", post(enter))
            .route("/oauth/token", post(token))
            .with_state(self.clone())
    }

    fn origin(&self) -> &str {
        self.0.accounts.rules().origin()
    }
    fn db(&self) -> &Db {
        self.0.accounts.db()
    }
    fn resource(&self) -> String {
        format!("{}{}", self.origin(), self.0.path)
    }
    fn names(&self) -> Vec<&str> {
        self.0.scopes.iter().map(|s| s.name.as_str()).collect()
    }
    fn basic(&self) -> String {
        self.0.scopes.iter().filter(|s| s.basic).map(|s| s.name.as_str()).collect::<Vec<_>>().join(" ")
    }

    /// The answer that tells a client where to sign in. `why` must be ASCII and without quotes.
    fn challenge(&self, status: u16, scope: &str, error: &str, why: &str) -> Response {
        let mut head = String::from("Bearer ");
        for (k, v) in [("error", error), ("error_description", why), ("scope", scope)] {
            if !v.is_empty() {
                head += &format!("{k}=\"{v}\", ");
            }
        }
        head += &format!("resource_metadata=\"{}/.well-known/oauth-protected-resource{}\"", self.origin(), self.0.path);
        let text = if status == 401 { "Inicia sesión para usar este servidor.".to_string() } else { format!("Falta el permiso `{scope}`.") };
        Problem::new(status, text).header(header::WWW_AUTHENTICATE, &head).header(header::CACHE_CONTROL, "no-store").into_response()
    }

    /// Who sent a request: the person that approved the agent, or the owner of a token of `auth`.
    /// Without either, the answer sends the client to sign in. For your own routes that agents call.
    pub async fn identify(&self, h: &HeaderMap) -> Result<Identity, Response> {
        let Some(t) = http::bearer(h) else { return Err(self.challenge(401, &self.basic(), "", "")) };
        let found = async {
            match self.access(t).await? {
                Some(who) => Ok(Some(who)),
                None => self.0.accounts.token(t).await,
            }
        };
        match found.await {
            Ok(Some(who)) if who.user.temporary => Err(Problem::new(403, "Primero cambia tu contraseña temporal.").into_response()),
            Ok(Some(who)) => Ok(who),
            Ok(None) => Err(self.challenge(401, &self.basic(), "invalid_token", "")),
            Err(e) => Err(e.into_response()),
        }
    }

    /// The client's address with the answer added. `iss` says which server answered (RFC 9207).
    fn back(&self, redirect: &str, state: &str, key: &str, value: &str) -> String {
        let mut u = format!("{redirect}{}{key}={}", if redirect.contains('?') { '&' } else { '?' }, http::encode(value));
        if !state.is_empty() {
            u += &format!("&state={}", http::encode(state));
        }
        u + &format!("&iss={}", http::encode(self.origin()))
    }

    async fn read(&self, p: &Pairs) -> Result<Request, Refusal> {
        let client = field(p, "client_id").to_string();
        let found: Option<(String, String)> = sql!("SELECT name, redirects FROM oauth_clients WHERE id = {client}").opt(self.db()).await?;
        let Some((agent, known)) = found else { return Err(Refusal::Here("Este agente no está registrado.")) };
        let redirect = field(p, "redirect_uri").to_string();
        let known: Vec<String> = serde_json::from_str(&known).unwrap_or_default();
        if !valid_redirect(&redirect) || !known.iter().any(|r| same_redirect(r, &redirect)) {
            return Err(Refusal::Here("El agente pidió volver a una dirección que no registró."));
        }
        let state = field(p, "state").to_string();
        let no = |e: &str| Refusal::Back(self.back(&redirect, &state, "error", e));
        if field(p, "response_type") != "code" {
            return Err(no("unsupported_response_type"));
        }
        let challenge = field(p, "code_challenge").to_string();
        if field(p, "code_challenge_method") != "S256" || challenge.len() != 43 {
            return Err(no("invalid_request"));
        }
        if !["", self.resource().as_str()].contains(&field(p, "resource")) {
            return Err(no("invalid_target"));
        }
        let basic = self.basic();
        let asked = Some(field(p, "scope")).filter(|s| !s.is_empty()).unwrap_or(&basic);
        let scopes: Vec<String> = self.0.scopes.iter().filter(|s| asked.split(' ').any(|a| a == s.name)).map(|s| s.name.clone()).collect();
        // Who asks for nothing may still enter, and learns which permission a tool needs when it calls it...
        if scopes.is_empty() && !asked.is_empty() && !self.0.scopes.is_empty() {
            return Err(no("invalid_scope"));
        }
        Ok(Request { client, agent, redirect, challenge, state, scopes })
    }

    /// Records the approval and returns the client's address with a code that works once, for five minutes.
    async fn approve(&self, r: Request, who: Identity, chosen: Vec<&str>, close: bool, generation: i64) -> Result<String, Fault> {
        let last: Vec<String> = r.scopes.iter().filter(|s| chosen.contains(&s.as_str()) && who.can(s)).cloned().collect();
        if last.is_empty() && !r.scopes.is_empty() {
            return Ok(self.back(&r.redirect, &r.state, "error", "access_denied"));
        }
        let (accounts, target, code) = (self.0.accounts.clone(), self.resource(), secret());
        let to = self.back(&r.redirect, &r.state, "code", &code);
        self.db()
            .tx(|tx| async move {
                let t = tx.now();
                // Approvals whose code nobody traded do not stay in the person's list...
                sql!("DELETE FROM auth_tokens WHERE hash IN (SELECT anchor FROM oauth_grants WHERE created_at < {t - 2 * CODE_LIFE} AND id NOT IN (SELECT grant_id FROM oauth_tokens))").exec(&tx).await?;
                sql!("DELETE FROM oauth_grants WHERE anchor NOT IN (SELECT hash FROM auth_tokens)").exec(&tx).await?;
                if close {
                    sql!(
                        "DELETE FROM auth_tokens WHERE user_id = {who.user.id} AND hash IN
                         (SELECT g.anchor FROM oauth_grants g JOIN oauth_clients c ON c.id = g.client_id WHERE c.name = {r.agent})"
                    )
                    .exec(&tx)
                    .await?;
                }
                let anchor = fingerprint(&accounts.within(&tx).create_token_at_generation(&who, &r.agent, &last, None, generation).await?.secret);
                let id: i64 = sql!("INSERT INTO oauth_grants (client_id, anchor, resource, created_at) VALUES ({r.client}, {anchor}, {target}, {t}) RETURNING id").scalar(&tx).await?;
                sql!("INSERT INTO oauth_codes (hash, grant_id, redirect, challenge, expires_at) VALUES ({fingerprint(&code)}, {id}, {r.redirect}, {r.challenge}, {t + CODE_LIFE})").exec(&tx).await?;
                Ok::<_, Fault>(())
            })
            .await?;
        Ok(to)
    }

    /// Trades a code or a refresh token for new tokens. The error is the one OAuth names.
    async fn trade(&self, p: Pairs) -> Result<Issued, Trade> {
        const BAD: Trade = Trade::Refused("invalid_grant");
        if !["", self.resource().as_str()].contains(&field(&p, "resource")) {
            return Err(Trade::Refused("invalid_target"));
        }
        let (db, client, t) = (self.db(), field(&p, "client_id"), self.db().now());
        match field(&p, "grant_type") {
            "authorization_code" => {
                #[derive(Row)]
                struct Code {
                    grant_id: i64,
                    redirect: String,
                    challenge: String,
                    expires_at: i64,
                    client_id: String,
                    anchor: String,
                    abilities: String,
                }
                let hash = fingerprint(field(&p, "code"));
                let c: Option<Code> = sql!(
                    "SELECT c.grant_id, c.redirect, c.challenge, c.expires_at, g.client_id, g.anchor, k.abilities
                     FROM oauth_codes c JOIN oauth_grants g ON g.id = c.grant_id JOIN auth_tokens k ON k.hash = g.anchor
                     JOIN auth_users u ON u.id = k.user_id AND u.generation = k.generation AND u.active WHERE c.hash = {hash}"
                )
                .opt(db)
                .await?;
                let c = c.ok_or(BAD)?;
                let first = sql!("UPDATE oauth_codes SET used = TRUE WHERE hash = {hash} AND NOT used").exec(db).await? > 0;
                let verifier = field(&p, "code_verifier");
                let made = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
                let ok =
                    c.expires_at > t && c.client_id == client && c.redirect == field(&p, "redirect_uri") && verifier.len() >= 43 && same(&made, &c.challenge);
                // A code used twice was stolen, so what the first use got stops working too...
                if !first || !ok {
                    disconnect(db, &c.anchor).await?;
                    return Err(BAD);
                }
                // The same client signed in again, so its new access replaces the one it had...
                sql!(
                    "DELETE FROM auth_tokens WHERE user_id = (SELECT user_id FROM auth_tokens WHERE hash = {c.anchor})
                     AND hash IN (SELECT anchor FROM oauth_grants WHERE client_id = {client} AND id < {c.grant_id})"
                )
                .exec(db)
                .await?;
                issue(db, c.grant_id, c.abilities).await
            }
            "refresh_token" => {
                #[derive(Row)]
                struct Refresh {
                    grant_id: i64,
                    expires_at: i64,
                    client_id: String,
                    anchor: String,
                    abilities: String,
                }
                let hash = fingerprint(field(&p, "refresh_token"));
                let r: Option<Refresh> = sql!(
                    "SELECT o.grant_id, o.expires_at, g.client_id, g.anchor, k.abilities
                     FROM oauth_tokens o JOIN oauth_grants g ON g.id = o.grant_id JOIN auth_tokens k ON k.hash = g.anchor
                     JOIN auth_users u ON u.id = k.user_id AND u.generation = k.generation AND u.active WHERE o.hash = {hash} AND o.kind = 'refresh'"
                )
                .opt(db)
                .await?;
                let r = r.filter(|r| r.client_id == client && r.expires_at > t).ok_or(BAD)?;
                if sql!("UPDATE oauth_tokens SET used = TRUE WHERE hash = {hash} AND NOT used").exec(db).await? == 0 {
                    disconnect(db, &r.anchor).await?;
                    return Err(BAD);
                }
                issue(db, r.grant_id, r.abilities).await
            }
            _ => Err(Trade::Refused("unsupported_grant_type")),
        }
    }

    /// Losing an ability in the role takes it from the agent too.
    async fn access(&self, token: &str) -> Result<Option<Identity>, Fault> {
        #[derive(Row)]
        struct Line {
            id: i64,
            email: String,
            name: String,
            role: String,
            temporary: bool,
            agent: String,
            abilities: String,
            anchor: String,
            token_id: i64,
            used_at: Option<i64>,
            generation: i64,
        }
        let (db, t) = (self.db(), self.db().now());
        let l: Option<Line> = sql!(
            "SELECT u.id, u.email, u.name, u.role, u.temporary, k.name AS agent, k.abilities, g.anchor, k.id AS token_id, k.used_at, k.generation
             FROM oauth_tokens o JOIN oauth_grants g ON g.id = o.grant_id JOIN auth_tokens k ON k.hash = g.anchor
             JOIN auth_users u ON u.id = k.user_id AND u.generation = k.generation
             WHERE o.hash = {fingerprint(token)} AND o.kind = 'access' AND o.expires_at > {t} AND g.resource = {self.resource()} AND u.active"
        )
        .opt(db)
        .await?;
        let Some(l) = l else { return Ok(None) };
        if l.used_at.unwrap_or(0) < t - 60 {
            sql!("UPDATE auth_tokens SET used_at = {t} WHERE hash = {l.anchor}").exec(db).await?;
        }
        Ok(Some(self.0.accounts.speaking(
            User { id: l.id, email: l.email, name: l.name, role: l.role, temporary: l.temporary },
            &l.abilities,
            l.agent,
            l.token_id,
            l.generation,
        )))
    }

    /// Only a session of the browser approves. A token must not give access to others.
    async fn signed_in(&self, h: &HeaderMap) -> Result<Option<Identity>, Fault> {
        match self.0.accounts.session_key(h) {
            Some(k) => self.0.accounts.session(k).await,
            None => Ok(None),
        }
    }

    async fn checked(&self, query: &str) -> Result<Request, Response> {
        self.read(&pairs(query)).await.map_err(|e| match e {
            Refusal::Here(why) => self.notice(400, "No se puede conectar", why),
            Refusal::Back(to) => go(&to),
            Refusal::Down => self.down(),
        })
    }

    fn down(&self) -> Response {
        self.notice(503, "Algo falló", "Intenta de nuevo.")
    }
    fn elsewhere(&self) -> Response {
        self.notice(403, "Petición rechazada", "Vuelve a empezar desde el agente.")
    }
    fn unfinished(&self) -> Response {
        self.notice(403, "Falta un paso", "Primero cambia tu contraseña temporal y vuelve a empezar desde el agente.")
    }
    fn notice(&self, status: u16, title: &str, text: &str) -> Response {
        self.page(status, title, "", html! { p { (text) } })
    }

    /// `leads` is where its form may end, besides this site: browsers apply `form-action` to the redirect that follows a form.
    fn page(&self, status: u16, title: &str, leads: &str, body: Html) -> Response {
        let policy = format!(
            "default-src 'none'; style-src 'unsafe-inline'; font-src 'self'; img-src 'self'; form-action 'self' {}; base-uri 'none'; frame-ancestors 'none'",
            source_of(leads)
        );
        let page = html! {
            (DOCTYPE)
            html lang="es" {
                head {
                    meta charset="utf-8";
                    meta name="viewport" content="width=device-width, initial-scale=1";
                    meta name="robots" content="noindex";
                    title { (title) }
                    style { (Html::from_already_escaped(self.0.css.clone())) }
                }
                body { main class="card alone" { h1 { (title) } (body) } }
            }
        };
        (
            StatusCode::from_u16(status).unwrap_or(StatusCode::OK),
            [
                ("cache-control", "no-store".to_string()),
                // With `no-referrer`, a browser sends the form with `Origin: null` and it looks like another site...
                ("referrer-policy", "same-origin".into()),
                ("x-content-type-options", "nosniff".into()),
                ("x-frame-options", "DENY".into()),
                ("content-security-policy", policy),
            ],
            page,
        )
            .into_response()
    }

    fn sign_in_page(&self, status: u16, query: &str, error: &str) -> Response {
        self.page(
            status,
            &format!("Entrar a {}", self.0.name),
            "",
            html! {
                p { "Un agente quiere conectarse a tu cuenta." }
                @if !error.is_empty() { p class="callout" role="alert" { (error) } }
                form method="post" action="/oauth/entrar" {
                    input type="hidden" name="solicitud" value=(query);
                    label class="field" { span { "Correo" } input type="email" name="correo" autocomplete="username" required; }
                    label class="field" { span { "Contraseña" } input type="password" name="clave" autocomplete="current-password" required; }
                    button class="primary" { "Entrar" }
                }
            },
        )
    }

    /// How many accesses this person gave to an agent with the same name, in another registration. Those are not replaced alone.
    async fn before(&self, r: &Request, who: &Identity) -> Result<i64, Error> {
        sql!(
            "SELECT count(*) FROM oauth_grants g JOIN oauth_clients c ON c.id = g.client_id JOIN auth_tokens k ON k.hash = g.anchor
             JOIN auth_users u ON u.id = k.user_id AND u.generation = k.generation
             WHERE k.user_id = {who.user.id} AND c.name = {r.agent} AND c.id <> {r.client}"
        )
        .scalar(self.db())
        .await
    }

    /// Asks for the password, with the approval inside so that nothing has to be chosen again.
    fn confirm_page(&self, status: u16, r: &Request, form: &Pairs, error: &str) -> Response {
        self.page(
            status,
            "Confirma que eres tú",
            &r.redirect,
            html! {
                p { "Vas a dar acceso a un agente en " (self.0.name) ". Escribe tu contraseña para continuar." }
                @if !error.is_empty() { p class="callout" role="alert" { (error) } }
                form method="post" action="/oauth/autorizar" {
                    @for (k, v) in form.iter().filter(|(k, _)| k != "clave") { input type="hidden" name=(k) value=(v); }
                    label class="field" { span { "Contraseña" } input type="password" name="clave" autocomplete="off" required; }
                    button class="primary" { "Continuar" }
                }
            },
        )
    }

    fn approve_page(&self, r: &Request, who: &Identity, query: &str, before: i64) -> Response {
        let list: Vec<&Scope> = self.0.scopes.iter().filter(|s| r.scopes.contains(&s.name) && who.can(&s.name)).collect();
        self.page(
            200,
            &format!("{} quiere conectarse a {}", r.agent, self.0.name),
            &r.redirect,
            html! {
                p {
                    "Entraste como " (who.user.email) ". El acceso se enviará a " strong { (origin_of(&r.redirect)) }
                    ". Aprueba solo si tú empezaste esta conexión."
                }
                form method="post" action="/oauth/autorizar" {
                    input type="hidden" name="solicitud" value=(query);
                    @if !list.is_empty() {
                        fieldset {
                            legend { "Podrá:" }
                            div class="switches" {
                                @for s in &list { label class="switch" { input type="checkbox" name="permiso" value=(s.name) checked; " " (s.text) } }
                            }
                        }
                    }
                    @if before > 0 {
                        label class="check" {
                            input type="checkbox" name="cerrar" value="1";
                            " Desconectar los accesos anteriores de «" (r.agent) "» (" (before) "). Déjalo sin marcar si lo usas en otra computadora."
                        }
                    }
                    div class="actions" {
                        button class="primary" name="decision" value="aprobar" { "Aprobar" }
                        button name="decision" value="negar" { "Cancelar" }
                    }
                }
            },
        )
    }
}

async fn issue(db: &Db, grant: i64, scope: String) -> Result<Issued, Trade> {
    let (access, refresh, t) = (secret(), secret(), db.now());
    sql!("DELETE FROM oauth_tokens WHERE expires_at < {t}").exec(db).await?;
    sql!(
        "INSERT INTO oauth_tokens (hash, grant_id, kind, expires_at) VALUES ({fingerprint(&access)}, {grant}, 'access', {t + ACCESS_LIFE}),
         ({fingerprint(&refresh)}, {grant}, 'refresh', {t + REFRESH_LIFE})"
    )
    .exec(db)
    .await?;
    Ok(Issued { access_token: access, token_type: "Bearer", expires_in: ACCESS_LIFE, refresh_token: refresh, scope })
}

async fn disconnect(db: &Db, anchor: &str) -> Result<(), Error> {
    sql!("DELETE FROM auth_tokens WHERE hash = {anchor}").exec(db).await.map(drop)
}

impl Gate for Login {
    async fn enter(&self, req: &Parts) -> Result<Cx, Response> {
        let who = self.identify(&req.headers).await?;
        Ok(Cx::new().allow(who.abilities.clone()).with(who))
    }
    fn shows(&self, _: &Tool) -> bool {
        true
    }
    async fn lacks(&self, who: &Cx, scope: &str) -> Option<Response> {
        // Asking again is useless when the role of the person does not reach...
        let who: Identity = who.who().ok()?;
        if !self.0.accounts.rules().abilities(&who.user.role).iter().any(|a| a == scope) {
            return None;
        }
        let why = format!("Falta el permiso {scope}. Detente y pide a la persona que lo autorice. No lo hagas por otra via.");
        Some(self.challenge(403, scope, "insufficient_scope", &why))
    }
}

fn answer(status: u16, v: &impl Serialize) -> Response {
    let mut r = http::json(status, v);
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r
}
fn wrong(status: u16, error: &str) -> Response {
    answer(status, &json!({ "error": error }))
}
fn go(to: &str) -> Response {
    let mut r = http::see_other(to);
    r.headers_mut().insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    r.headers_mut().insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    r.extensions_mut().insert(http::Allowed);
    r
}

async fn resource_meta(State(l): State<Login>) -> Response {
    answer(
        200,
        &json!({
            "resource": l.resource(), "authorization_servers": [l.origin()], "scopes_supported": l.names(),
            "bearer_methods_supported": ["header"], "resource_name": l.0.name,
        }),
    )
}

async fn server_meta(State(l): State<Login>) -> Response {
    let o = l.origin();
    answer(
        200,
        &json!({
            "issuer": o, "authorization_endpoint": format!("{o}/oauth/autorizar"), "token_endpoint": format!("{o}/oauth/token"),
            "registration_endpoint": format!("{o}/oauth/registro"), "scopes_supported": l.names(), "response_types_supported": ["code"],
            "grant_types_supported": ["authorization_code", "refresh_token"], "code_challenge_methods_supported": ["S256"],
            "token_endpoint_auth_methods_supported": ["none"], "authorization_response_iss_parameter_supported": true,
        }),
    )
}

/// Registration is open to anyone, so only the newest clients that nobody approved stay, for a day.
async fn register(State(l): State<Login>, body: String) -> Response {
    #[derive(serde::Deserialize)]
    struct New {
        #[serde(default)]
        client_name: String,
        #[serde(default)]
        redirect_uris: Vec<String>,
    }
    let Some(r) = serde_json::from_str::<New>(&body).ok().filter(|r| {
        body.len() <= 16_384 && (1..=10).contains(&r.redirect_uris.len()) && r.client_name.len() <= 100 && r.redirect_uris.iter().all(|u| valid_redirect(u))
    }) else {
        return wrong(400, "invalid_redirect_uri");
    };
    let (id, db, t) = (secret(), l.db(), l.db().now());
    let name = Some(r.client_name.trim()).filter(|n| !n.is_empty()).unwrap_or("Agente sin nombre");
    let save = async {
        sql!("DELETE FROM oauth_clients WHERE created_at < {t - 86_400} AND id NOT IN (SELECT client_id FROM oauth_grants)").exec(db).await?;
        sql!(
            "DELETE FROM oauth_clients WHERE id NOT IN (SELECT client_id FROM oauth_grants) AND seq NOT IN
             (SELECT seq FROM oauth_clients WHERE id NOT IN (SELECT client_id FROM oauth_grants) ORDER BY seq DESC LIMIT {MAX_UNUSED - 1})"
        )
        .exec(db)
        .await?;
        let redirects = serde_json::to_string(&r.redirect_uris).unwrap_or_default();
        sql!("INSERT INTO oauth_clients (id, name, redirects, created_at) VALUES ({id}, {name}, {redirects}, {t})").exec(db).await
    };
    if save.await.is_err() {
        return wrong(503, "temporarily_unavailable");
    }
    answer(
        201,
        &json!({
            "client_id": id, "client_name": name, "redirect_uris": r.redirect_uris, "grant_types": ["authorization_code", "refresh_token"],
            "response_types": ["code"], "token_endpoint_auth_method": "none",
        }),
    )
}

async fn ask(State(l): State<Login>, RawQuery(q): RawQuery, h: HeaderMap) -> Response {
    let query = q.unwrap_or_default();
    let r = match l.checked(&query).await {
        Ok(r) => r,
        Err(e) => return e,
    };
    match l.signed_in(&h).await {
        Err(_) => l.down(),
        Ok(Some(w)) if w.user.temporary => l.unfinished(),
        Ok(Some(w)) => match l.before(&r, &w).await {
            Ok(n) => l.approve_page(&r, &w, &query, n),
            Err(_) => l.down(),
        },
        Ok(None) if l.0.sign_in.is_empty() => l.sign_in_page(200, &query, ""),
        Ok(None) => go(&format!("{}?volver={}", l.0.sign_in, http::encode(&format!("/oauth/autorizar?{query}")))),
    }
}

async fn enter(State(l): State<Login>, h: HeaderMap, body: String) -> Response {
    if !l.0.accounts.same_origin(&h) {
        return l.elsewhere();
    }
    let form = pairs(&body);
    let query = field(&form, "solicitud");
    if let Err(e) = l.checked(query).await {
        return e;
    }
    match l.0.accounts.sign_in(field(&form, "correo"), field(&form, "clave")).await {
        Err(e) => l.sign_in_page(e.status(), query, &e.to_string()),
        Ok(key) => {
            // The query came in a form, so it is written again before it becomes an address...
            let q = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(pairs(query)).finish();
            let mut r = go(&format!("/oauth/autorizar?{q}"));
            if let Ok(v) = HeaderValue::from_str(&l.0.accounts.cookie(&key)) {
                r.headers_mut().insert(header::SET_COOKIE, v);
            }
            r
        }
    }
}

async fn decide(State(l): State<Login>, h: HeaderMap, body: String) -> Response {
    if !l.0.accounts.same_origin(&h) {
        return l.elsewhere();
    }
    let form = pairs(&body);
    let r = match l.checked(field(&form, "solicitud")).await {
        Ok(r) => r,
        Err(e) => return e,
    };
    let who = match l.signed_in(&h).await {
        Err(_) => return l.down(),
        Ok(None) => return l.notice(401, "Tu sesión terminó", "Vuelve a empezar desde el agente."),
        Ok(Some(w)) if w.user.temporary => return l.unfinished(),
        Ok(Some(w)) => w,
    };
    if field(&form, "decision") != "aprobar" {
        return go(&l.back(&r.redirect, &r.state, "error", "access_denied"));
    }
    let chosen: Vec<&str> = form.iter().filter(|(k, _)| k == "permiso").map(|(_, v)| v.as_str()).collect();
    let (accounts, key, password) = (&l.0.accounts, l.0.accounts.session_key(&h).unwrap_or(""), field(&form, "clave"));
    let generation = if l.0.confirm > 0 && l.0.scopes.iter().any(|s| s.confirm && chosen.contains(&s.name.as_str())) {
        match accounts.recent_generation(key, l.0.confirm).await {
            Ok(Some(generation)) => generation,
            Ok(None) if password.is_empty() => return l.confirm_page(403, &r, &form, ""),
            Ok(None) => match accounts.confirm_generation(&who.user, password, key).await {
                Ok(generation) => generation,
                Err(Fault::WrongPassword) => return l.confirm_page(403, &r, &form, "La contraseña no es correcta."),
                Err(e) => return l.confirm_page(e.status(), &r, &form, &e.to_string()),
            },
            Err(_) => return l.down(),
        }
    } else {
        match accounts.session_generation(key).await {
            Ok(Some(generation)) => generation,
            Ok(None) => return l.notice(401, "Tu sesión terminó", "Vuelve a empezar desde el agente."),
            Err(_) => return l.down(),
        }
    };
    match l.approve(r, who, chosen, field(&form, "cerrar") == "1", generation).await {
        Ok(to) => go(&to),
        Err(_) => l.down(),
    }
}

async fn token(State(l): State<Login>, body: String) -> Response {
    match l.trade(pairs(&body)).await {
        Ok(t) => answer(200, &t),
        Err(Trade::Refused(e)) => wrong(400, e),
        Err(Trade::Down) => wrong(503, "temporarily_unavailable"),
    }
}

// Where a client may receive its code. A loose rule here hands the code to someone else.

/// An address as a source of a content security policy. Those cannot name a numeric IPv6 host, so there it is the whole scheme.
fn source_of(uri: &str) -> String {
    match url::Url::parse(uri) {
        Ok(u) if matches!(u.host(), Some(url::Host::Ipv6(_))) => format!("{}:", u.scheme()),
        Ok(u) => u.origin().ascii_serialization(),
        Err(_) => String::new(),
    }
}

/// The start of `uri` when it is `http://localhost` or its numeric forms, followed by nothing but a port or a path.
fn local_prefix(uri: &str) -> Option<&'static str> {
    ["http://localhost", "http://127.0.0.1", "http://[::1]"]
        .into_iter()
        .find(|p| uri.strip_prefix(p).is_some_and(|r| r.is_empty() || r.starts_with([':', '/'])))
}

/// `https`, or plain `http` on the person's own computer.
fn valid_redirect(uri: &str) -> bool {
    uri.len() <= 500
        && uri.bytes().all(|b| b > b' ' && b < 127 && !br#"@#\;,"'<>*"#.contains(&b))
        && (local_prefix(uri).is_some() || uri.strip_prefix("https://").is_some_and(|r| !r.is_empty() && !r.starts_with('/')))
}

/// `scheme://host:port`.
fn origin_of(uri: &str) -> &str {
    let start = uri.find("://").map_or(0, |i| i + 3);
    let end = uri[start..].find(['/', '?']).map_or(uri.len(), |i| start + i);
    &uri[..end]
}

/// An app on the person's computer opens any free port, so only the port may differ there (RFC 8252).
fn same_redirect(registered: &str, asked: &str) -> bool {
    let bare = |u: &str| {
        let p = local_prefix(u)?;
        let r = &u[p.len()..];
        Some((p, r.strip_prefix(':').map_or(r, |r| r.trim_start_matches(|c: char| c.is_ascii_digit())).to_string()))
    };
    registered == asked || bare(registered).is_some_and(|a| Some(a) == bare(asked))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{self, Rules};
    use crate::db::migrate;
    use crate::testing::databases;

    #[tokio::test]
    async fn an_approval_from_before_password_change_cannot_create_a_grant() {
        for db in databases("oauth_late_approval").await {
            migrate(&db, &[auth::migrations(), migrations()]).await.unwrap();
            let accounts = Accounts::new(&db, Rules::new("https://example.test").role("member", &["read"]));
            let user = accounts.create("ana@example.test", "Ana", "member", "original password", false).await.unwrap();
            let cookie = accounts.sign_in(&user.email, "original password").await.unwrap();
            let who = accounts.session(&cookie).await.unwrap().unwrap();
            let generation = who.generation;
            let (client, agent, redirects, t) = ("test-client", "Bot", "[\"http://localhost/cb\"]", db.now());
            sql!("INSERT INTO oauth_clients (id, name, redirects, created_at) VALUES ({client}, {agent}, {redirects}, {t})").exec(&db).await.unwrap();
            let request = Request {
                client: client.into(),
                agent: agent.into(),
                redirect: "http://localhost/cb".into(),
                challenge: "x".repeat(43),
                state: String::new(),
                scopes: vec!["read".into()],
            };
            let login = Login::new(&accounts, "Example", "/mcp", vec![Scope::new("read", "Read")]);
            accounts.change_password(&who.user, "original password", "changed password").await.unwrap();
            assert!(matches!(login.approve(request, who, vec!["read"], false, generation).await, Err(Fault::WrongPassword)));
            let grants: i64 = sql!("SELECT count(*) FROM oauth_grants").scalar(&db).await.unwrap();
            assert_eq!(grants, 0);
        }
    }

    #[test]
    fn solo_vuelve_a_donde_se_registro() {
        for bad in [
            "http://malo.test/cb",
            "http://localhost.malo.test",
            "https://",
            "https:///x",
            "http://localhost@malo.test/",
            "javascript:x",
            "https://a.test/#x",
            "https://a b",
        ] {
            assert!(!valid_redirect(bad), "{bad}");
        }
        assert!(valid_redirect("https://a.test/cb") && valid_redirect("http://[::1]:80/cb"));
        assert!(same_redirect("http://127.0.0.1/cb", "http://127.0.0.1:4000/cb"));
        assert!(!same_redirect("http://127.0.0.1/cb", "http://localhost:4000/cb"));
        assert!(!same_redirect("http://127.0.0.1/cb", "http://127.0.0.1:4000/otra"));
        assert!(!same_redirect("https://a.test/cb", "https://a.test:4000/cb"));
        assert_eq!(origin_of("https://a.test:4?x=/y"), "https://a.test:4");
    }
}
