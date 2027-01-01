//! La misma pregunta a cuatro empresas, sin cambiar el código que la hace.

use stroma::ai::{Anthropic, Gemini, Model, OpenAi, OpenRouter};
use stroma::command::{Outcome, env_opt};
use stroma::serde_json::json;
use stroma::testing::Fake;

pub const FALTA: &str = "Para uno en tu máquina, sin pagar, pon su dirección en MODELO_URL y su nombre en MODELO. \
    Para uno de una empresa, pon ANTHROPIC_API_KEY u OPENAI_API_KEY, o GEMINI_API_KEY u OPENROUTER_API_KEY con MODELO.";

fn del_entorno(nombre: &'static str) -> Option<String> {
    env_opt(nombre).ok().flatten()
}

/// Los que se pueden usar con lo que hay en el entorno. Primero el de tu máquina.
pub fn con_llave() -> Vec<(String, Model)> {
    let modelo = del_entorno("MODELO");
    let mut hay = vec![];
    if let (Some(url), Some(m)) = (del_entorno("MODELO_URL"), &modelo) {
        // Ollama, llama.cpp, vLLM y otros hablan como OpenRouter.
        return vec![(format!("{m}, en {url}"), Model::new(OpenRouter::new("", m).url(&url)))];
    }
    if let Some(k) = del_entorno("ANTHROPIC_API_KEY") {
        hay.push(("Anthropic".into(), Model::new(Anthropic::new(k, "claude-opus-5-6"))));
    }
    if let Some(k) = del_entorno("OPENAI_API_KEY") {
        hay.push(("OpenAI".into(), Model::new(OpenAi::new(k, "gpt-6.3-astra"))));
    }
    if let (Some(k), Some(m)) = (del_entorno("GEMINI_API_KEY"), &modelo) {
        hay.push(("Gemini".into(), Model::new(Gemini::new(k, m))));
    }
    if let (Some(k), Some(m)) = (del_entorno("OPENROUTER_API_KEY"), &modelo) {
        hay.push(("OpenRouter".into(), Model::new(OpenRouter::new(k, m))));
    }
    hay
}

pub async fn preguntar() -> Outcome {
    let hay = con_llave();
    if hay.is_empty() {
        return Err(format!("Falta un modelo. {FALTA}").into());
    }
    let mut mal = 0;
    for (nombre, m) in hay {
        match m.say("Di hola en español, en tres palabras.").await {
            Ok(t) => println!("✓ {nombre}: {t}"),
            Err(f) => {
                mal += 1;
                println!("✗ {nombre}: {f}");
            }
        }
    }
    if mal == 0 { Ok(()) } else { Err("Alguna empresa no contestó.".into()) }
}

/// Un servidor de esta máquina imita a las cuatro. Cada una tiene su dirección, su forma de pedir y su forma de contestar.
pub async fn imitar() -> Outcome {
    println!("Un servidor de esta máquina imita a las cuatro empresas. Nada sale a internet.\n");
    let e = Fake::start().await;
    e.answer("POST /v1/messages", 200, json!({ "model": "imitación", "stop_reason": "end_turn", "content": [{ "type": "text", "text": "Hola." }], "usage": { "input_tokens": 5, "output_tokens": 2 } }));
    e.answer("POST /v1/responses", 200, json!({ "model": "imitación", "status": "completed", "output": [{ "type": "message", "content": [{ "type": "output_text", "text": "Hola." }] }], "usage": { "input_tokens": 5, "output_tokens": 2 } }));
    e.answer("POST /v1beta/interactions", 200, json!({ "model": "imitación", "status": "completed", "steps": [{ "type": "model_output", "content": [{ "type": "text", "text": "Hola." }] }], "usage": { "total_input_tokens": 5, "total_output_tokens": 2 } }));
    e.answer("POST /chat/completions", 200, json!({ "model": "imitación", "choices": [{ "finish_reason": "stop", "message": { "role": "assistant", "content": "Hola." } }], "usage": { "prompt_tokens": 5, "completion_tokens": 2 } }));
    let anthropic = Model::new(Anthropic::new("llave", "m").url(e.url()));
    let openai = Model::new(OpenAi::new("llave", "m").url(e.url()));
    let gemini = Model::new(Gemini::new("llave", "m").url(e.url()));
    let openrouter = Model::new(OpenRouter::new("llave", "m").url(e.url()));
    for (nombre, m) in [("Anthropic", &anthropic), ("OpenAI", &openai), ("Gemini", &gemini), ("OpenRouter", &openrouter)] {
        let dijo = m.say("Saluda").await?;
        println!("✓ {nombre:<11}{dijo}  {}", e.asked()[0].what);
    }

    println!("\nAhora Anthropic está saturado, y contesta el respaldo:");
    e.answer("POST /v1/messages", 529, json!({ "error": { "type": "overloaded_error", "message": "Overloaded" } }));
    let dijo = anthropic.or(openai).say("Saluda").await?;
    for (p, que) in e.asked().iter().zip(["saturado", dijo.as_str()]) {
        println!("  {}  {que}", p.what);
    }
    println!("\nPara preguntar de verdad, agrega --real. {FALTA}");
    Ok(())
}
