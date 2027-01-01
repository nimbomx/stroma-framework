//! Consultas reales sobre una biblioteca: páginas, filtros, relaciones y choques.

use std::collections::HashMap;

use stroma::db::{self, Migrations, migrate};
use stroma::prelude::*;
use stroma::testing::databases;

#[data(row)]
#[derive(PartialEq)]
pub struct Libro {
    pub id: i64,
    pub titulo: String,
    pub autor: String,
    pub anio: Option<i64>,
    pub precio: i64,
}

#[derive(Debug, Fail, PartialEq)]
pub enum LibroFallo {
    #[fail(404, "No hay un libro {id}.")]
    NoExiste { id: i64 },
    #[fail(409, "Ya hay un libro con ese título.")]
    Repetido,
    #[fail(503, "La base no responde.")]
    Base,
}

impl From<db::Error> for LibroFallo {
    fn from(e: db::Error) -> Self {
        match e {
            db::Error::Unique(_) => Self::Repetido,
            _ => Self::Base,
        }
    }
}

pub fn libros() -> Migrations {
    Migrations::new("libros")
        .step("libros", "CREATE TABLE libros (id {id}, titulo TEXT NOT NULL UNIQUE, autor TEXT NOT NULL, anio {int}, precio {int} NOT NULL)")
        .step("resenas", "CREATE TABLE resenas (id {id}, libro_id {int} NOT NULL REFERENCES libros (id), texto TEXT NOT NULL, estrellas {int} NOT NULL)")
        .step("por autor", "CREATE INDEX libros_autor ON libros (autor, id)")
}

pub async fn alta(db: &Db, titulo: &str, autor: &str, anio: Option<i64>, precio: i64) -> Result<Libro, LibroFallo> {
    Ok(sql!("INSERT INTO libros (titulo, autor, anio, precio) VALUES ({titulo}, {autor}, {anio}, {precio}) RETURNING id, titulo, autor, anio, precio")
        .one(db)
        .await?)
}

pub async fn uno(db: &Db, id: i64) -> Result<Libro, LibroFallo> {
    let fila = sql!("SELECT id, titulo, autor, anio, precio FROM libros WHERE id = {id}").opt(db).await?;
    fila.ok_or(LibroFallo::NoExiste { id })
}

pub async fn pagina(db: &Db, numero: i64, por: i64) -> Result<(Vec<Libro>, i64), db::Error> {
    let salto = (numero - 1) * por;
    let filas = sql!("SELECT id, titulo, autor, anio, precio FROM libros ORDER BY titulo, id LIMIT {por} OFFSET {salto}").all(db).await?;
    Ok((filas, sql!("SELECT count(*) FROM libros").scalar(db).await?))
}

pub async fn despues_de(db: &Db, cursor: i64, por: i64) -> Result<Vec<Libro>, db::Error> {
    sql!("SELECT id, titulo, autor, anio, precio FROM libros WHERE id > {cursor} ORDER BY id LIMIT {por}").all(db).await
}

#[derive(Default)]
pub struct Filtros {
    pub autores: Vec<String>,
    pub desde: Option<i64>,
    pub texto: Option<String>,
    pub orden: String,
}

pub async fn buscar(db: &Db, f: &Filtros) -> Result<Vec<Libro>, db::Error> {
    let mut q = sql!("SELECT id, titulo, autor, anio, precio FROM libros WHERE 1 = 1");
    if !f.autores.is_empty() {
        q = q.and(sql!("AND autor IN ({f.autores})"));
    }
    if let Some(anio) = f.desde {
        q = q.and(sql!("AND anio >= {anio}"));
    }
    if let Some(t) = &f.texto {
        let parecido = format!("%{}%", t.to_lowercase());
        q = q.and(sql!("AND lower(titulo) LIKE {parecido}"));
    }
    let orden = match f.orden.as_str() {
        "precio" => sql!("ORDER BY precio, id"),
        "nuevos" => sql!("ORDER BY anio DESC NULLS LAST, id"),
        _ => sql!("ORDER BY titulo, id"),
    };
    q.and(orden).all(db).await
}

#[data(row)]
pub struct Resena {
    pub libro_id: i64,
    pub texto: String,
    pub estrellas: i64,
}

pub async fn fichas(db: &Db) -> Result<Vec<(Libro, Vec<Resena>)>, db::Error> {
    let todos: Vec<Libro> = sql!("SELECT id, titulo, autor, anio, precio FROM libros ORDER BY id LIMIT 50").all(db).await?;
    let ids: Vec<i64> = todos.iter().map(|l| l.id).collect();
    let mut de_cada: HashMap<i64, Vec<Resena>> = HashMap::new();
    for r in sql!("SELECT libro_id, texto, estrellas FROM resenas WHERE libro_id IN ({ids}) ORDER BY id").all::<Resena>(db).await? {
        de_cada.entry(r.libro_id).or_default().push(r);
    }
    Ok(todos.into_iter().map(|l| (de_cada.remove(&l.id).unwrap_or_default(), l)).map(|(r, l)| (l, r)).collect())
}

