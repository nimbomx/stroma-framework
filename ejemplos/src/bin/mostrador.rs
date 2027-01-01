//! De punta a punta: la base, la ruta, la página del servidor y dos islas que siguen en vivo lo que queda de cada producto.
//! Construye las islas con `cd ejemplos/islas && npm ci && npm run build`, y corre `cargo run -p ejemplos --bin mostrador -- serve`.

use std::process::ExitCode;
use std::sync::{Arc, LazyLock};

use stroma::Program;
use stroma::axum::response::{IntoResponse, Response};
use stroma::clap::{self, Parser};
use stroma::command::{self, Outcome, env_or};
use stroma::db::{Migrations, migrate};
use stroma::events::{Bus, BusError};
use stroma::islands::{Islands, When};
use stroma::maud::{Html, html};
use stroma::page::{self, Page, Site};
use stroma::prelude::*;
use stroma::ui::Theme;
use stroma::ws::{Client, Gateway, Hub, Limits, Upgrade};

/// Lo que construyó `npm run build`.
static ISLAS: LazyLock<Islands> = LazyLock::new(|| Islands::open(concat!(env!("CARGO_MANIFEST_DIR"), "/islas/dist")));

const SALA: &str = "productos";

#[data(row)]
pub struct Producto {
    pub id: i64,
    pub nombre: String,
    pub precio: i64,
    pub quedan: i64,
}

/// Lo que reciben la ruta, la página y la isla: una sola forma para las tres.
#[data]
pub struct Catalogo {
    pub productos: Vec<Producto>,
}

#[data]
pub struct Renglon {
    pub producto: i64,
    pub cuantos: i64,
}

#[data]
pub struct NuevoPedido {
    pub renglones: Vec<Renglon>,
}

#[data]
pub struct Pedido {
    pub id: i64,
    pub total: i64,
}

impl Validate for NuevoPedido {
    fn validate(&self, v: &mut Validator) {
        v.check("renglones", (1..=50).contains(&self.renglones.len()), "lleva de 1 a 50 productos");
        v.check("renglones", self.renglones.iter().all(|r| (1..=100).contains(&r.cuantos)), "pide de 1 a 100 de cada uno");
    }
}

#[derive(Debug, Fail)]
pub enum Fallo {
    #[fail(409, "Ya no quedan suficientes. Revisa tu carrito.")]
    NoAlcanza,
    #[fail(from)]
    Base(stroma::db::Error),
    #[fail(from)]
    Aviso(BusError),
    #[fail(from)]
    Otro(Problem),
}

pub fn tablas() -> Migrations {
    Migrations::new("mostrador")
        .step("productos", "CREATE TABLE productos (id {id}, nombre TEXT NOT NULL, precio {int} NOT NULL, quedan {int} NOT NULL)")
        .step("ejemplos", "INSERT INTO productos (nombre, precio, quedan) VALUES ('Taza', 180, 12), ('Plato', 220, 8), ('Jarra', 540, 3)")
        .step("pedidos", "CREATE TABLE pedidos (id {id}, total {int} NOT NULL)")
}

/// Las reglas. No saben de páginas ni de islas.
pub struct Tienda {
    db: Db,
    avisos: Bus,
}

impl Tienda {
    pub async fn catalogo(&self) -> Result<Catalogo, Fallo> {
        Ok(Catalogo { productos: sql!("SELECT id, nombre, precio, quedan FROM productos ORDER BY id").all(&self.db).await? })
    }

    /// Guarda el pedido y avisa a todos lo que queda. El precio sale de la base, nunca de la isla.
    pub async fn pedir(&self, nuevo: NuevoPedido) -> Result<Pedido, Fallo> {
        let mut renglones = nuevo.renglones;
        // Siempre en el mismo orden, para que dos pedidos no se esperen uno al otro...
        renglones.sort_by_key(|r| r.producto);
        let (pedido, cambios) = self
            .db
            .tx(|tx| async move {
                let (mut total, mut cambios) = (0, vec![]);
                for r in renglones {
                    let p: Option<Producto> = sql!(
                        "UPDATE productos SET quedan = quedan - {r.cuantos} WHERE id = {r.producto} AND quedan >= {r.cuantos} RETURNING id, nombre, precio, quedan"
                    )
                    .opt(&tx)
                    .await?;
                    let p = p.ok_or(Fallo::NoAlcanza)?;
                    total += p.precio * r.cuantos;
                    cambios.push(p);
                }
                let id = sql!("INSERT INTO pedidos (total) VALUES ({total}) RETURNING id").scalar::<i64>(&tx).await?;
                Ok::<_, Fallo>((Pedido { id, total }, cambios))
            })
            .await?;
        for p in cambios {
            self.avisos.publish_json(SALA, &p).await?;
        }
        Ok(pedido)
    }
}

/// Quien abre la página escucha los cambios. No manda nada por aquí.
impl Gateway for Tienda {
    type Data = ();
    async fn opened(&self, c: &Client<()>) {
        c.join(SALA);
    }
    async fn message(&self, _: &Client<()>, _: String) {}
}

pub struct Mostrador {
    tienda: Arc<Tienda>,
    vivos: Hub,
    origen: String,
}

