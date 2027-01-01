//! Un álbum: recibe fotos, las guarda en una carpeta o en un bucket y las enseña.
//! `ARCHIVOS_CARPETA=./archivos cargo run -p ejemplos --bin album`

use std::process::ExitCode;

use stroma::axum::body::Bytes;
use stroma::axum::http::HeaderMap;
use stroma::axum::response::Response;
use stroma::clap::{self, Parser};
use stroma::command::{self, Outcome, env};
use stroma::files::{Files, FilesError, R2};
use stroma::prelude::*;
use stroma::{Program, auth};

/// Por qué una foto no se guardó.
#[derive(Debug, Fail)]
pub enum Fallo {
    #[fail(422, "Manda una foto PNG.")]
    NoEsFoto,
    #[fail(503, "Las fotos no están disponibles. Intenta en un momento.")]
    Lugar(FilesError),
}
impl From<FilesError> for Fallo {
    fn from(e: FilesError) -> Self {
        // La persona no puede repararlo, pero tú sí...
        stroma::tracing::error!("{e}");
        Self::Lugar(e)
    }
}

/// Dónde quedó una foto, o dónde dejarla.
#[data]
pub struct Foto {
    pub ruta: String,
    /// La dirección para subirla con `PUT`, si las fotos van a un bucket.
    pub subir_a: Option<String>,
}

#[derive(Clone)]
pub struct Fotos {
    archivos: Files,
}

/// Fotos
#[api]
impl Fotos {
    /// Guarda la foto que viene en el cuerpo.
    #[post("/", status = 201)]
    async fn guardar(&self, #[extract] datos: Bytes) -> Result<Foto, Fallo> {
        if !datos.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(Fallo::NoEsFoto);
        }
        let nombre = format!("{}.png", auth::secret());
        self.archivos.put(&format!("fotos/{nombre}"), datos).await?;
        Ok(Foto { ruta: format!("/fotos/{nombre}"), subir_a: None })
    }

    /// Da permiso de subir una foto directo al bucket durante 5 minutos.
    #[post("/permiso")]
    async fn permiso(&self) -> Result<Foto, Fallo> {
        let nombre = format!("{}.png", auth::secret());
        Ok(Foto { ruta: format!("/fotos/{nombre}"), subir_a: self.archivos.upload_link(&format!("fotos/{nombre}"), 300)? })
    }

    /// Enseña una foto.
    #[get("/{nombre}")]
    async fn ver(&self, nombre: String, #[extract] h: HeaderMap) -> Response {
        self.archivos.serve(&format!("fotos/{nombre}"), &h).await
    }
}

/// En tu máquina, una carpeta. En el servidor, el bucket.
fn archivos() -> Result<Files, Box<dyn std::error::Error + Send + Sync>> {
    if let Ok(carpeta) = env::<String>("ARCHIVOS_CARPETA") {
        return Ok(Files::folder(carpeta).forever());
    }
    let r2 = R2 { account: env("R2_CUENTA")?, bucket: env("R2_BUCKET")?, key: env("R2_LLAVE")?, secret: env("R2_SECRETO")? };
    Ok(Files::r2(r2)?.forever())
}

pub fn app(archivos: Files) -> App {
    App::new("Fotos").mount("/fotos", Fotos { archivos }).docs().health(|| async { None })
}

async fn correr(c: Comando) -> Outcome {
    match c {
        Comando::Serve => Program::new().serve(app(archivos()?), "127.0.0.1:8080").run().await?,
        Comando::Files(f) => f.run(&archivos()?).await?,
    }
    Ok(())
}

#[derive(Parser)]
enum Comando {
    /// Atiende el álbum en http://localhost:8080
    Serve,
    /// El lugar de los archivos
    #[command(subcommand)]
    Files(command::Files),
}

fn main() -> ExitCode {
    command::run(correr)
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn una_foto_va_y_vuelve() {
    let web = stroma::testing::Web::new(app(Files::memory()));
    assert_eq!(web.post("/fotos").bytes("image/png", "nada").send().await.status, 422);
    let foto = b"\x89PNG\r\n\x1a\nresto";
    let r = web.post("/fotos").bytes("image/png", foto).send().await;
    assert_eq!(r.status, 201, "{}", r.text());
    let r = web.get(&r.json::<Foto>().ruta).header("range", "bytes=8-").send().await;
    assert_eq!((r.status, r.header("content-type"), r.text().as_str()), (206, "image/png", "resto"));
    assert_eq!(web.get("/fotos/..%2Fotra.png").send().await.status, 404);

    let secret = stroma::command::Secret::new("s");
    let bucket = Files::r2(R2 { account: "a".into(), bucket: "b".into(), key: "k".into(), secret }).unwrap();
    let r = stroma::testing::Web::new(app(bucket)).post("/fotos/permiso").send().await;
    assert!(r.json::<Foto>().subir_a.unwrap().starts_with("https://a.r2.cloudflarestorage.com/b/fotos/"));
}
