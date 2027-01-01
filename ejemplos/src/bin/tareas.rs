//! Una API con reglas, una llave, su documentación y un servidor MCP, en memoria.
//! `LLAVE=secreta cargo run -p ejemplos --bin tareas`

use std::process::ExitCode;

use stroma::axum::http::request::Parts;
use stroma::axum::response::{IntoResponse, Response};
use stroma::clap::{self, Parser};
use stroma::command::{self, Outcome, Secret, env};
use stroma::db::{Migrations, migrate};
use stroma::mcp::{Mcp, Token};
use stroma::prelude::*;
use stroma::{Program, auth, http};

#[data(row)]
pub struct Tarea {
    pub id: i64,
    pub titulo: String,
    pub hecha: bool,
}

#[data]
pub struct NuevaTarea {
    pub titulo: String,
}

impl Validate for NuevaTarea {
    fn validate(&self, v: &mut Validator) {
        v.text("titulo", &self.titulo, 200);
    }
}

/// Por qué algo no se pudo hacer, con su estado HTTP.
#[derive(Debug, Fail)]
pub enum Fallo {
    #[fail(404, "No hay una tarea {id}.")]
    NoExiste { id: i64 },
    #[fail(from)]
    Base(stroma::db::Error),
}

pub fn tablas() -> Migrations {
    Migrations::new("tareas").step("tareas", "CREATE TABLE tareas (id {id}, titulo TEXT NOT NULL, hecha {bool} NOT NULL)")
}

#[derive(Clone)]
pub struct Tareas {
    db: Db,
}

/// Tareas
#[api(tools = "tareas_")]
impl Tareas {
    /// Las tareas, primero las pendientes.
    #[get("/")]
    async fn lista(
        &self,
        /// Solo las que tienen este texto en el título.
        buscar: Option<String>,
    ) -> Result<Vec<Tarea>, Fallo> {
        let mut q = sql!("SELECT id, titulo, hecha FROM tareas WHERE 1 = 1");
        if let Some(texto) = buscar {
            let parecido = format!("%{texto}%");
            q = q.and(sql!(" AND titulo LIKE {parecido}"));
        }
        Ok(q.and(sql!(" ORDER BY hecha, id LIMIT 100")).all(&self.db).await?)
    }

    /// Anota una tarea.
    #[post("/", status = 201)]
    async fn crear(&self, nueva: NuevaTarea) -> Result<Tarea, Fallo> {
        Ok(sql!("INSERT INTO tareas (titulo, hecha) VALUES ({nueva.titulo}, {false}) RETURNING id, titulo, hecha").one(&self.db).await?)
    }

    /// Marca una tarea como hecha.
    #[post("/{id}/completar")]
    async fn completar(&self, id: i64) -> Result<Tarea, Fallo> {
        let hecha = sql!("UPDATE tareas SET hecha = {true} WHERE id = {id} RETURNING id, titulo, hecha").opt(&self.db).await?;
        hecha.ok_or(Fallo::NoExiste { id })
    }
}

/// La puerta: deja pasar la petición, o la contesta.
#[derive(Clone)]
pub struct Llave(Secret);

impl Guard for Llave {
    type Who = ();
    async fn enter(&self, req: &mut Parts) -> Result<(), Response> {
        let dada = http::bearer(&req.headers).unwrap_or("");
        if auth::same(dada, self.0.expose()) { Ok(()) } else { Err(Problem::new(401, "Falta la llave o no es correcta.").into_response()) }
    }
}

/// Las mismas tareas, como API detrás de la llave y como herramientas para agentes con otra puerta.
pub fn app(db: &Db, llave: Secret) -> App {
    let tareas = Tareas { db: db.clone() };
    let puerta = Token { secret: llave.expose().into(), scopes: vec![] };
    App::new("Tareas")
        .mount("/tareas", tareas.clone().routes().guard(Llave(llave)))
        .merge(Mcp::new("Tareas", tareas, puerta).at("/mcp"))
        .docs()
        .health(|| async { None })
}

async fn correr() -> Outcome {
    let db = Db::memory().await;
    migrate(&db, &[tablas()]).await?;
    Program::new().serve(app(&db, env("LLAVE")?), "127.0.0.1:8080").run().await?;
    Ok(())
}

#[derive(Parser)]
#[command(about = "Las tareas, en http://localhost:8080/tareas, y su documentación en /api.md")]
struct Nada {}

fn main() -> ExitCode {
    command::run(|_: Nada| correr())
}

#[cfg(test)]
#[stroma::tokio::test(crate = "stroma::tokio")]
async fn una_tarea_se_anota_y_se_completa() {
    use stroma::serde_json::json;
    use stroma::testing::{Web, databases};
    for db in databases("tareas").await {
        migrate(&db, &[tablas()]).await.unwrap();
        let web = Web::new(app(&db, Secret::new("secreta")));
        assert_eq!(web.get("/tareas").send().await.status, 401);

        let con = |r: stroma::testing::Call| r.header("authorization", "Bearer secreta").send();
        let r = con(web.post("/tareas").json(json!({"titulo": ""}))).await;
        assert_eq!((r.status, r.text().contains("titulo")), (422, true));
        let t: Tarea = con(web.post("/tareas").json(json!({"titulo": "Regar"}))).await.json();
        assert!(!t.hecha);
        assert!(con(web.post(&format!("/tareas/{}/completar", t.id))).await.json::<Tarea>().hecha);
        assert_eq!(con(web.post("/tareas/9/completar")).await.status, 404);
        assert_eq!(con(web.get("/tareas?buscar=Reg")).await.json::<Vec<Tarea>>().len(), 1);
        assert_eq!(con(web.get("/tareas?buscar=nada")).await.json::<Vec<Tarea>>().len(), 0);
    }
}
