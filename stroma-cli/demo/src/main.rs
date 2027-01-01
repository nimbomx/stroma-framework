//! Los comandos del proyecto. Agrega los tuyos a `Comando` y a `correr`.

use std::process::ExitCode;

use stroma::address::PerAddress;
use stroma::cache::Cache;
use stroma::clap::{self, Parser};
use stroma::command::{self, Outcome};
use stroma::events::Bus;
use stroma::queue::Queue;
use stroma::{Db, Program, db};
use tienda_demo::{Piezas, ajustes::Ajustes, app, tablas, trabajador};

/// Reparte la memoria más rápido que la del sistema. Borra esto para usar la del sistema.
#[global_allocator]
static MEMORIA: mimalloc::MiMalloc = mimalloc::MiMalloc;

/// Los comandos de tienda_demo
#[derive(Parser)]
enum Comando {
    /// Atiende la web y los trabajos
    Serve,
    /// Las tablas de la base
    #[command(subcommand)]
    Db(command::Db),
    /// Las cuentas
    #[command(subcommand)]
    Users(command::Users),
    /// Los trabajos en segundo plano
    #[command(subcommand)]
    Queue(command::Queue),
    /// Escribe todas las rutas
    Routes,
    /// Escribe la API como OpenAPI 3.1
    Openapi,
}

async fn correr(c: Comando) -> Outcome {
    if let Comando::Routes | Comando::Openapi = c {
        let app = app(&Piezas::new(&Db::memory().await, "http://localhost", Cache::memory(), Bus::memory()));
        match c {
            Comando::Routes => print!("{}", app.routes_text()),
            _ => println!("{:#}", app.openapi()),
        }
        return Ok(());
    }

    let a = Ajustes::leer()?;
    let db = Db::open_with(a.base.expose(), db::Options { size: a.conexiones, ..Default::default() }).await?;
    match c {
        Comando::Serve => {
            let mut p = Piezas::new(&db, &a.origen, Cache::sql(&db), Bus::sql(&db)).primer_acceso(a.primer_acceso);
            if a.recuperacion_local {
                p = p.recuperacion_local();
            }
            let mut app = app(&p);
            match a.proxies {
                Some(n) if a.limite > 0 => {
                    let limites = PerAddress::new(&Cache::memory()).all(a.limite, 60).writes("/acceso", 20, 60).writes("/oauth", 60, 60);
                    app = app.proxies(n).per_address(limites);
                }
                _ => stroma::tracing::warn!("sin límite por dirección: mira PROXIES y LIMITE en .env.example"),
            }
            let (vivos, ecos) = (p.vivos.clone(), p.ecos.clone());
            let mut programa = Program::new().serve(app, a.escucha).named("los avisos", |alto| vivos.run(alto)).named("los ecos", |alto| ecos.run(alto));
            if a.trabajos > 0 {
                let t = trabajador(&p).size(a.trabajos);
                programa = programa.named("los trabajos", |alto| t.run(alto));
            }
            programa.run().await?;
        }
        Comando::Db(d) => d.run(&db, &tablas()).await?,
        Comando::Users(u) => u.run(&Piezas::new(&db, &a.origen, Cache::memory(), Bus::memory()).cuentas).await?,
        Comando::Queue(q) => q.run(&Queue::sql(&db)).await?,
        Comando::Routes | Comando::Openapi => {}
    }
    Ok(())
}

fn main() -> ExitCode {
    command::run(correr)
}
