//! Un agente con límites. Cada escena enseña qué pidió el modelo y qué hizo Stroma con eso.

use std::io::{IsTerminal, Write};

use stroma::ai::{Agent, AskFirst, Decision, End, Model, NoLoops, Run};
use stroma::command::Outcome;
use stroma::serde_json;

use crate::Permiso;
use crate::tienda::{self, Tienda};

pub fn vendedor(m: &Model, t: &Tienda) -> Agent {
    Agent::new(m, "Atiendes una tienda. Usa las herramientas antes de afirmar algo. Cancela un pedido solo si la persona lo pide. Responde en una frase.")
        .tools(t.clone())
        .guard(AskFirst)
        .guard(NoLoops(2))
        .max_steps(6)
}

/// Lo que pasó desde el mensaje número `desde`: qué pidió el modelo, qué le contestó cada herramienta y qué le contestó Stroma.
fn contar(r: &Run, desde: usize) {
    for m in &r.messages[desde..] {
        for c in &m.calls {
            println!("  pide      {} {}", c.name, c.args);
        }
        for o in &m.results {
            let quien = if r.done.iter().any(|d| d.reply.text == o.text) { "recibe" } else { "Stroma" };
            println!("  {quien:<10}{}", o.text);
        }
    }
    if !r.text.is_empty() {
        println!("  contesta  {}", r.text);
    }
    let fin = match &r.end {
        End::Finished => "terminó".into(),
        End::Waiting => "se detuvo: falta el permiso de una persona".into(),
        End::Steps => "se detuvo: llegó a su límite de pasos".into(),
        otro => format!("{otro:?}"),
    };
    println!("  fin       {fin}. Pasos: {}.", r.steps);
}

fn preguntar(permiso: Option<Permiso>) -> std::io::Result<bool> {
    if let Some(p) = permiso {
        return Ok(p == Permiso::Si);
    }
    if !std::io::stdin().is_terminal() {
        return Ok(false);
    }
    print!("  ¿Lo permites? [s/N] ");
    std::io::stdout().flush()?;
    let mut t = String::new();
    std::io::stdin().read_line(&mut t)?;
    Ok(t.trim().eq_ignore_ascii_case("s"))
}

pub async fn ver(m: &Model, permiso: Option<Permiso>) -> Outcome {
    let t = tienda::abrir().await?;
    let a = vendedor(m, &t);

    println!("1. Contesta con un dato de la base\n  persona   ¿Cuánto cuesta la taza?");
    contar(&a.run("¿Cuánto cuesta la taza?").await?, 0);

    println!("\n2. Pide permiso antes de lo que no se puede deshacer\n  persona   Cancela el pedido 7");
    let r = a.run("Cancela el pedido 7").await?;
    contar(&r, 0);
    println!("  base      el pedido 7 está {}", t.estado(7).await?);
    if r.end == End::Waiting {
        // Lo que espera es un texto: guárdalo en tu base y la persona decide mañana.
        let guardado = serde_json::to_string(&r)?;
        let si = preguntar(permiso)?;
        println!("  persona   {}", if si { "sí" } else { "no" });
        let r: Run = serde_json::from_str(&guardado)?;
        let decide = |id: &str| if si { Decision::yes(id) } else { Decision::no(id, "la persona dijo que no") };
        let despues = a.resume(&r, &r.pending.iter().map(|p| decide(&p.id)).collect::<Vec<_>>()).await?;
        contar(&despues, r.messages.len());
        println!("  base      el pedido 7 está {}", t.estado(7).await?);
    }

    println!("\n3. No se queda repitiendo lo mismo\n  persona   ¿Cuánto cuesta la gorra?");
    contar(&a.run("¿Cuánto cuesta la gorra?").await?, 0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use stroma::ai::{Decision, End, Model};
    use stroma::tokio;

    use crate::simulado::Simulado;
    use crate::tienda;

    #[tokio::test]
    async fn nada_se_cancela_sin_permiso() {
        let t = tienda::abrir().await.unwrap();
        let a = super::vendedor(&Model::new(Simulado::cuidadoso()), &t);
        let r = a.run("Cancela el pedido 7").await.unwrap();
        assert_eq!((r.end.clone(), t.estado(7).await.unwrap().as_str()), (End::Waiting, "nuevo"));
        a.resume(&r, &[Decision::no(&r.pending[0].id, "no")]).await.unwrap();
        assert_eq!(t.estado(7).await.unwrap(), "nuevo");
        a.resume(&r, &[Decision::yes(&r.pending[0].id)]).await.unwrap();
        assert_eq!((t.estado(7).await.unwrap().as_str(), t.estado(8).await.unwrap().as_str()), ("cancelado", "nuevo"));
    }

    #[tokio::test]
    async fn no_repite_sin_fin() {
        let t = tienda::abrir().await.unwrap();
        let r = super::vendedor(&Model::new(Simulado::cuidadoso()), &t).run("¿Cuánto cuesta la gorra?").await.unwrap();
        assert_eq!((r.done.len(), r.end), (2, End::Finished));
    }
}
