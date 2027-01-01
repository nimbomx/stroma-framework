//! Prepara una foto o un video para la web: `fotos imagen gato.jpg salida`, `fotos video gato.mov salida` y `fotos ffmpeg check`.

use std::path::PathBuf;
use std::process::ExitCode;

use stroma::clap::{self, Parser};
use stroma::command::{self, Outcome};
use stroma::images::{Images, Shown};
use stroma::video::{self, Ffmpeg};

/// Fotos y videos para la web
#[derive(Parser)]
enum Comando {
    /// Hace los tamaños de una imagen y escribe su etiqueta
    Imagen { original: PathBuf, carpeta: PathBuf },
    /// Hace los tamaños de un video y su portada
    Video { original: PathBuf, carpeta: PathBuf },
    /// El FFmpeg de esta máquina
    #[command(subcommand)]
    Ffmpeg(video::Command),
}

async fn imagen(original: PathBuf, carpeta: PathBuf) -> Outcome {
    let foto = Images::new().make(std::fs::read(&original)?).await?;
    std::fs::create_dir_all(&carpeta)?;
    let mut tamanos = vec![];
    for v in &foto.versions {
        let nombre = format!("{}.webp", v.width);
        std::fs::write(carpeta.join(&nombre), &v.bytes)?;
        tamanos.push((v.width, format!("/fotos/{nombre}")));
    }
    let etiqueta =
        Shown { src: "/fotos/original.jpg", alt: "Un gato", width: foto.width, height: foto.height, versions: &tamanos, sizes: "50vw", ..Shown::default() };
    println!("{}", etiqueta.html().into_string());
    Ok(())
}

async fn video(original: PathBuf, carpeta: PathBuf) -> Outcome {
    let v = Ffmpeg::find().await?.sides(&[480, 720]).convert(&original, &carpeta).await?;
    println!("Dura {:.0} segundos. Portada: {}", v.seconds, v.poster.display());
    for r in v.renditions {
        println!("{}×{}  {}", r.width, r.height, r.path.display());
    }
    Ok(())
}

async fn correr(c: Comando) -> Outcome {
    match c {
        Comando::Imagen { original, carpeta } => imagen(original, carpeta).await,
        Comando::Video { original, carpeta } => video(original, carpeta).await,
        Comando::Ffmpeg(c) => c.run().await,
    }
}

fn main() -> ExitCode {
    command::run(correr)
}
