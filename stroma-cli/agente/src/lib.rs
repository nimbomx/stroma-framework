//! La prueba de la plantilla.

pub mod ayudante;

#[cfg(test)]
#[stroma::tokio::test(crate = "stroma::tokio")]
async fn la_plantilla_responde_y_sus_evals_corren() {
    use stroma::ai::{Answer, Model};
    let guion = (0..5).map(|i| if i == 1 { Answer::say(r#"{"reason":"Lo dice","pass":true}"#) } else { Answer::say("Con tus notas.") });
    let m = Model::script(guion);
    let a = ayudante::ayudante(&m, stroma::tools::Toolbox::new());
    assert!(ayudante::casos(&m).samples(1).agent(&a).await.outcomes[0].passed);
}
