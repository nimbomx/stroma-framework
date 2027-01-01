//! La tienda de demostración: `app` monta los módulos y `main.rs` tiene los comandos.

pub mod ajustes;
pub mod cuenta;
pub mod medir;
pub mod paginas;
pub mod sala;
pub mod tienda;

use std::sync::Arc;

use stroma::auth::{self, ACCOUNTS, Accounts, First, Rules, Screens, Setup};
use stroma::cache::{self, Cache};
use stroma::db::Migrations;
use stroma::events::Bus;
use stroma::mcp::Mcp;
use stroma::oauth::{self, Login, Scope};
use stroma::prelude::*;
use stroma::queue::{self, Options, Queue, Task, Worker};
use stroma::tools::Toolbox;
use stroma::ws::{Hub, Limits};

use paginas::Marco;
use tienda::{Cobrar, LEER_PEDIDOS, PEDIR, Tienda};

/// El papel de la primera cuenta, la que se crea en `/setup`.
pub const PRIMERO: &str = "desarrollador";

/// Lo que puede hacer cada papel. Cualquiera se registra como miembro cuando ya existe la primera cuenta.
pub fn reglas(origen: &str) -> Rules {
    Rules::new(origen).role(PRIMERO, &[ACCOUNTS, "sala", LEER_PEDIDOS, PEDIR]).role("miembro", &["sala", LEER_PEDIDOS, PEDIR]).sign_up("miembro")
}

/// Las tablas de cada módulo, en el orden en que se crean.
pub fn tablas() -> Vec<Migrations> {
    vec![auth::migrations(), oauth::migrations(), cache::migrations(), queue::migrations(), tienda::tablas(), sala::tablas()]
}

/// Lo que comparten los módulos.
#[derive(Clone)]
pub struct Piezas {
    pub db: Db,
    pub cuentas: Accounts,
    pub cache: Cache,
    /// Lleva los avisos a todos los procesos.
    pub avisos: Bus,
    /// Las conexiones vivas del sitio.
    pub vivos: Hub,
    /// Las del eco. Están aparte porque cualquiera las abre.
    pub ecos: Hub,
}

impl Piezas {
    pub fn new(db: &Db, origen: &str, cache: Cache, avisos: Bus) -> Self {
        let cuentas = Accounts::new(db, reglas(origen));
        Self {
            db: db.clone(),
            cuentas,
            cache,
            vivos: Hub::new(&avisos, Limits::default()),
            ecos: Hub::new(&Bus::memory(), Limits { message: 4096, ..Limits::default() }),
            avisos,
        }
    }

    /// Quién puede crear la primera cuenta, en `/setup`.
    pub fn primer_acceso(mut self, quien: First) -> Self {
        self.cuentas = self.cuentas.first_access(PRIMERO, quien);
        self
    }

    /// Escribe en el registro el enlace de una contraseña olvidada. Solo para tu máquina: `stroma guide correo` dice cómo mandarlo.
    pub fn recuperacion_local(mut self) -> Self {
        let pantallas = Screens::new(&self.cuentas, paginas::NOMBRE);
        self.cuentas = self.cuentas.on_reset(move |_, llave| {
            let enlace = pantallas.reset_link(&llave);
            async move { stroma::tracing::info!("recuperación local: {enlace}") }
        });
        self
    }
    fn origen(&self) -> &str {
        self.cuentas.rules().origin()
    }
}

/// El módulo raíz: cada módulo en su ruta, y los privados detrás de una puerta.
pub fn app(p: &Piezas) -> App {
    let salud = p.db.clone();
    let marco = Marco::new(p);
    let pantallas = Screens::new(&p.cuentas, paginas::NOMBRE).home("/cuenta").theme(&paginas::tema()).accounts();
    let tienda = Arc::new(Tienda::new(p));
    // Un agente entra con la cuenta de la persona, y solo pide lo que ella le permite.
    let permisos = vec![Scope::new(LEER_PEDIDOS, "Leer tus pedidos").only_if_asked(), Scope::new(PEDIR, "Hacer pedidos a tu nombre").only_if_asked()];
    let login = Login::new(&p.cuentas, paginas::NOMBRE, "/mcp", permisos).sign_in("/acceso/entrar").theme(&paginas::tema()).confirm_after(900);
    let herramientas = Toolbox::new().add(tienda::Consultas(tienda.clone())).add(tienda::Agente(tienda.clone()));

    App::new(paginas::NOMBRE)
        .setup(Setup::new(&p.cuentas, paginas::NOMBRE).home("/cuenta").theme(&paginas::tema()))
        .mount("/api", tienda::Consultas(tienda.clone()))
        .mount("/api", medir::Medir::new(p))
        .mount("/api/cuenta", auth::Api::new(&p.cuentas))
        .mount("/", paginas::Paginas::new(p, &marco, &tienda))
        .mount("/sala", sala::Rutas::new(p, &marco).guard(pantallas.door()))
        .mount("/cuenta", cuenta::Cuenta::new(p, &marco, &tienda).guard(pantallas.door()))
        .mount("/acceso", pantallas)
        .merge(login.site())
        .merge(Mcp::new(paginas::NOMBRE, herramientas, login).origin(p.origen()).at("/mcp"))
        .docs()
        .health(move || {
            let db = salud.clone();
            async move { db.problem().await }
        })
}

/// Borra lo que ya pasó de un día, para que una demostración pública no crezca sin fin. Nunca borra productos ni cuentas.
#[data]
pub struct Limpiar {}
impl Task for Limpiar {
    const KIND: &'static str = "limpiar";
}

/// Lo que corre en segundo plano.
pub fn trabajador(p: &Piezas) -> Worker {
    let (tienda, db) = (Arc::new(Tienda::new(p)), p.db.clone());
    Worker::new(Queue::sql(&p.db))
        .on(move |c: Cobrar| {
            let t = tienda.clone();
            async move { t.cobrar(c.pedido).await }
        })
        .on(move |_: Limpiar| {
            let db = db.clone();
            async move {
                let ayer = db.now() - 86_400;
                sql!("DELETE FROM pedidos WHERE creado < {ayer}").exec(&db).await.map_err(queue::Failed::retry)?;
                sql!("DELETE FROM mensajes WHERE creado < {ayer}").exec(&db).await.map_err(queue::Failed::retry)?;
                Ok(())
            }
        })
        .every(&p.db, "limpiar", "0 * * * *", &Limpiar {}, Options::default())
}
