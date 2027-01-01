//! Stroma: un framework para APIs, sitios y agentes, inspirado en Nest y en Laravel.
//!
//! Empieza por `docs/inicio.md`. Cada pieza es un módulo, y las que traen dependencias pesadas van en su propia
//! característica de Cargo: `redis`, `bcrypt`, `client`, `mail`, `mcp`, `ai`, `images`, `video`, `islands`, y `s3` o `r2`.

extern crate self as stroma;

pub mod address;
#[cfg(feature = "ai")]
pub mod ai;
pub mod app;
pub mod auth;
#[cfg(feature = "backup")]
pub mod backup;
mod body;
pub mod cache;
#[cfg(all(feature = "chatgpt", unix))]
pub mod chatgpt;
#[cfg(feature = "client")]
pub mod client;
pub mod command;
pub mod compress;
#[cfg(feature = "client")]
pub mod connect;
pub mod db;
#[cfg(feature = "ai")]
pub mod evals;
pub mod events;
pub mod files;
mod form;
#[doc(hidden)]
pub mod hex;
pub mod http;
#[cfg(feature = "images")]
pub mod images;
#[cfg(feature = "islands")]
pub mod islands;
#[cfg(feature = "mail")]
pub mod mail;
#[cfg(feature = "mcp")]
pub mod mcp;
#[cfg(feature = "mcp")]
pub mod oauth;
pub mod openapi;
pub mod page;
mod problem;
pub mod program;
pub mod queue;
#[cfg(feature = "redis")]
pub mod redis;
pub mod testing;
pub mod tools;
pub mod ui;
mod validate;
pub mod vault;
#[cfg(feature = "video")]
pub mod video;
pub mod webhook;
pub mod ws;

pub use app::{App, Asked, Guard, Module, Routes};
pub use db::Db;
pub use form::Sent;
pub use problem::{FieldError, Problem};
pub use program::Program;
pub use stroma_macros::{Fail, Row, api, data, migrations, sql, tools};
pub use validate::{Validate, Validator};

// What the macros name, and what a project needs without adding it to its own Cargo.toml.
pub use {axum, clap, futures_util, jiff, maud, schemars, serde, serde_json, tokio, tokio_postgres, tracing, uuid};

/// What most files of a project need.
pub mod prelude {
    pub use crate::{App, Db, Fail, Guard, Module, Problem, Routes, Row, Validate, Validator, api, data, sql, tools};
    // Only its method, so that the name does not meet another...
    pub use crate::tools::Tools as _;
}

/// For the code that the macros write. Do not use it by hand.
#[doc(hidden)]
pub mod __ {
    pub use crate::validate::probe::{Probe, ViaCheck, ViaNone};
    pub use crate::{__check as check, __check_sent as check_sent, __check_tool as check_tool};
}
