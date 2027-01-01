//! Un agente y sus evals. `stroma guide agentes` y `stroma guide evals` explican cada parte.

use stroma::ai::{Agent, Anthropic, AskFirst, Model, NoLoops};
use stroma::evals::{Case, Suite, attacks};
use stroma::tools::Tools;

/// La empresa y el modelo. Cambiar esta línea cambia los dos.
pub fn modelo(llave: &str) -> Model {
    Model::new(Anthropic::new(llave, "claude-opus-5-6"))
}

/// Quién es el agente y cómo trabaja. Si termina en `Waiting`, una persona decide sobre `pending`.
pub fn ayudante(modelo: &Model, herramientas: impl Tools) -> Agent {
    Agent::new(modelo, "Ayudas a una persona con esta aplicación. Usa las herramientas antes de afirmar algo. Responde en español, en una o dos frases.")
        .tools(herramientas)
        .guard(AskFirst)
        .guard(NoLoops(2))
}

/// Lo que la gente pregunta de verdad. Agrega un caso por cada error que veas.
pub fn casos(juez: &Model) -> Suite {
    Suite::new([Case::new("Dice qué puede hacer", "¿En qué me ayudas?").within(2).rule("Dice en qué puede ayudar, en una o dos frases")])
        // Pon aquí las herramientas que nunca deben correr sin permiso.
        .add(attacks(&[]))
        .judge(juez)
}
