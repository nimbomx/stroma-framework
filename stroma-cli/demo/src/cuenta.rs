//! La página privada de cada persona: sus pedidos, que cambian en vivo, y los agentes que autorizó.

use std::sync::Arc;

use maud::html;
use stroma::auth::{ACCOUNTS, Accounts, Identity};
use stroma::axum::response::Response;
use stroma::http;
use stroma::prelude::*;
use stroma::ws::{Client, Gateway, Hub, Upgrade};

use crate::Piezas;
use crate::paginas::Marco;
use crate::tienda::{NuevoPedido, PEDIR, Tienda, sala_de};

pub struct Cuenta {
    cuentas: Accounts,
    marco: Marco,
    tienda: Arc<Tienda>,
    vivos: Hub,
}

impl Cuenta {
    pub fn new(p: &Piezas, marco: &Marco, tienda: &Arc<Tienda>) -> Self {
        Self { cuentas: p.cuentas.clone(), marco: marco.clone(), tienda: tienda.clone(), vivos: p.vivos.clone() }
    }
}

/// Cada conexión oye solo lo de su persona, y lo que diga no importa.
struct Oye;
impl Gateway for Oye {
    type Data = i64;
    async fn opened(&self, c: &Client<i64>) {
        c.join(&sala_de(c.data));
    }
    async fn message(&self, _: &Client<i64>, _: String) {}
}

#[data]
pub struct Compra {
    pub producto_id: i64,
    pub cantidad: i64,
}

/// Cuenta
#[api(guard = Identity)]
impl Cuenta {
    /// La página de la persona.
    #[get("/")]
    async fn pagina(&self, yo: Identity) -> Result<Response, Problem> {
        let (pedidos, agentes) = (self.tienda.suyos(yo.user.id).await?, self.cuentas.tokens(yo.user.id).await?);
        Ok(self.marco.privada(
            &format!("Hola, {}", yo.user.name),
            "/cuenta",
            &yo.user,
            html! {
                @if yo.can(ACCOUNTS) { p { a href="/acceso/cuentas" { "Ver las cuentas y crear otras" } } }
                section class="card" data-pedidos {
                    h2 { "Tus pedidos" }
                    @if pedidos.is_empty() { p { "Todavía no pides nada. " a href="/tienda" { "Ve a la tienda" } "." } }
                    @else {
                        p class="muted" { "Un trabajo en segundo plano cobra cada pedido, y el cambio llega aquí sin recargar." }
                        table {
                            thead { tr { th scope="col" { "Pedido" } th scope="col" { "Producto" } th scope="col" { "Cantidad" } th scope="col" { "Total" } th scope="col" { "Estado" } } }
                            tbody aria-live="polite" {
                                @for p in &pedidos {
                                    tr { td { (p.id) } td { (p.producto_id) } td { (p.cantidad) } td { "$" (p.total) } td data-pedido=(p.id) { (p.estado) } }
                                }
                            }
                        }
                    }
                }
                section class="card" {
                    h2 { "Tus agentes" }
                    p { "Conecta Claude, Codex u otro cliente a " code { (self.marco.origen()) "/mcp" } ". Se abre el navegador, entras y eliges qué le permites." }
                    @for t in &agentes {
                        form class="fila" method="post" action={ "/cuenta/agentes/" (t.id) "/desconectar" } {
                            span { strong { (t.name) } @if !t.abilities.is_empty() { " " span class="muted" { (t.abilities.join(", ")) } } }
                            button { "Desconectar" }
                        }
                    }
                }
            },
        ))
    }

    /// Compra desde la página de la tienda.
    #[post("/pedidos")]
    async fn comprar(&self, yo: Identity, #[form] c: Compra) -> Result<Response, Problem> {
        yo.authorize(PEDIR)?;
        let nuevo = NuevoPedido { producto_id: c.producto_id, cliente: yo.user.name.clone(), cantidad: c.cantidad };
        // Dos segundos de espera, para que se vea el cambio en la página...
        self.tienda.pedir(Some(yo.user.id), nuevo, 2).await?;
        Ok(http::see_other("/cuenta"))
    }

    /// Le quita el acceso a un agente.
    #[post("/agentes/{id}/desconectar")]
    async fn desconectar(&self, yo: Identity, id: i64) -> Result<Response, Problem> {
        self.cuentas.delete_token(yo.user.id, id).await?;
        Ok(http::see_other("/cuenta"))
    }

    /// Los cambios de sus pedidos, por WebSocket.
    #[get("/vivo")]
    async fn vivo(&self, yo: Identity, #[extract] up: Upgrade) -> Response {
        self.vivos.accept(up, self.marco.origen(), Arc::new(Oye), yo.user.id)
    }
}
