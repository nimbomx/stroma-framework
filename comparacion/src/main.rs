//! La tienda con Stroma: las mismas rutas, el mismo SQL y las mismas respuestas que `laravel/` y `nest/`.
//! `BASE_URL`, `PUERTO`, `CONEXIONES`, `COLA` (trabajos a la vez) y `WEB=0` para no atender la web.

use std::process::ExitCode;
use std::time::Duration;

use argon2::{Algorithm, Argon2, Params, Version};
use maud::{DOCTYPE, Html, html};
use stroma::Program;
use stroma::command::{Outcome, Secret, env, env_or};
use stroma::db::{self, migrate};
use stroma::prelude::*;
use stroma::queue::{self, Failed, Options, Queue, QueueError, Task, Worker};
use subtle::ConstantTimeEq;

#[global_allocator]
static MEMORIA: mimalloc::MiMalloc = mimalloc::MiMalloc;

#[data]
struct Bien {
    ok: bool,
}

#[data(row)]
struct Producto {
    id: i64,
    nombre: String,
    descripcion: String,
    precio: i64,
    existencias: i64,
    categoria: String,
}

#[data]
struct Lista {
    pagina: i64,
    productos: Vec<Producto>,
}

#[data(row)]
struct Pedido {
    id: i64,
    producto_id: i64,
    cliente: String,
    cantidad: i64,
    total: i64,
    estado: String,
}

#[data]
struct NuevoPedido {
    producto_id: i64,
    cliente: String,
    cantidad: i64,
}

impl Validate for NuevoPedido {
    fn validate(&self, v: &mut Validator) {
        v.text("cliente", &self.cliente, 80);
        v.check("cantidad", (1..=99).contains(&self.cantidad), "va de 1 a 99");
    }
}

#[data]
struct Entrada {
    correo: String,
    clave: String,
}

#[derive(Debug, Fail)]
enum Fallo {
    #[fail(404, "No existe.")]
    NoExiste,
    #[fail(401, "Correo o contraseña incorrectos.")]
    Clave,
    #[fail(from)]
    Base(db::Error),
    #[fail(from)]
    Cola(QueueError),
}

#[data]
struct Cobrar {
    pedido: i64,
}
impl Task for Cobrar {
    const KIND: &'static str = "cobrar";
}

struct Tienda {
    db: Db,
}

/// Tienda
#[api]
impl Tienda {
    #[get("/api/salud")]
    async fn salud(&self) -> Bien {
        Bien { ok: true }
    }

    /// Hace de un servicio lento de fuera, como un pago.
    #[get("/api/espera")]
    async fn espera(&self) -> Bien {
        stroma::tokio::time::sleep(Duration::from_millis(50)).await;
        Bien { ok: true }
    }

    #[get("/api/productos")]
    async fn productos(&self, pagina: Option<i64>) -> Result<Lista, Fallo> {
        let pagina = pagina.unwrap_or(1).max(1);
        let salto = (pagina - 1) * 20;
        let productos = sql!("SELECT p.id, p.nombre, p.descripcion, p.precio, p.existencias, c.nombre AS categoria FROM productos p JOIN categorias c ON c.id = p.categoria_id ORDER BY p.id LIMIT 20 OFFSET {salto}").all(&self.db).await?;
        Ok(Lista { pagina, productos })
    }

    #[get("/api/productos/{id}")]
    async fn producto(&self, id: i64) -> Result<Producto, Fallo> {
        sql!("SELECT p.id, p.nombre, p.descripcion, p.precio, p.existencias, c.nombre AS categoria FROM productos p JOIN categorias c ON c.id = p.categoria_id WHERE p.id = {id}").opt(&self.db).await?.ok_or(Fallo::NoExiste)
    }

