//! Los productos y los pedidos: consultas, una transacción, un trabajo en segundo plano y herramientas para agentes.

use std::sync::Arc;

use stroma::auth::Identity;
use stroma::db::Migrations;
use stroma::events::Bus;
use stroma::prelude::*;
use stroma::queue::{Failed, Options, Queue, QueueError, Task};

use crate::Piezas;

/// El permiso para leer los pedidos de una persona.
pub const LEER_PEDIDOS: &str = "pedidos:leer";
/// El permiso para pedir a nombre de una persona.
pub const PEDIR: &str = "pedidos:crear";

#[data(row)]
pub struct Producto {
    pub id: i64,
    pub nombre: String,
    pub descripcion: String,
    /// En pesos.
    pub precio: i64,
    pub existencias: i64,
    pub categoria: String,
}

#[data]
pub struct Lista {
    pub pagina: i64,
    pub productos: Vec<Producto>,
}

#[data(row)]
pub struct Pedido {
    pub id: i64,
    pub producto_id: i64,
    pub cliente: String,
    pub cantidad: i64,
    pub total: i64,
    /// `nuevo` hasta que un trabajo lo cobra.
    pub estado: String,
}

#[data]
pub struct NuevoPedido {
    pub producto_id: i64,
    pub cliente: String,
    pub cantidad: i64,
}

impl Validate for NuevoPedido {
    fn validate(&self, v: &mut Validator) {
        v.text("cliente", &self.cliente, 80);
        v.check("cantidad", (1..=99).contains(&self.cantidad), "va de 1 a 99");
    }
}

#[derive(Debug, Fail)]
pub enum Fallo {
    #[fail(404, "No existe.")]
    NoExiste,
    #[fail(from)]
    Base(stroma::db::Error),
    #[fail(from)]
    Cola(QueueError),
    #[fail(from)]
    Otro(Problem),
}

/// 10,000 productos, para que las páginas y las mediciones tengan con qué trabajar.
const PRODUCTOS: &str = "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 10000)
INSERT INTO productos (nombre, descripcion, precio, existencias, categoria_id)
SELECT 'Producto <' || i || '>', 'Hecho a mano & \"a tiempo\", con materiales de la región. Hecho a mano & \"a tiempo\", con materiales de la región. ', 1000 + (i * 37) % 90000, (i * 13) % 500, 1 + i % 10 FROM n ORDER BY i";

/// Sus tablas. `tablas` en `lib.rs` las nombra.
pub fn tablas() -> Migrations {
    Migrations::new("tienda")
        .step(
            "productos",
            "CREATE TABLE categorias (id {id}, nombre TEXT NOT NULL);
            CREATE TABLE productos (id {id}, nombre TEXT NOT NULL, descripcion TEXT NOT NULL, precio {int} NOT NULL, existencias {int} NOT NULL, categoria_id {int} NOT NULL REFERENCES categorias (id));
            WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 10) INSERT INTO categorias (nombre) SELECT 'Categoría ' || i FROM n ORDER BY i",
        )
        .step("10,000 productos", PRODUCTOS)
        .step(
            "pedidos",
            "CREATE TABLE pedidos (id {id}, producto_id {int} NOT NULL REFERENCES productos (id), persona_id {int}, cliente TEXT NOT NULL, cantidad {int} NOT NULL, total {int} NOT NULL, estado TEXT NOT NULL DEFAULT 'nuevo', creado {int} NOT NULL);
            CREATE INDEX pedidos_persona ON pedidos (persona_id, id) WHERE persona_id IS NOT NULL",
        )
}

/// Cobra un pedido en segundo plano. Aquí solo cambia su estado.
#[data]
pub struct Cobrar {
    pub pedido: i64,
}
impl Task for Cobrar {
    const KIND: &'static str = "cobrar";
}

/// La sala donde una persona oye lo que pasa con sus pedidos.
pub fn sala_de(persona: i64) -> String {
    format!("persona:{persona}")
}

/// Las reglas de la tienda. No saben de HTTP ni de agentes.
pub struct Tienda {
    db: Db,
    avisos: Bus,
}

impl Tienda {
    pub fn new(p: &Piezas) -> Self {
        Self { db: p.db.clone(), avisos: p.avisos.clone() }
    }

    pub async fn lista(&self, pagina: i64) -> Result<Lista, Fallo> {
        let pagina = pagina.clamp(1, 1_000_000);
        let salto = (pagina - 1) * 20;
        let productos = sql!("SELECT p.id, p.nombre, p.descripcion, p.precio, p.existencias, c.nombre AS categoria FROM productos p JOIN categorias c ON c.id = p.categoria_id ORDER BY p.id LIMIT 20 OFFSET {salto}").all(&self.db).await?;
        Ok(Lista { pagina, productos })
    }

