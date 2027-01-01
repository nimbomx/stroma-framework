//! Lo que una API necesita además de JSON: filtros, cambios parciales, formularios, cookies, descargas y CORS.

use stroma::axum::extract::Request;
use stroma::axum::http::{HeaderMap, HeaderValue, Method, header};
use stroma::axum::middleware::Next;
use stroma::axum::response::{IntoResponse, Response};
use stroma::http;
use stroma::maud::html;
use stroma::prelude::*;
use stroma::serde::{Deserialize, Deserializer};
use stroma::serde_json::json;
use stroma::testing::Web;

#[data]
#[serde(default)]
pub struct Hoja {
    pub pagina: i64,
    pub por: i64,
    pub autor: Option<String>,
}
impl Default for Hoja {
    fn default() -> Self {
        Self { pagina: 1, por: 20, autor: None }
    }
}
impl Validate for Hoja {
    fn validate(&self, v: &mut Validator) {
        v.check("pagina", self.pagina >= 1, "empieza en 1");
        v.check("por", (1..=100).contains(&self.por), "va de 1 a 100");
    }
}

/// Los campos que alguien quiere cambiar. `anio` distingue entre no venir y venir en `null`.
#[data]
pub struct Cambios {
    pub titulo: Option<String>,
    #[serde(default, deserialize_with = "vino")]
    pub anio: Option<Option<i64>>,
}

fn vino<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<i64>>, D::Error> {
    Option::deserialize(d).map(Some)
}

#[data]
pub struct Contacto {
    pub nombre: String,
    pub mensaje: String,
}

pub struct Rutas;

/// Ejemplos de peticiones
#[api]
impl Rutas {
    /// Una hoja de la lista.
    #[get("/libros")]
    async fn lista(&self, #[query] hoja: Hoja) -> Result<Hoja, Problem> {
        let mut v = Validator::new();
        hoja.validate(&mut v);
        v.finish()?;
        Ok(hoja)
    }

    /// Cambia solo lo que viene.
    #[patch("/libros/{id}")]
    async fn cambiar(&self, id: i64, cambios: Cambios) -> String {
        let anio = match cambios.anio {
            None => "igual".into(),
            Some(None) => "borrado".into(),
            Some(Some(a)) => a.to_string(),
        };
        format!("{id}: {}, {anio}", cambios.titulo.unwrap_or("igual".into()))
    }

    /// Crea y dice dónde quedó.
    #[post("/libros")]
    async fn crear(&self) -> Response {
        let mut r = http::json(201, &json!({ "id": 7 }));
        r.headers_mut().insert(header::LOCATION, HeaderValue::from_static("/libros/7"));
        r
    }

    /// Recibe el formulario de contacto.
    #[post("/contacto")]
    async fn contacto(&self, #[form] datos: Contacto) -> Response {
        if datos.nombre.trim().is_empty() || datos.mensaje.trim().is_empty() {
            return Problem::new(422, "Escribe tu nombre y tu mensaje.").into_response();
        }
        http::see_other("/gracias")
    }

    /// El tema que la persona eligió.
    #[get("/tema")]
    async fn tema(&self, #[extract] h: HeaderMap) -> String {
        http::cookie(&h, "tema").unwrap_or("claro").to_string()
    }

    /// Guarda el tema por un año.
    #[put("/tema/oscuro")]
    async fn oscuro(&self) -> Response {
        ([(header::SET_COOKIE, "tema=oscuro; Path=/; Max-Age=31536000; Secure; HttpOnly; SameSite=Lax")], ()).into_response()
    }

    /// Los libros para una hoja de cálculo.
    #[get("/libros.csv")]
    async fn exportar(&self) -> Response {
        let csv = format!("titulo,precio\r\n{},100\r\n{},90\r\n", celda("Aura"), celda("=1+1"));
        let cabezas = [(header::CONTENT_TYPE, "text/csv; charset=utf-8"), (header::CONTENT_DISPOSITION, "attachment; filename=\"libros.csv\"")];
        (cabezas, csv).into_response()
    }

    /// Todo lo que sigue a `/archivos/`.
    #[get("/archivos/{*ruta}")]
    async fn archivo(&self, ruta: String) -> Result<String, Problem> {
        if ruta.split('/').any(|p| p == "..") { Err(Problem::new(404, "No existe.")) } else { Ok(ruta) }
    }
}

/// Un texto en una celda. El apóstrofo evita que una hoja de cálculo lo tome por fórmula.
fn celda(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@']) { format!("'{s}") } else { s.to_string() };
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// Deja que una página de estos sitios lea las respuestas.
async fn cors(sitios: &'static [&'static str], req: Request, next: Next) -> Response {
    let sitio = http::head(req.headers(), "origin").and_then(|o| sitios.iter().find(|s| **s == o));
    let pregunta = req.method() == Method::OPTIONS && req.headers().contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);
    let mut r = if pregunta { http::empty(204) } else { next.run(req).await };
    let h = r.headers_mut();
    h.append(header::VARY, HeaderValue::from_static("Origin"));
    if let Some(s) = sitio {
        h.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static(s));
        h.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static("GET, POST, PUT, PATCH, DELETE"));
        h.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("Content-Type, Authorization"));
        h.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
    }
    r
}

