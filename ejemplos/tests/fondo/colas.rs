//! Un cobro que no se repite, un informe por partes y una cola aparte para lo urgente.

use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use stroma::db::{Migrations, migrate};
use stroma::prelude::*;
use stroma::queue::{self, Counts, Failed, Options, Queue, QueueError, Task, Worker};
use stroma::testing::databases;

#[data]
pub struct Cobro {
    pub pedido: i64,
    pub pesos: i64,
    /// Los cobros que se guardaron antes de este campo no lo traen.
    #[serde(default = "pesos_mexicanos")]
    pub moneda: String,
}
impl Task for Cobro {
    const KIND: &'static str = "cobro";
}
fn pesos_mexicanos() -> String {
    "MXN".into()
}

/// Suma los cobros de cien en cien. `desde` es el último pedido que ya sumó.
#[data]
pub struct Informe {
    pub desde: i64,
}
impl Task for Informe {
    const KIND: &'static str = "informe";
}

pub fn tablas() -> Vec<Migrations> {
    let cobros = Migrations::new("cobros")
        .step("cobros", "CREATE TABLE cobros (pedido {int} PRIMARY KEY, recibo TEXT NOT NULL)")
        .step("avance", "CREATE TABLE avance (id {int} PRIMARY KEY, partes {int} NOT NULL)");
    vec![queue::migrations(), cobros]
}

/// La empresa de pagos. `llave` es la misma cada vez que se intenta el mismo cobro.
pub trait Pagos: Send + Sync + 'static {
    /// Devuelve el estado de la respuesta y su texto.
    fn cobrar(&self, llave: &str, c: &Cobro) -> impl Future<Output = Result<(u16, String), String>> + Send;
}

pub async fn cobrar(db: &Db, pagos: &impl Pagos, c: Cobro) -> Result<(), Failed> {
    let hecho = sql!("SELECT recibo FROM cobros WHERE pedido = {c.pedido}").scalar_opt::<String>(db).await?;
    if hecho.is_some() {
        return Ok(());
    }
    let (estado, texto) = pagos.cobrar(&format!("pedido-{}", c.pedido), &c).await.map_err(Failed::retry)?;
    match estado {
        200..=299 => {}
        400..=499 if estado != 429 => return Err(Failed::discard(format!("pagos contestó {estado}"))),
        _ => return Err(Failed::retry(format!("pagos contestó {estado}"))),
    }
    sql!("INSERT INTO cobros (pedido, recibo) VALUES ({c.pedido}, {texto}) ON CONFLICT DO NOTHING").exec(db).await?;
    Ok(())
}

pub async fn encolar(cola: &Queue, pedido: i64, pesos: i64) -> Result<bool, QueueError> {
    let o = Options { queue: "pagos".into(), unique: format!("pedido-{pedido}"), priority: 10, max_attempts: 8, ..Options::default() };
    cola.push(&Cobro { pedido, pesos, moneda: pesos_mexicanos() }, o).await
}

pub async fn informar(db: &Db, i: Informe) -> Result<(), Failed> {
    let parte = sql!("SELECT pedido FROM cobros WHERE pedido > {i.desde} ORDER BY pedido LIMIT 100").scalars::<i64>(db).await?;
    let Some(ultimo) = parte.last().copied() else { return Ok(()) };
    db.tx(|tx| async move {
        sql!("INSERT INTO avance (id, partes) VALUES (1, 1) ON CONFLICT (id) DO UPDATE SET partes = avance.partes + 1").exec(&tx).await?;
        Queue::sql(&tx).push(&Informe { desde: ultimo }, Options::default()).await.map_err(Failed::retry)?;
        Ok(())
    })
    .await
}

/// Dos trabajadores: uno solo para pagos, y otro para lo que puede tardar.
pub fn trabajadores(db: &Db, pagos: Arc<impl Pagos>) -> (Worker, Worker) {
    let (d1, d2) = (db.clone(), db.clone());
    let urgentes = Worker::new(Queue::sql(db)).queues(&["pagos"]).size(4).on(move |c: Cobro| {
        let (db, pagos) = (d1.clone(), pagos.clone());
        async move { cobrar(&db, &*pagos, c).await }
    });
    let lentos = Worker::new(Queue::sql(db)).size(1).on(move |i: Informe| {
        let db = d2.clone();
        async move { informar(&db, i).await }
    });
    (urgentes, lentos)
}

/// Contesta siempre lo mismo y cuenta cuántas veces le preguntan.
struct Fingidos(u16, AtomicUsize);
impl Pagos for Fingidos {
    async fn cobrar(&self, llave: &str, _: &Cobro) -> Result<(u16, String), String> {
        self.1.fetch_add(1, Ordering::Relaxed);
        Ok((self.0, format!("R-{llave}")))
    }
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn un_cobro_se_hace_una_vez() {
    for db in databases("fondo_cobro").await {
        migrate(&db, &tablas()).await.unwrap();
        let (cola, pagos) = (Queue::sql(&db), Arc::new(Fingidos(200, AtomicUsize::new(0))));
        let (urgentes, _) = trabajadores(&db, pagos.clone());
        assert!(encolar(&cola, 1, 100).await.unwrap());
        assert!(!encolar(&cola, 1, 100).await.unwrap());
        assert_eq!(urgentes.drain().await.unwrap(), 1);
        assert!(encolar(&cola, 1, 100).await.unwrap());
        assert_eq!(urgentes.drain().await.unwrap(), 1);
        assert_eq!(pagos.1.load(Ordering::Relaxed), 1);
    }
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn un_rechazo_se_descarta_y_una_caida_espera() {
    for db in databases("fondo_rechazo").await {
        migrate(&db, &tablas()).await.unwrap();
        let cola = Queue::sql(&db);
        let (urgentes, _) = trabajadores(&db, Arc::new(Fingidos(402, AtomicUsize::new(0))));
        encolar(&cola, 1, 100).await.unwrap();
        assert_eq!(urgentes.drain().await.unwrap(), 1);
        assert_eq!(cola.counts().await.unwrap(), Counts { waiting: 0, running: 0, failed: 1 });

        let (urgentes, _) = trabajadores(&db, Arc::new(Fingidos(503, AtomicUsize::new(0))));
        encolar(&cola, 2, 100).await.unwrap();
        assert_eq!(urgentes.drain().await.unwrap(), 1);
        assert_eq!(cola.counts().await.unwrap().waiting, 1);
    }
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn un_informe_avanza_por_partes() {
    for db in databases("fondo_informe").await {
        migrate(&db, &tablas()).await.unwrap();
        for p in 1..=250 {
            sql!("INSERT INTO cobros (pedido, recibo) VALUES ({p}, 'R')").exec(&db).await.unwrap();
        }
        let (_, lentos) = trabajadores(&db, Arc::new(Fingidos(200, AtomicUsize::new(0))));
        Queue::sql(&db).push(&Informe { desde: 0 }, Options::default()).await.unwrap();
        // Tres partes con pedidos, y una vacía que termina...
        assert_eq!(lentos.drain().await.unwrap(), 4);
        assert_eq!(sql!("SELECT partes FROM avance").scalar::<i64>(&db).await.unwrap(), 3);
    }
}

#[test]
fn un_cobro_viejo_todavia_se_lee() {
    let c: Cobro = stroma::serde_json::from_str(r#"{"pedido":1,"pesos":5}"#).unwrap();
    assert_eq!(c.moneda, "MXN");
}
