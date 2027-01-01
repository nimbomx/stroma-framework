use std::pin::Pin;
use std::sync::Arc;

use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use maud::{DOCTYPE, Html, html};
use serde::Deserialize;

use super::{ACCOUNTS, Accounts, Fault, PageGuard, User, check_name, secret};
use crate::ui::Theme;
use crate::{Problem, api, http};

/// The screens of the accounts, with the look of `ui::Theme` and without JavaScript: sign in, sign up and passwords.
///
/// ```no_run
/// # fn e(accounts: stroma::auth::Accounts, privado: stroma::Module<stroma::auth::Identity>) {
/// use stroma::{App, Routes, auth::Screens};
/// let screens = Screens::new(&accounts, "Mi tienda");
/// App::new("Mi tienda").mount("/panel", privado.guard(screens.door())).mount("/acceso", screens);
/// # }
/// ```
#[derive(Clone)]
pub struct Screens {
    pub(super) accounts: Accounts,
    name: String,
    path: String,
    pub(super) home: String,
    css: axum::body::Bytes,
    people: bool,
    welcome: Option<Welcome>,
}

type Welcome = Arc<dyn Fn(User) -> Pin<Box<dyn Future<Output = String> + Send>> + Send + Sync>;

impl Screens {
    /// `name` is the application, as the person knows it. Mount them on `/acceso`.
    pub fn new(accounts: &Accounts, name: &str) -> Self {
        Self {
            accounts: accounts.clone(),
            name: name.into(),
            path: "/acceso".into(),
            home: "/".into(),
            css: Theme::default().css().into(),
            people: false,
            welcome: None,
        }
    }
    /// The path where they are mounted, when it is another.
    pub fn at(mut self, path: &str) -> Self {
        self.path = path.into();
        self
    }
    /// Where a person goes after signing in, when they were not on their way to another page.
    pub fn home(mut self, path: &str) -> Self {
        self.home = path.into();
        self
    }
    /// The look of the project.
    pub fn theme(mut self, t: &Theme) -> Self {
        self.css = t.css().into();
        self
    }
    /// Adds `/cuentas`, where who has the ability `auth::ACCOUNTS` sees the accounts, creates others, changes their role and turns them off.
    pub fn accounts(mut self) -> Self {
        self.people = true;
        self
    }
    /// The sentence that an invited person reads before choosing a password, such as who invites them and to which business.
    /// Without this it says the name of the application.
    pub fn welcome<F, Fut>(mut self, f: F) -> Self
    where
        F: Fn(User) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = String> + Send + 'static,
    {
        self.welcome = Some(Arc::new(move |u| Box::pin(f(u))));
        self
    }
    /// The guard of the pages behind these screens.
    pub fn door(&self) -> PageGuard {
        PageGuard { accounts: self.accounts.clone(), path: self.path.clone(), home: self.home.clone() }
    }
    /// The address that goes in the mail of `Accounts::on_reset`.
    pub fn reset_link(&self, key: &str) -> String {
        self.reset_link_at(self.accounts.rules().origin(), key)
    }
    /// The same, in another address of `Rules::also`, such as the one of the business of this person.
    pub fn reset_link_at(&self, origin: &str, key: &str) -> String {
        format!("{origin}{}/restablecer?llave={}", self.path, http::encode(key))
    }

    fn address(&self, screen: &str, next: &str) -> String {
        address(&self.path, &self.home, screen, next)
    }
    fn go(&self, screen: &str, next: &str) -> Response {
        http::see_other(&self.address(screen, next))
    }
    pub(super) fn enter(&self, key: &str, next: &str) -> Response {
        self.cookie(http::see_other(next), key)
    }
    fn cookie(&self, mut r: Response, key: &str) -> Response {
        if let Ok(v) = HeaderValue::from_str(&self.accounts.cookie(key)) {
            r.headers_mut().insert(header::SET_COOKIE, v);
        }
        r
    }
    /// Only a path of this site: an address from outside could take the person anywhere.
    fn next(&self, value: &Option<String>) -> String {
        http::local_path(value.as_deref().unwrap_or(""), &self.home)
    }
    /// Who is signed in with a cookie. A token does not use these screens.
    async fn person(&self, h: &HeaderMap) -> Result<Option<User>, Fault> {
        match self.accounts.session_key(h) {
            Some(k) => Ok(self.accounts.session(k).await?.map(|i| i.user)),
            None => Ok(None),
        }
    }

