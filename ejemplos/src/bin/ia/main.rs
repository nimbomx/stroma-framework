//! La parte de IA de Stroma, para verla funcionar en tu terminal. Sin llave contesta un modelo simulado.
//! `cargo run -p ejemplos --bin ia -- agente`, y lo mismo con `evals`, `conectores` y `mcp`.

mod agente;
mod conectores;
mod evals;
mod mcp;
mod simulado;
mod tienda;

use std::process::ExitCode;

use stroma::ai::Model;
use stroma::clap::{self, Parser};
use stroma::command::{self, Outcome};

use simulado::Simulado;

/// Mira funcionar la parte de IA de Stroma
#[derive(Parser)]
enum Comando {
    /// Un agente usa herramientas, pide permiso antes de cancelar y no se queda dando vueltas
    Agente {
        /// Usa un modelo de verdad: el de MODELO_URL, o el primero que tenga su llave en el entorno
        #[arg(long)]
        real: bool,
        /// Qué contestas cuando pida permiso. Sin esto, te pregunta
        #[arg(long)]
        permiso: Option<Permiso>,
    },
    /// Mide a dos agentes con los mismos casos: uno cuidadoso y uno descuidado
    Evals {
        /// Mide a un modelo de verdad: el de MODELO_URL, o el primero que tenga su llave en el entorno
        #[arg(long)]
        real: bool,
    },
    /// Hace la misma pregunta a las cuatro empresas, y una se cae
    Conectores {
        /// Pregunta de verdad a cada empresa que tenga su llave en el entorno
        #[arg(long)]
        real: bool,
    },
    /// Las herramientas de la tienda como servidor MCP
    Mcp {
        /// Lo deja abierto en esta máquina para que conectes a tu agente
        #[arg(long)]
        abierto: bool,
    },
}

#[derive(Clone, Copy, PartialEq, clap::ValueEnum)]
enum Permiso {
    Si,
    No,
}

/// El modelo que contesta, y lo dice antes de empezar.
fn modelo(real: bool) -> Result<Model, String> {
    if !real {
        println!("Modelo simulado: contesta con las reglas de simulado.rs. El agente, los límites, las herramientas y la base son los de verdad.\n");
        return Ok(Model::new(Simulado::cuidadoso()));
    }
    let (nombre, m) = conectores::con_llave().into_iter().next().ok_or_else(|| format!("Falta un modelo. {}", conectores::FALTA))?;
    println!("Modelo de verdad: {nombre}.\n");
    Ok(m)
}

async fn correr(c: Comando) -> Outcome {
    match c {
        Comando::Agente { real, permiso } => agente::ver(&modelo(real)?, permiso).await,
        Comando::Evals { real: true } => evals::medir(&modelo(true)?).await,
        Comando::Evals { real: false } => evals::comparar().await,
        Comando::Conectores { real: true } => conectores::preguntar().await,
        Comando::Conectores { real: false } => conectores::imitar().await,
        Comando::Mcp { abierto: true } => mcp::abrir().await,
        Comando::Mcp { abierto: false } => mcp::ver().await,
    }
}

fn main() -> ExitCode {
    command::run(correr)
}

#[cfg(test)]
mod tests {
    use stroma::tokio;

    #[tokio::test]
    async fn cada_ejemplo_corre_sin_llave() {
        super::evals::comparar().await.unwrap();
        super::conectores::imitar().await.unwrap();
        super::mcp::ver().await.unwrap();
    }
}
