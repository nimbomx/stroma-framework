//! The macros of Stroma. Use them through the `stroma` crate, which re-exports them.

use proc_macro::TokenStream;

mod api;
mod data;
mod fail;
mod migrations;
mod sql;

/// Turns the methods of an `impl` into routes, and into tools with `#[api(tools = "prefix_")]`.
///
/// A parameter whose name is in the path comes from the path. In `GET` and `DELETE` the others come from the
/// query, and elsewhere the other one is the JSON body. Mark the exceptions: `#[query]` reads a whole struct from
/// the query, `#[form]` reads a form, and `#[extract]` takes any extractor of axum.
///
/// With `#[api(guard = Identity)]`, a parameter of that type is who asks, and the module can only be mounted
/// behind a guard that says it.
#[proc_macro_attribute]
pub fn api(args: TokenStream, item: TokenStream) -> TokenStream {
    api::api(args.into(), item.into()).unwrap_or_else(syn::Error::into_compile_error).into()
}

/// Makes a tool of each method marked with `#[tool]`, for models and MCP clients.
#[proc_macro_attribute]
pub fn tools(args: TokenStream, item: TokenStream) -> TokenStream {
    api::tools(args.into(), item.into()).unwrap_or_else(syn::Error::into_compile_error).into()
}

/// What travels as JSON: derives `Debug`, `Clone`, `Serialize`, `Deserialize` and `JsonSchema`.
/// `#[data(row)]` also reads it from the database.
#[proc_macro_attribute]
pub fn data(args: TokenStream, item: TokenStream) -> TokenStream {
    data::data(args.into(), item.into()).unwrap_or_else(syn::Error::into_compile_error).into()
}

/// Reads a struct from a row of PostgreSQL or SQLite, by the names of its fields. `#[row(json)]` reads a `{json}` column.
#[proc_macro_derive(Row, attributes(row))]
pub fn row(item: TokenStream) -> TokenStream {
    data::row(item.into()).unwrap_or_else(syn::Error::into_compile_error).into()
}

/// The failures of a module: each variant has the status and the sentence for the person, `#[fail(404, "Esa tarea no existe.")]`.
/// `#[fail(from)]` wraps another failure and keeps its answer.
#[proc_macro_derive(Fail, attributes(fail))]
pub fn fail(item: TokenStream) -> TokenStream {
    fail::fail(item.into()).unwrap_or_else(syn::Error::into_compile_error).into()
}

/// A query whose `{values}` always travel apart from the text: `sql!("SELECT * FROM tareas WHERE id = {id}")`.
#[proc_macro]
pub fn sql(item: TokenStream) -> TokenStream {
    sql::sql(item.into()).unwrap_or_else(syn::Error::into_compile_error).into()
}

/// The migrations of a module, from the `.sql` files of a folder of the project: `migrations!("agenda", "migraciones/agenda")`.
///
/// Each file is one, in the order of its number, such as `0001-citas.sql`. With `0002-indice.postgres.sql` and `0002-indice.sqlite.sql`,
/// each database has its own. Cargo only notices a new file if `build.rs` has `println!("cargo:rerun-if-changed=migraciones")`.
#[proc_macro]
pub fn migrations(item: TokenStream) -> TokenStream {
    migrations::migrations(item.into()).unwrap_or_else(syn::Error::into_compile_error).into()
}
