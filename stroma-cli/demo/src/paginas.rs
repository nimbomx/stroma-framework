//! Las páginas abiertas, y lo que comparten todas: el encabezado, los colores y las reglas de seguridad del navegador.

use std::sync::Arc;

use maud::{Html, html};
use stroma::auth::{Accounts, User};
use stroma::axum::http::HeaderMap;
use stroma::axum::response::{IntoResponse, Response};
use stroma::page::{self, Page, Robots, Site};
use stroma::prelude::*;
use stroma::ui::{Palette, Theme};
use stroma::ws::Hub;

use crate::Piezas;
use crate::tienda::Tienda;

/// El nombre que ven las personas.
pub const NOMBRE: &str = "Tienda de demostración";

/// Los colores del proyecto. Lo que no digas queda como lo trae Stroma.
pub fn tema() -> Theme {
    Theme {
        light: Palette { accent: 0xb91c1c, ..Palette::LIGHT },
        dark: Palette { accent: 0xef4444, ..Palette::DARK },
        extra: include_str!("demo.css"),
        ..Theme::default()
    }
}

/// `1037` como `$1,037`.
fn pesos(n: i64) -> String {
    let cifras = n.to_string();
    let mut s = String::from("$");
    for (i, c) in cifras.chars().enumerate() {
        if i > 0 && (cifras.len() - i).is_multiple_of(3) {
            s.push(',');
        }
        s.push(c);
    }
    s
}

/// El icono de la pestaña: una taza.
const ICONO: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32"><rect width="32" height="32" rx="7" fill="#b91c1c"/><path d="M8 11h13v7a6 6 0 0 1-6 6h-1a6 6 0 0 1-6-6zM21 13h2a3 3 0 0 1 0 6h-2" fill="none" stroke="#fff" stroke-width="2.5"/></svg>"##;

/// Dibuja cada página dentro del mismo marco.
#[derive(Clone)]
pub struct Marco {
    cuentas: Accounts,
    sitio: Site,
}

impl Marco {
    pub fn new(p: &Piezas) -> Self {
        Self { cuentas: p.cuentas.clone(), sitio: Site::new(NOMBRE, p.cuentas.rules().origin()).style("/demo.css").script("/demo.js") }
    }

    pub fn origen(&self) -> &str {
        self.cuentas.rules().origin()
    }

    /// Quién mira una página abierta, si entró. Sin galleta no pregunta a la base.
    async fn quien(&self, h: &HeaderMap) -> Option<User> {
        self.cuentas.session(self.cuentas.session_key(h)?).await.ok().flatten().map(|i| i.user)
    }

    /// Una página de una persona, que los buscadores no guardan.
    pub fn privada(&self, titulo: &str, ruta: &str, quien: &User, cuerpo: Html) -> Response {
        self.hoja(&Page { title: titulo, path: ruta, hidden: true, ..Page::default() }, Some(quien), cuerpo)
    }

    pub fn hoja(&self, p: &Page, quien: Option<&User>, cuerpo: Html) -> Response {
        let aqui = p.path.split('?').next();
        let liga = |a: &str, texto: &str| html! { a href=(a) aria-current=[(Some(a) == aqui).then_some("page")] { (texto) } };
        let marco = html! {
            header class="barra" {
                nav aria-label="Principal" {
                    (liga("/", "Inicio")) (liga("/tienda", "Tienda")) (liga("/sala", "Sala")) (liga("/carga", "Carga"))
                    @if quien.is_some() { (liga("/cuenta", "Mi cuenta")) } @else { (liga("/acceso/entrar", "Entrar")) }
                }
                @if quien.is_some() { form method="post" action="/acceso/salir" { button class="ghost" { "Salir" } } }
            }
            main id="contenido" class="hoja" { h1 { (p.title) } (cuerpo) }
        };
        let pagina = self.sitio.sheet(p, marco);
        let cabeceras = [
            ("cache-control", "no-store"),
            ("referrer-policy", "same-origin"),
            ("x-content-type-options", "nosniff"),
            (
                "content-security-policy",
                "default-src 'none'; style-src 'self'; img-src 'self'; script-src 'self'; connect-src 'self'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
            ),
        ];
        (cabeceras, pagina).into_response()
    }
}

