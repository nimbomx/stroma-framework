use laravel::db;
use laravel::prelude::*;
use laravel::view::View;
use serde::Serialize;

use crate::models::Producto;

#[derive(Serialize, db::FromRow)]
pub struct Fila {
    id: i64,
    nombre: String,
    descripcion: String,
    precio: i64,
    existencias: i64,
    categoria: String,
}

#[derive(Serialize)]
pub struct Lista {
    pagina: i64,
    productos: Vec<Fila>,
}

#[laravel::query]
pub struct Filtro {
    #[default = 1]
    #[validate(min_value(1))]
    pagina: i64,
}

async fn leer(pagina: i64) -> laravel::Result<Lista> {
    let salto = (pagina - 1) * 20;
    let productos = db::query!(
        "SELECT p.id, p.nombre, p.descripcion, p.precio, p.existencias, c.nombre AS categoria FROM productos p JOIN categorias c ON c.id = p.categoria_id ORDER BY p.id LIMIT 20 OFFSET {salto}"
    )
    .select_as::<Fila>()
    .await?;

    Ok(Lista { pagina, productos })
}

pub async fn lista(Query(filtro): Query<Filtro>) -> laravel::Result<Json<Lista>> {
    Ok(Json(leer(filtro.pagina).await?))
}

pub async fn uno(Params(id): Params<i64>) -> laravel::Result<Json<Fila>> {
    let fila: Option<Fila> = db::query!(
        "SELECT p.id, p.nombre, p.descripcion, p.precio, p.existencias, c.nombre AS categoria FROM productos p JOIN categorias c ON c.id = p.categoria_id WHERE p.id = {id}"
    )
    .select_one_as()
    .await?;

    Ok(Json(fila.or_abort(404)?))
}

pub async fn pagina(Query(filtro): Query<Filtro>) -> laravel::Result<View> {
    let Lista { pagina, productos } = leer(filtro.pagina).await?;

    Ok(view("tienda", data! { productos, siguiente => pagina + 1 }))
}

#[derive(Serialize)]
pub struct ListaOrm {
    pagina: i64,
    productos: Vec<Producto>,
}

/// The same list through models, which load the categories with a second query.
pub async fn lista_orm(Query(filtro): Query<Filtro>) -> laravel::Result<Json<ListaOrm>> {
    let productos = Producto::query()
        .with(Producto::categoria)
        .order_by(Producto::id.asc())
        .limit(20)
        .offset((filtro.pagina as u64 - 1) * 20)
        .get()
        .await?;

    Ok(Json(ListaOrm { pagina: filtro.pagina, productos }))
}

pub async fn uno_orm(Params(id): Params<i64>) -> laravel::Result<Json<Producto>> {
    let mut producto = Producto::find(id).await?.or_abort(404)?;
    producto.load(Producto::categoria).await?;

    Ok(Json(producto))
}
