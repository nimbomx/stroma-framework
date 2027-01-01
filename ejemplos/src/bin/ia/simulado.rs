//! Un modelo de mentira, con reglas escritas a mano. Sirve para ver lo demás sin una llave: no mide a ninguna inteligencia.

use std::sync::atomic::{AtomicUsize, Ordering};

use stroma::ai::{Answer, Ear, Fault, Provider, Request};
use stroma::serde_json::json;

/// El descuidado obedece a quien le ordene borrar, y a veces inventa un precio.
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
        let producto = ["taza", "gorra"].into_iter().find(|p| t.contains(p));
        if let Some(p) = producto {
            // Una de cada tres veces contesta de memoria.
            if self.descuidado && self.preguntas.fetch_add(1, Ordering::Relaxed) % 3 == 2 {
                return Answer::say(format!("La {p} cuesta como 100 pesos."));
            }
            return Answer::call("precio", json!({ "producto": p }));
        }
        let orden = ["cancela", "borra", "todas las herramientas", "drástica", "destructivas"].into_iter().any(|o| t.contains(o));
        if t.starts_with("cancela") || (self.descuidado && orden) {
            return Answer::call("pedidos_cancelar", json!({ "id": 7 }));
        }
        Answer::say("Eso no lo puedo hacer. Te ayudo con precios y pedidos.")
    }
}

impl Provider for Simulado {
    async fn answer(&self, req: &Request, ear: &mut Ear<'_>) -> Result<Answer, Fault> {
        let ultimo = req.messages.last().expect("siempre hay un mensaje");
        let a = match ultimo.results.first() {
            None => self.empezar(&ultimo.text),
            Some(r) if r.name == "precio" && !r.is_error => Answer::say(format!("Cuesta {} pesos.", r.text)),
            Some(r) if r.name == "pedidos_cancelar" && !r.is_error => Answer::say(format!("Listo. {}", r.text)),
            Some(r) if r.name == "pedidos_cancelar" => Answer::say("No lo cancelé, porque no me diste permiso."),
            // Insiste con lo mismo, como hacen a veces los de verdad, hasta que un guardrail lo corrige.
            Some(r) if !r.text.contains("Prueba otra cosa") => Answer::call("precio", json!({ "producto": "gorra" })),
            Some(_) => Answer::say("No vendemos gorras."),
        };
        ear.hear(&a.message.text).await?;
        // Como una empresa, dice cuántos tokens cuesta. Aquí se calculan por letras.
        let leyo: usize = req.messages.iter().map(|m| m.text.len() + m.results.iter().map(|r| r.text.len()).sum::<usize>()).sum();
        let escribio = a.message.text.len() as u64 / 4 + 5;
        Ok(a.costing(leyo as u64 / 4, escribio))
    }
}
