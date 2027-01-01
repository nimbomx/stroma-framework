use laravel::db;
use laravel::prelude::*;
use serde::Serialize;

use crate::jobs::Cobrar;

#[laravel::input]
#[validate(anyone)]
pub struct NuevoPedido {
    producto_id: i64,
    #[validate(required, max_length(80))]
    cliente: String,
    #[validate(required, min_value(1), max_value(99))]
    cantidad: i64,
}

#[derive(Serialize, db::FromRow)]
pub struct Pedido {
    id: i64,
    producto_id: i64,
    cliente: String,
    cantidad: i64,
    total: i64,
    estado: String,
}

pub async fn crear(Valid(entrada): Valid<NuevoPedido>) -> laravel::Result<(StatusCode, Json<Pedido>)> {
    let pedido = db::transaction(async |tx| {
        let precio = db::query!(tx, "SELECT precio FROM productos WHERE id = {entrada.producto_id}")
            .scalar::<i64>()
            .await?
            .or_abort(404)?;
        let total = precio * entrada.cantidad;
        let pedido: Pedido = db::query!(
            tx,
            "INSERT INTO pedidos (producto_id, cliente, cantidad, total) VALUES ({entrada.producto_id}, {entrada.cliente}, {entrada.cantidad}, {total}) RETURNING id, producto_id, cliente, cantidad, total, estado"
        )
        .select_one_as()
        .await?
        .or_abort(500)?;
        // Laravel adds the job right after the commit.
        Cobrar { pedido: pedido.id }.dispatch().await?;

        Ok(pedido)
    })
    .await?;

    Ok((StatusCode::CREATED, Json(pedido)))
}
