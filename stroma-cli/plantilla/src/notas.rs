//! Un módulo: su tabla, sus reglas y sus rutas. Cámbialo por el tuyo.

use stroma::auth::Identity;
use stroma::db::Migrations;
use stroma::prelude::*;

#[data(row)]
pub struct Nota {
    pub id: i64,
    pub texto: String,
}

#[data]
pub struct NuevaNota {
    pub texto: String,
}

impl Validate for NuevaNota {
    fn validate(&self, v: &mut Validator) {
        v.text("texto", &self.texto, 1000);
    }
}

/// Por qué algo no se pudo hacer, con su estado HTTP.
#[derive(Debug, Fail)]
pub enum Fallo {
    #[fail(404, "No tienes nada con ese id.")]
    NoExiste,
    #[fail(from)]
    Base(stroma::db::Error),
}

/// Sus tablas. `tablas` en `lib.rs` las nombra.
pub fn tablas() -> Migrations {
    Migrations::new("notas").step("notas", "CREATE TABLE notas (id {id}, persona_id {int} NOT NULL, texto TEXT NOT NULL)")
}

/// Cada persona ve solo lo que guardó.
pub struct Notas {
    db: Db,
}

impl Notas {
    pub fn new(db: &Db) -> Self {
        Self { db: db.clone() }
    }
}

/// Notas
#[api(guard = Identity, tools = "notas_")]
impl Notas {
    /// Lo que la persona guardó en `notas`, de lo más nuevo a lo más viejo.
    #[get("/")]
    async fn lista(&self, yo: Identity) -> Result<Vec<Nota>, Fallo> {
        Ok(sql!("SELECT id, texto FROM notas WHERE persona_id = {yo.user.id} ORDER BY id DESC LIMIT 100").all(&self.db).await?)
    }

    /// Guarda en `notas`.
    #[post("/", status = 201)]
    async fn crear(&self, yo: Identity, nueva: NuevaNota) -> Result<Nota, Fallo> {
        Ok(sql!("INSERT INTO notas (persona_id, texto) VALUES ({yo.user.id}, {nueva.texto}) RETURNING id, texto").one(&self.db).await?)
    }

    /// Borra de `notas`. No se puede deshacer.
    #[delete("/{id}")]
    async fn borrar(&self, yo: Identity, id: i64) -> Result<(), Fallo> {
        match sql!("DELETE FROM notas WHERE id = {id} AND persona_id = {yo.user.id}").exec(&self.db).await? {
            0 => Err(Fallo::NoExiste),
            _ => Ok(()),
        }
    }
}
