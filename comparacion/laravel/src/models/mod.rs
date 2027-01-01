use laravel::model::{BelongsTo, model};

#[model(table = "categorias")]
pub struct Categoria {
    pub id: i64,
    pub nombre: String,
}

#[model(table = "productos")]
pub struct Producto {
    pub id: i64,
    pub nombre: String,
    pub descripcion: String,
    pub precio: i64,
    pub existencias: i64,
    #[serde(skip)]
    pub categoria_id: i64,

    #[belongs_to]
    pub categoria: BelongsTo<Categoria>,
}