    /// A card alone in the page. Personal: never cached, never framed.
    pub(super) fn sheet(&self, status: u16, title: &str, body: Html) -> Response {
        let page = html! {
            (DOCTYPE)
            html lang="es" {
                head {
                    meta charset="utf-8";
                    meta name="viewport" content="width=device-width, initial-scale=1";
                    meta name="robots" content="noindex";
                    title { (title) " · " (self.name) }
                    link rel="stylesheet" href={ (self.path) "/estilos.css" };
                }
                body { main class="card alone" { h1 { (title) } (body) } }
            }
        };
        let status = StatusCode::from_u16(status).unwrap_or(StatusCode::OK);
        (
            status,
            [
                ("cache-control", "no-store"),
                // The key to reset a password travels in the address, and no other site may see it...
                ("referrer-policy", "same-origin"),
                ("x-content-type-options", "nosniff"),
                (
                    "content-security-policy",
                    "default-src 'none'; style-src 'self'; font-src 'self'; img-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
                ),
            ],
            page,
        )
            .into_response()
    }

    pub(super) fn css(&self) -> Response {
        ([("content-type", "text/css; charset=utf-8"), ("cache-control", "public, max-age=300")], self.css.clone()).into_response()
    }

    fn form(&self, screen: &str, body: Html) -> Html {
        html! { form method="post" action={ (self.path) "/" (screen) } { (body) } }
    }
    pub(super) fn new_password(&self, label: &str, name: &str) -> Html {
        field(label, name, "password", "", "new-password", &format!("Al menos {} caracteres.", self.accounts.rules().min_password))
    }

    fn sign_in_page(&self, status: u16, next: &str, email: &str, error: &str, good: &str) -> Response {
        self.sheet(
            status,
            &format!("Entrar a {}", self.name),
            html! {
                (alert(error))
                @if !good.is_empty() { p role="status" { (good) } }
                (self.form("entrar", html! {
                    (hidden("volver", next))
                    (field("Correo", "correo", "email", email, "username", ""))
                    (field("Contraseña", "clave", "password", "", "current-password", ""))
                    button class="primary" { "Entrar" }
                }))
                p class="links" {
                    a href=(self.address("olvide", "")) { "Olvidé mi contraseña" }
                    @if self.accounts.rules().sign_up.is_some() { a href=(self.address("registro", next)) { "Crear una cuenta" } }
                }
            },
        )
    }

    fn sign_up_page(&self, status: u16, next: &str, name: &str, email: &str, error: &str) -> Response {
        self.sheet(
            status,
            "Crear una cuenta",
            html! {
                (alert(error))
                (self.form("registro", html! {
                    (hidden("volver", next))
                    (field("Nombre", "nombre", "text", name, "name", ""))
                    (field("Correo", "correo", "email", email, "username", ""))
                    (self.new_password("Contraseña", "clave"))
                    button class="primary" { "Crear cuenta" }
                }))
                p class="links" { a href=(self.address("entrar", next)) { "Ya tengo cuenta" } }
            },
        )
    }

    fn forgot_page(&self, status: u16, email: &str, error: &str) -> Response {
        self.sheet(
            status,
            "Olvidé mi contraseña",
            html! {
                (alert(error))
                p { "Escribe tu correo y te mandamos una liga para elegir otra." }
                (self.form("olvide", html! {
                    (field("Correo", "correo", "email", email, "username", ""))
                    button class="primary" { "Mandar la liga" }
                }))
                p class="links" { a href=(self.address("entrar", "")) { "Volver a entrar" } }
            },
        )
    }

