use std::sync::Arc;

use axum::http::request::Parts;
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};

use super::{Accounts, Identity};
use crate::ws::Pass;
use crate::{Guard, Problem, http};

impl Accounts {
    /// The door of private routes: a session cookie or a token. Without one it answers 401.
    pub fn door(&self) -> SessionGuard {
        SessionGuard { accounts: self.clone(), needs: None }
    }

    /// The session secret of the cookie.
    pub fn session_key<'a>(&self, h: &'a HeaderMap) -> Option<&'a str> {
        http::cookie(h, &self.rules.cookie)
    }

    /// Whether a request that changes something comes from a page of this site. Browsers always say where they come from.
    pub fn same_origin(&self, h: &HeaderMap) -> bool {
        match http::head(h, "origin") {
            Some(o) => self.rules.is_home(o, http::head(h, "host")),
            None => matches!(http::head(h, "sec-fetch-site"), None | Some("same-origin" | "none")),
        }
    }

    /// The `Set-Cookie` value that opens a session, or closes it when `key` is empty.
    pub fn cookie(&self, key: &str) -> String {
        let age = if key.is_empty() { 0 } else { self.rules.session_days * super::DAY };
        let secure = if self.rules.origin.starts_with("https://") { "; Secure" } else { "" };
        format!("{}={key}; Path=/; Max-Age={age}; HttpOnly; SameSite=Lax{secure}", self.rules.cookie)
    }

    /// Who makes a request. It lets through a temporary password, for the page where it is changed.
    /// A change that arrives with a cookie from another site gets a 403. A token does not need that, since no browser sends it alone.
    pub async fn identify(&self, method: &Method, h: &HeaderMap) -> Result<Identity, Problem> {
        let found = if let Some(t) = http::bearer(h) {
            self.token(t).await?
        } else if let Some(k) = self.session_key(h) {
            if !method.is_safe() && !self.same_origin(h) {
                return Err(Problem::new(403, "La petición viene de otro sitio."));
            }
            self.session(k).await?
        } else {
            None
        };
        found.ok_or_else(|| Problem::new(401, "Inicia sesión o manda un token."))
    }
}

/// Leaves in a request for a WebSocket the way to ask again who it is, with the same cookie or token.
fn leave_pass(accounts: &Accounts, req: &mut Parts, who: &Identity) {
    // HTTP/2 asks with CONNECT instead of the header...
    if !req.headers.contains_key(header::UPGRADE) && req.method != Method::CONNECT {
        return;
    }
    let mut kept = HeaderMap::new();
    for name in [header::AUTHORIZATION, header::COOKIE] {
        for v in req.headers.get_all(&name) {
            kept.append(&name, v.clone());
        }
    }
    let home = accounts.same_origin(&req.headers);
    let known = Arc::new((accounts.clone(), kept, who.abilities.clone()));
    req.extensions.insert(
        Pass::new(move || {
            let known = known.clone();
            async move {
                let (accounts, headers, had) = &*known;
                match accounts.identify(&Method::GET, headers).await {
                    Ok(now) => !now.user.temporary && had.iter().all(|a| now.can(a)),
                    Err(p) => p.status != StatusCode::UNAUTHORIZED,
                }
            }
        })
        .seen_home(home),
    );
}

/// See `Accounts::door`.
#[derive(Clone)]
pub struct SessionGuard {
    accounts: Accounts,
    needs: Option<&'static str>,
}

impl SessionGuard {
    /// Only for who may do `ability`. The others get a 403.
    pub fn needs(mut self, ability: &'static str) -> Self {
        self.needs = Some(ability);
        self
    }
}

impl Guard for SessionGuard {
    type Who = Identity;
    async fn enter(&self, req: &mut Parts) -> Result<Identity, Response> {
        let check = async {
            let who = self.accounts.identify(&req.method, &req.headers).await?;
            if who.user.temporary {
                return Err(Problem::new(403, "Primero cambia tu contraseña temporal."));
            }
            if let Some(a) = self.needs {
                who.authorize(a)?;
            }
            Ok(who)
        };
        let who = check.await.map_err(Problem::into_response)?;
        leave_pass(&self.accounts, req, &who);
        Ok(who)
    }
}

/// Like `SessionGuard`, for pages: instead of an error, the person goes to sign in, or to change a temporary password, and then comes back.
/// It refuses tokens: pages show and do everything that the person can, and a token may hold less than that.
#[derive(Clone)]
pub struct PageGuard {
    pub(super) accounts: Accounts,
    pub(super) path: String,
    pub(super) home: String,
}

impl PageGuard {
    fn go(&self, screen: &str, req: &Parts) -> Response {
        // A change cannot be repeated, so after one the person goes home...
        let next = if req.method == Method::GET { original(req) } else { self.home.clone() };
        http::see_other(&super::pages::address(&self.path, &self.home, screen, &next))
    }
}

/// The address as it arrived, before the mounts took their part.
fn original(req: &Parts) -> String {
    let uri = req.extensions.get::<axum::extract::OriginalUri>().map_or(&req.uri, |u| &u.0);
    uri.path_and_query().map_or("/".into(), |p| p.to_string())
}

impl Guard for PageGuard {
    type Who = Identity;
    async fn enter(&self, req: &mut Parts) -> Result<Identity, Response> {
        match self.accounts.identify(&req.method, &req.headers).await {
            Ok(who) if !who.token.is_empty() || who.token_id.is_some() => Err(Problem::new(403, "Esto necesita que inicies sesión.").into_response()),
            Ok(who) if who.user.temporary => Err(self.go("clave", req)),
            Ok(who) => {
                leave_pass(&self.accounts, req, &who);
                Ok(who)
            }
            Err(p) if p.status == StatusCode::UNAUTHORIZED => Err(self.go("entrar", req)),
            Err(p) => Err(p.into_response()),
        }
    }
}
