//! Pedidos con su cobro en la cola: guardar el pedido y encolar el trabajo son una sola transacción.
//! `BASE_URL=postgres://usuario:clave@localhost/pedidos cargo run -p ejemplos --bin pedidos -- serve`

use std::process::ExitCode;

use stroma::Program;
use stroma::clap::{self, Parser};
use stroma::command::{self, Outcome, Secret, env, env_or};
use stroma::db::{Migrations, migrate};
use stroma::prelude::*;
use stroma::queue::{self, Failed, Options, Queue, QueueError, Task, Worker};

#[data(row)]
pub struct Pedido {
    pub id: i64,
    pub cliente: String,
    pub total: i64,
    pub estado: String,
}

#[data]
pub struct NuevoPedido {
    pub cliente: String,
    pub total: i64,
}

impl Validate for NuevoPedido {
    fn validate(&self, v: &mut Validator) {
        v.text("cliente", &self.cliente, 80);
        v.check("total", self.total > 0, "debe ser mayor que cero");
    }
}

#[derive(Debug, Fail)]
pub enum Fallo {
    #[fail(404, "No existe ese pedido.")]
    NoExiste,
    #[fail(from)]
    Base(stroma::db::Error),
    #[fail(from)]
    Cola(QueueError),
}

/// El trabajo que cobra un pedido.
#[data]
pub struct Cobrar {
    pub pedido: i64,
}
impl Task for Cobrar {
    const KIND: &'static str = "cobrar";
}

/// Las tablas del programa, en el orden en que se crean.
pub fn tablas() -> Vec<Migrations> {
    let pedidos = Migrations::new("pedidos")
        .step("pedidos", "CREATE TABLE pedidos (id {id}, cliente TEXT NOT NULL, total {int} NOT NULL, estado TEXT NOT NULL DEFAULT 'nuevo')");
    vec![queue::migrations(), pedidos]
}

pub struct Pedidos {
    db: Db,
}

/// Pedidos
#[api]
impl Pedidos {
    /// Guarda un pedido. Un trabajo lo cobra después.
    #[post("/", status = 201)]
    async fn crear(&self, nuevo: NuevoPedido) -> Result<Pedido, Fallo> {
        self.db
            .tx(|tx| async move {
                let p: Pedido =
                    sql!("INSERT INTO pedidos (cliente, total) VALUES ({nuevo.cliente}, {nuevo.total}) RETURNING id, cliente, total, estado").one(&tx).await?;
                Queue::sql(&tx).push(&Cobrar { pedido: p.id }, Options::default()).await?;
                Ok(p)
            })
            .await
    }

    /// Un pedido y su estado.
    #[get("/{id}")]
    async fn ver(&self, id: i64) -> Result<Pedido, Fallo> {
        sql!("SELECT id, cliente, total, estado FROM pedidos WHERE id = {id}").opt(&self.db).await?.ok_or(Fallo::NoExiste)
    }
}

/// Lo que hacen los trabajadores con cada trabajo. Puede llegar dos veces, así que cobrar otra vez no cambia nada.
pub fn trabajador(db: &Db) -> Worker {
    let db = db.clone();
    Worker::new(Queue::sql(&db)).on(move |c: Cobrar| {
        let db = db.clone();
        async move {
            sql!("UPDATE pedidos SET estado = 'cobrado' WHERE id = {c.pedido}").exec(&db).await.map_err(Failed::retry)?;
            Ok(())
        }
    })
}

pub fn app(db: &Db) -> App {
    let salud = db.clone();
    App::new("Pedidos").mount("/pedidos", Pedidos { db: db.clone() }).docs().health(move || {
        let db = salud.clone();
        async move { db.problem().await }
    })
}

/// Pedidos que se cobran en la cola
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
async fn un_pedido_se_guarda_con_su_trabajo_y_se_cobra() {
    use stroma::serde_json::json;
    use stroma::testing::{Web, databases};
    for db in databases("pedidos").await {
        migrate(&db, &tablas()).await.unwrap();
        let web = Web::new(app(&db));
        let p: Pedido = web.post("/pedidos").json(json!({"cliente": "Ana", "total": 100})).send().await.json();
        assert_eq!(p.estado, "nuevo");
        assert_eq!(trabajador(&db).drain().await.unwrap(), 1);
        assert_eq!(web.get(&format!("/pedidos/{}", p.id)).send().await.json::<Pedido>().estado, "cobrado");
        assert_eq!(web.post("/pedidos").json(json!({"cliente": "", "total": 0})).send().await.status, 422);
        assert_eq!(web.get("/pedidos/9").send().await.status, 404);
        assert_eq!(trabajador(&db).drain().await.unwrap(), 0);
    }
}