    async fn reset_page(&self, status: u16, key: &str, error: &str) -> Response {
        let (user, invited) = match self.accounts.key_owner(key).await {
            Ok(Some(owner)) => owner,
            Ok(None) => return self.old_key(),
            Err(e) => return self.broken(&e),
        };
        let hello = match &self.welcome {
            _ if !invited => String::new(),
            Some(f) => f(user).await,
            None => format!("Hola, {}. Te invitaron a {}.", user.name, self.name),
        };
        let form =
            self.form("restablecer", html! { (hidden("llave", key)) (self.new_password("Contraseña nueva", "nueva")) button class="primary" { "Guardar" } });
        self.sheet(status, "Elige tu contraseña", html! { (alert(error)) @if !hello.is_empty() { p { (hello) } } (form) })
    }
    fn old_key(&self) -> Response {
        self.notice(
            401,
            "La liga ya no sirve",
            "Se usa una sola vez, tiene un límite de tiempo y deja de servir cuando te mandan otra.",
            "olvide",
            "Pedir otra",
        )
    }

    fn password_page(&self, status: u16, u: &User, next: &str, error: &str) -> Response {
        self.sheet(
            status,
            "Cambia tu contraseña",
            html! {
                (alert(error))
                @if u.temporary { p { "Entraste con una contraseña temporal. Elige la tuya para continuar." } }
                (self.form("clave", html! {
                    (hidden("volver", next))
                    (field("Contraseña actual", "actual", "password", "", "current-password", ""))
                    (self.new_password("Contraseña nueva", "nueva"))
                    button class="primary" { "Guardar" }
                }))
            },
        )
    }

    async fn people_page(&self, status: u16, f: Option<&Sent>, error: &str, made: Option<(&str, &str)>, done: Option<&str>, me: i64) -> Response {
        let all = match self.accounts.users().await {
            Ok(all) => all,
            Err(e) => return self.broken(&e),
        };
        let waiting: Vec<i64> = match self.accounts.invited().await {
            Ok(all) => all.into_iter().map(|i| i.user.id).collect(),
            Err(e) => return self.broken(&e),
        };
        let (name, email, role) = f.map_or(("", "", ""), |f| (&f.nombre, &f.correo, &f.rol));
        self.sheet(
            status,
            "Cuentas",
            html! {
                (alert(error))
                @if let Some((email, password)) = made {
                    div class="callout done" role="status" {
                        p { "Listo: " (email) " ya tiene cuenta. Dale esta contraseña temporal, que no se vuelve a mostrar. La cambia al entrar." }
                        p { code { (password) } }
                    }
                }
                @if let Some(done) = done { div class="callout done" role="status" { p { (done) } } }
                ul { @for (u, active) in &all { li {
                    (u.name) " · " (u.email) " · " (u.role) @if !active { " · apagada" } @else if waiting.contains(&u.id) { " · sin contraseña todavía" }
                    // Nobody takes away their own access, so somebody always keeps it...
                    @if u.id != me {
                        details {
                            summary { "Cambiar a " (u.name) }
                            (self.form("cuentas/cambiar", html! {
                                (hidden("id", &u.id.to_string()))
                                (self.role_field(&u.role))
                                label class="check" {
                                    input type="checkbox" name="activa" value="si" checked[*active];
                                    span { "Puede entrar. Si la apagas, se cierran sus sesiones." }
                                }
                                button { "Guardar" }
                            }))
                        }
                    }
                } } }
                h2 { "Crear otra" }
                (self.form("cuentas", html! {
                    (field("Nombre", "nombre", "text", name, "off", ""))
                    (field("Correo", "correo", "email", email, "off", ""))
                    (self.role_field(role))
                    button class="primary" { "Crear cuenta" }
                }))
                p class="links" { a href=(self.home) { "Volver" } " " a href=(self.address("clave", "")) { "Cambiar mi contraseña" } }
                (self.form("salir", html! { button { "Salir" } }))
            },
        )
    }

