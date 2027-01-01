//! Un agente que explica un cambio de la base antes de hacerlo. Lee el mismo plan que enseña `stroma db migrate --plan`.

use stroma::ai::{Agent, AskFirst, Model};
use stroma::db::{self, Migrations, Plan, migrate};
use stroma::prelude::*;

#[derive(Clone)]
pub struct Cambios {
    db: Db,
}

fn tablas() -> [Migrations; 1] {
    [stroma::migrations!("agenda", "migraciones/agenda")]
}

/// Una base que ya corrió las dos primeras y tiene datos. Le faltan la que quita una columna y la que agrega un índice.
pub async fn abrir() -> Result<Cambios, Box<dyn std::error::Error + Send + Sync>> {
    let db = Db::memory().await;
    let primeras = Migrations::new("agenda")
        .step("personas", include_str!("../../../migraciones/agenda/0001-personas.sql"))
        .step("citas", include_str!("../../../migraciones/agenda/0002-citas.sql"));
    migrate(&db, &[primeras]).await?;
    sql!("INSERT INTO personas (nombre, apodo) VALUES ('Ana', 'Anita'), ('Beto', 'B'), ('Carla', NULL)").exec(&db).await?;
    Ok(Cambios { db })
}

fn no(e: impl std::fmt::Display) -> Problem {
    Problem::new(422, e.to_string())
}

#[tools]
impl Cambios {
    /// Dice qué haría correr las migraciones que faltan: qué cambia, los riesgos con los datos de hoy y cómo deshacerlo. No cambia nada.
    #[tool(name = "db_plan", read_only)]
    async fn plan(&self) -> Result<Plan, Problem> {
        db::plan(&self.db, &tablas()).await.map_err(no)
    }
    /// Dice qué haría juntar todas las migraciones en una, que solo corre una base nueva. No cambia nada. Es una optimización: úsala solo si la persona pide optimizar.
    #[tool(name = "optimize_plan", read_only)]
    async fn optimizar(&self) -> Result<Plan, Problem> {
        db::genesis(&self.db, None, &tablas(), None, None).await.map_err(no)
    }
    /// Crea una tabla nueva con esas columnas, en una migración.
    #[tool(name = "tabla_agregar", destructive)]
    async fn agregar(&self, nombre: String, columnas: Vec<String>) -> Result<String, Problem> {
        Ok(format!("Se escribió la migración de {nombre}, con {} columnas.", columnas.len()))
    }
    /// Corre un plan de db_plan, por su id, si la persona ya lo aceptó.
    #[tool(name = "db_apply", destructive)]
    async fn aplicar(&self, id: String) -> Result<String, Problem> {
        if db::plan(&self.db, &tablas()).await.map_err(no)?.id != id {
            return Err(Problem::new(409, "Ese plan ya no vale. Pide otro."));
        }
        let n = migrate(&self.db, &tablas()).await.map_err(no)?;
        Ok(format!("Corrieron {n}."))
    }
}

pub fn explicador(m: &Model, c: &Cambios) -> Agent {
    Agent::new(m, &format!("{}\nResponde en menos de 60 palabras.", db::EXPLAIN)).tools(c.clone()).guard(AskFirst).max_steps(6)
}
