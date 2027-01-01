//! Una agenda con los tipos propios de PostgreSQL, donde la base impide encimar dos citas.

use stroma::db::{self, Migrations, migrate};
use stroma::jiff::Timestamp;
use stroma::prelude::*;
use stroma::serde_json::{Value, json};
use stroma::testing::{Web, databases};
use stroma::uuid::Uuid;

pub fn citas() -> Migrations {
    Migrations::new("citas").step(
        "citas",
        "CREATE TABLE citas (
            id {uuid} PRIMARY KEY,
            cliente TEXT NOT NULL,
            empieza {timestamp} NOT NULL,
            termina {timestamp} NOT NULL,
            CONSTRAINT dura_algo CHECK (termina > empieza),
            CONSTRAINT sin_encimar EXCLUDE USING gist (tstzrange(empieza, termina) WITH &&)
        )",
    )
}

#[data(row)]
pub struct Cita {
    pub id: Uuid,
    pub cliente: String,
    #[schemars(with = "String")]
    pub empieza: Timestamp,
    #[schemars(with = "String")]
    pub termina: Timestamp,
}

#[data]
pub struct Nueva {
    pub cliente: String,
    #[schemars(with = "String")]
    pub empieza: Timestamp,
    pub minutos: i32,
}

#[derive(Debug, Fail)]
pub enum CitaFallo {
    #[fail(404, "Esa cita no existe.")]
    NoExiste,
    #[fail(409, "Ese horario ya está ocupado.")]
    Ocupado,
    #[fail(422, "Una cita dura al menos un minuto.")]
    SinDuracion,
    #[fail(503, "La base no responde.")]
    Base,
}

impl From<db::Error> for CitaFallo {
    fn from(e: db::Error) -> Self {
        match e {
            db::Error::Overlap(_) => Self::Ocupado,
            db::Error::Check(regla) if regla == "dura_algo" => Self::SinDuracion,
            _ => Self::Base,
        }
    }
}

pub struct Agenda {
    db: Db,
}

/// Citas
#[api]
impl Agenda {
    #[post("/", status = 201)]
    async fn reserva(&self, n: Nueva) -> Result<Cita, CitaFallo> {
        let id = Uuid::now_v7();
        Ok(sql!(
            "INSERT INTO citas (id, cliente, empieza, termina)
             VALUES ({id}, {n.cliente}, {n.empieza}, {n.empieza} + make_interval(mins => {n.minutos})) RETURNING id, cliente, empieza, termina"
        )
        .one(&self.db)
        .await?)
    }

    #[get("/{id}")]
    async fn una(&self, id: Uuid) -> Result<Cita, CitaFallo> {
        let fila = sql!("SELECT id, cliente, empieza, termina FROM citas WHERE id = {id}").opt(&self.db).await?;
        fila.ok_or(CitaFallo::NoExiste)
    }
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn dos_citas_no_se_enciman() {
    // SQLite no sabe excluir, así que esto solo se prueba con PostgreSQL...
    let Some(db) = databases("fondo_citas").await.into_iter().find(|d| d.dialect() == db::Dialect::Postgres) else { return };
    migrate(&db, &[citas()]).await.unwrap();
    let web = Web::new(App::new("Agenda").mount("/citas", Agenda { db }));
    let reserva = |hora: &str, minutos: i32| web.post("/citas").json(json!({"cliente": "Ana", "empieza": hora, "minutos": minutos})).send();
    let r = reserva("2027-01-04T10:00:00-06:00", 30).await;
    assert_eq!(r.status, 201, "{}", r.text());
    let hecha: Value = r.json();
    assert_eq!(hecha["empieza"], "2027-01-04T16:00:00Z");
    let encima = reserva("2027-01-04T10:15:00-06:00", 30).await;
    assert!(encima.status == 409 && encima.text().contains("ya está ocupado"));
    assert_eq!(reserva("2027-01-04T10:30:00-06:00", 30).await.status, 201);
    assert_eq!(reserva("2027-01-04T12:00:00-06:00", 0).await.status, 422);
    assert_eq!(web.get(&format!("/citas/{}", hecha["id"].as_str().unwrap())).send().await.json::<Value>()["cliente"], "Ana");
    assert_eq!(web.get(&format!("/citas/{}", Uuid::nil())).send().await.status, 404);
    assert!(web.get("/citas/no-es-uuid").send().await.status < 500);
}