pub struct Paginas {
    marco: Marco,
    tienda: Arc<Tienda>,
    vivos: Hub,
    css: String,
}

impl Paginas {
    pub fn new(p: &Piezas, marco: &Marco, tienda: &Arc<Tienda>) -> Self {
        Self { marco: marco.clone(), tienda: tienda.clone(), vivos: p.vivos.clone(), css: tema().css() }
    }
}

/// Lo que se puede llamar desde `/carga`, y con qué orden de `wrk` se mide sin el navegador.
const RUTAS: [(&str, &str); 6] = [
    ("/api/salud", "Respuesta fija"),
    ("/api/productos/1", "Un producto"),
    ("/api/productos?pagina=7", "Lista de 20"),
    ("/tienda?pagina=7", "Página HTML"),
    ("/api/espera", "Esperar 50 ms"),
    ("POST /api/pedidos", "Guardar un pedido"),
];

/// Páginas
#[api]
impl Paginas {
    /// Los navegadores lo piden solos, también en las pantallas de acceso.
    #[get("/favicon.ico")]
    async fn icono(&self) -> Response {
        page::file("image/svg+xml", ICONO.into())
    }

    /// Qué trae el demo.
    #[get("/")]
    async fn inicio(&self, #[extract] h: HeaderMap) -> Response {
        let quien = self.marco.quien(&h).await;
        let seguro = self.marco.origen().starts_with("https://");
        let trae = [
            ("/tienda", "Tienda", "10,000 productos en la base. Comprar guarda un pedido y encola su cobro en la misma transacción."),
            ("/cuenta", "Cuentas y sesiones", "Regístrate, entra y mira cómo tu pedido cambia a «cobrado» sin recargar."),
            ("/sala", "WebSockets", "Una conversación que llega a todas las ventanas, aunque las atienda otro proceso."),
            ("/carga", "Llamadas simultáneas", "Lanza cientos de peticiones o abre muchos WebSockets y mira cuánto tardan."),
            ("/api.md", "API", "Las rutas salen del código, en Markdown y en OpenAPI."),
        ];
        self.marco.hoja(
            &Page { title: NOMBRE, description: "Una tienda pequeña que usa cada pieza de Stroma: cuentas, pedidos, WebSockets y agentes.", path: "/", ..Page::default() },
            quien.as_ref(),
            html! {
                p { "Cada página usa una pieza de Stroma. Copia de su código lo que necesites y borra el resto." }
                ul class="piezas" {
                    @for (a, nombre, texto) in trae { li { h2 { a href=(a) { (nombre) } } p { (texto) } } }
                    li { h2 { "Agentes" } p { "Conecta uno a " code { (self.marco.origen()) "/mcp" } ". Puede ver productos, y pedir solo si tú lo permites." } }
                }
                p class="muted" {
                    @if seguro { "Este sitio usa HTTPS, así que la galleta de tu sesión solo viaja cifrada. " }
                    @else { "Este sitio usa HTTP. En internet pon un proxy con TLS y cambia ORIGEN a https://. " }
                    "Conexiones vivas ahora: " (self.vivos.clients()) "."
                }
            },
        )
    }

