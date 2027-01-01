//! Las páginas para personas. Cada una sale con lo que necesitan los buscadores, los agentes y un lector de pantalla.

use maud::{Html, html};
use stroma::auth::{ACCOUNTS, Accounts, Identity};
use stroma::axum::http::HeaderMap;
use stroma::axum::response::{IntoResponse, Response};
use stroma::page::{self, Page, Robots, Site};
use stroma::prelude::*;
use stroma::ui::Theme;

/// El nombre que ven las personas.
pub const NOMBRE: &str = "plantilla";

/// El icono de la pestaña. Cámbialo por el tuyo.
const ICONO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect width="32" height="32" rx="7" fill="#dc2626"/><circle cx="16" cy="16" r="6" fill="#fff"/></svg>"##;

pub struct Paginas {
    cuentas: Accounts,
    sitio: Site,
}

impl Paginas {
    pub fn new(cuentas: &Accounts) -> Self {
        Self { cuentas: cuentas.clone(), sitio: Site::new(NOMBRE, cuentas.rules().origin()).style("/estilos.css") }
    }

    /// Quién abrió la página, si entró.
    async fn quien(&self, h: &HeaderMap) -> Option<Identity> {
        self.cuentas.session(self.cuentas.session_key(h)?).await.ok().flatten()
    }

    /// El marco de todas las páginas: lo que se repite va aquí.
    fn hoja(&self, p: &Page, cuerpo: Html) -> Response {
        let pagina = self.sitio.sheet(p, html! { main id="contenido" class="card alone" { h1 { (p.title) } (cuerpo) } });
        let seguro = "default-src 'none'; style-src 'self'; img-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'";
        ([("content-security-policy", seguro), ("x-content-type-options", "nosniff"), ("cache-control", "no-store")], pagina).into_response()
    }
}

/// Páginas
#[api]
impl Paginas {
    #[get("/")]
    async fn inicio(&self, #[extract] h: HeaderMap) -> Response {
        let yo = self.quien(&h).await;
        let p = Page { title: NOMBRE, description: "Di aquí, en una o dos frases, qué es y para quién.", path: "/", ..Page::default() };
        self.hoja(
            &p,
            html! {
                p { "Tu proyecto funciona. Cambia esta página en " code { "src/paginas.rs" } "." }
                @if let Some(yo) = &yo { p { "Entraste como " strong { (yo.user.name) } "." } }
                ul {
                    @if yo.is_none() { li { a href="/acceso/entrar" { "Entrar" } } }
                    @if yo.as_ref().is_some_and(|yo| yo.can(ACCOUNTS)) { li { a href="/acceso/cuentas" { "Ver y crear cuentas" } } }
                    li { a href="/api.md" { "Las rutas de la API" } ", en texto para programas y agentes" }
                }
                @if yo.is_some() { form method="post" action="/acceso/salir" { button { "Salir" } } }
            },
        )
    }

    #[get("/estilos.css")]
    async fn estilos(&self) -> Response {
        page::file("text/css", Theme::default().css())
    }

    /// Los navegadores lo piden solos, también en las pantallas de acceso.
    #[get("/favicon.ico")]
    async fn icono(&self) -> Response {
        page::file("image/svg+xml", ICONO.into())
    }

    /// Qué no deben visitar los robots. También les pide no entrenar modelos con tu sitio: con `.allow_training()` lo permites.
    #[get("/robots.txt")]
    async fn robots(&self) -> Response {
        Robots::new(self.cuentas.rules().origin()).private("/cuenta").private("/notas").into_response()
    }

    /// Las páginas que quieres que se encuentren.
    #[get("/sitemap.xml")]
    async fn mapa(&self) -> Response {
        page::file("application/xml", page::sitemap(self.cuentas.rules().origin(), [("/".to_string(), 0)]))
    }
}
