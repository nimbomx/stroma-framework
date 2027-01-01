//! Mensajes con su envío en la cola: guardar el mensaje y encolar el trabajo son una sola transacción.
//! `BASE_URL=postgres://usuario:clave@localhost/mensajes stroma mensajes serve`

use std::process::ExitCode;

use stroma::Program;
use stroma::clap::{self, Parser};
use stroma::command::{self, Outcome, Secret, env, env_or};
use stroma::db::{Migrations, migrate};
use stroma::prelude::*;
use stroma::queue::{self, Failed, Options, Queue, QueueError, Task, Worker};

#[data(row)]
pub struct Mensaje {
    pub id: i64,
    pub para: String,
    pub texto: String,
    pub estado: String,
}

#[data]
pub struct NuevoMensaje {
    pub para: String,
    pub texto: String,
}

impl Validate for NuevoMensaje {
    fn validate(&self, v: &mut Validator) {
        v.text("texto", &self.texto, 500);
        v.check("para", self.para.contains('@'), "debe ser un correo");
    }
}

#[derive(Debug, Fail)]
pub enum Fallo {
    #[fail(404, "No existe ese mensaje.")]
    NoExiste,
    #[fail(from)]
    Base(stroma::db::Error),
    #[fail(from)]
    Cola(QueueError),
}

/// El trabajo que envía un mensaje.
#[data]
pub struct Enviar {
    pub mensaje: i64,
}
impl Task for Enviar {
    const KIND: &'static str = "enviar";
}

/// Las tablas del programa, en el orden en que se crean.
pub fn tablas() -> Vec<Migrations> {
    let mensajes = Migrations::new("mensajes")
        .step("mensajes", "CREATE TABLE mensajes (id {id}, para TEXT NOT NULL, texto TEXT NOT NULL, estado TEXT NOT NULL DEFAULT 'nuevo')");
    vec![queue::migrations(), mensajes]
}

pub struct Mensajes {
    db: Db,
}

/// Mensajes
#[api]
impl Mensajes {
    /// Guarda un mensaje. Un trabajo lo envía después.
    #[post("/", status = 201)]
    async fn crear(&self, nuevo: NuevoMensaje) -> Result<Mensaje, Fallo> {
        self.db
            .tx(|tx| async move {
                let m: Mensaje =
                    sql!("INSERT INTO mensajes (para, texto) VALUES ({nuevo.para}, {nuevo.texto}) RETURNING id, para, texto, estado").one(&tx).await?;
                Queue::sql(&tx).push(&Enviar { mensaje: m.id }, Options::default()).await?;
                Ok(m)
            })
            .await
    }

    /// Un mensaje y su estado.
    #[get("/{id}")]
    async fn ver(&self, id: i64) -> Result<Mensaje, Fallo> {
        sql!("SELECT id, para, texto, estado FROM mensajes WHERE id = {id}").opt(&self.db).await?.ok_or(Fallo::NoExiste)
    }
}

/// Lo que hacen los trabajadores con cada trabajo. Puede llegar dos veces, así que envíar otra vez no cambia nada.
pub fn trabajador(db: &Db) -> Worker {
    let db = db.clone();
    Worker::new(Queue::sql(&db)).on(move |c: Enviar| {
        let db = db.clone();
        async move {
            sql!("UPDATE mensajes SET estado = 'enviado' WHERE id = {c.mensaje}").exec(&db).await.map_err(Failed::retry)?;
            Ok(())
        }
    })
}

pub fn app(db: &Db) -> App {
    let salud = db.clone();
    App::new("Mensajes").mount("/mensajes", Mensajes { db: db.clone() }).docs().health(move || {
        let db = salud.clone();
        async move { db.problem().await }
    })
}

/// Mensajes que se envían en la cola
#[derive(Parser)]
enum Comando {
    /// Atiende la web y trabaja la cola
    Serve,
    /// Las tablas de la base
    #[command(subcommand)]
    Db(command::Db),
    /// Los trabajos en espera
    #[command(subcommand)]
    Queue(command::Queue),
}

async fn correr(c: Comando) -> Outcome {
    let base: Secret = env("BASE_URL")?;
    let db = Db::open(base.expose()).await?;
    match c {
        Comando::Serve => {
            migrate(&db, &tablas()).await?;
            let cola = trabajador(&db);
            let escucha = env_or("ESCUCHA", "127.0.0.1:8080".to_string())?;
            Program::new().serve(app(&db), escucha).task(|alto| cola.run(alto)).run().await?;
        }
        Comando::Db(d) => d.run(&db, &tablas()).await?,
        Comando::Queue(q) => q.run(&Queue::sql(&db)).await?,
    }
    Ok(())
}

fn main() -> ExitCode {
    command::run(correr)
}

#[cfg(test)]
#[stroma::tokio::test(crate = "stroma::tokio")]
async fn un_mensaje_se_guarda_con_su_trabajo_y_se_cobra() {
    use stroma::serde_json::json;
    use stroma::testing::{Web, databases};
    for db in databases("mensajes").await {
        migrate(&db, &tablas()).await.unwrap();
        let web = Web::new(app(&db));
        let m: Mensaje = web.post("/mensajes").json(json!({"para": "ana@correo.example", "texto": "Hola"})).send().await.json();
        assert_eq!(m.estado, "nuevo");
        assert_eq!(trabajador(&db).drain().await.unwrap(), 1);
        assert_eq!(web.get(&format!("/mensajes/{}", m.id)).send().await.json::<Mensaje>().estado, "enviado");
        assert_eq!(web.post("/mensajes").json(json!({"para": "ana", "texto": ""})).send().await.status, 422);
        assert_eq!(web.get("/mensajes/9").send().await.status, 404);
        assert_eq!(trabajador(&db).drain().await.unwrap(), 0);
    }
}
