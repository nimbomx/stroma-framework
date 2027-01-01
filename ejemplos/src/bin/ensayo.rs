//! `cargo run -p ejemplos --features chatgpt --bin ensayo -- "¿Qué es un estroma?"` pregunta con tu plan de ChatGPT.
//! Antes, una vez al día: `stroma chatgpt ensayo`. Es un programa aparte, así que el que publicas no lleva nada de esto.

use std::process::ExitCode;

use stroma::ai::Model;
use stroma::chatgpt::Plan;

#[stroma::tokio::main(crate = "stroma::tokio")]
async fn main() -> ExitCode {
    let Ok(modelo) = std::env::var("MODELO") else {
        eprintln!("Pon en MODELO uno de los que dice `stroma chatgpt ensayo`");
        return ExitCode::FAILURE;
    };
    let modelo = Model::new(Plan::new("ensayo", &modelo));
    let pregunta = std::env::args().nth(1).unwrap_or_else(|| "Saluda en una línea.".into());
    match modelo.say(pregunta).await {
        Ok(texto) => {
            println!("{texto}");
            ExitCode::SUCCESS
        }
        Err(f) => {
            eprintln!("{}", f.detail);
            ExitCode::FAILURE
        }
    }
}
