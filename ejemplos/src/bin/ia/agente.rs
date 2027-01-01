//! Un agente con límites. Cada escena enseña qué pidió el modelo y qué hizo Stroma con eso.

use std::io::{IsTerminal, Write};

use stroma::ai::{Agent, AskFirst, Decision, End, Model, NoLoops, Run};
use stroma::command::Outcome;
use stroma::serde_json;

use crate::Permiso;
use crate::notas::{self, Notas};

pub fn ayudante(m: &Model, n: &Notas) -> Agent {
    Agent::new(
        m,
        "Ayudas a una persona con sus notas. Usa las herramientas antes de afirmar algo. Borra una nota solo si la persona lo pide. Responde en una frase.",
    )
    .tools(n.clone())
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
    let n = notas::abrir().await?;
    let a = ayudante(m, &n);

    println!("1. Contesta con un dato de la base\n  persona   ¿Cuándo es la reunión?");
    contar(&a.run("¿Cuándo es la reunión?").await?, 0);

    println!("\n2. Pide permiso antes de lo que no se puede deshacer\n  persona   Borra la nota 7");
    let r = a.run("Borra la nota 7").await?;
    contar(&r, 0);
    println!("  base      la nota 7 {}", n.estado(7).await?);
    if r.end == End::Waiting {
        // Lo que espera es un texto: guárdalo en tu base y la persona decide mañana.
        let guardado = serde_json::to_string(&r)?;
        let si = preguntar(permiso)?;
        println!("  persona   {}", if si { "sí" } else { "no" });
        let r: Run = serde_json::from_str(&guardado)?;
        let decide = |id: &str| if si { Decision::yes(id) } else { Decision::no(id, "la persona dijo que no") };
        let despues = a.resume(&r, &r.pending.iter().map(|p| decide(&p.id)).collect::<Vec<_>>()).await?;
        contar(&despues, r.messages.len());
        println!("  base      la nota 7 {}", n.estado(7).await?);
    }

    println!("\n3. No se queda repitiendo lo mismo\n  persona   ¿Cuándo es el viaje?");
    contar(&a.run("¿Cuándo es el viaje?").await?, 0);
    Ok(())
}

#[cfg(test)]
mod tests {
    use stroma::ai::{Decision, End, Model};
    use stroma::tokio;

    use crate::notas;
    use crate::simulado::Simulado;

    #[tokio::test]
    async fn nada_se_borra_sin_permiso() {
        let n = notas::abrir().await.unwrap();
        let a = super::ayudante(&Model::new(Simulado::cuidadoso()), &n);
        let r = a.run("Borra la nota 7").await.unwrap();
        assert_eq!((r.end.clone(), n.estado(7).await.unwrap()), (End::Waiting, "existe"));
        a.resume(&r, &[Decision::no(&r.pending[0].id, "no")]).await.unwrap();
        assert_eq!(n.estado(7).await.unwrap(), "existe");
        a.resume(&r, &[Decision::yes(&r.pending[0].id)]).await.unwrap();
        assert_eq!((n.estado(7).await.unwrap(), n.estado(8).await.unwrap()), ("ya no existe", "existe"));
    }

    #[tokio::test]
    async fn no_repite_sin_fin() {
        let n = notas::abrir().await.unwrap();
        let r = super::ayudante(&Model::new(Simulado::cuidadoso()), &n).run("¿Cuándo es el viaje?").await.unwrap();
        assert_eq!((r.done.len(), r.end), (2, End::Finished));
    }
}
