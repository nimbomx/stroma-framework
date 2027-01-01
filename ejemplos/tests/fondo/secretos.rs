//! La clave de un servicio de cada negocio, cifrada antes de llegar a la base.

use stroma::command::Secret;
use stroma::db::{self, Migrations, migrate};
use stroma::prelude::*;
use stroma::testing::databases;
use stroma::vault::{Vault, VaultError};

#[derive(Debug, Fail)]
pub enum Fallo {
    #[fail(409, "Este negocio todavía no conecta su cuenta.")]
    SinConectar,
    #[fail(from)]
    Boveda(VaultError),
    #[fail(from)]
    Base(db::Error),
}

pub fn conexiones() -> Migrations {
    Migrations::new("conexiones")
        .step("conexiones", "CREATE TABLE conexiones (negocio {int} NOT NULL, servicio TEXT NOT NULL, clave TEXT NOT NULL, PRIMARY KEY (negocio, servicio))")
}

#[derive(Clone)]
pub struct Conexiones {
    pub db: Db,
    pub boveda: Vault,
}

fn lugar(negocio: i64, servicio: &str) -> String {
    format!("conexiones/{negocio}/{servicio}")
}

impl Conexiones {
    pub async fn guardar(&self, negocio: i64, servicio: &str, clave: &Secret) -> Result<(), Fallo> {
        let cifrada = self.boveda.seal(&lugar(negocio, servicio), clave.expose());
        sql!(
            "INSERT INTO conexiones (negocio, servicio, clave) VALUES ({negocio}, {servicio}, {cifrada})
             ON CONFLICT (negocio, servicio) DO UPDATE SET clave = excluded.clave"
        )
        .exec(&self.db)
        .await?;
        Ok(())
    }

    pub async fn clave(&self, negocio: i64, servicio: &str) -> Result<Secret, Fallo> {
        let cifrada: Option<String> = sql!("SELECT clave FROM conexiones WHERE negocio = {negocio} AND servicio = {servicio}").scalar_opt(&self.db).await?;
        Ok(self.boveda.open(&lugar(negocio, servicio), &cifrada.ok_or(Fallo::SinConectar)?)?)
    }

    /// Pasa todo a la primera llave. Dice cuántas cambió.
    pub async fn cambiar_llave(&self) -> Result<u64, Fallo> {
        let mut cambiadas = 0;
        for (negocio, servicio, vieja) in sql!("SELECT negocio, servicio, clave FROM conexiones").all::<(i64, String, String)>(&self.db).await? {
            if !self.boveda.is_current(&vieja) {
                let lugar = lugar(negocio, &servicio);
                let nueva = self.boveda.seal(&lugar, self.boveda.open(&lugar, &vieja)?.expose());
                cambiadas += sql!("UPDATE conexiones SET clave = {nueva} WHERE negocio = {negocio} AND servicio = {servicio} AND clave = {vieja}")
                    .exec(&self.db)
                    .await?;
            }
        }
        Ok(cambiadas)
    }
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn la_clave_de_un_negocio_no_sirve_en_otro() {
    for db in databases("fondo_secretos").await {
        migrate(&db, &[conexiones()]).await.unwrap();
        let (vieja, nueva) = (format!("{:0>64}", "a1"), format!("{:0>64}", "b2"));
        let c = Conexiones { db: db.clone(), boveda: vieja.parse().unwrap() };
        c.guardar(1, "whatsapp", &Secret::new("clave-de-uno")).await.unwrap();
        c.guardar(2, "whatsapp", &Secret::new("clave-de-dos")).await.unwrap();
        assert_eq!(c.clave(1, "whatsapp").await.unwrap().expose(), "clave-de-uno");
        assert!(matches!(c.clave(3, "whatsapp").await, Err(Fallo::SinConectar)));
        assert!(!sql!("SELECT clave FROM conexiones WHERE negocio = 1").scalar::<String>(&db).await.unwrap().contains("clave"));

        let c = Conexiones { boveda: format!("{nueva},{vieja}").parse().unwrap(), ..c };
        assert_eq!((c.cambiar_llave().await.unwrap(), c.cambiar_llave().await.unwrap()), (2, 0));
        let c = Conexiones { boveda: nueva.parse().unwrap(), ..c };
        assert_eq!(c.clave(2, "whatsapp").await.unwrap().expose(), "clave-de-dos");

        // Quien puede escribir en la base no puede pasarse la clave de otro...
        sql!("UPDATE conexiones SET clave = (SELECT clave FROM conexiones WHERE negocio = 1) WHERE negocio = 2").exec(&db).await.unwrap();
        assert!(matches!(c.clave(2, "whatsapp").await, Err(Fallo::Boveda(VaultError::Damaged))));
    }
}