    pub async fn producto(&self, id: i64) -> Result<Producto, Fallo> {
        sql!("SELECT p.id, p.nombre, p.descripcion, p.precio, p.existencias, c.nombre AS categoria FROM productos p JOIN categorias c ON c.id = p.categoria_id WHERE p.id = {id}").opt(&self.db).await?.ok_or(Fallo::NoExiste)
    }

    /// El pedido y el trabajo que lo cobra se guardan juntos, o ninguno.
    pub async fn pedir(&self, persona: Option<i64>, n: NuevoPedido, espera: i64) -> Result<Pedido, Fallo> {
        let mut v = Validator::new();
        n.validate(&mut v);
        v.finish()?;
        let ahora = self.db.now();
        self.db
            .tx(|tx| async move {
                let precio: i64 = sql!("SELECT precio FROM productos WHERE id = {n.producto_id}").scalar_opt(&tx).await?.ok_or(Fallo::NoExiste)?;
                let total = precio * n.cantidad;
                let p: Pedido = sql!("INSERT INTO pedidos (producto_id, persona_id, cliente, cantidad, total, creado) VALUES ({n.producto_id}, {persona}, {n.cliente}, {n.cantidad}, {total}, {ahora}) RETURNING id, producto_id, cliente, cantidad, total, estado").one(&tx).await?;
                Queue::sql(&tx).push(&Cobrar { pedido: p.id }, Options { delay: espera, ..Options::default() }).await?;
                Ok(p)
            })
            .await
    }

    /// Los pedidos de una persona, de lo más nuevo a lo más viejo.
    pub async fn suyos(&self, persona: i64) -> Result<Vec<Pedido>, Fallo> {
        Ok(sql!("SELECT id, producto_id, cliente, cantidad, total, estado FROM pedidos WHERE persona_id = {persona} ORDER BY id DESC LIMIT 20")
            .all(&self.db)
            .await?)
    }

    /// Marca el pedido y avisa a su persona. Repetirlo no cobra dos veces.
    pub async fn cobrar(&self, pedido: i64) -> Result<(), Failed> {
        let de: Option<Option<i64>> = sql!("UPDATE pedidos SET estado = 'cobrado' WHERE id = {pedido} AND estado = 'nuevo' RETURNING persona_id")
            .scalar_opt(&self.db)
            .await
            .map_err(Failed::retry)?;
        if let Some(Some(persona)) = de {
            // Un aviso perdido no importa: la página lo ve al recargar.
            let aviso = stroma::serde_json::json!({ "pedido": pedido, "estado": "cobrado" }).to_string();
            let _ = self.avisos.publish(&sala_de(persona), &aviso).await;
        }
        Ok(())
    }
}

/// Lo que cualquiera puede ver, y pedir sin cuenta por la API.
#[derive(Clone)]
pub struct Consultas(pub Arc<Tienda>);

/// Tienda
#[api(tools = "tienda_")]
impl Consultas {
    /// Una página de 20 productos.
    #[get("/productos")]
    async fn productos(&self, pagina: Option<i64>) -> Result<Lista, Fallo> {
        self.0.lista(pagina.unwrap_or(1)).await
    }

    /// Un producto.
    #[get("/productos/{id}")]
    async fn producto(&self, id: i64) -> Result<Producto, Fallo> {
        self.0.producto(id).await
    }

    /// Hace un pedido sin cuenta. Es la ruta que se mide.
    #[post("/pedidos", status = 201)]
    #[tool(hide)]
    async fn pedir(&self, nuevo: NuevoPedido) -> Result<Pedido, Fallo> {
        self.0.pedir(None, nuevo, 0).await
    }
}

/// Lo que un agente hace a nombre de la persona que lo autorizó.
pub struct Agente(pub Arc<Tienda>);

#[tools(guard = Identity)]
impl Agente {
    /// Los pedidos de la persona.
    #[tool(name = "pedidos_lista", scope = "pedidos:leer", read_only)]
    async fn lista(&self, yo: Identity) -> Result<Vec<Pedido>, Fallo> {
        self.0.suyos(yo.user.id).await
    }

    /// Hace un pedido a nombre de la persona. Confirma con ella el producto y la cantidad.
    #[tool(name = "pedidos_crear", scope = "pedidos:crear")]
    async fn crear(&self, yo: Identity, producto_id: i64, cantidad: i64) -> Result<Pedido, Fallo> {
        self.0.pedir(Some(yo.user.id), NuevoPedido { producto_id, cliente: yo.user.name.clone(), cantidad }, 2).await
    }
}
