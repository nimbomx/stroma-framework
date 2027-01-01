//! Una sala de conversación por WebSocket. Un mensaje llega a todos, aunque estén en otro proceso.

use std::sync::Arc;

use maud::html;
use stroma::auth::Identity;
use stroma::axum::response::Response;
use stroma::cache::Cache;
use stroma::db::Migrations;
use stroma::events::Bus;
use stroma::prelude::*;
use stroma::ws::{Client, Gateway, Hub, Upgrade};

use crate::Piezas;
use crate::paginas::Marco;

const SALA: &str = "sala";

#[data(row)]
pub struct Mensaje {
    pub id: i64,
    pub autor: String,
    pub texto: String,
}

pub fn tablas() -> Migrations {
    Migrations::new("sala").step("mensajes", "CREATE TABLE mensajes (id {id}, autor TEXT NOT NULL, texto TEXT NOT NULL, creado {int} NOT NULL)")
}

/// Las reglas de la sala.
pub struct Sala {
    db: Db,
    cache: Cache,
    avisos: Bus,
}

impl Sala {
    pub async fn ultimos(&self) -> Result<Vec<Mensaje>, Problem> {
        let mut m: Vec<Mensaje> = sql!("SELECT id, autor, texto FROM mensajes ORDER BY id DESC LIMIT 50").all(&self.db).await?;
        m.reverse();
        Ok(m)
    }

    /// Guarda un mensaje y lo lleva a todos. Cada persona puede decir uno por segundo.
    async fn decir(&self, yo: &Identity, texto: &str) -> Result<(), Problem> {
        yo.authorize("sala")?;
        let mut v = Validator::new();
        v.text("texto", texto, 500);
        v.finish()?;
        self.cache.limit(&format!("decir:{}", yo.user.id), 1, 1).await?;
        let (texto, ahora) = (texto.trim(), self.db.now());
        let m: Mensaje =
            sql!("INSERT INTO mensajes (autor, texto, creado) VALUES ({yo.user.name}, {texto}, {ahora}) RETURNING id, autor, texto").one(&self.db).await?;
        self.avisos.publish_json(SALA, &m).await?;
        Ok(())
    }
}

/// Qué pasa con cada conexión abierta.
impl Gateway for Sala {
    type Data = Identity;
    async fn opened(&self, c: &Client<Identity>) {
        c.join(SALA);
    }
    async fn message(&self, c: &Client<Identity>, texto: String) {
        // Todos lo reciben por la sala, también quien lo dijo...
        if let Err(p) = self.decir(&c.data, &texto).await {
            c.send(stroma::serde_json::json!({ "error": p.text() }).to_string());
        }
    }
}

pub struct Rutas {
    sala: Arc<Sala>,
    vivos: Hub,
    marco: Marco,
}

impl Rutas {
    pub fn new(p: &Piezas, marco: &Marco) -> Self {
        let sala = Sala { db: p.db.clone(), cache: p.cache.clone(), avisos: p.avisos.clone() };
        Self { sala: Arc::new(sala), vivos: p.vivos.clone(), marco: marco.clone() }
    }
}

/// Sala
#[api(guard = Identity)]
impl Rutas {
    /// La página de la sala.
    #[get("/")]
    async fn pagina(&self, yo: Identity) -> Result<Response, Problem> {
        yo.authorize("sala")?;
        let dichos = self.sala.ultimos().await?;
        Ok(self.marco.privada(
            "Sala",
            "/sala",
            &yo.user,
            html! {
                p class="muted" { "Abre esta página en dos ventanas. Lo que escribes en una aparece en la otra por WebSocket." }
                section class="card" data-sala {
                    ol class="dichos" aria-live="polite" { @for m in &dichos { li { strong { (m.autor) } " " (m.texto) } } }
                    p class="error" role="alert" {}
                    form class="fila" {
                        input name="texto" maxlength="500" autocomplete="off" aria-label="Mensaje" placeholder="Di algo" required;
                        button class="primary" { "Enviar" }
                    }
                    p class="muted" data-estado { "Conectando…" }
                }
            },
        ))
    }

    /// Abre el WebSocket.
    #[get("/vivo")]
    async fn vivo(&self, yo: Identity, #[extract] up: Upgrade) -> Result<Response, Problem> {
        yo.authorize("sala")?;
        Ok(self.vivos.accept(up, self.marco.origen(), self.sala.clone(), yo))
    }
}
