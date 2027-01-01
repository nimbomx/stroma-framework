//! Salas de conversación: cuentas, eventos, caché, límites y WebSockets. Un mensaje llega a todos, aunque estén en otro proceso.
//! `BASE_URL=postgres://usuario:clave@localhost/sala cargo run -p ejemplos --bin sala`

use std::process::ExitCode;
use std::sync::Arc;

use stroma::Program;
use stroma::auth::{self, Accounts, Identity, Rules, User};
use stroma::axum::response::Response;
use stroma::cache::{self, Cache, CacheError};
use stroma::clap::{self, Parser};
use stroma::command::{self, Outcome, Secret, env, env_or};
use stroma::db::{Migrations, migrate};
use stroma::events::{Bus, BusError, Events};
use stroma::prelude::*;
use stroma::ws::{Client, Gateway, Hub, Limits, Upgrade};

/// Lo que se dice en una sala. También es el evento que otros escuchan.
#[data(row)]
pub struct Mensaje {
    pub id: i64,
    pub sala: String,
    pub autor: String,
    pub texto: String,
}

#[derive(Debug, Fail)]
pub enum Fallo {
    #[fail(from)]
    Base(stroma::db::Error),
    #[fail(from)]
    Cache(CacheError),
    #[fail(from)]
    Otro(Problem),
}

pub fn tablas() -> Vec<Migrations> {
    let salas = Migrations::new("sala")
        .step("mensajes", "CREATE TABLE mensajes (id {id}, sala TEXT NOT NULL, autor TEXT NOT NULL, texto TEXT NOT NULL)")
        .step("por sala", "CREATE INDEX mensajes_sala ON mensajes (sala, id)");
    vec![auth::migrations(), cache::migrations(), salas]
}

/// Las reglas de las salas. No saben quién escucha.
#[derive(Clone)]
pub struct Salas {
    db: Db,
    cache: Cache,
    eventos: Events,
}

impl Salas {
    /// Guarda un mensaje y avisa. Cada persona puede decir 30 por minuto.
    pub async fn decir(&self, sala: &str, autor: &User, texto: &str) -> Result<Mensaje, Fallo> {
        let mut v = Validator::new();
        v.text("texto", texto, 2000);
        v.finish()?;
        self.cache.limit(&format!("decir:{}", autor.id), 30, 60).await?;
        let m: Mensaje = sql!("INSERT INTO mensajes (sala, autor, texto) VALUES ({sala}, {autor.name}, {texto.trim()}) RETURNING id, sala, autor, texto")
            .one(&self.db)
            .await?;
        self.eventos.emit(&self.db, m.clone()).await?;
        Ok(m)
    }

    /// Los últimos 50 mensajes, de la caché cuando están ahí.
    pub async fn ultimos(&self, sala: &str) -> Result<Vec<Mensaje>, Fallo> {
        let leer = || async { Ok(sql!("SELECT id, sala, autor, texto FROM mensajes WHERE sala = {sala} ORDER BY id DESC LIMIT 50").all(&self.db).await?) };
        self.cache.remember(&format!("sala:{sala}"), 60, leer).await
    }
}

/// Quién reacciona a un mensaje: la caché olvida la lista, y el aviso sale a todos los procesos.
pub fn eventos(cache: &Cache, avisos: &Bus) -> Events {
    let (cache, avisos) = (cache.clone(), avisos.clone());
    Events::new()
        .on(move |m: Arc<Mensaje>, _db| {
            let cache = cache.clone();
            async move { Ok(cache.forget(&format!("sala:{}", m.sala)).await?) }
        })
        .on(move |m: Arc<Mensaje>, _db| {
            let avisos = avisos.clone();
            async move {
                let texto = stroma::serde_json::to_string(&*m).map_err(Problem::internal)?;
                match avisos.publish(&format!("sala:{}", m.sala), &texto).await {
                    // Quien lo reciba verá el mensaje al volver a pedir la lista...
                    Ok(()) | Err(BusError::TooLong) => Ok(()),
                    Err(e) => Err(e.into()),
                }
            }
        })
}

/// Lo que la ruta sabe de cada conexión cuando la acepta.
pub struct Conectado {
    sala: String,
    yo: Identity,
}

/// Qué pasa con cada conexión abierta.
impl Gateway for Salas {
    type Data = Conectado;
    async fn opened(&self, c: &Client<Conectado>) {
        c.join(&format!("sala:{}", c.data.sala));
    }
    async fn message(&self, c: &Client<Conectado>, texto: String) {
        // Todos en la sala lo reciben, también quien lo dijo...
        let r = match c.data.yo.authorize("sala:escribir") {
            Ok(()) => self.decir(&c.data.sala, &c.data.yo.user, &texto).await.map_err(Problem::from),
            Err(p) => Err(p),
        };
        if let Err(p) = r {
            c.send(stroma::serde_json::json!({ "error": p.text() }).to_string());
        }
    }
}

