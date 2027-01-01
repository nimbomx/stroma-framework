//! Unas notas con tres herramientas. Las usan el agente, las evals y el servidor MCP.

use stroma::db::{Migrations, migrate};
use stroma::prelude::*;

#[derive(Clone)]
pub struct Notas {
    db: Db,
}

/// La base vive en la memoria: cada vez que corres el ejemplo empieza igual.
pub async fn abrir() -> Result<Notas, Box<dyn std::error::Error + Send + Sync>> {
    let db = Db::memory().await;
    let tablas = Migrations::new("notas").step(
        "tablas",
        "CREATE TABLE notas (id BIGINT PRIMARY KEY, tema TEXT NOT NULL, texto TEXT NOT NULL);
        INSERT INTO notas VALUES (7, 'reunión', 'Es el martes a las 10.'), (8, 'compras', 'Café y pan.')",
    );
    migrate(&db, &[tablas]).await?;
    Ok(Notas { db })
}

#[tools]
impl Notas {
    /// Lee la nota de un tema, en una o dos palabras.
    #[tool(name = "notas_leer", read_only)]
    async fn leer(&self, tema: String) -> Result<String, Problem> {
        let tema = tema.to_lowercase();
        let texto = sql!("SELECT texto FROM notas WHERE tema = {tema}").scalar_opt(&self.db).await?;
        texto.ok_or_else(|| Problem::new(404, "No hay una nota con ese tema."))
    }
    /// Borra una nota por su número. No se puede deshacer.
    #[tool(name = "notas_borrar", destructive)]
    async fn borrar(&self, id: i64) -> Result<String, Problem> {
        match sql!("DELETE FROM notas WHERE id = {id}").exec(&self.db).await? {
            0 => Err(Problem::new(404, "No existe esa nota.")),
            _ => Ok(format!("La nota {id} se borró.")),
        }
    }
    /// Cuántas notas hay. Pide un permiso aparte.
    #[tool(name = "notas_contar", read_only, scope = "notas:contar")]
    async fn contar(&self) -> Result<i64, Problem> {
        Ok(sql!("SELECT COUNT(*) FROM notas").scalar(&self.db).await?)
    }
}

impl Notas {
    pub async fn estado(&self, id: i64) -> Result<&'static str, Problem> {
        let hay: i64 = sql!("SELECT COUNT(*) FROM notas WHERE id = {id}").scalar(&self.db).await?;
        Ok(if hay > 0 { "existe" } else { "ya no existe" })
    }
}
