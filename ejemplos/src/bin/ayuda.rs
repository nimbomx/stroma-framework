//! Un agente que contesta con los textos de tu negocio: los busca por lo que significan, no por sus palabras.
//! `BASE_URL=sqlite:ayuda.sqlite OPENAI_API_KEY=... cargo run -p ejemplos --bin ayuda -- "¿Y si llega rota?"`

use std::io::Write;
use std::process::ExitCode;

use stroma::ai::{Agent, Embedder, Library, Model, NoLoops, OpenAi, library};
use stroma::clap::{self, Parser};
use stroma::command::{self, Outcome, Secret, env, env_or};
use stroma::db::migrate;
use stroma::prelude::*;

const TEXTOS: [(&str, &str); 3] = [
    ("envios", "Los envíos tardan tres días y cuestan 90 pesos."),
    ("roturas", "Si tu taza llega rota, mándanos una foto y te enviamos otra sin costo."),
    ("horario", "Contestamos de lunes a viernes, de nueve a seis."),
];

pub struct Ayuda {
    textos: Library,
}

#[tools]
impl Ayuda {
    /// Busca en los textos de la tienda. Úsala antes de contestar.
    #[tool(read_only)]
    async fn buscar(&self, pregunta: String) -> Result<Vec<String>, Problem> {
        Ok(self.textos.search(&pregunta, 2).await?.into_iter().map(|t| t.text).collect())
    }
}

/// Al arrancar solo se miden los textos que cambiaron.
pub async fn abrir(db: &Db, mide: &Embedder) -> Result<Ayuda, Problem> {
    let textos = Library::new(db, "ayuda", mide);
    textos.put(&TEXTOS).await?;
    Ok(Ayuda { textos })
}

pub fn agente(m: &Model, ayuda: Ayuda) -> Agent {
    Agent::new(m, "Contestas dudas de una tienda de tazas, en dos frases. Usa solo lo que encuentres; si no está, dilo.").tools(ayuda).guard(NoLoops(2))
}

/// Pregunta a la tienda
#[derive(Parser)]
struct Pregunta {
    /// Lo que quieres saber
    pregunta: String,
}

async fn correr(p: Pregunta) -> Outcome {
    let llave: Secret = env("OPENAI_API_KEY")?;
    let db = Db::open(&env::<String>("BASE_URL")?).await?;
    migrate(&db, &[library::migrations()]).await?;
    let mide = Embedder::openai(llave.expose(), "text-embedding-3-small").size(512);
    let m = Model::new(OpenAi::new(llave.expose(), &env_or("MODELO", "gpt-6.3-astra".to_string())?));
    let r = agente(&m, abrir(&db, &mide).await?).run(p.pregunta).await?;
    writeln!(std::io::stdout(), "{}", r.text)?;
    Ok(())
}

fn main() -> ExitCode {
    command::run(correr)
}

#[cfg(test)]
#[stroma::tokio::test(crate = "stroma::tokio")]
async fn contesta_con_lo_que_encuentra() {
    use stroma::ai::Answer;
    let db = Db::memory().await;
    migrate(&db, &[library::migrations()]).await.unwrap();
    let ayuda = abrir(&db, &Embedder::fake()).await.unwrap();
    let m = Model::script([Answer::call("buscar", stroma::serde_json::json!({"pregunta": "mi taza llega rota"})), Answer::say("Te enviamos otra.")]);
    let r = agente(&m, ayuda).run("¿Y si llega rota?").await.unwrap();
    assert_eq!(r.text, "Te enviamos otra.");
    assert!(format!("{:?}", r.messages).contains("sin costo"));
}
