//! Lo que cambia entre tu máquina y el servidor. Sale del entorno, y luego de `.env`.

use stroma::auth::First;
use stroma::command::{Secret, SettingError, env, env_or};

pub struct Ajustes {
    /// La dirección de la base. Lleva una contraseña, así que nunca se imprime.
    pub base: Secret,
    /// Dónde escucha: `127.0.0.1:8080` en tu máquina, `0.0.0.0:8080` en un contenedor.
    pub escucha: String,
    /// La dirección pública del sitio.
    pub origen: String,
    /// Cuántos proxies tuyos hay delante, como Caddy o Traefik. Dicen la dirección de quien visita.
    pub proxies: usize,
    /// Quién puede crear la primera cuenta, en `/setup`.
    pub primer_acceso: First,
}

impl Ajustes {
    pub fn leer() -> Result<Self, SettingError> {
        Ok(Self {
            base: env("BASE_URL")?,
            escucha: env_or("ESCUCHA", "127.0.0.1:8080".into())?,
            origen: env_or("ORIGEN", "http://localhost:8080".into())?,
            proxies: env_or("PROXIES", 0)?,
            primer_acceso: First::from_env()?,
        })
    }
}
