//! Los comandos del proyecto. Agrega los tuyos a `Comando` y a `correr`.

use std::process::ExitCode;

use plantilla::{PRIMERO, ajustes::Ajustes, app, reglas, tablas};
use stroma::auth::Accounts;
use stroma::clap::{self, Parser};
use stroma::command::{self, Outcome};
use stroma::{Db, Program, sql};

/// Reparte la memoria más rápido que la del sistema. Borra esto para usar la del sistema.
#[global_allocator]
static MEMORIA: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Los comandos de plantilla
#[derive(Parser)]
enum Comando {
    /// Atiende la web
    Serve,
    /// Las tablas de la base
    #[command(subcommand)]
    Db(command::Db),
    /// Las cuentas
    #[command(subcommand)]
    Users(command::Users),
    /// Cuenta las notas: un comando de ejemplo
    Notes,
    /// Escribe todas las rutas
    Routes,
    /// Escribe la API como OpenAPI 3.1
    Openapi,
}

async fn correr(c: Comando) -> Outcome {
    if let Comando::Routes | Comando::Openapi = c {
        let db = Db::memory().await;
        let app = app(&db, &Accounts::new(&db, reglas("http://localhost")));
        match c {
            Comando::Routes => print!("{}", app.routes_text()),
            _ => println!("{:#}", app.openapi()),
        }
        return Ok(());
    }

    let a = Ajustes::leer()?;
    let db = Db::open(a.base.expose()).await?;
    let cuentas = Accounts::new(&db, reglas(&a.origen)).first_access(PRIMERO, a.primer_acceso);
    match c {
        Comando::Serve => Program::new().serve(app(&db, &cuentas).proxies(a.proxies), a.escucha).run().await?,
        Comando::Db(d) => d.run(&db, &tablas()).await?,
        Comando::Users(u) => u.run(&cuentas).await?,
        Comando::Notes => println!("Hay {} notas.", sql!("SELECT count(*) FROM notas").scalar::<i64>(&db).await?),
        Comando::Routes | Comando::Openapi => {}
    }
    Ok(())
}

fn main() -> ExitCode {
    command::run(correr)
}