    #[post("/api/pedidos", status = 201)]
    async fn pedir(&self, n: NuevoPedido) -> Result<Pedido, Fallo> {
        self.db
            .tx(|tx| async move {
                let precio: i64 = sql!("SELECT precio FROM productos WHERE id = {n.producto_id}").scalar_opt(&tx).await?.ok_or(Fallo::NoExiste)?;
                let total = precio * n.cantidad;
                let p: Pedido = sql!("INSERT INTO pedidos (producto_id, cliente, cantidad, total) VALUES ({n.producto_id}, {n.cliente}, {n.cantidad}, {total}) RETURNING id, producto_id, cliente, cantidad, total, estado").one(&tx).await?;
                Queue::sql(&tx).push(&Cobrar { pedido: p.id }, Options::default()).await?;
                Ok(p)
            })
            .await
    }

    /// Argon2id con 19 MB y 2 pasadas, como las otras dos. Un proyecto de verdad usa `stroma::auth`.
    #[post("/api/entrar")]
    async fn entrar(&self, e: Entrada) -> Result<Bien, Fallo> {
        let cuenta: Option<(String, String)> = sql!("SELECT sal, clave FROM cuentas WHERE correo = {e.correo}").opt(&self.db).await?;
        let (sal, clave) = cuenta.ok_or(Fallo::NoExiste)?;
        let igual = stroma::tokio::task::spawn_blocking(move || {
            let costo = Params::new(19_456, 2, 1, Some(32)).expect("un costo válido");
            let mut suya = [0u8; 32];
            Argon2::new(Algorithm::Argon2id, Version::V0x13, costo).hash_password_into(e.clave.as_bytes(), sal.as_bytes(), &mut suya).expect("una sal válida");
            bool::from(stroma::hex::encode(suya).as_bytes().ct_eq(clave.as_bytes()))
        })
        .await
        .expect("el resumen termina");
        if igual { Ok(Bien { ok: true }) } else { Err(Fallo::Clave) }
    }

    #[get("/tienda")]
    async fn pagina(&self, pagina: Option<i64>) -> Result<Html, Fallo> {
        Ok(hoja(&self.productos(pagina).await?))
    }
}

fn hoja(l: &Lista) -> Html {
    html! {
        (DOCTYPE)
        html lang="es" {
            head { meta charset="utf-8"; meta name="viewport" content="width=device-width, initial-scale=1"; title { "Tienda" } }
            body { main {
                h1 { "Tienda" }
                ul class="productos" {
                    @for p in &l.productos {
                        li {
                            h2 { a href={ "/api/productos/" (p.id) } { (p.nombre) } }
                            p { (p.descripcion) }
                            p class="precio" { "$" (p.precio) " · " (p.categoria) " · quedan " (p.existencias) }
                        }
                    }
                }
                a href={ "/tienda?pagina=" (l.pagina + 1) } { "Siguiente" }
            } }
        }
    }
}

fn trabajador(db: &Db, a_la_vez: usize) -> Worker {
    let db = db.clone();
    Worker::new(Queue::sql(&db)).size(a_la_vez).on(move |c: Cobrar| {
        let db = db.clone();
        async move {
            sql!("UPDATE pedidos SET estado = 'cobrado' WHERE id = {c.pedido}").exec(&db).await.map_err(Failed::retry)?;
            Ok(())
        }
    })
}

async fn correr() -> Outcome {
    let base: Secret = env("BASE_URL")?;
    let db = Db::open_with(base.expose(), db::Options { size: env_or("CONEXIONES", 16)?, ..Default::default() }).await?;
    migrate(&db, &[queue::migrations()]).await?;
    let mut programa = Program::new();
    if env_or("WEB", 1)? > 0 {
        let puerto: u16 = env_or("PUERTO", 8080)?;
        // Without a line for each request, like the other two.
        programa = programa.serve(App::new("Tienda").mount("/", Tienda { db: db.clone() }).quiet(), format!("127.0.0.1:{puerto}"));
    }
    let cola = env_or("COLA", 0)?;
    if cola > 0 {
        let t = trabajador(&db, cola);
        programa = programa.task(|alto| t.run(alto));
    }
    Ok(programa.run().await?)
}

#[stroma::tokio::main(crate = "stroma::tokio")]
async fn main() -> ExitCode {
    match correr().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