    fn role_field(&self, role: &str) -> Html {
        html! {
            label class="field" {
                span { "Papel" }
                select name="rol" required {
                    option value="" { "Elige uno" }
                    @for r in self.accounts.rules().roles() { option value=(r) selected[r == role] { (r) } }
                }
            }
        }
    }

    /// Who may see the accounts, or what to answer.
    async fn keeper(&self, h: &HeaderMap) -> Result<User, Response> {
        let who = match self.accounts.session_key(h) {
            Some(k) if self.people => self.accounts.session(k).await.map_err(|e| self.broken(&e))?,
            None if self.people => None,
            _ => return Err(self.notice(404, "No existe", "Esta página no existe.", "entrar", "Volver a entrar")),
        };
        match who {
            None => Err(self.go("entrar", &self.address("cuentas", ""))),
            Some(w) if w.user.temporary => Err(self.go("clave", &self.address("cuentas", ""))),
            Some(w) if !w.can(ACCOUNTS) => {
                Err(self.sheet(403, "Sin permiso", html! { p { "Tu cuenta no puede ver ni crear otras." } p { a href=(self.home) { "Volver" } } }))
            }
            Some(w) => Ok(w.user),
        }
    }

    /// A sentence, and the link to what can be done next.
    fn notice(&self, status: u16, title: &str, text: &str, screen: &str, label: &str) -> Response {
        self.sheet(status, title, html! { p { (text) } p { a href=(self.address(screen, "")) { (label) } } })
    }
    fn closed(&self) -> Response {
        self.notice(404, "El registro está cerrado", &format!("Pide una cuenta a quien administra {}.", self.name), "entrar", "Volver a entrar")
    }
    fn elsewhere(&self) -> Response {
        self.notice(403, "Petición rechazada", "Venía de otro sitio. Abre la página otra vez.", "entrar", "Volver a entrar")
    }
    fn broken(&self, f: &Fault) -> Response {
        self.notice(f.status(), "Algo falló", &f.to_string(), "entrar", "Volver a entrar")
    }
}

pub(super) fn address(path: &str, home: &str, screen: &str, next: &str) -> String {
    if next.is_empty() || next == home { format!("{path}/{screen}") } else { format!("{path}/{screen}?volver={}", http::encode(next)) }
}

fn hidden(name: &str, value: &str) -> Html {
    html! { input type="hidden" name=(name) value=(value); }
}

/// One field. `fill` is the `autocomplete` that password managers read.
pub(super) fn field(label: &str, name: &str, kind: &str, value: &str, fill: &str, hint: &str) -> Html {
    html! {
        label class="field" {
            span { (label) }
            input type=(kind) name=(name) value=(value) autocomplete=(fill) required;
            @if !hint.is_empty() { span class="muted" { (hint) } }
        }
    }
}

pub(super) fn alert(error: &str) -> Html {
    if error.is_empty() {
        html! {}
    } else {
        html! { p class="callout" role="alert" { (error) } }
    }
}

#[derive(Deserialize, schemars::JsonSchema)]
struct Asked {
    volver: Option<String>,
    clave: Option<String>,
    llave: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct Sent {
    #[serde(default)]
    correo: String,
    #[serde(default)]
    nombre: String,
    #[serde(default)]
    clave: String,
    #[serde(default)]
    actual: String,
    #[serde(default)]
    nueva: String,
    #[serde(default)]
    llave: String,
    #[serde(default)]
    rol: String,
    volver: Option<String>,
}

#[derive(Deserialize, schemars::JsonSchema)]
struct Change {
    id: i64,
    #[serde(default)]
    rol: String,
    activa: Option<String>,
}

/// Pantallas de las cuentas
#[api]
impl Screens {
    #[get("/estilos.css")]
    async fn estilos(&self) -> Response {
        self.css()
    }

