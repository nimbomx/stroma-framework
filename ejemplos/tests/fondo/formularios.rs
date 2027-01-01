//! Un formulario que no pierde lo escrito: guarda y regresa, o vuelve a salir con lo que falta corregir.

use std::sync::Mutex;

use stroma::Sent;
use stroma::axum::response::Response;
use stroma::maud::{Html, html};
use stroma::prelude::*;
use stroma::testing::Web;

/// Una clase del taller.
#[data]
#[derive(PartialEq)]
pub struct Clase {
    pub nombre: String,
    pub cupo: i64,
    /// Sin ninguna casilla marcada, el navegador no manda el campo.
    #[serde(default)]
    pub dias: Vec<String>,
    /// Un campo vacío es `None`.
    pub desde: Option<i64>,
}

impl Validate for Clase {
    fn validate(&self, v: &mut Validator) {
        v.text("nombre", &self.nombre, 60);
        v.check("dias", !self.dias.is_empty(), "elige al menos uno");
    }
}

#[derive(Debug, Fail)]
pub enum ClaseFallo {
    #[fail(409, "Ya hay una clase que se llama {nombre}.")]
    Repetida { nombre: String },
    #[fail(403, "Esta clase es de otra persona.")]
    Ajena,
}

#[derive(Default)]
pub struct Clases {
    pub guardadas: Mutex<Vec<Clase>>,
}

/// Lo que una página le da a su isla, y ninguna ruta contesta.
#[data]
pub struct Semana {
    pub clases: Vec<Clase>,
}

#[api]
impl Clases {
    #[get("/clases/nueva")]
    async fn nueva(&self) -> Html {
        self.hoja(Sent::default()).await
    }

    #[get("/clases/{n}")]
    async fn cambiar(&self, n: usize) -> Result<Html, Problem> {
        let clase = self.guardadas.lock().unwrap().get(n).cloned().ok_or_else(|| Problem::new(404, "Esa clase no existe."))?;
        Ok(self.hoja(Sent::of(&clase)).await)
    }

    #[post("/clases")]
    async fn guardar(&self, #[form] enviado: Sent<Clase>) -> Response {
        enviado.finish(|clase| self.agregar(clase), |enviado| self.hoja(enviado)).await
    }

    #[get("/buscar")]
    async fn buscar(&self, dia: Vec<String>) -> String {
        dia.join(",")
    }
}

impl Clases {
    async fn agregar(&self, c: Clase) -> Result<&'static str, ClaseFallo> {
        let mut todas = self.guardadas.lock().unwrap();
        if c.nombre == "Ajena" {
            return Err(ClaseFallo::Ajena);
        }
        if todas.iter().any(|x| x.nombre == c.nombre) {
            return Err(ClaseFallo::Repetida { nombre: c.nombre });
        }
        todas.push(c);
        Ok("/clases")
    }

    async fn hoja(&self, f: Sent<Clase>) -> Html {
        html! {
            form method="post" action="/clases" {
                @if let Some(p) = f.problem() { p role="alert" { (p.detail) } }
                label { "Nombre" input name="nombre" value=(f.text("nombre")) aria-invalid[f.error("nombre").is_some()]; }
                @if let Some(e) = f.error("nombre") { p { "El nombre " (e) } }
                label { "Cupo" input name="cupo" inputmode="numeric" value=(f.text("cupo")); }
                @if let Some(e) = f.error("cupo") { p { "El cupo " (e) } }
                fieldset {
                    legend { "Días" }
                    @for dia in ["lunes", "jueves"] {
                        label { input type="checkbox" name="dias" value=(dia) checked[f.has("dias", dia)]; (dia) }
                    }
                    @if let Some(e) = f.error("dias") { p { "Días: " (e) } }
                }
                button { "Guardar" }
            }
        }
    }
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn un_formulario_no_pierde_lo_escrito() {
    let app = App::new("Taller").mount("/", Clases::default().routes()).shares::<Semana>();
    let doc = app.openapi();
    assert!(doc["components"]["schemas"]["Semana"].is_object());
    assert_eq!(doc["paths"]["/clases"]["post"]["requestBody"]["content"]["application/x-www-form-urlencoded"]["schema"]["$ref"], "#/components/schemas/Clase");
    let web = Web::new(app);
    let mandar = async |campos: &[(&str, &str)]| web.post("/clases").form(campos).send().await;

    // Casillas repetidas: una, varias y ninguna...
    let r = mandar(&[("nombre", "Yoga"), ("cupo", "8"), ("dias", "lunes"), ("dias", "jueves"), ("desde", "")]).await;
    assert_eq!((r.status, r.header("location")), (303, "/clases"));
    assert_eq!(mandar(&[("nombre", "Barro"), ("cupo", "8"), ("dias", "jueves")]).await.status, 303);
    let r = mandar(&[("nombre", "Danza"), ("cupo", "8")]).await;
    assert_eq!(r.status, 422);
    assert!(r.text().contains("elige al menos uno") && r.text().contains(r#"value="Danza""#), "{}", r.text());

    // Un número mal escrito dice cuál campo es, y lo demás se queda...
    let r = mandar(&[("nombre", "<Danza>"), ("cupo", "ocho"), ("dias", "jueves")]).await;
    assert_eq!(r.status, 422);
    for parte in ["El cupo tiene un valor que no sirve", r#"value="ocho""#, r#"value="&lt;Danza&gt;""#, r#"value="jueves" checked"#] {
        assert!(r.text().contains(parte), "falta {parte} en {}", r.text());
    }
    assert!(mandar(&[("nombre", "Danza"), ("dias", "jueves")]).await.text().contains("El cupo es obligatorio"));

    // Lo que rechaza la regla también regresa al formulario, y lo que no se corrige ahí, no...
    let r = mandar(&[("nombre", "Yoga"), ("cupo", "8"), ("dias", "lunes")]).await;
    assert_eq!(r.status, 409);
    assert!(r.text().contains("Ya hay una clase que se llama Yoga."));
    let r = mandar(&[("nombre", "Ajena"), ("cupo", "8"), ("dias", "lunes")]).await;
    assert_eq!((r.status, r.header("content-type")), (403, "application/problem+json"));

    // Al editar sale lo guardado...
    let hoja = web.get("/clases/0").send().await.text();
    assert!(hoja.contains(r#"value="Yoga""#) && hoja.contains(r#"value="8""#) && hoja.matches(" checked").count() == 2, "{hoja}");
    assert!(!web.get("/clases/nueva").send().await.text().contains("checked"));

    assert_eq!(web.get("/buscar?dia=lunes&dia=jueves").send().await.text(), "lunes,jueves");
    assert_eq!(web.get("/buscar").send().await.text(), "");
    assert_eq!(web.post("/clases").bytes("application/json", "{}").send().await.status, 415);
}