/// Lo que se ve antes de que abra la isla, y sin JavaScript. Tiene la misma forma que `Productos.tsx`.
fn tabla(c: &Catalogo) -> Html {
    html! {
        ul class="productos" {
            @for p in &c.productos { li { span { (p.nombre) ", $" (p.precio) } span class="muted" { "Quedan " (p.quedan) } } }
        }
    }
}

/// Mostrador
#[api]
impl Mostrador {
    #[get("/")]
    async fn inicio(&self) -> Result<Response, Fallo> {
        let catalogo = self.tienda.catalogo().await?;
        let p = Page { title: "Mostrador", description: "Tazas, platos y jarras de barro.", path: "/", ..Page::default() };
        let cuerpo = html! {
            main id=(page::CONTENT) class="card alone" {
                h1 { "Mostrador" }
                (ISLAS.show("Productos", &catalogo, When::Load, tabla(&catalogo)))
                (ISLAS.show("Carrito", &(), When::Load, html! { p { "Para pedir aquí hace falta JavaScript. También puedes llamar al 951 000 0000." } }))
            }
        };
        let seguro = "default-src 'none'; style-src 'self'; script-src 'self'; connect-src 'self'; base-uri 'none'; frame-ancestors 'none'";
        Ok(([("content-security-policy", seguro)], Site::new("Barro", &self.origen).style("/estilos.css").sheet(&p, cuerpo)).into_response())
    }

    /// Los productos y cuántos quedan.
    #[get("/api/productos")]
    async fn productos(&self) -> Result<Catalogo, Fallo> {
        self.tienda.catalogo().await
    }

    /// Hace un pedido.
    #[post("/api/pedidos", status = 201)]
    async fn pedir(&self, nuevo: NuevoPedido) -> Result<Pedido, Fallo> {
        self.tienda.pedir(nuevo).await
    }

    /// Un WebSocket con cada `Producto` que cambia.
    #[get("/api/productos/vivo")]
    async fn vivo(&self, #[extract] up: Upgrade) -> Response {
        self.vivos.accept(up, &self.origen, self.tienda.clone(), ())
    }

    #[get("/estilos.css")]
    async fn estilos(&self) -> Response {
        page::file("text/css", format!("{}{}", Theme::default().css(), include_str!("../../islas/pagina.css")))
    }
}

pub fn app(db: &Db, avisos: &Bus, vivos: &Hub, origen: &str) -> App {
    let tienda = Arc::new(Tienda { db: db.clone(), avisos: avisos.clone() });
    App::new("Mostrador").mount("/", Mostrador { tienda, vivos: vivos.clone(), origen: origen.into() }).mount("/islas", ISLAS.clone())
}

/// Un mostrador con existencias en vivo
#[derive(Parser)]
enum Comando {
    /// Atiende la web
    Serve,
    /// Escribe la API como OpenAPI 3.1. `stroma types` la lee
    Openapi,
}

async fn correr(c: Comando) -> Outcome {
    let puerto: u16 = env_or("PUERTO", 8080)?;
    let db = Db::open(&env_or("BASE_URL", "sqlite::memory:".to_string())?).await?;
    let avisos = Bus::memory();
    let vivos = Hub::new(&avisos, Limits::default());
    let app = app(&db, &avisos, &vivos, &format!("http://localhost:{puerto}"));
    match c {
        Comando::Serve => {
            migrate(&db, &[tablas()]).await?;
            Program::new().serve(app, format!("127.0.0.1:{puerto}")).task(|alto| vivos.run(alto)).run().await?;
        }
        Comando::Openapi => println!("{:#}", app.openapi()),
    }
    Ok(())
}

fn main() -> ExitCode {
    command::run(correr)
}

#[cfg(test)]
#[stroma::tokio::test(crate = "stroma::tokio")]
async fn la_pagina_sirve_sin_islas_y_un_pedido_avisa_lo_que_queda() {
    use stroma::serde_json::json;
    use stroma::testing::{Web, databases};
    for db in databases("mostrador").await {
        migrate(&db, &[tablas()]).await.unwrap();
        let avisos = Bus::memory();
        let mut oido = avisos.listen();
        let web = Web::new(app(&db, &avisos, &Hub::new(&avisos, Limits::default()), "http://mostrador.test"));
        let t = web.get("/").send().await.text();
        assert!(t.contains("Taza, $180") && t.contains("Quedan 12"), "{t}");
        assert_eq!(page::review(&t), Vec::<String>::new());

        let pedir = |r: stroma::serde_json::Value| web.post("/api/pedidos").json(json!({ "renglones": r })).send();
        let r = pedir(json!([{ "producto": 1, "cuantos": 2 }, { "producto": 3, "cuantos": 1 }])).await;
        assert_eq!((r.status, r.json::<Pedido>().total), (201, 900));
        assert_eq!(stroma::serde_json::from_str::<Producto>(&oido.recv().await.unwrap().text).unwrap().quedan, 10);
        // No alcanza una cosa, así que no se guarda ninguna...
        assert_eq!(pedir(json!([{ "producto": 1, "cuantos": 1 }, { "producto": 3, "cuantos": 9 }])).await.status, 409);
        let quedan: Vec<i64> = web.get("/api/productos").send().await.json::<Catalogo>().productos.iter().map(|p| p.quedan).collect();
        assert_eq!(quedan, [10, 8, 2]);
        assert_eq!(pedir(json!([])).await.status, 422);
    }
}
