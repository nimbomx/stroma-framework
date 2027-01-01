//! The first account of an installation, created once at `/setup`.

use std::net::{IpAddr, Ipv4Addr};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use axum::extract::Request;
use axum::http::{HeaderMap, Method, header};
use axum::response::{IntoResponse, Response};
use maud::html;
use serde::Deserialize;

use super::pages::{alert, field};
use super::{Accounts, Fault, Screens, User, check_name, fingerprint, same};
use crate::address::{Address, group};
use crate::cache::Cache;
use crate::command::{Secret, SettingError, env, env_or};
use crate::db::Db;
use crate::ui::Theme;
use crate::{Problem, api, http, sql};

/// The fewest characters of a token: with these, trying them all is not a plan.
const TOKEN: usize = 20;

/// Who may create the first account.
#[derive(Debug, Clone, Default)]
pub enum First {
    /// Whoever writes this secret.
    Token(Secret),
    /// The first person to arrive, if they sit at this very machine.
    Local,
    /// The first person to arrive, from anywhere. A robot may be faster than you.
    Anyone,
    /// Nobody yet. The page says which setting is missing.
    #[default]
    Closed,
}

impl First {
    /// Reads `TOKEN_INICIO` and `PRIMER_ACCESO`, which is `token`, `abierto` or `abierto-en-internet`. The token wins when it is there.
    pub fn from_env() -> Result<Self, SettingError> {
        Self::read(
            match env::<Secret>("TOKEN_INICIO") {
                Err(SettingError::Missing(_)) => None,
                r => Some(r?),
            },
            &env_or("PRIMER_ACCESO", "token".to_string())?,
        )
    }

    fn read(token: Option<Secret>, way: &str) -> Result<Self, SettingError> {
        match (token, way) {
            (Some(t), "token" | "abierto" | "abierto-en-internet") if t.expose().chars().count() >= TOKEN => Ok(Self::Token(t)),
            (Some(_), "token" | "abierto" | "abierto-en-internet") => {
                Err(SettingError::Wrong("TOKEN_INICIO", format!("usa {TOKEN} caracteres o más, al azar")))
            }
            (None, "token") => Ok(Self::Closed),
            (None, "abierto") => Ok(Self::Local),
            (None, "abierto-en-internet") => Ok(Self::Anyone),
            _ => Err(SettingError::Wrong("PRIMER_ACCESO", "es token, abierto o abierto-en-internet".into())),
        }
    }
}

/// What `Accounts` remembers of its first account.
#[derive(Clone)]
pub(super) struct Opening {
    role: Arc<str>,
    way: Arc<First>,
    done: Arc<AtomicBool>,
}

/// Leaves for ever the mark that this database had its first account, and says if it is new.
pub(super) async fn mark(db: &Db) -> Result<bool, crate::db::Error> {
    let t = db.now();
    Ok(sql!("INSERT INTO auth_setup (id, done_at) VALUES (1, {t}) ON CONFLICT DO NOTHING").exec(db).await? > 0)
}

impl Accounts {
    /// Asks for the first account at `/setup`, with `role`. Mount the page with `App::setup`.
    pub fn first_access(mut self, role: &str, who: First) -> Self {
        self.opening = Some(Opening { role: role.into(), way: Arc::new(who), done: Arc::default() });
        self
    }

    /// Whether this installation still waits for its first account. Without `first_access`, never.
    pub async fn pending(&self) -> Result<bool, Fault> {
        let Some(o) = self.opening.as_ref().filter(|o| !o.done.load(Ordering::Relaxed)) else { return Ok(false) };
        let done = sql!("SELECT count(*) FROM auth_setup").scalar::<i64>(&self.db).await? > 0;
        // Inside a transaction it may still be undone...
        if done && !self.db.in_tx() {
            o.done.store(true, Ordering::Relaxed);
        }
        Ok(!done)
    }

    /// Creates the first account and opens its session. Only one call can ever do it in each database, and it does not check who asks.
    pub async fn create_first(&self, email: &str, name: &str, password: &str) -> Result<(User, String), Fault> {
        let role = self.opening.as_ref().ok_or(Fault::AlreadySetUp)?.role.clone();
        let (email, sealed) = self.prepare(email, password).await?;
        let name = name.to_string();
        self.db
            .tx(|tx| async move {
                // Two at once meet here: the second waits for the first, and then finds the mark...
                if !mark(&tx).await? {
                    return Err(Fault::AlreadySetUp);
                }
                let me = self.within(&tx);
                let u = me.insert(&email, &name, &role, &sealed, false).await?;
                let key = me.open_session(u.id).await?;
                Ok((u, key))
            })
            .await
    }
}

/// The page of the first account. While it is missing, `App::setup` brings here whoever opens a page; afterwards it does not exist.
#[derive(Clone)]
pub struct Setup {
    screens: Screens,
    tries: Cache,
}

