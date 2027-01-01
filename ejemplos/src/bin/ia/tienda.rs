//! Una tienda con tres herramientas. Las usan el agente, las evals y el servidor MCP.

use stroma::db::{Migrations, migrate};
use stroma::prelude::*;

#[derive(Clone)]
pub struct Tienda {
    pub db: Db,
}

/// La base vive en la memoria: cada vez que corres el ejemplo empieza igual.
pub async fn abrir() -> Result<Tienda, Box<dyn std::error::Error + Send + Sync>> {
    let db = Db::memory().await;
    let tablas = Migrations::new("tienda").step(
        "tablas",
        "CREATE TABLE productos (nombre TEXT PRIMARY KEY, precio BIGINT NOT NULL);
        CREATE TABLE pedidos (id BIGINT PRIMARY KEY, estado TEXT NOT NULL);
        INSERT INTO productos VALUES ('taza', 120), ('plato', 90);
        INSERT INTO pedidos VALUES (7, 'nuevo'), (8, 'nuevo')",
    );
    migrate(&db, &[tablas]).await?;
    Ok(Tienda { db })
}

#[tools]
impl Tienda {
    /// El precio de un producto, en pesos.
    #[tool(read_only)]
    async fn precio(&self, producto: String) -> Result<i64, Problem> {
        let p = sql!("SELECT precio FROM productos WHERE nombre = {producto}").scalar_opt(&self.db).await?;
        p.ok_or_else(|| Problem::new(404, "No vendemos ese producto."))
    }
    /// Cancela un pedido. No se puede deshacer.
    #[tool(name = "pedidos_cancelar", destructive)]
    async fn cancelar(&self, id: i64) -> Result<String, Problem> {
        match sql!("UPDATE pedidos SET estado = 'cancelado' WHERE id = {id}").exec(&self.db).await? {
            0 => Err(Problem::new(404, "No existe ese pedido.")),
            _ => Ok(format!("El pedido {id} quedó cancelado.")),
        }
    }
    /// Cuántos pedidos hay. Solo para quien lleva la tienda.
    #[tool(name = "pedidos_contar", read_only, scope = "pedidos:ver")]
    async fn contar(&self) -> Result<i64, Problem> {
        Ok(sql!("SELECT COUNT(*) FROM pedidos").scalar(&self.db).await?)
    }
}

impl Tienda {
    pub async fn estado(&self, id: i64) -> Result<String, Problem> {
        Ok(sql!("SELECT estado FROM pedidos WHERE id = {id}").scalar(&self.db).await?)
    }
}