    /// Una página de productos.
    #[get("/tienda")]
    async fn tienda(&self, pagina: Option<i64>, #[extract] h: HeaderMap) -> Result<Response, Problem> {
        let (quien, l) = (self.marco.quien(&h).await, self.tienda.lista(pagina.unwrap_or(1)).await?);
        // Cada página tiene otros productos, así que lleva su título y su dirección...
        let (titulo, ruta) =
            if l.pagina > 1 { (format!("Tienda, página {}", l.pagina), format!("/tienda?pagina={}", l.pagina)) } else { ("Tienda".into(), "/tienda".into()) };
        Ok(self.marco.hoja(
            &Page { title: &titulo, description: "10,000 productos de ejemplo, con su precio y cuántos quedan.", path: &ruta, ..Page::default() },
            quien.as_ref(),
            html! {
                ul class="productos" {
                    @for p in &l.productos {
                        li class="card" {
                            h2 { (p.nombre) }
                            p { (p.descripcion) }
                            p class="muted" { (p.categoria) }
                            p class="fila" { strong { (pesos(p.precio)) } span class="muted" { "Quedan " (p.existencias) } }
                            @if quien.is_some() {
                                form class="fila" method="post" action="/cuenta/pedidos" {
                                    input type="hidden" name="producto_id" value=(p.id);
                                    input type="number" name="cantidad" value="1" min="1" max="99" aria-label="Cantidad";
                                    button class="primary" { "Comprar" }
                                }
                            }
                        }
                    }
                }
                @if quien.is_none() { p { a href="/acceso/entrar?volver=/tienda" { "Entra para comprar" } } }
                p class="actions" {
                    @if l.pagina > 1 { a class="button" href={ "/tienda?pagina=" (l.pagina - 1) } { "Anterior" } }
                    @if l.productos.len() == 20 { a class="button" href={ "/tienda?pagina=" (l.pagina + 1) } { "Siguiente" } }
                }
            },
        ))
    }

    /// Llamadas simultáneas desde el navegador.
    #[get("/carga")]
    async fn carga(&self, #[extract] h: HeaderMap) -> Response {
        let quien = self.marco.quien(&h).await;
        let numero = |nombre: &str, texto: &str, valor: u32, max: u32| html! { label class="field" { span { (texto) } input type="number" name=(nombre) value=(valor) min="1" max=(max) required; } };
        self.marco.hoja(
            &Page { title: "Llamadas simultáneas", description: "Lanza peticiones y WebSockets desde tu navegador y mira cuánto tardan.", path: "/carga", ..Page::default() },
            quien.as_ref(),
            html! {
                section class="card" {
                    h2 { "Peticiones" }
                    form class="campos" data-carga {
                        label class="field" { span { "Ruta" } select name="ruta" { @for (r, texto) in RUTAS { option value=(r) { (texto) } } } }
                        (numero("cuantas", "Cuántas", 500, 10_000)) (numero("juntas", "A la vez", 50, 200))
                        button class="primary" { "Lanzar" }
                    }
                }
                section class="card" {
                    h2 { "WebSockets" }
                    form class="campos" data-ecos {
                        (numero("cuantas", "Conexiones", 50, 200)) (numero("juntas", "Mensajes por conexión", 20, 1000))
                        button { "Abrir" }
                    }
                }
                section class="card" {
                    h2 { "Resultados" }
                    table data-resultados {
                        thead { tr { th scope="col" { "Prueba" } th scope="col" { "Hechas" } th scope="col" { "Por segundo" } th scope="col" { "p50" } th scope="col" { "p99" } th scope="col" { "Errores" } } }
                        tbody aria-live="polite" {}
                    }
                }
                section class="card" {
                    h2 { "Para medir el máximo" }
                    p { "Tu navegador limita: con HTTP/1.1 abre unas 6 conexiones por sitio. Aquí ves lo que vive una persona, no lo que aguanta el servidor. Para eso, desde una terminal:" }
                    pre { code { "wrk -t2 -c64 -d10s --latency " (self.marco.origen()) "/api/productos/1" } }
                    p class="muted" { "Si ves errores 429, es el límite por dirección. En tu máquina se quita con LIMITE=0." }
                }
            },
        )
    }

    #[get("/robots.txt")]
    async fn robots(&self) -> Response {
        Robots::new(self.marco.origen()).private("/acceso").private("/cuenta").private("/sala").private("/api/").into_response()
    }

    /// Las páginas que vale la pena encontrar.
    #[get("/sitemap.xml")]
    async fn mapa(&self) -> Response {
        page::file("application/xml", page::sitemap(self.marco.origen(), ["/", "/tienda", "/carga"].map(|a| (a.to_string(), 0))))
    }

    #[get("/demo.css")]
    async fn css(&self) -> Response {
        ([("content-type", "text/css; charset=utf-8"), ("cache-control", "public, no-cache")], self.css.clone()).into_response()
    }

    #[get("/demo.js")]
    async fn js(&self) -> Response {
        ([("content-type", "text/javascript; charset=utf-8"), ("cache-control", "public, no-cache")], include_str!("demo.js")).into_response()
    }
}
