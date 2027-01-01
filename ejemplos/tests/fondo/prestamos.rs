//! Préstamos con reloj, avisos que se guardan con su dato, presencia y un candado entre procesos.

use std::sync::Arc;

use stroma::axum::response::Response;
use stroma::cache::{self, Cache, CacheError};
use stroma::db::{self, Clock, Migrations, migrate};
use stroma::events::{Bus, Events};
use stroma::prelude::*;
use stroma::testing::{Web, databases};
use stroma::ws::{Client, Gateway, Hub, Limits, Upgrade};

#[data(row)]
#[derive(PartialEq)]
pub struct Prestamo {
    pub id: i64,
    pub libro: String,
    pub vence: i64,
}

pub fn tablas() -> Vec<Migrations> {
    let prestamos = Migrations::new("prestamos")
        .step("prestamos", "CREATE TABLE prestamos (id {id}, libro TEXT NOT NULL, vence {int} NOT NULL)")
        .step("historial", "CREATE TABLE historial (id {id}, que TEXT NOT NULL)");
    vec![cache::migrations(), prestamos]
}

/// Presta un libro por siete días. El préstamo y lo que escriban sus oyentes se guardan juntos.
pub async fn prestar(db: &Db, eventos: &Events, libro: &str) -> Result<Prestamo, Problem> {
    let vence = db.now() + 7 * 86_400;
    db.tx(|tx| async move {
        let p: Prestamo = sql!("INSERT INTO prestamos (libro, vence) VALUES ({libro}, {vence}) RETURNING id, libro, vence").one(&tx).await?;
        eventos.emit(&tx, p.clone()).await?;
        Ok(p)
    })
    .await
}

pub async fn vencidos(db: &Db) -> Result<Vec<Prestamo>, db::Error> {
    sql!("SELECT id, libro, vence FROM prestamos WHERE vence < {db.now()} ORDER BY id").all(db).await
}

/// Anota cada préstamo y avisa a los demás procesos, dentro de la transacción de quien lo emitió.
pub fn oyentes(avisos: &Bus) -> Events {
    let avisos = avisos.clone();
    Events::new()
        .on(|p: Arc<Prestamo>, tx| async move {
            sql!("INSERT INTO historial (que) VALUES ({p.libro})").exec(&tx).await?;
            Ok(())
        })
        .on(move |p: Arc<Prestamo>, tx| {
            let avisos = avisos.within(&tx);
            async move { Ok(avisos.publish("prestamos", &p.libro).await?) }
        })
}

/// Si a este proceso le toca el resumen de ese día.
pub async fn me_toca(cache: &Cache, dia: &str) -> Result<bool, CacheError> {
    cache.add(&format!("resumen:{dia}"), "1", 86_400).await
}

/// Quién está en una sala.
#[data]
pub struct Presente {
    pub sala: String,
    pub nombre: String,
}

pub struct Presencia {
    pub avisos: Bus,
    pub cache: Cache,
}

impl Presencia {
    async fn avisar(&self, p: &Presente, que: &str) {
        let texto = stroma::serde_json::json!({ "que": que, "quien": p.nombre }).to_string();
        if let Err(e) = self.avisos.publish(&format!("sala:{}", p.sala), &texto).await {
            stroma::tracing::warn!("presencia: {e}");
        }
    }
}

impl Gateway for Presencia {
    type Data = Presente;
    async fn opened(&self, c: &Client<Presente>) {
        c.join(&format!("sala:{}", c.data.sala));
        self.avisar(&c.data, "entra").await;
    }
    async fn message(&self, c: &Client<Presente>, texto: String) {
        if texto == "escribe" && self.cache.allow(&format!("escribe:{}", c.id), 5, 10).await.unwrap_or(false) {
            self.avisar(&c.data, "escribe").await;
        }
    }
    async fn closed(&self, c: &Client<Presente>) {
        self.avisar(&c.data, "sale").await;
    }
}

struct Sala {
    vivos: Hub,
    presencia: Arc<Presencia>,
}

/// La sala
#[api]
impl Sala {
    /// Entra a la sala. En tu proyecto, el nombre sale de la sesión.
    #[get("/{sala}/{nombre}")]
    async fn entrar(&self, sala: String, nombre: String, #[extract] up: Upgrade) -> Response {
        self.vivos.accept(up, "http://biblioteca.test", self.presencia.clone(), Presente { sala, nombre })
    }
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn la_sala_dice_quien_entra_y_quien_sale() {
    let avisos = Bus::memory();
    let mut oido = avisos.listen();
    let vivos = Hub::new(&avisos, Limits::default());
    let presencia = Arc::new(Presencia { avisos, cache: Cache::memory() });
    let web = Web::new(App::new("Sala").mount("/", Sala { vivos, presencia }));

    let mut ana = web.get("/uno/Ana").socket().await.unwrap();
    assert_eq!(oido.recv().await.unwrap().text, r#"{"que":"entra","quien":"Ana"}"#);
    ana.send("escribe").await;
    assert_eq!(oido.recv().await.unwrap().text, r#"{"que":"escribe","quien":"Ana"}"#);
    drop(ana);
    let ultimo = oido.recv().await.unwrap();
    assert_eq!((ultimo.channel.as_str(), ultimo.text.as_str()), ("sala:uno", r#"{"que":"sale","quien":"Ana"}"#));
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn un_prestamo_vence_al_octavo_dia() {
    for db in databases("fondo_reloj").await {
        let reloj = Clock::fixed(1_800_000_000);
        let db = db.with_clock(reloj.clone());
        migrate(&db, &tablas()).await.unwrap();
        let p = prestar(&db, &Events::new(), "Aura").await.unwrap();
        assert_eq!(vencidos(&db).await.unwrap(), []);
        reloj.advance(8 * 86_400);
        assert_eq!(vencidos(&db).await.unwrap(), [p]);
    }
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn si_un_oyente_falla_no_queda_nada() {
    for db in databases("fondo_oyente").await {
        migrate(&db, &tablas()).await.unwrap();
        let avisos = Bus::memory();
        let mut oido = avisos.listen();
        prestar(&db, &oyentes(&avisos), "Aura").await.unwrap();
        assert_eq!(oido.recv().await.unwrap().text, "Aura");

        let terco = oyentes(&avisos).on(|_: Arc<Prestamo>, _db| async { Err(Problem::new(503, "no")) });
        assert!(prestar(&db, &terco, "Balún Canán").await.is_err());
        let cuantos = async |q: stroma::db::Query| q.scalar::<i64>(&db).await.unwrap();
        assert_eq!((cuantos(sql!("SELECT count(*) FROM prestamos")).await, cuantos(sql!("SELECT count(*) FROM historial")).await), (1, 1));
    }
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn el_resumen_le_toca_a_uno() {
    for db in databases("fondo_candado").await {
        migrate(&db, &tablas()).await.unwrap();
        let (uno, otro) = (Cache::sql(&db), Cache::sql(&db));
        assert!(me_toca(&uno, "2027-01-15").await.unwrap());
        assert!(!me_toca(&otro, "2027-01-15").await.unwrap());
        assert!(me_toca(&otro, "2027-01-16").await.unwrap());
    }
}
