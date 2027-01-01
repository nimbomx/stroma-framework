use laravel::db;
use laravel::queue::{Queueable, job};

#[derive(Queueable)]
pub struct Cobrar {
    pub pedido: i64,
}

#[job]
impl Cobrar {
    async fn handle(self) -> laravel::Result<()> {
        db::query!("UPDATE pedidos SET estado = 'cobrado' WHERE id = {self.pedido}").update().await?;

        Ok(())
    }
}
