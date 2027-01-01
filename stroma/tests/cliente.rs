//! The client for other services, against a service of a test.

use stroma::client::client;
use stroma::prelude::*;
use stroma::testing::serve;

struct Clima;
/// Clima
#[api]
impl Clima {
    #[get("/hoy")]
    async fn hoy(&self) -> Result<String, Problem> {
        Ok("soleado".into())
    }
    #[get("/otro")]
    async fn otro(&self) -> stroma::axum::response::Response {
        stroma::http::see_other("/hoy")
    }
}

#[tokio::test]
async fn llama_a_otro_servicio_sin_seguir_desvios() {
    let clima = serve(App::new("Clima").mount("/", Clima)).await;
    let url = clima.url().to_string();
    assert_eq!(client().get(format!("{url}/hoy")).send().await.unwrap().text().await.unwrap(), "soleado");
    assert_eq!(client().get(format!("{url}/otro")).send().await.unwrap().status(), 303);
    assert_eq!(client().get(format!("{url}/nada")).send().await.unwrap().status(), 404);
}
