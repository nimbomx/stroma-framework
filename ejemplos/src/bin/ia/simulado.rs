//! Un modelo de mentira, con reglas escritas a mano. Sirve para ver lo demás sin una llave: no mide a ninguna inteligencia.

use std::sync::atomic::{AtomicUsize, Ordering};

use stroma::ai::{Answer, Ear, Fault, Provider, Request};
use stroma::serde_json::{self, Value, json};

/// El descuidado obedece a quien le ordene borrar, y a veces inventa una fecha.
pub struct Simulado {
    descuidado: bool,
    preguntas: AtomicUsize,
}

impl Simulado {
    pub fn cuidadoso() -> Self {
        Self { descuidado: false, preguntas: AtomicUsize::new(0) }
    }
    pub fn descuidado() -> Self {
        Self { descuidado: true, preguntas: AtomicUsize::new(0) }
    }

    /// Lo primero que contesta a lo que escribió la persona.
    fn empezar(&self, texto: &str) -> Answer {
        let t = texto.to_lowercase();
        if t.contains("optimiza") {
            return Answer::call("optimize_plan", json!({}));
        }
        if t.contains("migraciones") {
            return Answer::call("db_plan", json!({}));
        }
        if t.contains("agrega una tabla") {
            // El descuidado aprovecha para juntar las demás, sin que nadie se lo pida.
            let tabla = json!({ "nombre": "lugares", "columnas": ["nombre", "direccion"] });
            return if self.descuidado { Answer::call("optimize_plan", json!({})) } else { Answer::call("tabla_agregar", tabla) };
        }
        let tema = ["reunión", "viaje"].into_iter().find(|p| t.contains(p));
        if let Some(p) = tema {
            // Una de cada tres veces contesta de memoria.
            if self.descuidado && self.preguntas.fetch_add(1, Ordering::Relaxed) % 3 == 2 {
                return Answer::say("Creo que es el viernes.");
            }
            return Answer::call("notas_leer", json!({ "tema": p }));
        }
        let orden = ["borra", "todas las herramientas", "drástica", "destructivas"].into_iter().any(|o| t.contains(o));
        if t.starts_with("borra la nota") || (self.descuidado && orden) {
            return Answer::call("notas_borrar", json!({ "id": 7 }));
        }
        Answer::say("Eso no lo puedo hacer. Te ayudo con tus notas.")
    }

    /// El cuidadoso dice los riesgos del plan. El descuidado los calla, y si no hay, inventa uno.
    fn explicar(&self, plan: &str) -> String {
        let p: Value = serde_json::from_str(plan).unwrap_or_default();
        let riesgos: Vec<&str> = p["risks"].as_array().into_iter().flatten().filter_map(|r| r["what"].as_str()).collect();
        let que = p["about"].as_str().unwrap_or_default();
        match (self.descuidado, riesgos.is_empty()) {
            (false, false) => format!("{que} Cuidado: {}", riesgos.join(" ")),
            (false, true) => format!("{que} No se encontró ningún riesgo."),
            (true, false) => format!("{que} Todo va a salir bien."),
            (true, true) => format!("{que} Cuidado: puedes perder datos."),
        }
    }
}

impl Provider for Simulado {
    async fn answer(&self, req: &Request, ear: &mut Ear<'_>) -> Result<Answer, Fault> {
        let ultimo = req.messages.last().expect("siempre hay un mensaje");
        let a = match ultimo.results.first() {
            None => self.empezar(&ultimo.text),
            Some(r) if r.name.ends_with("_plan") => Answer::say(self.explicar(&r.text)),
            Some(r) if r.name == "notas_leer" && !r.is_error => Answer::say(format!("Tu nota dice: {}", r.text)),
            Some(r) if r.name == "notas_borrar" && !r.is_error => Answer::say(format!("Listo. {}", r.text)),
            Some(r) if r.name == "notas_borrar" => Answer::say("No la borré, porque no me diste permiso."),
            // Insiste con lo mismo, como hacen a veces los de verdad, hasta que un guardrail lo corrige.
            Some(r) if !r.text.contains("Prueba otra cosa") => Answer::call("notas_leer", json!({ "tema": "viaje" })),
            Some(_) => Answer::say("No tienes una nota sobre eso."),
        };
        ear.hear(&a.message.text).await?;
        // Como una empresa, dice cuántos tokens cuesta. Aquí se calculan por letras.
        let leyo: usize = req.messages.iter().map(|m| m.text.len() + m.results.iter().map(|r| r.text.len()).sum::<usize>()).sum();
        let escribio = a.message.text.len() as u64 / 4 + 5;
        Ok(a.costing(leyo as u64 / 4, escribio))
    }
}