    #[get("/entrar")]
    async fn entrar(&self, #[extract] h: HeaderMap, #[query] q: Asked) -> Response {
        let next = self.next(&q.volver);
        if let Ok(Some(_)) = self.person(&h).await {
            return http::see_other(&next);
        }
        let good = if q.clave.as_deref() == Some("nueva") { "Tu contraseña cambió. Entra con la nueva." } else { "" };
        self.sign_in_page(200, &next, "", "", good)
    }

    #[post("/entrar")]
    async fn manda_entrar(&self, #[extract] h: HeaderMap, #[form] f: Sent) -> Response {
        if !self.accounts.same_origin(&h) {
            return self.elsewhere();
        }
        let next = self.next(&f.volver);
        match self.accounts.sign_in(&f.correo, &f.clave).await {
            Ok(key) => self.enter(&key, &next),
            Err(e) => self.sign_in_page(e.status(), &next, &f.correo, &e.to_string(), ""),
        }
    }

    #[get("/registro")]
    async fn registro(&self, #[extract] h: HeaderMap, #[query] q: Asked) -> Response {
        let next = self.next(&q.volver);
        if self.accounts.rules().sign_up.is_none() {
            return self.closed();
        }
        if let Ok(Some(_)) = self.person(&h).await {
            return http::see_other(&next);
        }
        self.sign_up_page(200, &next, "", "", "")
    }

    #[post("/registro")]
    async fn manda_registro(&self, #[extract] h: HeaderMap, #[form] f: Sent) -> Response {
        if !self.accounts.same_origin(&h) {
            return self.elsewhere();
        }
        let Some(role) = self.accounts.rules().sign_up.clone() else { return self.closed() };
        let (next, name) = (self.next(&f.volver), f.nombre.trim());
        let made = async {
            check_name(name)?;
            if self.accounts.pending().await? {
                return Err(Fault::NotSetUp);
            }
            self.accounts.open_session(self.accounts.create(&f.correo, name, &role, &f.clave, false).await?.id).await
        };
        match made.await {
            Ok(key) => self.enter(&key, &next),
            Err(e) => self.sign_up_page(e.status(), &next, name, &f.correo, &e.to_string()),
        }
    }

    #[get("/olvide")]
    async fn olvide(&self) -> Response {
        self.forgot_page(200, "", "")
    }

    #[post("/olvide")]
    async fn manda_olvide(&self, #[extract] h: HeaderMap, #[form] f: Sent) -> Response {
        if !self.accounts.same_origin(&h) {
            return self.elsewhere();
        }
        if let Err(e) = self.accounts.forgot_password(&f.correo).await {
            return self.forgot_page(e.status(), &f.correo, &e.to_string());
        }
        // The same words whether the account exists or not...
        self.notice(
            200,
            "Revisa tu correo",
            "Si hay una cuenta con ese correo, te mandamos una liga para elegir otra contraseña. Sirve durante una hora.",
            "entrar",
            "Volver a entrar",
        )
    }

    #[get("/restablecer")]
    async fn restablecer(&self, #[query] q: Asked) -> Response {
        match q.llave.as_deref() {
            Some(k) if !k.is_empty() => self.reset_page(200, k, "").await,
            _ => self.go("olvide", ""),
        }
    }

    #[post("/restablecer")]
    async fn manda_restablecer(&self, #[extract] h: HeaderMap, #[form] f: Sent) -> Response {
        if !self.accounts.same_origin(&h) {
            return self.elsewhere();
        }
        match self.accounts.reset_password(&f.llave, &f.nueva).await {
            Ok(()) => http::see_other(&format!("{}/entrar?clave=nueva", self.path)),
            Err(Fault::BadKey) => self.old_key(),
            Err(e) => self.reset_page(e.status(), &f.llave, &e.to_string()).await,
        }
    }

