use argon2::{Algorithm, Argon2, Params as Costo, Version};
use laravel::db;
use laravel::prelude::*;

use super::salud::Bien;

#[laravel::input]
#[validate(anyone)]
pub struct Entrada {
    #[validate(required)]
    correo: String,
    #[validate(required)]
    clave: String,
}

#[derive(db::FromRow)]
struct Cuenta {
    sal: String,
    clave: String,
}

/// Laravel hashes with bcrypt. This uses Argon2id with the cost of the other two: 19 MB and 2 passes.
pub async fn entrar(Valid(entrada): Valid<Entrada>) -> laravel::Result<Json<Bien>> {
    let cuenta: Option<Cuenta> =
        db::query!("SELECT sal, clave FROM cuentas WHERE correo = {entrada.correo}").select_one_as().await?;
    let cuenta = cuenta.or_abort(404)?;
    let suya = tokio::task::spawn_blocking(move || {
        let costo = Costo::new(19_456, 2, 1, Some(32)).expect("valid cost");
        let mut salida = [0u8; 32];
        Argon2::new(Algorithm::Argon2id, Version::V0x13, costo)
            .hash_password_into(entrada.clave.as_bytes(), cuenta.sal.as_bytes(), &mut salida)
            .expect("valid salt");
        salida.iter().map(|b| format!("{b:02x}")).collect::<String>() == cuenta.clave
    })
    .await
    .expect("the hash ends");
    if !suya {
        laravel::abort!(401, "Correo o contraseña incorrectos.");
    }

    Ok(Json(Bien { ok: true }))
}
