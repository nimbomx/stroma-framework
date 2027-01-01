//! Un respaldo cifrado: se guarda, se abre y no acepta uno a medias.

use stroma::backup::{BackupError, Backups, Key, WHOLE};
use stroma::clap::{self, Parser};
use stroma::command::{self, Outcome, env};
use stroma::files::Files;

/// Dónde quedan y con qué llave. Cada uno está en `respaldos/`, dentro de esa carpeta.
pub fn respaldos() -> Result<Backups, Box<dyn std::error::Error + Send + Sync>> {
    Ok(Backups::new(Files::folder("."), env("LLAVE_RESPALDOS")?))
}

#[derive(Parser)]
pub enum Comando {
    /// Los respaldos cifrados de la base
    #[command(subcommand)]
    Backups(command::Backups),
}

pub async fn correr(c: Comando) -> Outcome {
    match c {
        Comando::Backups(b) => b.run(respaldos).await,
    }
}

#[stroma::tokio::test(crate = "stroma::tokio", flavor = "multi_thread")]
async fn guarda_y_abre() {
    correr(Comando::try_parse_from(["tienda", "backups", "key"]).unwrap()).await.unwrap();
    let llave: Key = Key::create().0.expose().parse().unwrap();
    let respaldos = Backups::new(Files::memory(), llave);
    let copia = [b"lo que dijo pg_dump", WHOLE].concat();
    let r = respaldos.save("", &copia[..]).await.unwrap();
    let mut abierta = vec![];
    respaldos.open(&r.name, &mut abierta).await.unwrap();
    assert_eq!(abierta, b"lo que dijo pg_dump");
    assert!(matches!(respaldos.save("", &copia[..10]).await, Err(BackupError::Cut)));
}