    #[get("/clave")]
    async fn clave(&self, #[extract] h: HeaderMap, #[query] q: Asked) -> Response {
        let next = self.next(&q.volver);
        match self.person(&h).await {
            Ok(Some(u)) => self.password_page(200, &u, &next, ""),
            Ok(None) => self.go("entrar", &self.address("clave", &next)),
            Err(e) => self.broken(&e),
        }
    }

    #[post("/clave")]
    async fn manda_clave(&self, #[extract] h: HeaderMap, #[form] f: Sent) -> Response {
        if !self.accounts.same_origin(&h) {
            return self.elsewhere();
        }
        let next = self.next(&f.volver);
        let u = match self.person(&h).await {
            Ok(Some(u)) => u,
            Ok(None) => return self.go("entrar", &self.address("clave", &next)),
            Err(e) => return self.broken(&e),
        };
        if f.nueva == f.actual {
            return self.password_page(422, &u, &next, "La nueva contraseña debe ser distinta de la actual.");
        }
        match self.accounts.change_password(&u, &f.actual, &f.nueva).await {
            Ok(()) => self.cookie(self.go("entrar", &next), ""),
            Err(Fault::WrongPassword) => self.password_page(401, &u, &next, "La contraseña actual no es correcta."),
            Err(e) => self.password_page(e.status(), &u, &next, &e.to_string()),
        }
    }

    #[get("/cuentas")]
    async fn cuentas(&self, #[extract] h: HeaderMap) -> Response {
        match self.keeper(&h).await {
            Ok(me) => self.people_page(200, None, "", None, None, me.id).await,
            Err(r) => r,
        }
    }

    #[post("/cuentas")]
    async fn crea_cuenta(&self, #[extract] h: HeaderMap, #[form] f: Sent) -> Response {
        if !self.accounts.same_origin(&h) {
            return self.elsewhere();
        }
        let me = match self.keeper(&h).await {
            Ok(me) => me.id,
            Err(r) => return r,
        };
        if !self.accounts.rules().roles().any(|r| r == f.rol) {
            return self.people_page(422, Some(&f), "Elige un papel.", None, None, me).await;
        }
        let password = &secret()[..20];
        let made = async { self.accounts.create(&f.correo, check_name(&f.nombre)?, &f.rol, password, true).await };
        match made.await {
            Ok(u) => self.people_page(201, None, "", Some((&u.email, password)), None, me).await,
            Err(e) => self.people_page(e.status(), Some(&f), &e.to_string(), None, None, me).await,
        }
    }

    #[post("/cuentas/cambiar")]
    async fn cambia_cuenta(&self, #[extract] h: HeaderMap, #[form] f: Change) -> Response {
        if !self.accounts.same_origin(&h) {
            return self.elsewhere();
        }
        let me = match self.keeper(&h).await {
            Ok(me) => me,
            Err(r) => return r,
        };
        if f.id == me.id {
            return self.people_page(422, None, "Pide a otra persona que cambie tu cuenta.", None, None, me.id).await;
        }
        if !self.accounts.rules().roles().any(|r| r == f.rol) {
            return self.people_page(422, None, "Elige un papel.", None, None, me.id).await;
        }
        // Two people who turn each other off at the same time: the second finds that it would be the last one...
        match self.accounts.update(f.id, &f.rol, f.activa.is_some(), Some(&me.role)).await {
            Ok(()) => self.people_page(200, None, "", None, Some("Listo: el cambio ya vale."), me.id).await,
            Err(e) => self.people_page(e.status(), None, &e.to_string(), None, None, me.id).await,
        }
    }

    #[post("/salir")]
    async fn salir(&self, #[extract] h: HeaderMap) -> Result<Response, Problem> {
        if !self.accounts.same_origin(&h) {
            return Ok(self.elsewhere());
        }
        if let Some(k) = self.accounts.session_key(&h) {
            self.accounts.sign_out(k).await?;
        }
        Ok(self.cookie(self.go("entrar", ""), ""))
    }
}
