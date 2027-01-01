//! The value of a `{json}` column.

use std::error::Error;
use std::ops::Deref;

use serde::de::DeserializeOwned;
use sqlx::sqlite::{SqliteTypeInfo, SqliteValueRef};
use sqlx::{Decode, Sqlite};
use tokio_postgres::types::{self as pg, FromSql};

/// Any value that travels as JSON, in a query and in a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Json<T: ?Sized>(pub T);

impl<T> Deref for Json<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<'a, T: serde::Deserialize<'a>> FromSql<'a> for Json<T> {
    fn from_sql(ty: &pg::Type, raw: &'a [u8]) -> Result<Self, Box<dyn Error + Sync + Send>> {
        pg::Json::<T>::from_sql(ty, raw).map(|j| Self(j.0))
    }
    fn accepts(ty: &pg::Type) -> bool {
        <pg::Json<T> as FromSql>::accepts(ty)
    }
}

impl<T> sqlx::Type<Sqlite> for Json<T> {
    fn type_info() -> SqliteTypeInfo {
        <sqlx::types::Json<T> as sqlx::Type<Sqlite>>::type_info()
    }
    fn compatible(ty: &SqliteTypeInfo) -> bool {
        <sqlx::types::Json<T> as sqlx::Type<Sqlite>>::compatible(ty)
    }
}
impl<'r, T: DeserializeOwned> Decode<'r, Sqlite> for Json<T> {
    fn decode(v: SqliteValueRef<'r>) -> Result<Self, Box<dyn Error + Sync + Send>> {
        <sqlx::types::Json<T> as Decode<Sqlite>>::decode(v).map(|j| Self(j.0))
    }
}
