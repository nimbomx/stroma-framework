//! Las herramientas de la tienda, para el agente de otra persona.

use stroma::command::Outcome;
use stroma::mcp::{Mcp, Open, Token};
use stroma::prelude::*;
use stroma::program::Program;
use stroma::serde_json::{Value, json};
use stroma::testing::Web;
use stroma::tracing::instrument::WithSubscriber;
use stroma::tracing::subscriber::NoSubscriber;

use crate::tienda;

/// La llave del ejemplo. La tuya léela del entorno.
const LLAVE: &str = "llave-de-ejemplo";

async fn pedir(web: &Web, metodo: &str, params: Value) -> Value {
    let p = json!({ "jsonrpc": "2.0", "id": 1, "method": metodo, "params": params });
    let r = web.post("/mcp").header("accept", "application/json, text/event-stream").header("authorization", format!("Bearer {LLAVE}"));
    // Sin el registro de cada petición, para que se lea lo demás.
    let r = r.json(p).send().with_subscriber(NoSubscriber::default()).await;
    if r.status == 200 { r.json::<Value>()["result"].clone() } else { json!({ "status": r.status }) }
}

/// Un cliente conecta con tres puertas distintas y ve lo que cada una permite.
pub async fn ver() -> Outcome {
    let t = tienda::abrir().await?;
    let con = |permisos: &[&str]| Token { secret: LLAVE.into(), scopes: permisos.iter().map(|p| p.to_string()).collect() };
    let puertas = [
        ("Con la llave, sin permisos", Web::new(App::new("Tienda").merge(Mcp::new("Tienda", t.clone(), con(&[])).at("/mcp")))),
        ("Con la llave y el permiso de ver pedidos", Web::new(App::new("Tienda").merge(Mcp::new("Tienda", t.clone(), con(&["pedidos:ver"])).at("/mcp")))),
    ];
    for (nombre, web) in &puertas {
        println!("{nombre}, el agente ve:");
        for h in pedir(web, "tools/list", json!({})).await["tools"].as_array().into_iter().flatten() {
            println!("  {:<18}{}", h["name"].as_str().unwrap_or(""), h["description"].as_str().unwrap_or(""));
        }
        let r = pedir(web, "tools/call", json!({ "name": "pedidos_contar", "arguments": {} })).await;
        println!("  llama a pedidos_contar y recibe: {}\n", r["content"][0]["text"].as_str().unwrap_or("nada"));
    }
    let otra = Web::new(App::new("Tienda").merge(Mcp::new("Tienda", t, Token { secret: "otra".into(), scopes: vec![] }).at("/mcp")));
    println!("Con una llave equivocada, el servidor contesta {}.\n", pedir(&otra, "tools/list", json!({})).await["status"]);
    println!("Para conectar a tu propio agente: cargo run -p ejemplos --bin ia -- mcp --abierto");
    Ok(())
}

pub async fn abrir() -> Outcome {
    let t = tienda::abrir().await?;
    println!("Abierto en http://127.0.0.1:8123/mcp, solo para esta máquina y sin llave. Ciérralo con Ctrl+C.");
    println!("Agrégalo a tu agente como servidor MCP por HTTP, y pídele: «¿Cuánto cuesta la taza?»");
    println!("En Claude Code: claude mcp add --transport http tienda http://127.0.0.1:8123/mcp");
    Program::new().serve(App::new("Tienda").merge(Mcp::new("Tienda", t, Open).at("/mcp")), "127.0.0.1:8123").run().await?;
    Ok(())
}