struct Rutas {
    salas: Arc<Salas>,
    vivos: Hub,
    origen: String,
}

#[data]
pub struct Nuevo {
    pub texto: String,
}

/// Salas
#[api(guard = Identity)]
impl Rutas {
    /// Los últimos mensajes de una sala.
    #[get("/{sala}")]
    async fn historia(&self, sala: String) -> Result<Vec<Mensaje>, Fallo> {
        self.salas.ultimos(&sala).await
    }

    /// Dice algo en una sala.
    #[post("/{sala}", status = 201)]
    async fn escribir(&self, yo: Identity, sala: String, nuevo: Nuevo) -> Result<Mensaje, Fallo> {
        yo.authorize("sala:escribir")?;
        self.salas.decir(&sala, &yo.user, &nuevo.texto).await
    }

    /// Abre un WebSocket con la sala.
    #[get("/{sala}/vivo")]
    async fn vivo(&self, yo: Identity, sala: String, #[extract] up: Upgrade) -> Response {
        self.vivos.accept(up, &self.origen, self.salas.clone(), Conectado { sala, yo })
    }
}

/// Cualquiera se registra y escribe. Un invitado solo lee.
pub fn reglas(origen: &str) -> Rules {
    Rules::new(origen).role("miembro", &["sala:leer", "sala:escribir"]).role("invitado", &["sala:leer"]).sign_up("miembro")
}

pub fn app(db: &Db, cache: &Cache, avisos: &Bus, vivos: &Hub, origen: &str) -> App {
    let cuentas = Accounts::new(db, reglas(origen));
    let salas = Arc::new(Salas { db: db.clone(), cache: cache.clone(), eventos: eventos(cache, avisos) });
    let rutas = Rutas { salas, vivos: vivos.clone(), origen: origen.into() };
    App::new("Salas").mount("/cuenta", auth::Api::new(&cuentas)).mount("/salas", rutas.guard(cuentas.door()))
}

async fn correr() -> Outcome {
    let base: Secret = env("BASE_URL")?;
    let origen = env_or("ORIGEN", "http://localhost:8080".to_string())?;
    let db = Db::open(base.expose()).await?;
    migrate(&db, &tablas()).await?;
    let (cache, avisos) = (Cache::sql(&db), Bus::sql(&db));
    let vivos = Hub::new(&avisos, Limits::default());
    let app = app(&db, &cache, &avisos, &vivos, &origen);
    Program::new().serve(app, env_or("ESCUCHA", "127.0.0.1:8080".to_string())?).task(|alto| vivos.run(alto)).run().await?;
    Ok(())
}

/// Salas de conversación en vivo
#[derive(Parser)]
struct Nada {}

fn main() -> ExitCode {
    command::run(|_: Nada| correr())
}

#[cfg(test)]
#[stroma::tokio::test(crate = "stroma::tokio")]
async fn una_persona_se_registra_habla_y_la_sala_la_oye() {
    use stroma::serde_json::json;
    use stroma::testing::{Web, databases};
    for db in databases("sala").await {
        migrate(&db, &tablas()).await.unwrap();
        let (cache, avisos) = (Cache::memory(), Bus::memory());
        let mut oido = avisos.listen();
        let vivos = Hub::new(&avisos, Limits::default());
        let web = Web::new(app(&db, &cache, &avisos, &vivos, "http://sala.test"));
        assert_eq!(web.get("/salas/uno").send().await.status, 401);

        let alta = web.post("/cuenta/registro").json(json!({"correo": "ana@sala.test", "nombre": "Ana", "clave": "una frase larga"})).send().await;
        let ana = alta.header("set-cookie").split(';').next().unwrap().to_string();
        let con = |r: stroma::testing::Call| r.header("cookie", &ana).header("origin", "http://sala.test").send();
        assert_eq!(con(web.get("/salas/uno")).await.text(), "[]");
        assert_eq!(con(web.post("/salas/uno").json(json!({"texto": "hola"}))).await.status, 201);
        assert_eq!(oido.recv().await.unwrap().channel, "sala:uno");
        assert_eq!(con(web.get("/salas/uno")).await.json::<Vec<Mensaje>>()[0].texto, "hola");
        assert_eq!(con(web.post("/salas/uno").json(json!({"texto": " "}))).await.status, 422);
        for _ in 0..29 {
            con(web.post("/salas/uno").json(json!({"texto": "otra vez"}))).await;
        }
        assert_eq!(con(web.post("/salas/uno").json(json!({"texto": "otra vez"}))).await.status, 429);
    }
}
