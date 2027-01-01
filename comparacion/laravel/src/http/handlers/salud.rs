use std::time::Duration;

use laravel::prelude::*;
use serde::Serialize;

#[derive(Serialize)]
pub struct Bien {
    pub ok: bool,
}

pub async fn salud() -> Json<Bien> {
    Json(Bien { ok: true })
}

/// Stands for a slow service outside, such as a payment.
pub async fn espera() -> Json<Bien> {
    tokio::time::sleep(Duration::from_millis(50)).await;

    Json(Bien { ok: true })
}
