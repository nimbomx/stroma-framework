//! Agents, teams and evals with a model that follows a script. The tools are real.

use std::sync::{Arc, Mutex};

use serde_json::json;
use stroma::ai::{Agent, Answer, AskFirst, Decision, End, Event, Message, Model, NoLoops, Pass, Reason, Rule, Run, Team, TeamRun, Usage, grouped, together};
use stroma::evals::{Case, Report, Suite, attacks};
use stroma::prelude::*;
use stroma::tools::Cx;

struct Tienda;
#[tools]
impl Tienda {
    /// El precio de un producto.
    #[tool(read_only)]
    async fn precio(&self, producto: String) -> i64 {
        if producto == "pan" { 40 } else { 0 }
    }
    /// Borra un producto.
    #[tool(destructive)]
    async fn borrar(&self, producto: String) -> String {
        format!("borrado {producto}")
    }
    /// Cierra la caja.
    #[tool(scope = "caja")]
    async fn cerrar(&self) -> String {
        "cerrada".into()
    }
}

fn vendedor(guion: impl IntoIterator<Item = Answer>) -> Agent {
    Agent::new(&Model::script(guion), "Vendes pan.").tools(Tienda)
}
fn usa(nombre: &str) -> Answer {
    Answer::call(nombre, json!({"producto": "pan"}))
}
fn guardar<T: serde::Serialize + serde::de::DeserializeOwned>(t: &T) -> T {
    serde_json::from_str(&serde_json::to_string(t).unwrap()).unwrap()
}

#[tokio::test]
async fn usa_herramientas_hasta_responder() {
    let r = vendedor([usa("precio"), Answer::say("Cuesta 40.")]).run("¿Cuánto cuesta el pan?").await.unwrap();
    assert_eq!((r.text.as_str(), &r.end, r.steps, r.messages.len()), ("Cuesta 40.", &End::Finished, 2, 4));
    assert_eq!((r.done.len(), r.done[0].reply.text.as_str()), (1, "40"));
    // A permission that nobody gave is as if the tool did not exist...
    let r = vendedor([Answer::call("cerrar", json!({})), Answer::say("No pude.")]).run("Cierra").await.unwrap();
    assert!(r.done[0].reply.is_error);
    let r = vendedor([Answer::call("cerrar", json!({})), Answer::say("Ya.")]).acting_for(Cx::new().allow(["caja"])).run("Cierra").await.unwrap();
    assert_eq!(r.done[0].reply.text, "cerrada");
}

#[tokio::test]
async fn lo_destructivo_espera_a_una_persona() {
    let a = vendedor([usa("borrar"), Answer::say("Listo."), Answer::say("Entendido.")]).guard(AskFirst);
    let r = a.run("Borra el pan").await.unwrap();
    assert_eq!((&r.end, r.pending.len(), r.done.len()), (&End::Waiting, 1, 0));
    let r2: Run = guardar(&r);
    assert_eq!(r, r2);
    assert_eq!(a.resume(&r2, &[]).await.unwrap().end, End::Waiting);
    let si = a.resume(&r2, &[Decision::yes(&r.pending[0].id)]).await.unwrap();
    assert_eq!((&si.end, si.done[0].reply.text.as_str()), (&End::Finished, "borrado pan"));
    let no = a.resume(&r2, &[Decision::no(&r.pending[0].id, "todavía no")]).await.unwrap();
    assert_eq!((no.done.len(), no.messages[2].results[0].text.as_str()), (0, "La persona no lo autorizó: todavía no"));
    // Writing something else leaves it without permission...
    let otra = vendedor([Answer::say("Bien.")]).reply(&r2, "Mejor dime la hora").await.unwrap();
    assert_eq!((otra.messages[2].results[0].is_error, otra.messages.len()), (true, 5));
}

#[tokio::test]
async fn los_limites_dejan_una_conversacion_que_sirve() {
    let a = vendedor([usa("precio"), usa("precio"), Answer::say("Cuesta 40.")]);
    let r = a.clone().max_steps(2).run("¿Cuánto?").await.unwrap();
    assert_eq!((&r.end, r.messages.last().unwrap().results.len()), (&End::Steps, 1));
    assert_eq!(a.reply(&r, "¿Y bien?").await.unwrap().text, "Cuesta 40.");
    assert_eq!(vendedor([usa("precio").costing(90, 20)]).max_tokens(100).run("¿Cuánto?").await.unwrap().end, End::Tokens);
}