/// Contesta en lugar de la ruta mientras esté cerrada.
async fn avisa_si_cerro(db: Db, req: Request, next: Next) -> Response {
    let ruta = req.uri().path().to_string();
    let motivo: Option<String> = sql!("SELECT motivo FROM cierres WHERE ruta = {ruta}").scalar_opt(&db).await.unwrap_or_default();
    match motivo {
        Some(m) => Problem::new(503, m).into_response(),
        None => next.run(req).await,
    }
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn una_capa_puede_esperar_a_la_base() {
    let db = Db::memory().await;
    db.script("CREATE TABLE cierres (ruta TEXT PRIMARY KEY, motivo TEXT NOT NULL)").await.unwrap();
    sql!("INSERT INTO cierres VALUES ('/tema', 'Volvemos a las seis.')").exec(&db).await.unwrap();
    let app = App::new("Peticiones").mount("/", Rutas).layer_fn(move |req, next| avisa_si_cerro(db.clone(), req, next));
    let web = Web::new(app);
    assert!(web.get("/tema").send().await.text().contains("Volvemos a las seis."));
    assert_eq!(web.get("/libros").send().await.status, 200);
}

pub fn app() -> App {
    App::new("Peticiones").mount("/", Rutas).layer_fn(|req, next| cors(&["https://tienda.test"], req, next))
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn cada_forma_de_peticion() {
    let web = Web::new(app());
    assert_eq!(web.get("/libros?por=5").send().await.json::<Hoja>().por, 5);
    assert_eq!(web.get("/libros?por=500").send().await.status, 422);
    assert_eq!(web.get("/libros?por=x").send().await.status, 400);

    let patch = async |j| web.call("PATCH", "/libros/1").json(j).send().await.text();
    assert_eq!(patch(json!({})).await, "1: igual, igual");
    assert_eq!(patch(json!({"titulo": "Aura", "anio": null})).await, "1: Aura, borrado");
    assert_eq!(patch(json!({"anio": 1962})).await, "1: igual, 1962");

    let r = web.post("/libros").send().await;
    assert_eq!((r.status, r.header("location")), (201, "/libros/7"));
    let r = web.post("/contacto").form(&[("nombre", "Ana"), ("mensaje", "Hola")]).send().await;
    assert_eq!((r.status, r.header("location")), (303, "/gracias"));
    assert_eq!(web.post("/contacto").form(&[("nombre", ""), ("mensaje", "")]).send().await.status, 422);

    assert_eq!(web.get("/tema").header("cookie", "a=b; tema=oscuro").send().await.text(), "oscuro");
    assert!(web.call("PUT", "/tema/oscuro").send().await.header("set-cookie").starts_with("tema=oscuro;"));
    let r = web.get("/libros.csv").send().await;
    assert!(r.header("content-disposition").contains("libros.csv") && r.text().contains("\"'=1+1\""));

    assert_eq!(web.get("/archivos/fotos/mar.jpg").send().await.text(), "fotos/mar.jpg");

    let de = async |sitio: &str| web.get("/tema").header("origin", sitio).send().await.header("access-control-allow-origin").to_string();
    assert_eq!((de("https://tienda.test").await.as_str(), de("https://otra.test").await.as_str()), ("https://tienda.test", ""));
    let pregunta = web.call("OPTIONS", "/tema").header("origin", "https://tienda.test").header("access-control-request-method", "GET").send().await;
    assert_eq!((pregunta.status, pregunta.header("access-control-max-age")), (204, "600"));
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn cada_error_tiene_su_pagina() {
    let app = App::new("Biblioteca")
        .not_found(include_str!("404.html"))
        .error_page(|p| html! { h1 { "No se pudo" } p { (p.detail) } a href="/" { "Volver al inicio" } })
        .layer_fn(|req: Request, next: Next| async move {
            if req.uri().path() == "/cerrado" { Problem::new(403, "Hoy no abrimos.").into_response() } else { next.run(req).await }
        });
    let web = Web::new(app);
    let abre = async |ruta: &str| web.get(ruta).header("accept", "text/html").send().await;
    let r = abre("/nada").await;
    assert_eq!((r.status, r.text()), (404, include_str!("404.html").into()));
    let r = abre("/cerrado").await;
    assert!(r.status == 403 && r.text().contains("Hoy no abrimos."));

    let web = Web::new(App::new("Biblioteca").error_page_for(|p, pedido| {
        html! { h1 { "No se pudo" } p { (p.detail) } a href=(pedido.back.as_deref().unwrap_or("/")) { "Regresar" } }
    }));
    let desde = async |de: &str| {
        let r = web.get("/libros/9").header("accept", "text/html").header("host", "tienda.test").header("referer", de).send().await;
        r.text().split("href=\"").nth(1).unwrap().split('"').next().unwrap().to_string()
    };
    assert_eq!(desde("https://tienda.test/libros?pagina=2").await, "/libros?pagina=2");
    for otro in ["https://otra.test/libros", "https://tienda.test/libros/9", "https://tienda.test//otra.test", "nada", ""] {
        assert_eq!(desde(otro).await, "/", "{otro}");
    }
}
