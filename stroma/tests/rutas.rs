//! Routes, guards, validation, documentation and tools, from one module.

use serde_json::{Value, json};
use stroma::axum::http::request::Parts;
use stroma::axum::response::{IntoResponse, Response};
use stroma::db::{Migrations, migrate};
use stroma::prelude::*;
use stroma::testing::{Web, databases};
use stroma::tools::{Cx, Reply, Tools};

#[data(row)]
#[derive(PartialEq)]
struct Tarea {
    /// Un número que no cambia.
    id: i64,
    titulo: String,
    hecha: bool,
}

#[data]
struct NuevaTarea {
    titulo: String,
}
impl Validate for NuevaTarea {
    fn validate(&self, v: &mut Validator) {
        v.text("titulo", &self.titulo, 10);
    }
}

#[derive(Debug, Fail)]
enum Fallo {
    #[fail(404, "No hay una tarea con ese id. Usa `lista` para ver las que hay.")]
    NoExiste,
    #[fail(409, "Ya hay {cuantas} tareas.")]
    Llena { cuantas: i64 },
    #[fail(from)]
    Base(stroma::db::Error),
}

#[derive(Clone, PartialEq, Debug)]
struct Quien(String);

struct Llave(&'static str);
impl Guard for Llave {
    type Who = Quien;
    async fn enter(&self, req: &mut Parts) -> Result<Quien, Response> {
        match stroma::http::bearer(&req.headers) {
            Some(k) if k == self.0 => Ok(Quien("Ana".into())),
            _ => Err(Problem::new(401, "Falta la llave.").into_response()),
        }
    }
}

struct Tareas {
    db: Db,
}

/// Tareas
#[api(guard = Quien, tools = "tareas_")]
impl Tareas {
    /// Las tareas que contienen un texto.
    #[get("/")]
    async fn lista(&self, buscar: Option<String>) -> Result<Vec<Tarea>, Fallo> {
        let q =
            sql!("SELECT id, titulo, hecha FROM tareas").and_if(buscar.is_some(), || sql!("WHERE titulo LIKE {format!(\"%{}%\", buscar.clone().unwrap())}"));
        Ok(q.and(sql!("ORDER BY id")).all(&self.db).await?)
    }

    /// Crea una tarea.
    #[post("/", status = 201)]
    #[tool(scope = "escribir")]
    async fn crear(&self, quien: Quien, nueva: NuevaTarea) -> Result<Tarea, Fallo> {
        let cuantas = sql!("SELECT count(*) FROM tareas").scalar::<i64>(&self.db).await?;
        if cuantas >= 2 {
            return Err(Fallo::Llena { cuantas });
        }
        let titulo = format!("{} ({})", nueva.titulo, quien.0);
        Ok(sql!("INSERT INTO tareas (titulo) VALUES ({titulo}) RETURNING id, titulo, hecha").one(&self.db).await?)
    }

    /// Marca una tarea como hecha.
    #[post("/{id}/completar")]
    async fn completar(&self, id: i64) -> Result<Tarea, Fallo> {
        sql!("UPDATE tareas SET hecha = TRUE WHERE id = {id} RETURNING id, titulo, hecha").opt(&self.db).await?.ok_or(Fallo::NoExiste)
    }

    /// Borra una tarea.
    #[delete("/{id}")]
    async fn borrar(&self, id: i64) -> Result<(), Fallo> {
        if sql!("DELETE FROM tareas WHERE id = {id}").exec(&self.db).await? == 0 { Err(Fallo::NoExiste) } else { Ok(()) }
    }
}

fn tablas() -> Migrations {
    Migrations::new("tareas").step("tareas", "CREATE TABLE tareas (id {id}, titulo TEXT NOT NULL, hecha {bool} NOT NULL DEFAULT FALSE)")
}

#[tokio::test]
async fn un_modulo_detras_de_su_guard() {
    for db in databases("rutas").await {
        migrate(&db, &[tablas()]).await.unwrap();
        let web = Web::new(App::new("Prueba").mount("/tareas", Tareas { db }.guard(Llave("abc"))).docs());
        let con = |c: stroma::testing::Call| c.header("authorization", "Bearer abc");

        assert_eq!(web.get("/tareas").send().await.status, 401);
        assert_eq!(web.get("/nada").send().await.status, 404);
        let r = con(web.post("/tareas")).json(json!({"titulo": "pan"})).send().await;
        assert_eq!((r.status, r.json::<Tarea>()), (201, Tarea { id: 1, titulo: "pan (Ana)".into(), hecha: false }));
        let r = con(web.post("/tareas")).json(json!({"titulo": " "})).send().await;
        assert_eq!((r.status, r.header("content-type")), (422, "application/problem+json"));
        assert_eq!(r.json::<Value>()["errors"][0], json!({"field": "titulo", "message": "es obligatorio"}));
        assert_eq!(con(web.post("/tareas")).json(json!({"titulo": 3})).send().await.status, 422);
        assert_eq!(con(web.post("/tareas")).bytes("application/json", "{").send().await.status, 400);
        assert_eq!(con(web.post("/tareas")).bytes("text/plain", "{}").send().await.status, 415);
        assert!(con(web.post("/tareas/1/completar")).send().await.json::<Tarea>().hecha);
        assert_eq!(con(web.post("/tareas/9/completar")).send().await.status, 404);
        assert_eq!(con(web.post("/tareas/x/completar")).send().await.status, 404);
        assert_eq!(con(web.call("PUT", "/tareas")).send().await.status, 405);
        assert_eq!(con(web.get("/tareas?buscar=zzz")).send().await.json::<Vec<Tarea>>(), []);
        assert_eq!(con(web.get("/tareas?buscar=pa")).send().await.json::<Vec<Tarea>>().len(), 1);
        con(web.post("/tareas")).json(json!({"titulo": "sal"})).send().await;
        let r = con(web.post("/tareas")).json(json!({"titulo": "ajo"})).send().await;
        assert_eq!(r.json::<Value>()["detail"], "Ya hay 2 tareas.");
        assert_eq!(con(web.call("DELETE", "/tareas/1")).send().await.status, 204);

        let doc = web.get("/openapi.json").send().await.json::<Value>();
        assert_eq!(doc["paths"]["/tareas"]["post"]["requestBody"]["content"]["application/json"]["schema"]["$ref"], "#/components/schemas/NuevaTarea");
        assert_eq!(doc["paths"]["/tareas"]["get"]["parameters"][0]["required"], false);
        assert_eq!(doc["components"]["schemas"]["Tarea"]["properties"]["id"]["description"], "Un número que no cambia.");
        assert!(web.get("/api.md").send().await.text().contains("## `POST /tareas/{id}/completar`"));
    }
}

#[tokio::test]
async fn cada_ruta_es_tambien_una_herramienta() {
    let db = Db::memory().await;
    migrate(&db, &[tablas()]).await.unwrap();
    let caja = Tareas { db }.tools();
    assert_eq!(caja.list().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["tareas_lista", "tareas_crear", "tareas_completar", "tareas_borrar"]);
    let lista = caja.get("tareas_lista").unwrap();
    assert!(lista.read_only && lista.input_schema["required"] == json!([]));
    assert!(caja.get("tareas_borrar").unwrap().destructive);

    let ana = Cx::new().with(Quien("Ana".into())).allow(["escribir"]);
    assert_eq!(caja.call("tareas_crear", json!({"nueva": {"titulo": "pan"}}), &Cx::new()).await, Reply::error("Falta el permiso `escribir`."));
    assert_eq!(caja.call("tareas_crear", json!({"nueva": {"titulo": "pan"}}), &ana).await, Reply::ok(r#"{"id":1,"titulo":"pan (Ana)","hecha":false}"#));
    assert_eq!(caja.call("tareas_crear", json!({"nueva": {"titulo": ""}}), &ana).await, Reply::error("Datos no válidos: `titulo` es obligatorio."));
    assert_eq!(caja.call("tareas_completar", json!({}), &ana).await, Reply::error("Argumentos no válidos: falta `id`."));
    assert!(caja.call("tareas_completar", json!({"id": "uno"}), &ana).await.is_error);
    assert!(caja.call("tareas_completar", json!({"id": 1, "ya": true}), &ana).await.text.contains("`ya` no es un argumento"));
    assert_eq!(caja.call("tareas_completar", json!({"id": 7}), &ana).await, Reply::error("No hay una tarea con ese id. Usa `lista` para ver las que hay."));
    assert!(caja.clone().read_only().call("tareas_borrar", json!({"id": 1}), &ana).await.is_error);
    assert_eq!(caja.only(&["tareas_borrar"]).call("tareas_borrar", json!({"id": 1}), &ana).await, Reply::ok("ok"));
}

#[tokio::test]
async fn cada_direccion_tiene_su_limite() {
    use stroma::address::{Address, PerAddress};
    use stroma::cache::Cache;
    struct Quien;
    /// Quién
    #[api]
    impl Quien {
        #[get("/acceso")]
        async fn ver(&self, #[extract] a: Address) -> String {
            a.0.to_string()
        }
        #[post("/acceso/entrar")]
        async fn entrar(&self) -> String {
            "pasa".into()
        }
    }
    let app = App::new("Quién").mount("/", Quien).health(|| async { None }).proxies(1);
    let web = Web::new(app.per_address(PerAddress::new(&Cache::memory()).all(5, 60).writes("/acceso", 2, 60)));
    let pide = |m: &str, p: &str, quien: &str| web.call(m, p).from("10.0.0.1").header("x-forwarded-for", format!("6.6.6.6, {quien}")).send();
    assert_eq!(pide("GET", "/acceso", "1.1.1.1").await.text(), "1.1.1.1");
    for espera in [200, 200, 429] {
        assert_eq!(pide("POST", "/acceso/entrar", "1.1.1.1").await.status, espera);
    }
    // Reading still works, until the limit of everything...
    assert_eq!(pide("GET", "/acceso", "1.1.1.1").await.status, 200);
    let no = pide("GET", "/acceso", "1.1.1.1").await;
    assert_eq!((no.status, no.header("retry-after")), (429, "60"));
    assert_eq!(pide("GET", "/up", "1.1.1.1").await.status, 200);
    assert_eq!(pide("POST", "/acceso/entrar", "2.2.2.2").await.status, 200);
}