pub async fn importar(db: &Db, nuevos: &[(String, String, i64)]) -> Result<usize, LibroFallo> {
    db.tx(|tx| async move {
        for (titulo, autor, precio) in nuevos {
            sql!("INSERT INTO libros (titulo, autor, precio) VALUES ({titulo}, {autor}, {precio})").exec(&tx).await?;
        }
        Ok(nuevos.len())
    })
    .await
}

pub async fn resenar(db: &Db, libro: i64, texto: &str, estrellas: i64) -> Result<(), db::Error> {
    db.tx(|tx| async move {
        sql!("INSERT INTO resenas (libro_id, texto, estrellas) VALUES ({libro}, {texto}, {estrellas})").exec(&tx).await?;
        if estrellas == 1 {
            sql!("UPDATE libros SET precio = precio - 10 WHERE id = {libro}").exec(&tx).await?;
        }
        Ok(())
    })
    .await
}

pub async fn cambiar_precio(db: &Db, id: i64, antes: i64, ahora: i64) -> Result<bool, db::Error> {
    Ok(sql!("UPDATE libros SET precio = {ahora} WHERE id = {id} AND precio = {antes}").exec(db).await? == 1)
}

pub async fn resumen(db: &Db) -> Result<(i64, Vec<Libro>), db::Error> {
    stroma::tokio::try_join!(
        sql!("SELECT count(*) FROM libros").scalar(db),
        sql!("SELECT id, titulo, autor, anio, precio FROM libros ORDER BY id DESC LIMIT 5").all(db),
    )
}

#[stroma::tokio::test(crate = "stroma::tokio")]
async fn la_biblioteca_completa() {
    for db in databases("fondo_datos").await {
        migrate(&db, &[libros()]).await.unwrap();
        let aura = alta(&db, "Aura", "Fuentes", Some(1962), 100).await.unwrap();
        assert_eq!(alta(&db, "Aura", "Otro", None, 1).await, Err(LibroFallo::Repetido));
        assert_eq!(uno(&db, 99).await, Err(LibroFallo::NoExiste { id: 99 }));
        let nuevos = [("Pedro Páramo", "Rulfo", 90), ("Balún Canán", "Castellanos", 80)].map(|(t, a, p)| (t.to_string(), a.to_string(), p));
        assert_eq!(importar(&db, &nuevos).await, Ok(2));
        // Una repetida deshace también las que iban bien...
        let malos = [("Farabeuf", "Elizondo", 1), ("Aura", "Fuentes", 1)].map(|(t, a, p)| (t.to_string(), a.to_string(), p));
        assert_eq!(importar(&db, &malos).await, Err(LibroFallo::Repetido));

        let (hoja, total) = pagina(&db, 2, 2).await.unwrap();
        assert_eq!((hoja.len(), hoja[0].titulo.as_str(), total), (1, "Pedro Páramo", 3));
        assert_eq!(despues_de(&db, aura.id, 1).await.unwrap()[0].titulo, "Pedro Páramo");

        let titulos = async |f: Filtros| buscar(&db, &f).await.unwrap().into_iter().map(|l| l.titulo).collect::<Vec<_>>();
        assert_eq!(titulos(Filtros { texto: Some("AURA".into()), desde: Some(1900), ..Default::default() }).await, ["Aura"]);
        assert_eq!(
            titulos(Filtros { autores: vec!["Rulfo".into(), "Fuentes".into()], orden: "precio".into(), ..Default::default() }).await,
            ["Pedro Páramo", "Aura"]
        );
        assert_eq!(titulos(Filtros { orden: "nuevos".into(), ..Default::default() }).await[0], "Aura");

        resenar(&db, aura.id, "No la terminé", 1).await.unwrap();
        assert!(matches!(resenar(&db, 99, "¿?", 5).await, Err(db::Error::Reference(_))));
        let (f, vistas) = db::watch(fichas(&db)).await;
        assert_eq!(vistas.len(), 2);
        let f = f.unwrap();
        assert_eq!((f.len(), f[0].0.precio, f[0].1.len(), f[1].1.len()), (3, 90, 1, 0));

        assert!(cambiar_precio(&db, aura.id, 90, 95).await.unwrap());
        assert!(!cambiar_precio(&db, aura.id, 90, 50).await.unwrap());
        assert_eq!(resumen(&db).await.unwrap().0, 3);
    }
}