/// What a request may do here.
enum Turn {
    Token,
    Free,
    No(&'static str),
}

impl Setup {
    /// `name` is the application, as the person knows it.
    pub fn new(accounts: &Accounts, name: &str) -> Self {
        Self { screens: Screens::new(accounts, name).at("/setup"), tries: Cache::memory() }
    }
    /// Where the person goes once the account exists.
    pub fn home(mut self, path: &str) -> Self {
        self.screens = self.screens.home(path);
        self
    }
    /// The look of the project.
    pub fn theme(mut self, t: &Theme) -> Self {
        self.screens = self.screens.theme(t);
        self
    }

    fn accounts(&self) -> &Accounts {
        &self.screens.accounts
    }

    /// Whether this request opens a page that would come here if the first account were missing. It must cost nothing once it exists.
    pub(crate) fn may_take(&self, req: &Request) -> bool {
        let path = req.uri().path();
        self.accounts().opening.as_ref().is_some_and(|o| !o.done.load(Ordering::Relaxed))
            && req.method() == Method::GET
            && http::head(req.headers(), "accept").is_some_and(|a| a.contains("text/html"))
            && path != "/up"
            && !self.is_here(req)
    }

    pub(crate) async fn take(&self) -> Option<Response> {
        // If the database does not answer, the page itself will say it better...
        self.accounts().pending().await.unwrap_or(false).then(|| ([(header::CACHE_CONTROL, "no-store")], http::see_other("/setup")).into_response())
    }

    /// Says in the log what is missing, or what is no longer needed.
    pub(crate) async fn announce(&self) {
        let Some(o) = &self.accounts().opening else { return };
        let page = format!("{}/setup", self.accounts().rules().origin());
        match (self.accounts().pending().await, &*o.way) {
            (Ok(true), First::Token(_)) => tracing::info!("falta la primera cuenta: créala en {page} con tu TOKEN_INICIO"),
            (Ok(true), First::Local) => tracing::info!("falta la primera cuenta: créala en {page}, desde esta misma máquina"),
            (Ok(true), First::Anyone) => {
                tracing::warn!("falta la primera cuenta, y PRIMER_ACCESO=abierto-en-internet se la da a quien llegue antes: créala ya en {page}");
            }
            (Ok(true), First::Closed) => tracing::warn!("falta la primera cuenta: pon TOKEN_INICIO, enciende otra vez y créala en {page}"),
            (Ok(false), First::Token(_)) => tracing::warn!("la primera cuenta ya existe y TOKEN_INICIO ya no sirve: quítalo"),
            (Ok(false), First::Anyone) => tracing::info!("la primera cuenta ya existe: puedes quitar PRIMER_ACCESO"),
            (Ok(false), _) => {}
            (Err(_), _) => tracing::warn!("no se pudo saber si falta la primera cuenta: revisa la base, y que `db migrate` ya corrió"),
        }
    }

    fn turn(&self, h: &HeaderMap, from: Option<Address>) -> Turn {
        match self.accounts().opening.as_ref().map(|o| &*o.way) {
            Some(First::Token(_)) => Turn::Token,
            Some(First::Anyone) => Turn::Free,
            Some(First::Local) if self.at_this_machine(h, from) => Turn::Free,
            Some(First::Local) => Turn::No("Aquí la primera cuenta se crea desde la misma máquina donde corre el programa. Desde otra, hace falta un token."),
            _ => Turn::No("Para crear la primera cuenta hace falta un token."),
        }
    }

    /// The whole way is inside this machine. Each of these can lie alone: a proxy speaks from here, and a page of another site can point
    /// its own name at this address.
    fn at_this_machine(&self, h: &HeaderMap, from: Option<Address>) -> bool {
        let host = |s: &str| {
            let name = if s.starts_with('[') { s.split(']').next().unwrap_or("").trim_start_matches('[') } else { s.split(':').next().unwrap_or("") };
            name == "localhost" || name.parse::<IpAddr>().is_ok_and(|i| i.is_loopback())
        };
        let origin = self.accounts().rules().origin().split_once("://").is_some_and(|(_, rest)| host(rest));
        let through = ["x-forwarded-for", "x-forwarded-host", "x-forwarded-proto", "x-real-ip", "forwarded", "via"].iter().any(|n| h.contains_key(*n));
        origin && !through && from.is_some_and(|a| a.0.is_loopback()) && http::head(h, "host").is_some_and(host)
    }

    pub(crate) fn is_here(&self, req: &Request) -> bool {
        let path = req.uri().path();
        path == "/setup" || path.starts_with("/setup/")
    }

    /// Whether the first account already exists. If the database does not answer, the page itself will say it better.
    pub(crate) async fn is_over(&self) -> bool {
        !self.accounts().pending().await.unwrap_or(true)
    }

    fn gone() -> Response {
        // Like any other address that does not exist, so it also has the page of the project...
        Problem::new(404, crate::app::WRONG).into_response()
    }

