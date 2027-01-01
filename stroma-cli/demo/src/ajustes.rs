//! Lo que cambia entre tu máquina y el servidor. Sale del entorno, y luego de `.env`.

use stroma::auth::First;
use stroma::command::{Secret, SettingError, env, env_or};

pub struct Ajustes {
    /// La dirección de la base. Lleva una contraseña, así que nunca se imprime.
    pub base: Secret,
    /// Conexiones a la base.
    pub conexiones: u32,
    /// Dónde escucha: `127.0.0.1:8080` en tu máquina, `0.0.0.0:8080` en un contenedor.
    pub escucha: String,
    /// La dirección pública del sitio.
    pub origen: String,
    /// Quién puede crear la primera cuenta, en `/setup`.
    pub primer_acceso: First,
    /// Cuántos proxies tuyos hay delante. Sin él no hay límite, porque detrás de un proxy todos parecerían la misma dirección.
    pub proxies: Option<usize>,
    /// Peticiones por minuto de cada dirección. 0 quita el límite.
    pub limite: i64,
    /// Trabajos de la cola a la vez.
    pub trabajos: usize,
    /// Escribe en el registro los enlaces de una contraseña olvidada. Solo en tu máquina.
    pub recuperacion_local: bool,
}

impl Ajustes {
    pub fn leer() -> Result<Self, SettingError> {
        let proxies = match env("PROXIES") {
            Err(SettingError::Missing(_)) => None,
            r => Some(r?),
        };
        Ok(Self {
            base: env("BASE_URL")?,
            conexiones: env_or("CONEXIONES", 16)?,
            escucha: env_or("ESCUCHA", "127.0.0.1:8080".into())?,
            origen: env_or("ORIGEN", "http://localhost:8080".into())?,
            primer_acceso: First::from_env()?,
            proxies,
            limite: env_or("LIMITE", 600)?,
            trabajos: env_or("TRABAJOS", 4)?,
            recuperacion_local: env_or("RECUPERACION_LOCAL", false)?,
        })
    }
}
