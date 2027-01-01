//! Agentes que contestan en vivo: un equipo, varios a la vez, imágenes y datos que salen de un texto.
//! `ANTHROPIC_API_KEY=... cargo run -p ejemplos --bin tienda -- "¿Cuánto cuesta una taza?"`

use std::io::Write;
use std::process::ExitCode;

use stroma::ai::{Agent, Anthropic, Event, Fault, Gemini, Image, Message, Model, OpenAi, OpenRouter, Run, Team, grouped, together};
use stroma::clap::{self, Parser};
use stroma::command::{self, Outcome, Secret, env};
use stroma::events::{Bus, BusError};
use stroma::prelude::*;

/// Cambia de empresa sin cambiar tus agentes. Si la primera falla dos veces, contesta la segunda.
pub fn modelo(anthropic: &Secret, openai: &Secret) -> Model {
    let uno = Model::new(Anthropic::new(anthropic.expose(), "claude-opus-5-6").effort("medium")).retry(2);
    uno.or(Model::new(OpenAi::new(openai.expose(), "gpt-6.3-astra")))
}
/// Los nombres de los modelos cambian seguido, así que aquí llegan de fuera.
pub fn otros(gemini: &Secret, uno: &str, openrouter: &Secret, otro: &str) -> (Model, Model) {
    (Model::new(Gemini::new(gemini.expose(), uno)), Model::new(OpenRouter::new(openrouter.expose(), otro)))
}

pub fn vendedor(m: &Model) -> Agent {
    Agent::new(m, "Vendes tazas. Cuestan 120 pesos. Responde en dos frases.")
}

/// Cada uno contesta, o le pasa el trabajo a otro con una nota.
pub fn tienda(m: &Model) -> Team {
    Team::new().member("ventas", "Precios y pedidos nuevos.", vendedor(m)).member(
        "garantias",
        "Productos rotos y devoluciones.",
        Agent::new(m, "Resuelves quejas."),
    )
}

/// Lleva lo que el agente escribe a una sala. Las páginas que la escuchan por WebSocket lo reciben al instante.
/// Llámala desde un trabajo de la cola: así la respuesta sigue aunque la persona cierre la página.
pub async fn contestar(m: &Model, avisos: &Bus, sala: &str, antes: &Run, pregunta: &str) -> Result<Run, Problem> {
    let (a, s) = (avisos.clone(), sala.to_string());
    let mira = grouped(80, move |e| {
        let (a, s) = (a.clone(), s.clone());
        async move {
            let aviso = match e {
                Event::Turn => "borra:".into(),
                Event::Text(t) => format!("texto:{t}"),
                Event::Tool(t) => format!("usa:{t}"),
            };
            // Un aviso perdido no importa: al final llega el texto completo.
            let _ = a.publish(&s, &aviso).await;
            true
        }
    });
    let r = vendedor(m).watch(mira).reply(antes, pregunta).await?;
    match avisos.publish(sala, &format!("fin:{}", r.text)).await {
        Err(BusError::TooLong) => avisos.publish(sala, "fin:").await?,
        r => r?,
    }
    Ok(r)
}

/// Varios agentes leen lo mismo, cada uno con sus ojos. Si uno falla, los demás siguen.
pub async fn revisar(m: &Model, contrato: &str) -> Vec<String> {
    let quienes = ["abogada", "contador"].map(|q| Agent::new(m, &format!("Lees un contrato como {q}. Di lo que te preocupa, en tres frases.")));
    let respuestas = together(4, quienes.iter().map(|a| a.run(contrato))).await;
    respuestas.into_iter().map(|r| r.map_or_else(|f| format!("No contestó: {}", f.detail), |r| r.text)).collect()
}

#[data]
pub struct Recibo {
    /// En centavos.
    pub total: i64,
    pub tienda: String,
}

/// Saca datos con forma de una foto.
pub async fn leer_recibo(m: &Model, foto: &[u8]) -> Result<Recibo, Fault> {
    m.extract("Lee el recibo. No inventes lo que no se vea.", Message::user("Este es el recibo.").image(Image::of(foto)?)).await
}

/// Pregunta a la tienda
#[derive(Parser)]
struct Pregunta {
    /// Lo que quieres saber
    pregunta: String,
}

async fn correr(p: Pregunta) -> Outcome {
    let llave: Secret = env("ANTHROPIC_API_KEY")?;
    let m = Model::new(Anthropic::new(llave.expose(), "claude-opus-5-6"));
    let r = tienda(&m).run(p.pregunta).await?;
    writeln!(std::io::stdout(), "{}: {}", r.by, r.run.text)?;
    Ok(())
}

fn main() -> ExitCode {
    command::run(correr)
}

#[cfg(test)]
#[stroma::tokio::test(crate = "stroma::tokio")]
async fn la_tienda_contesta_en_vivo_y_lee_un_recibo() {
    use stroma::ai::Answer;
    let avisos = Bus::memory();
    let mut oido = avisos.listen();
    let m = Model::script([Answer::say("Cuesta 120.")]);
    contestar(&m, &avisos, "sala", &Run::default(), "¿Cuánto?").await.unwrap();
    let mut dicho = vec![];
    while let Ok(x) = oido.try_recv() {
        dicho.push(x.text);
    }
    assert_eq!((dicho[0].as_str(), dicho.last().unwrap().as_str()), ("borra:", "fin:Cuesta 120."));

    let m = Model::script([Answer::say("Nada."), Answer::say("Nada."), Answer::say(r#"{"total":12000,"tienda":"Tazas"}"#)]);
    assert_eq!(revisar(&m, "...").await, ["Nada.", "Nada."]);
    let foto = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";
    assert_eq!(leer_recibo(&m, foto).await.unwrap().total, 12000);
    assert_eq!(tienda(&Model::script([Answer::say("120")])).run("Hola").await.unwrap().by, "ventas");
}
