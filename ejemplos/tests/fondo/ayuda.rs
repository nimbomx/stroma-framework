//! Un ayudante que recuerda cada conversación, no da precios y tiene un modelo de respaldo.

use stroma::ai::{Agent, Answer, Done, Ear, End, Fault, Guardrail, Model, Provider, Reason, Request, Run, Verdict};
use stroma::db::{Json, Migrations, migrate};
use stroma::prelude::*;
use stroma::queue::Failed;
use stroma::testing::databases;

pub fn tablas() -> Migrations {
    Migrations::new("ayuda")
        .step("charlas", "CREATE TABLE charlas (persona {int} PRIMARY KEY, estado {json} NOT NULL, gastado {int} NOT NULL, cambiada_en {int} NOT NULL)")
}

/// No deja salir un precio.
struct SinPrecios;
impl Guardrail for SinPrecios {
    async fn output(&self, text: &str, _: &[Done]) -> Verdict {
        if text.contains('$') { Verdict::Guide("No des precios. Di que están en la página del libro.".into()) } else { Verdict::Pass }
    }
    fn reviews(&self) -> bool {
        true
    }
}

pub fn ayudante(modelo: &Model) -> Agent {
    Agent::new(modelo, "Ayudas con la biblioteca. Si no sabes algo, dilo.").guard(SinPrecios).max_steps(6).max_tokens(40_000)
}

#[derive(Row)]
struct Guardada {
    #[row(json)]
    estado: Run,
}

/// Contesta y guarda la conversación de esa persona.
pub async fn conversar(db: &Db, modelo: &Model, persona: i64, texto: &str) -> Result<Run, Problem> {
    let agente = ayudante(modelo);
    let previa: Option<Guardada> = sql!("SELECT estado FROM charlas WHERE persona = {persona}").opt(db).await?;
    let r = match &previa {
        Some(g) => agente.reply(&g.estado, texto).await?,
        None => agente.run(texto).await?,
    };
    let (estado, gastado) = (Json(&r), r.usage.total() as i64);
    sql!(
        "INSERT INTO charlas (persona, estado, gastado, cambiada_en) VALUES ({persona}, {estado}, {gastado}, {db.now()})
         ON CONFLICT (persona) DO UPDATE SET estado = excluded.estado, gastado = excluded.gastado, cambiada_en = excluded.cambiada_en"
    )
    .exec(db)
    .await?;
    Ok(r)
}

/// Qué hace un trabajo cuando el modelo falla.
pub fn segun(f: Fault) -> Failed {
    if f.is_temporary() { Failed::retry(f) } else { Failed::discard(f) }
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn recuerda_y_no_da_precios() {
    for db in databases("fondo_ayuda").await {
        migrate(&db, &[tablas()]).await.unwrap();
        let modelo = Model::script([Answer::say("Hola, Ana."), Answer::say("Cuesta $100."), Answer::say("El precio está en su página.")]);
        assert_eq!(conversar(&db, &modelo, 1, "Hola").await.unwrap().text, "Hola, Ana.");
        let r = conversar(&db, &modelo, 1, "¿Cuánto cuesta Aura?").await.unwrap();
        assert_eq!((r.text.as_str(), &r.end), ("El precio está en su página.", &End::Finished));
        assert!(r.messages.iter().any(|m| m.text == "Hola"));
        assert_eq!(sql!("SELECT count(*) FROM charlas").scalar::<i64>(&db).await.unwrap(), 1);
    }
}

/// Un modelo que siempre falla por lo mismo.
struct Caido(Reason);
impl Provider for Caido {
    async fn answer(&self, _: &Request, _: &mut Ear<'_>) -> Result<Answer, Fault> {
        Err(Fault::new(self.0, "no hay servicio"))
    }
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn el_respaldo_entra_solo_si_el_primero_se_cayo() {
    let respaldo = || Model::script([Answer::say("Aquí estoy.")]);
    assert_eq!(Model::new(Caido(Reason::Down)).or(respaldo()).say("Hola").await.unwrap(), "Aquí estoy.");
    let f = Model::new(Caido(Reason::Key)).or(respaldo()).say("Hola").await.unwrap_err();
    assert!(matches!(segun(f), Failed::Discard(_)));
}
