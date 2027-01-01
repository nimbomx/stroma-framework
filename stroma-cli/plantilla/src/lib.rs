//! El proyecto: `app` monta los módulos y `main.rs` tiene los comandos.

pub mod ajustes;
pub mod notas;
pub mod paginas;

use stroma::auth::{self, ACCOUNTS, Accounts, Rules, Screens, Setup};
use stroma::db::Migrations;
use stroma::prelude::*;

/// El papel de la primera cuenta, la que se crea en `/setup`.
pub const PRIMERO: &str = "desarrollador";

/// Lo que puede hacer cada papel. Nadie se registra solo hasta que agregues `.sign_up("miembro")`.
pub fn reglas(origen: &str) -> Rules {
    Rules::new(origen).role(PRIMERO, &[ACCOUNTS, "notas"]).role("miembro", &["notas"])
}

/// Las tablas de cada módulo, en el orden en que se crean.
pub fn tablas() -> Vec<Migrations> {
    vec![auth::migrations(), notas::tablas()]
}

/// El módulo raíz: cada módulo en su ruta, y los privados detrás de la puerta de las cuentas.
pub fn app(db: &Db, cuentas: &Accounts) -> App {
    let salud = db.clone();
    let pantallas = Screens::new(cuentas, paginas::NOMBRE).accounts();
    App::new(paginas::NOMBRE)
        .setup(Setup::new(cuentas, paginas::NOMBRE))
        .mount("/", paginas::Paginas::new(cuentas))
        .mount("/acceso", pantallas)
        .mount("/cuenta", auth::Api::new(cuentas))
        .mount("/notas", notas::Notas::new(db).guard(cuentas.door().needs("notas")))
        .docs()
        .health(move || {
            let db = salud.clone();
            async move { db.problem().await }
        })
}
