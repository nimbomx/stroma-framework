//! Las rutas para medir. Con `/api/productos` y `/api/pedidos` son las mismas en cada versión de Stroma, para compararlas.

use std::sync::Arc;
use std::time::Duration;

use stroma::axum::response::Response;
use stroma::prelude::*;
use stroma::ws::{Client, Gateway, Hub, Upgrade};

use crate::Piezas;

#[data]
pub struct Bien {
    pub ok: bool,
}

/// Devuelve lo que oye.
struct Eco;
impl Gateway for Eco {
    type Data = ();
    async fn opened(&self, _: &Client<()>) {}
    async fn message(&self, c: &Client<()>, texto: String) {
        c.send(texto);
    }
}

pub struct Medir {
    ecos: Hub,
    origen: String,
}

impl Medir {
    pub fn new(p: &Piezas) -> Self {
        Self { ecos: p.ecos.clone(), origen: p.cuentas.rules().origin().into() }
    }
}

/// Medir
#[api]
impl Medir {
    /// Contesta sin tocar la base.
    #[get("/salud")]
    async fn salud(&self) -> Bien {
        Bien { ok: true }
    }

    /// Espera 50 ms, como quien llama a un servicio lento de fuera.
    #[get("/espera")]
    async fn espera(&self) -> Bien {
        stroma::tokio::time::sleep(Duration::from_millis(50)).await;
        Bien { ok: true }
    }

    /// Un WebSocket que repite lo que oye, hasta 4 KB.
    #[get("/eco")]
    async fn eco(&self, #[extract] up: Upgrade) -> Response {
        self.ecos.accept(up, &self.origen, Arc::new(Eco), ())
    }
}