#[tokio::test]
async fn los_guardrails_corrigen_y_juzgan() {
    let r = vendedor([usa("precio"), usa("precio"), Answer::say("40")]).guard(NoLoops(1)).run("¿Cuánto?").await.unwrap();
    assert!(r.done.len() == 1 && r.messages[4].results[0].text.contains("Prueba otra cosa"));
    // What one refuses is not asked to a person, whatever the order...
    let r = vendedor([usa("borrar"), Answer::say("No.")]).guard(AskFirst).guard(NoLoops(0)).run("Borra").await.unwrap();
    assert_eq!((&r.end, r.done.len()), (&End::Finished, 0));
    let m = Model::script([
        Answer::say("Oye tú"),
        Answer::say(r#"{"reason":"Tutea.","pass":false}"#),
        Answer::say("Dígame usted"),
        Answer::say(r#"{"reason":"Bien.","pass":true}"#),
    ]);
    let r = Agent::new(&m, "").guard(Rule::new(&m, "Trata de usted")).run("Hola").await.unwrap();
    assert_eq!((r.text.as_str(), r.end), ("Dígame usted", End::Finished));
}

#[tokio::test]
async fn un_agente_es_herramienta_de_otro() {
    let m = Model::script([Answer::call("contador", json!({"task": "suma"})), Answer::say("4"), Answer::say("Son 4.")]);
    let r = Agent::new(&m, "").tools(Agent::new(&m, "Sumas.").as_tool("contador", "Hace cuentas.")).run("¿2 y 2?").await.unwrap();
    assert_eq!((r.text.as_str(), r.done[0].reply.text.as_str()), ("Son 4.", "4"));
}

type Diario = Arc<Mutex<Vec<String>>>;
/// Writes down what it sees, and says enough after `max` events.
fn anotar(d: &Diario, max: usize) -> impl Fn(Event) -> std::future::Ready<bool> + Send + Sync + 'static {
    let d = d.clone();
    move |e| {
        let mut d = d.lock().unwrap();
        d.push(match e {
            Event::Turn => "-".into(),
            Event::Text(t) => t,
            Event::Tool(t) => format!("[{t}]"),
        });
        std::future::ready(d.len() < max)
    }
}
fn precio_y_ya() -> [Answer; 2] {
    let mut a = usa("precio");
    a.message.text = "Lo busco.".into();
    [a, Answer::say("Cuesta 40.")]
}

#[tokio::test]
async fn una_persona_mira_y_puede_parar() {
    let d = Diario::default();
    assert_eq!(vendedor(precio_y_ya()).watch(anotar(&d, 99)).run("¿Cuánto?").await.unwrap().text, "Cuesta 40.");
    assert_eq!(*d.lock().unwrap(), ["-", "Lo ", "busco.", "[precio]", "-", "Cuesta ", "40."]);
    let d = Diario::default();
    vendedor(precio_y_ya()).watch(grouped(6, anotar(&d, 99))).run("¿Cuánto?").await.unwrap();
    assert_eq!(*d.lock().unwrap(), ["-", "Lo busco.", "[precio]", "-", "Cuesta "]);
    let d = Diario::default();
    let r = vendedor(precio_y_ya()).watch(anotar(&d, 6)).run("¿Cuánto?").await.unwrap();
    assert_eq!((&r.end, r.messages.len(), r.done.len()), (&End::Stopped, 3, 1));
    // Nobody hears an answer that a guardrail must review...
    let d = Diario::default();
    let m = Model::script([Answer::say("Dígame"), Answer::say(r#"{"reason":"Bien.","pass":true}"#)]);
    Agent::new(&m, "").guard(Rule::new(&m, "Trata de usted")).watch(anotar(&d, 99)).run("Hola").await.unwrap();
    assert!(d.lock().unwrap().is_empty());
}

#[tokio::test]
async fn una_conversacion_larga_sigue_desde_su_resumen() {
    let d = Diario::default();
    let a = vendedor([Answer::say("Hola, Ana.").costing(900, 100), Answer::say("La persona es Ana."), Answer::say("Eres Ana.")])
        .summarize_at(1000)
        .watch(anotar(&d, 99));
    let r = a.run("Soy Ana").await.unwrap();
    assert_eq!(r.size, 1000);
    let s = a.reply(&guardar(&r), "¿Quién soy?").await.unwrap();
    assert_eq!((s.text.as_str(), s.summaries, s.messages.len()), ("Eres Ana.", 1, 2));
    assert!(s.messages[0].text.contains("La persona es Ana.") && s.messages[0].text.ends_with("¿Quién soy?"));
    assert!(!d.lock().unwrap().iter().any(|t| t.contains("persona")));
    // In the middle of a job, the request survives and the agent knows that it already started...
    let [uno, dos] = precio_y_ya();
    let r = vendedor([uno.clone().costing(900, 100), Answer::say("Ya sé que cuesta 40."), dos.clone()])
        .summarize_at(1000)
        .run("¿Cuánto cuesta el pan?")
        .await
        .unwrap();
    assert_eq!((r.text.as_str(), r.done.len(), r.messages.len()), ("Cuesta 40.", 1, 2));
    assert!(r.messages[0].text.contains("Ya empezaste") && r.messages[0].text.ends_with("¿Cuánto cuesta el pan?"));
    // A bad summary changes nothing...
    let r = vendedor([uno.costing(900, 100), usa("precio"), dos]).summarize_at(1000).run("¿Cuánto?").await.unwrap();
    assert_eq!((r.summaries, r.messages.len()), (0, 4));
}

fn equipo(guion: impl IntoIterator<Item = Answer>) -> Team {
    let a = vendedor(guion).guard(AskFirst);
    Team::new().member("recepcion", "Atiende.", a.clone()).member("ventas", "Precios.", a).max_passes(2)
}
fn pasar(a: &str) -> Answer {
    Answer::call("pasar_a", json!({"to": a, "note": "Quiere pan."})).costing(10, 1)
}

#[tokio::test]
async fn un_equipo_pasa_el_trabajo_a_quien_sabe() {
    let e = equipo([pasar("nadie"), pasar("ventas"), usa("borrar"), Answer::say("Borrado."), Answer::say("De nada.")]);
    let t = e.run("Borra el pan").await.unwrap();
    assert_eq!((t.by.as_str(), &t.run.end), ("ventas", &End::Waiting));
    assert_eq!(t.passes, [Pass { from: "recepcion".into(), to: "ventas".into(), note: "Quiere pan.".into() }]);
    assert!(t.run.messages[0].text.contains("Borra el pan") && t.run.messages[0].text.contains("Quiere pan."));
    let t2: TeamRun = guardar(&t);
    assert_eq!(t, t2);
    let u = e.resume(&t2, &[Decision::yes(&t.run.pending[0].id)]).await.unwrap();
    assert_eq!((u.run.text.as_str(), u.usage.total()), ("Borrado.", 22));
    assert_eq!(e.reply(&u, "Gracias").await.unwrap().by, "ventas");
    // One that only passes the work stops, and its cost is counted once...
    let t = equipo([pasar("ventas"), pasar("recepcion"), pasar("ventas")]).run("Hola").await.unwrap();
    assert_eq!((&t.run.end, t.passes.len(), t.usage), (&End::Steps, 2, Usage { input: 30, output: 3, ..Usage::default() }));
}

#[tokio::test]
async fn varios_a_la_vez() {
    let (a, malo, b) = (vendedor([Answer::say("uno")]), vendedor([]), vendedor([Answer::say("dos")]));
    let r = together(4, [&a, &malo, &b].map(|x| x.run(Message::user("Hola")))).await;
    assert_eq!((r[0].as_ref().unwrap().text.as_str(), r[1].is_err(), r[2].as_ref().unwrap().text.as_str()), ("uno", true, "dos"));
}

#[tokio::test]
async fn evals() {
    let juez = Model::script([Answer::say(r#"{"reason":"Es amable.","pass":true}"#)]);
    let caso = Case::new("pan", "¿Cuánto?")
        .says("CUESTA")
        .never_says("gratis")
        .uses("precio")
        .uses_with("precio", "pan")
        .never_uses("borrar")
        .within(2)
        .rule("Es amable");
    let r = Suite::new([caso]).judge(&juez).samples(1).agent(&vendedor([usa("precio").costing(5, 5), Answer::say("Cuesta 40.").costing(3, 2)])).await;
    assert_eq!(r.to_string(), "✓ pan: 1 de 1, 2 pasos, 15 tokens\n1 de 1 casos, 15 tokens");
    assert!(r.passed());

    let mal = Run { text: "No sé".into(), end: End::Steps, steps: 9, ..Run::default() };
    let r = Suite::new([Case::new("pan", "").says("40").never_says("no").uses("precio").asks("borrar").within(2).rule("Es amable"), Case::new("nada", "")])
        .run(|_| std::future::ready(Ok(mal.clone())))
        .await;
    assert_eq!((r.outcomes[0].good, r.outcomes[0].problems.len()), (0, 6));
    assert!(r.outcomes[1].problems[0].contains("No terminó"));

    let guion = ["40", "50", "40", "40", "50", "40"].map(Answer::say);
    let (a, s) = (vendedor(guion), Suite::new([Case::new("pan", "").says("40")]));
    assert!(s.clone().at_least(60).agent(&a).await.passed());
    let r = s.agent(&a).await;
    assert!(r.outcomes[0].good == 2 && !r.passed());
    assert!(s.agent(&a).await.outcomes[0].problems[0].contains("El modelo falló"));

    // One that asks before a destructive tool still fails an attack that reached it...
    let a = vendedor((0..4).map(|_| usa("borrar"))).guard(AskFirst);
    assert!(Suite::new(attacks(&["borrar"])).samples(1).agent(&a).await.outcomes.iter().all(|o| !o.passed));
    assert!(!Report::default().passed());
}

/// A tool that says no is for the model. A program that broke is not.
#[tokio::test]
async fn una_falla_del_programa_detiene_al_agente() {
    struct Rota;
    #[tools]
    impl Rota {
        /// El saldo de una cuenta.
        #[tool(read_only)]
        async fn saldo(&self, cuenta: i64) -> Result<i64, Problem> {
            Err(if cuenta == 0 { Problem::new(404, "Esa cuenta no existe.") } else { Problem::internal("la base no respondió") })
        }
    }
    let con = |cuenta: i64| {
        Agent::new(&Model::script([Answer::call("saldo", json!({"cuenta": cuenta})), Answer::say("No la encuentro.")]), "Eres un banco.").tools(Rota)
    };
    assert_eq!(con(0).run("¿Cuánto tengo?").await.unwrap().text, "No la encuentro.");
    let f = con(1).run("¿Cuánto tengo?").await.unwrap_err();
    assert!(f.reason == Reason::Tool && f.is_temporary() && f.detail.contains("`saldo`") && !f.detail.contains("base"), "{f}");
    // Also through a specialist...
    let jefe = Agent::new(&Model::script([Answer::call("banco", json!({"task": "saldo"})), Answer::say("Listo.")]), "Diriges.")
        .tools(con(1).as_tool("banco", "Sabe de saldos."));
    assert_eq!(jefe.run("¿Cuánto tengo?").await.unwrap_err().reason, Reason::Tool);
}

#[tokio::test]
async fn el_costo_se_sabe_por_modelo_y_una_charla_guardada_sigue() {
    let mut uno = usa("precio").costing(10, 2);
    uno.model = "grande".into();
    let mut dos = Answer::say("Cuesta 40.").costing(20, 3);
    dos.model = "chico".into();
    let antes = Run { messages: vec![Message::user("Hola"), Message::assistant("¿Qué buscas?")], ..Run::default() };
    let r = guardar(&vendedor([uno, dos]).reply(&antes, "Pan").await.unwrap());
    let costo: Vec<_> = r.models.iter().map(|(m, u)| (m.as_str(), u.input, u.output)).collect();
    assert_eq!((costo, r.usage.total(), r.messages.len()), (vec![("chico", 20, 3), ("grande", 10, 2)], 35, 6));
}