    fn page(&self, status: u16, turn: &Turn, f: &FirstForm, error: &str) -> Response {
        if let Turn::No(why) = turn {
            return self.screens.sheet(
                status,
                "Falta la primera cuenta",
                html! {
                    p { (why) }
                    p { "Quien administra el servidor lo pone en la variable " code { "TOKEN_INICIO" } ", con " (TOKEN) " caracteres o más, y enciende el programa otra vez." }
                },
            );
        }
        self.screens.sheet(
            status,
            "Crea la primera cuenta",
            html! {
                (alert(error))
                p { "Podrá hacer todo y crear las demás. Esta página se cierra para siempre en cuanto la crees." }
                form method="post" action="/setup" {
                    @if let Turn::Token = turn {
                        (field("Token de inicio", "token", "password", "", "off", "El valor de TOKEN_INICIO en el servidor."))
                    }
                    (field("Nombre", "nombre", "text", &f.nombre, "name", ""))
                    (field("Correo", "correo", "email", &f.correo, "username", ""))
                    (self.screens.new_password("Contraseña", "clave"))
                    button class="primary" { "Crear cuenta" }
                }
            },
        )
    }

    async fn create(&self, turn: &Turn, f: &FirstForm, from: Option<Address>) -> Result<Response, Fault> {
        if let (Turn::Token, Some(o)) = (turn, &self.accounts().opening)
            && let First::Token(real) = &*o.way
        {
            // Counted before looking at it, and by address: a stranger must not be able to stop the owner...
            let who = group(from.map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |a| a.0));
            if !self.tries.allow(&who, 10, 900).await.map_err(|_| Fault::Unavailable)? {
                return Err(Fault::TooManyTries);
            }
            if !same(&fingerprint(f.token.trim()), &fingerprint(real.expose())) {
                return Err(Fault::BadStart);
            }
        }
        let name = check_name(&f.nombre)?;
        let (_, key) = self.accounts().create_first(&f.correo, name, &f.clave).await?;
        self.announce().await;
        Ok(self.screens.enter(&key, &self.screens.home))
    }
}

#[derive(Deserialize, schemars::JsonSchema, Default)]
struct FirstForm {
    #[serde(default)]
    token: String,
    #[serde(default)]
    nombre: String,
    #[serde(default)]
    correo: String,
    #[serde(default)]
    clave: String,
}

/// Primera cuenta
#[api]
impl Setup {
    #[get("/")]
    async fn mira(&self, #[extract] h: HeaderMap, #[extract] from: Option<axum::Extension<Address>>) -> Response {
        match self.accounts().pending().await {
            Ok(true) => {
                let turn = self.turn(&h, from.map(|a| a.0));
                self.page(if matches!(turn, Turn::No(_)) { 403 } else { 200 }, &turn, &FirstForm::default(), "")
            }
            Ok(false) => Self::gone(),
            Err(e) => self.screens.sheet(e.status(), "Algo falló", html! { p { (e) } }),
        }
    }

    #[post("/")]
    async fn crea(&self, #[extract] h: HeaderMap, #[extract] from: Option<axum::Extension<Address>>, #[form] f: FirstForm) -> Response {
        match self.accounts().pending().await {
            Ok(true) => {}
            Ok(false) => return Self::gone(),
            Err(e) => return self.screens.sheet(e.status(), "Algo falló", html! { p { (e) } }),
        }
        if !self.accounts().same_origin(&h) {
            return self.screens.sheet(403, "Petición rechazada", html! { p { "Venía de otro sitio. " a href="/setup" { "Abre la página otra vez" } "." } });
        }
        let from = from.map(|a| a.0);
        let turn = self.turn(&h, from);
        if let Turn::No(_) = turn {
            return self.page(403, &turn, &f, "");
        }
        match self.create(&turn, &f, from).await {
            Ok(r) => r,
            Err(Fault::AlreadySetUp) => Self::gone(),
            Err(e) => self.page(e.status(), &turn, &f, &e.to_string()),
        }
    }

    #[get("/estilos.css")]
    async fn estilos(&self) -> Response {
        self.screens.css()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn las_variables_dicen_quien_puede() {
        let t = || Some(Secret::new("un token bien largo y al azar"));
        for modo in ["token", "abierto", "abierto-en-internet"] {
            assert!(matches!(First::read(t(), modo), Ok(First::Token(_))));
            assert!(First::read(Some(Secret::new("corto")), modo).is_err());
        }
        assert!(matches!(First::read(None, "token"), Ok(First::Closed)));
        assert!(matches!(First::read(None, "abierto"), Ok(First::Local)));
        assert!(matches!(First::read(None, "abierto-en-internet"), Ok(First::Anyone)));
        assert!(First::read(t(), "abirto").is_err() && First::read(None, "").is_err());
    }
}
